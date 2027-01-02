"""Opt-in #82 coverage. Chromium + mock Tauri is not a native hit/recording test."""

import pytest_asyncio

from ui_support import capsule_action, enable_model, ready_capsule


@pytest_asyncio.fixture
async def stage_page(orb_page_72):
    page, shot, errors = orb_page_72
    await page.add_init_script('window.__stageV2 = true')
    await page.reload()
    await page.wait_for_function('__mock.layout?.frame && __mock.cfg.position && !morphing')
    yield page, shot
    assert not errors


async def test_reversible_reveal_and_reduced_motion(stage_page):
    pg, shot = stage_page
    result = await pg.evaluate('''async () => {
      const stage = await import('./app/stage.js'), morph = await import('./app/morph.js');
      const initial = stage.screenBall(), host = __mock.host, writes = __mock.resizeCount;
      // 照原型：往左长（flip-x）时胶囊以右端为锚，小球跟着胶囊左端走；往右长时小球不动。竖直方向始终不动
      let frames = 0, blank = 0, offset = 0, dy = 0, drift = 0, raf;
      const sample = () => {
        const p = stage.screenBall();
        const opacity = s => Number(getComputedStyle(document.querySelector(s)).opacity);
        frames++;
        if (!opacity('#app') || (!opacity('#orb .glass') && !opacity('.cap') && !opacity('#card'))) blank++;
        offset = Math.max(offset, Math.abs(p.x - initial.x));
        dy = Math.max(dy, Math.abs(p.y - initial.y));
        // 小球左边和胶囊（#bar）左边对齐：小球在胶囊左端
        const o = orb.getBoundingClientRect(), b = document.querySelector('#bar').getBoundingClientRect();
        drift = Math.max(drift, Math.abs(o.left - b.left));
        raf = requestAnimationFrame(sample);
      };
      sample();
      await expand('chat');
      const opened = __mock.layout;
      const closing = collapse();
      await new Promise(requestAnimationFrame);
      const before = morph.progress;
      const opening = expand();
      await Promise.resolve();
      const after = morph.progress;
      await Promise.all([closing, opening]);
      cancelAnimationFrame(raf);
      const flip = document.body.classList.contains('flip-x'),
        o = orb.getBoundingClientRect(), c = document.querySelector('#bar .cap').getBoundingClientRect();
      return {initial, frames, blank, offset, dy, drift, flip, eyeLeft: o.left - c.left, before, after, card: opened.card,
        same: __mock.host === host && __mock.resizeCount === writes,
        size: [innerWidth, innerHeight], open: S.open && !morphing && morph.progress === 1,
        strip: !!__mock.hitRegion, frameAdvanced: __mock.layout.frame > opened.frame};
    }''')
    assert result['initial'] == {'x': 2600, 'y': 760, 'width': 192, 'height': 192}
    assert result['frames'] > 1 and result['blank'] == 0 and result['dy'] <= 1 and result['drift'] <= 1
    # 小球在屏幕右半边：往左长，小球跟着胶囊左端最远走到「胶囊宽 − 球宽」（物理像素 ×2，含弹簧过冲）
    assert result['flip'] and 2 * (288 - 72) - 2 <= result['offset'] <= 2 * 288 * 1.06
    assert abs(result['eyeLeft']) <= 1, result
    assert result['before'] == result['after'] and result['open']
    assert result['same'] and result['size'] == [856, 728] and result['card'][2] == 340
    assert not result['strip'] and result['frameAdvanced']
    await pg.wait_for_function('document.activeElement === ask')
    await shot('stage_open')
    await pg.emulate_media(reduced_motion='reduce')
    await pg.keyboard.press('Escape')
    await pg.wait_for_function('!S.open && !morphing && !__mock.layout.card')
    assert await pg.evaluate('document.activeElement === orb && __mock.layout.hit.length === 1')
    # 收起后回到原位（胶囊右端）
    assert await pg.evaluate("(async () => (await import('./app/stage.js')).screenBall())()") == result['initial']
    assert await pg.evaluate('''async () => {
      const morph = await import('./app/morph.js');
      const p = expand();
      await Promise.resolve();
      const snap = morph.progress === 1 && !morphing;
      await p; await collapse();
      return snap && morph.progress === 0 && !morphing;
    }''')
    await shot('stage_closed')


async def test_reduced_motion_first_and_rapid_frames_match_host(stage_page):
    pg, _ = stage_page
    await pg.emulate_media(reduced_motion='reduce')
    await pg.reload()
    await pg.wait_for_function('__mock.layout?.frame && __mock.cfg.position && !morphing')
    frames = await pg.evaluate('''async () => {
      const stage = await import('./app/stage.js');
      const read = () => {
        const {origin, scale} = __mock.host, r = orb.getBoundingClientRect();
        const [x, y, w, h] = __mock.layout.orb;
        return [origin[0] + (x+w/2)*scale, origin[1] + (y+h/2)*scale,
                origin[0] + (r.left+r.width/2)*scale, origin[1] + (r.top+r.height/2)*scale];
      };
      const frames = [read()];
      for (const change of [expand, collapse, expand, collapse]) {
        await change(); await stage.settled(); frames.push(read());
      }
      await new Promise(requestAnimationFrame);
      frames.push(read());
      return frames;
    }''')
    # 程序记的小球和页面上的小球每一帧都在同一处；收起时回原位，展开时照原型在胶囊左端（往左长：左移「胶囊宽 − 球宽」）
    assert all(f[:2] == f[2:] for f in frames), frames
    assert frames[0] == frames[2] == frames[4] == frames[5] == [2696, 856, 2696, 856], frames
    assert frames[1] == frames[3] == [2696 - 2 * (288 - 72), 856] * 2, frames


async def test_negative_monitor_stale_frames_lens_and_grab(stage_page):
    pg, _ = stage_page
    result = await pg.evaluate('''async () => {
      const stage = await import('./app/stage.js'), win = await import('./app/window.js');
      const old = __mock.layout;
      __mock.screens = [{x:-2560, y:-1000, w:2560, h:1800, scale:2, primary:false}];
      __emit('stage:drag', [-2400, -840]);
      await stage.settled(); await win.settle();
      const frame = __mock.layout, invoke = __TAURI__.core.invoke;
      const late = await invoke('stage_hit', {frame:{...old, frame:frame.frame+1}, strip:null});
      const duplicate = await invoke('stage_hit', {frame, strip:null});
      const strip = await invoke('stage_hit', {frame:null, strip:[0,0]});
      const preserved = __mock.layout === frame;
      await refreshLens(true);
      const lens = __mock.lensArgs.at(-1);
      await expand();
      const card = __mock.layout.card;
      const box = win.orbBox();
      await (await import('./app/attach.js')).startGrab();
      return {late, duplicate, strip, preserved, lens, box, card, ball:stage.screenBall(),
        saved:__mock.cfg.position, grabs:__mock.grabStarted, origin:__mock.host.origin};
    }''')
    assert result['preserved'] and not any(result[k] for k in ('late', 'duplicate', 'strip'))
    assert result['origin'] == [-2560, -1000] and result['saved'] == [-1248, -468]
    assert result['ball'] == {'x': -2496, 'y': -936, 'width': 192, 'height': 192}
    lens = result['lens']
    assert [lens[k] for k in ('wx', 'wy', 'ww', 'wh')] == [-2496, -936, 192, 192]
    assert lens['x'] + lens['w'] / 2 == -2400 and lens['y'] + lens['h'] / 2 == -840
    assert result['card'][1] > result['box']['b'] and result['box']['l'] == 44
    assert result['grabs'] == 1


async def test_failed_region_restores_legacy_window(stage_page):
    pg, _ = stage_page
    await pg.evaluate('async () => { __mock.hitFails = true; await expand(); }')
    await pg.wait_for_function('!__mock.host && !document.body.classList.contains("stage") && !morphing')
    assert await pg.evaluate('[S.open, innerWidth, innerHeight, __mock.pos]') == [False, 96, 96, {'x': 1300, 'y': 380}]
    await pg.evaluate('expand()')
    await pg.wait_for_function('!!__mock.hitRegion')
    assert await pg.evaluate('S.open && innerWidth === 364 && __mock.hitRegion.bottom > __mock.hitRegion.top')
    await pg.evaluate('collapse()')
    assert await pg.evaluate('!S.open && !__mock.host && innerWidth === 96 && __mock.hitRegion.bottom === 0')


async def test_drop_filters_and_single_delivery(stage_page):
    pg, _ = stage_page
    await pg.evaluate('''() => {
      const [x,y,w,h] = __mock.layout.orb;
      const event = (type, x, y) => ({type, position:{x,y}, paths:['/mock/测试 文件.txt']});
      __emit('filedrop', event('drop', 2, 2));
      __mock.drop({payload:event('drop', x*2, y*2)});
      window.dropEvent = type => event(type, 2*x+w, 2*y+h);
      __emit('filedrop', dropEvent('enter'));
    }''')
    await pg.wait_for_function('orb.classList.contains("s-feed")')
    assert await pg.evaluate('!__mock.calls.includes("read_text_file")')
    await pg.evaluate('__emit("filedrop", {type:"over", position:{x:1,y:1}})')
    await pg.wait_for_function('!orb.classList.contains("s-feed")')
    await pg.evaluate('''() => {
      __emit('filedrop', dropEvent('enter'));
      __emit('filedrop', dropEvent('drop'));
      __mock.drop({payload:dropEvent('drop')});
    }''')
    await pg.wait_for_function('S.open && !morphing && S.attach.length > 0')
    assert await pg.evaluate('S.attach.map(a => a.name)') == ['测试 文件.txt']
    assert await pg.evaluate('__mock.calls.filter(c => c === "read_text_file").length') == 1
    assert await pg.evaluate('!__mock.calls.includes("chat") && __mock.layout.drops.length === 2 && ask.clientWidth > 0')


async def test_esc_preserves_pending_approval(stage_page):
    pg, _ = stage_page
    await enable_model(pg)
    await pg.evaluate('async () => { __mock.progressProbe = {limit:10}; await expand(); }')
    await pg.fill('#ask', '等确认')
    await pg.press('#ask', 'Enter')
    await pg.wait_for_function('!!__mock.progressRuns?.length')
    await pg.evaluate('__mock.progressRuns.at(-1).ask()')
    await pg.wait_for_function('orb.classList.contains("need")')
    await pg.keyboard.press('Escape')
    await pg.wait_for_function('!S.open && !morphing')
    assert await pg.evaluate('!!S.busy && orb.classList.contains("need") && !__mock.calls.includes("cancel_chat")')
    await pg.evaluate('expand()')
    assert await pg.evaluate('!!S.busy && !!__mock.layout.card && !__mock.calls.includes("cancel_chat")')


async def test_share_excludes_both_masks_then_observes_uncovered_cells(stage_page):
    pg, _ = stage_page
    await enable_model(pg)
    # 本用例测遮罩；严格金额准入需要可信的合成价格和上下文，不连接真实模型。
    await pg.evaluate('''() => {
      const m = __mock.cfg.models[0];
      m.input_cost = 0.01;
      m.output_cost = 0.02;
      m.ctx = 128000;
      m.caps_src = "exact";
      __mock.mockCost = 0.01;
      __emit("config");
    }''')
    await pg.wait_for_function(
        "S.cfg.models[0].ctx === 128000 && S.cfg.models[0].input_cost === 0.01 && S.cfg.models[0].caps_src === 'exact'"
    )
    await pg.evaluate('''async () => {
      const {startSharing, activeShare} = await import('./app/attach.js');
      startSharing(S.conv, {title:'mock', target:{kind:'screen', id:3}});
      window.share = activeShare(S.conv);
      __mock.sig = Array(576).fill(100);
      __mock.mask = __mock.sig.map((_,i) => i < 12);
      __mock.sig.fill(0, 0, 12);
    }''')
    await ready_capsule(pg)
    await capsule_action(pg, 'auto', 'mock')
    await pg.wait_for_function('share.base && share.base[0] === null')
    await pg.evaluate('''() => {
      __mock.mask = __mock.sig.map((_,i) => i >= 12 && i < 24);
      __mock.sig.fill(100, 0, 12).fill(0, 12, 24);
    }''')
    await pg.wait_for_function('share.base[0] === 100 && share.base[12] === null')
    assert await pg.evaluate('!__mock.calls.includes("capture_shared")')
    await pg.evaluate('__mock.sig.fill(200, 0, 12)')
    await pg.wait_for_function('!!__mock.sharedTarget', timeout=10000)
    assert await pg.evaluate('__mock.sharedTarget') == {'kind': 'screen', 'id': 3}
    assert await pg.evaluate('__mock.calls.filter(c => c === "capture_shared").length') == 1


async def test_drag_open_capsule_keeps_orb_at_left_end(stage_page):
    """照原型往左长时小球在胶囊左端：展开着拖动，小球跟着光标、始终在胶囊左端，收起回到胶囊右端那一处；拖过屏幕中线换边也不跳"""
    pg, _ = stage_page
    r = await pg.evaluate('''async () => {
      const stage = await import('./app/stage.js'), win = await import('./app/window.js');
      await expand('chat');
      const s = __mock.host.scale, at = () => stage.screenBall(), out = [];
      const left = () => { const o = orb.getBoundingClientRect(), b = document.querySelector('#bar').getBoundingClientRect(); return Math.abs(o.left - b.left); };
      // 先往左拖一点（还在右边，照旧往左长）；再拖到屏幕最左边（往左长放不下了：换成往右长，小球仍在左端、不跳）
      for (const dx of [-200, null]) {
        const b = at(), c = [dx === null ? 200 : b.x + b.width / 2 + dx, b.y + b.height / 2 + 40];
        __emit('stage:drag', c);
        await stage.settled();
        await new Promise(requestAnimationFrame);
        S.userMoved = true;
        await win.settle();
        const n = at();
        out.push({dx, flip: document.body.classList.contains('flip-x'), center: [n.x + n.width / 2, n.y + n.height / 2], want: c,
                  anchor: {...S.anchor}, ball: stage.ballPos(), left: left()});
      }
      await collapse();
      await stage.settled();
      const end = at();
      return {out, end, anchor: S.anchor, s};
    }''')
    for o in r['out']:
        assert abs(o['center'][0] - o['want'][0]) <= 1 and abs(o['center'][1] - o['want'][1]) <= 1, o
        assert o['left'] <= 1, o
        off = 288 - 72 if o['flip'] else 0
        assert abs(o['anchor']['x'] - (o['ball']['x'] + off)) <= 1 and abs(o['anchor']['y'] - o['ball']['y']) <= 1, o
    assert r['out'][0]['flip'] and not r['out'][1]['flip'], r['out']
    s = r['s']
    assert abs(r['end']['x'] - r['anchor']['x'] * s) <= 1 and abs(r['end']['y'] - r['anchor']['y'] * s) <= 1, r
