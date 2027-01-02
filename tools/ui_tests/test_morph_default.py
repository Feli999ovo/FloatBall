"""展开 / 收起照原型形变时间轴、点球只开胶囊有内容才出卡（#82 的行为搬到 main），舞台窗口开 / 关两条路径都测。

window：默认路径（改真窗口，FLOATBALL_STAGE_V2 没开）；stage：舞台窗口（__stageV2，#88）。
Chromium + mock Tauri：核对时间轴的数值、宽高比、出卡时机、收鼠标的区域；真机的空帧、截图要看 Windows 审计录制。
"""
import pytest
import pytest_asyncio

from ui_support import check, enable_model

REC = """async () => {
    const M = (await import('./app/morph.js')).M;
    const q = (s) => document.querySelector(s), bar = q('#bar'), card = q('#card'), orb = q('#orb'), app = q('#app');
    const glass = orb.querySelector('.glass'), cap = q('#bar .cap'), eye = orb.querySelector('.eye'), arc = orb.querySelector('.arc'), breath = orb.querySelector('.breath');
    window.__rec = [];
    // 原型 design-reference/index.html:2322,2454–2460,2550,2703–2706：松手启动计时，T > 0 才开始形变。
    // stage 隔离 CPU 1.5× 第 201 轮：REC 在首笔正进度写入的同一帧先读到 T=0，把 2 帧误数成 3 帧。
    // src/app/morph.js:116–126 在 T > 0 时写入玻璃的变形；观察该写入，用与 rAF 相同的帧时钟归属。
    let firstWriteFrame = null;
    const observer = !S.open && M.T === 0 && !M.anim ? new MutationObserver(() => {
        if (M.T > 0) {
            firstWriteFrame = document.timeline.currentTime;
            observer.disconnect();
        }
    }) : null;
    observer?.observe(glass, { attributes: true, attributeFilter: ['style'] });
    window.__stopRec = () => {
        observer?.disconnect();
        const rec = window.__rec;
        window.__rec = window.__stopRec = null;
        return { rec, firstWriteFrame };
    };
    const f = (t) => {
        if (!window.__rec) return;
        const cs = getComputedStyle(card), g = glass.getBoundingClientRect();
        __rec.push({ t, T: M.T, anim: !!M.anim, app: +getComputedStyle(app).opacity, glass: +getComputedStyle(glass).opacity,
            cap: +getComputedStyle(cap).opacity, card: +cs.opacity, cardOn: document.body.classList.contains('card'),
            barW: bar.getBoundingClientRect().width, eye: +getComputedStyle(eye).opacity, arc: +getComputedStyle(arc).opacity,
            core: orb.style.getPropertyValue('--core'), asp: g.width / g.height, jelly: orb.querySelector('.jelly').style.transform,
            breathTr: getComputedStyle(breath).transitionDuration, open: S.open, ofade: +getComputedStyle(orb.querySelector('.ofade')).opacity });
        requestAnimationFrame(f);
    };
    requestAnimationFrame(f);
}"""
STOP = "() => window.__stopRec()"
FRAME_AT = "async ([T, S, dir]) => (await import('./app/morph.js')).frameAt(T, S, dir)"
CAP_GEOM = """(() => { const q = (s) => document.querySelector(s), R = (el) => { const r = el.getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; };
    const cap = R(q('#bar .cap')), orb = R(q('#orb')), eyes = [...q('#orb').querySelectorAll('.eye')].map(R);
    return { cap, orbCy: orb[1] + orb[3] / 2, capCy: cap[1] + cap[3] / 2, eyes: eyes.map((e) => [e[2], e[3]]),
        eyeCx: (eyes[0][0] + eyes[1][0] + eyes[1][2]) / 2 - cap[0], eyeCy: (eyes[0][1] * 2 + eyes[0][3]) / 2 }; })()"""
EASE = lambda u: 2 * u * u if u < 0.5 else 1 - (-2 * u + 2) ** 2 / 2  # noqa: E731


@pytest_asyncio.fixture(params=["window", "stage"])
async def morph_page(request, orb_page):
    page, shot, errors = orb_page
    if request.param == "stage":
        await page.add_init_script("window.__stageV2 = true")
        await page.reload()
        await page.wait_for_function("__mock.layout?.frame && __mock.cfg.position && !morphing")
    await enable_model(page)  # 没配模型时卡片里是「先去设置」，展开就出卡片
    await page.wait_for_timeout(300)
    yield page, shot, errors, request.param
    check(not errors, f"没有前端报错 {errors}")


async def test_default_orb_geometry(morph_page):
    pg, _, _, mode = morph_page
    geom = await pg.evaluate("""async () => {
        const stage = await import('./app/stage.js'), r = orb.getBoundingClientRect();
        const frame = stage.host ? stage.screenBall() : {width: innerWidth * 2, height: innerHeight * 2};
        return [S.cfg.orb_size, r.width, r.height, frame.width, frame.height, __mock.hoverArea.r,
                document.querySelector('#bar').offsetWidth, getComputedStyle(orb.querySelector('.hl')).borderTopWidth];
    }""")
    assert geom == [96, 96, 96, 240, 240, 48, 96, '3px'], (mode, geom)
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("S.open && !morphing")
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    assert await pg.evaluate("""async () => {
        const stage = await import('./app/stage.js');
        return stage.host ? stage.screenBall() : {x: __mock.pos.x * 2, y: __mock.pos.y * 2,
            width: innerWidth * 2, height: innerHeight * 2};
    }""") == {'x': 2592, 'y': 760, 'width': 240, 'height': 240}


async def sample_cap_geom(pg):
    """等随机眨眼及回弹过渡结束，同一帧取样，避免再次眨眼。"""
    snapshot = await pg.wait_for_function(
        f"""() => {{
            const face = document.querySelector('#face'), eyes = [...document.querySelectorAll('#orb .eye')];
            if (!face || face.classList.contains('blink') || eyes.length !== 2) return false;
            if (!eyes.every(eye => eye.getAnimations().every(a => a.playState === 'finished'))) return false;
            return {CAP_GEOM};
        }}""",
        timeout=1000,
    )
    try:
        return await snapshot.json_value()
    finally:
        await snapshot.dispose()


async def capsule_hit(pg, mode):
    """只有胶囊时收鼠标的区域：(高, 宽 or None, 有没有卡片)"""
    if mode == "stage":
        lay = await pg.evaluate("__mock.layout")
        return max(h[3] for h in lay["hit"]), max(h[2] for h in lay["hit"]), bool(lay["card"])
    r = await pg.evaluate("__mock.hitRegion")
    return r["bottom"] - r["top"], None, await pg.evaluate("document.body.classList.contains('card')")


async def test_timeline_capsule_only(morph_page):
    pg, shot, errs, mode = morph_page
    await pg.evaluate("window.__up = 0; addEventListener('pointerup', () => (window.__up = performance.now()), true)")
    await pg.evaluate(REC)
    await pg.click("#orb")
    await pg.wait_for_timeout(1400)
    recording = await pg.evaluate(STOP)
    rec, first_write_frame = recording["rec"], recording["firstWriteFrame"]
    up = await pg.evaluate("__up")
    mv = [f for f in rec if f["anim"]]
    check(len(mv) > 20, f"[{mode}] 录到形变帧 {len(mv)}")
    t0 = next((f["t"] for f in rec if f["T"] > 0), None)
    if (first_write_frame is None or t0 is None or not 0 < up <= first_write_frame <= t0
            or sum(f["t"] == first_write_frame for f in rec) != 1):
        raise AssertionError(f"[{mode}] 缺少首笔正进度写入或无法归属录制帧：松手 {up}，写入帧 {first_write_frame}，首个正进度采样 {t0}")
    nf = sum(1 for f in rec if up <= f["t"] < first_write_frame)
    check(nf <= 2, f"[{mode}] 松手后一两帧内开始形变（中间 {nf} 帧）")
    end = next((f["t"] for f in rec if f["t"] > t0 and not f["anim"]), None)
    dur = round(end - t0) if end else None
    check(dur is not None and 850 <= dur <= 1000, f"[{mode}] 展开照原型 900ms 走完 {dur}ms")
    # 宽高比照原型：压扁峰值（T 60–120）约 1.45，T≈250 回到约 1.05
    asp = [(round(f["T"]), round(f["asp"], 2)) for f in mv]
    pk = [a for t, a in asp if 60 <= t <= 120]
    mid = [a for t, a in asp if 235 <= t <= 265]
    check(pk and 1.3 <= min(pk) and max(pk) <= 1.6 and mid and max(mid) <= 1.12, f"[{mode}] 压扁那段宽高比照原型 {asp[:12]}")
    check(all(f["breathTr"] in ("0s", "0s, 0s") for f in mv), f"[{mode}] 形变期间 .breath 不带 0.4s 过渡 {set(f['breathTr'] for f in mv)}")
    # 胶囊宽、球 / 胶囊交叉淡入每帧都和原型时间轴在同一个 T 上一致
    S = await pg.evaluate("orb.offsetWidth")
    off = []
    for f in mv[::3]:
        g = await pg.evaluate(FRAME_AT, [f["T"], S, -1])
        if abs(f["barW"] - g["gw"]) > 0.6 or abs(f["glass"] - (1 - g["xf"])) > 0.02 or abs(f["cap"] - g["xf"]) > 0.02:
            off.append((round(f["T"]), round(f["barW"], 1), round(g["gw"], 1), f["glass"], f["cap"]))
    check(not off, f"[{mode}] 每帧胶囊宽、交叉淡入照原型时间轴 {off[:3]}")
    core = [(round(f["T"]), float(f["core"] or 1)) for f in mv if 250 < f["T"] < 550]
    check(len(core) > 5 and all(b[1] <= a[1] for a, b in zip(core, core[1:]))
          and all(abs(c - (1 - EASE((t - 250) / 650))) < 0.03 for t, c in core) and core[-1][1] < 0.8,
          f"[{mode}] T 250–550 玻璃暗心渐清（原型 coreK） {core[:2]}…{core[-2:]}")
    # 原型 .x-ofade：一点开，球的暗底和透镜 0.3s 淡掉，压扁阶段（T≈200）球已清透
    of = [(round(f["t"] - t0), round(f["ofade"], 2)) for f in mv]
    check(any(dt <= 60 and o > 0.7 for dt, o in of) and all(o < 0.4 for dt, o in of if 220 <= dt <= 400),
          f"[{mode}] 暗底和透镜点开后 0.3s 淡掉（原型 .x-ofade） {of[:3]}…{[x for x in of if 200 <= x[0] <= 260][:3]}")
    sq = [f for f in mv if f["T"] < 400]
    check(sq and all(f["arc"] > 0.5 for f in sq[len(sq) // 2:]), f"[{mode}] 形变前半段眼睛眯成 ^^")
    k = [f["jelly"] for f in rec if f["t"] >= up][:3]
    check(any("scale" in j and "scale(1," not in j for j in k), f"[{mode}] 展开那一下弹簧第一两帧就走 {k}")
    check(all(not f["cardOn"] and f["card"] < 0.01 for f in rec), f"[{mode}] 点小球（新对话）只拉成胶囊，卡片一帧都不出")
    check(all(f["app"] > 0.999 for f in rec if f["t"] >= t0 + 50) and all(max(f["glass"], f["cap"]) >= 0.5 for f in mv),
          f"[{mode}] 形变途中球或胶囊每帧都看得见（浏览器里；真机空帧看审计）")
    h, w, card = await capsule_hit(pg, mode)
    check(not card and h <= 74 + 2 * 8 + 0.5 and (w is None or w <= 288 * 1.06 + 16), f"[{mode}] 只有胶囊时只有胶囊那一条收鼠标 高 {h} 宽 {w}")
    st = await pg.evaluate("[document.activeElement.id, orb.className.match(/s-\\w+/)[0], document.body.classList.contains('morph')]")
    check(st == ["ask", "s-idle", False], f"[{mode}] 展开后输入框聚焦、眼睛待机、交给 CSS 终态 {st}")
    await pg.wait_for_timeout(500)
    cg = await sample_cap_geom(pg)
    ex = 37  # 照原型：两条路径、往哪边长，眼睛都在胶囊左端圆帽中心
    check(abs(cg["cap"][2] - 288) < 0.6 and abs(cg["cap"][3] - 74) < 0.6 and abs(cg["capCy"] - cg["orbCy"]) < 0.6, f"[{mode}] 胶囊 288×74、和小球同一条中线 {cg}")
    check(all(abs(a - 8) < 0.3 and abs(b - 18) < 0.3 for a, b in cg["eyes"]) and abs(cg["eyeCx"] - ex) < 0.8 and abs(cg["eyeCy"] - cg["capCy"]) < 0.8,
          f"[{mode}] 胶囊里眼睛 8×18、在左端圆帽中心、竖直居中 {cg}")
    await shot(f"morph_{mode}_capsule")
    # 收起：1.5 倍速倒放
    await pg.evaluate(REC)
    await pg.evaluate("collapse()")
    await pg.wait_for_timeout(1300)
    rec = (await pg.evaluate(STOP))["rec"]
    mv = [f for f in rec if f["anim"]]
    dur = round(mv[-1]["t"] - mv[0]["t"]) if mv else None
    check(dur is not None and 530 <= dur <= 680, f"[{mode}] 收起照原型 1.5 倍速倒放约 600ms {dur}ms")
    of = [(round(f["t"] - mv[0]["t"]), round(f["ofade"], 2)) for f in mv]
    check(any(o < 0.3 for dt, o in of if dt <= 60) and all(o > 0.9 for dt, o in of if dt >= 330),
          f"[{mode}] 收起一开始暗底和透镜 0.3s 淡回 {of[:3]}…{[x for x in of if x[0] >= 330][:2]}")
    s = await pg.evaluate("[S.open, morphing, document.body.className.includes('collapsed'), getComputedStyle(document.querySelector('#app')).overflow]")
    check(s[:3] == [False, False, True] and s[3] == "clip", f"[{mode}] 收完、#app overflow: clip {s}")


async def test_card_timing(morph_page):
    pg, shot, errs, mode = morph_page
    watch = """() => { window.__cardAt = 0; const f = (t) => { if (document.body.classList.contains('card') && !__cardAt) __cardAt = performance.now(); else requestAnimationFrame(f); }; requestAnimationFrame(f); }"""
    # 新对话：点开只有胶囊；回车发送后 680ms 出卡
    await pg.click("#orb"); await pg.wait_for_timeout(1200)
    check(not await pg.evaluate("document.body.classList.contains('card')"), f"[{mode}] 新对话点开 1.2 秒还是只有胶囊")
    await pg.fill("#ask", "你好")
    await pg.evaluate(watch)
    t = await pg.evaluate("performance.now()")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__cardAt > 0", timeout=3000)
    d = await pg.evaluate("__cardAt") - t
    check(640 <= d <= 820, f"[{mode}] 回车后约 680ms 出卡（字先飞进眼睛） {round(d)}ms")
    await pg.wait_for_timeout(1500)
    h, w, card = await capsule_hit(pg, mode)
    check(card and h > 200, f"[{mode}] 出卡后收鼠标的区域扩到卡片 {h} {card}")
    await shot(f"morph_{mode}_card")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1300)
    # 已有消息的对话：点开 750ms 出卡
    await pg.evaluate(watch)
    t = await pg.evaluate("performance.now()")
    await pg.click("#orb")
    await pg.wait_for_function("__cardAt > 0", timeout=3000)
    d = await pg.evaluate("__cardAt") - t
    check(700 <= d <= 880, f"[{mode}] 有消息的对话点开 750ms 出卡 {round(d)}ms")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1300)
    # 打开某一页（菜单 / 小泡 / 快捷键）：马上出卡
    await pg.evaluate(watch)
    t = await pg.evaluate("performance.now()")
    await pg.evaluate("__emit('menu', 'history')")
    await pg.wait_for_function("__cardAt > 0", timeout=3000)
    d = await pg.evaluate("__cardAt") - t
    check(d <= 250, f"[{mode}] 菜单开「历史」立即出卡 {round(d)}ms")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1300)
    # 未配模型：马上出卡（卡片里是「先去设置」）
    await pg.evaluate("__mock.cfg.models = []; __mock.cfg.default_model = null; __emit('config')"); await pg.wait_for_timeout(200)
    await pg.evaluate("newChat()")
    await pg.evaluate(watch)
    t = await pg.evaluate("performance.now()")
    await pg.click("#orb")
    await pg.wait_for_function("__cardAt > 0", timeout=3000)
    d = await pg.evaluate("__cardAt") - t
    check(d <= 250, f"[{mode}] 未配模型时点开立即出卡 {round(d)}ms")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1300)


async def test_empty_enter_and_pending(morph_page):
    pg, shot, errs, mode = morph_page
    await pg.click("#orb"); await pg.wait_for_timeout(1100)
    await pg.fill("#ask", "   ")
    await pg.press("#ask", "Enter"); await pg.wait_for_timeout(1300)
    st = await pg.evaluate("[S.open, document.body.classList.contains('collapsed'), morphing, document.querySelectorAll('#msgs .m').length]")
    check(st == [False, True, False, 0], f"[{mode}] 空输入回车：收起、不发送 {st}")
    await pg.click("#orb"); await pg.wait_for_timeout(1100)
    await pg.evaluate("S.attach.push({ kind: 'file', name: 'a.txt', text: 'x' })")
    await pg.press("#ask", "Enter"); await pg.wait_for_timeout(300)
    check(await pg.evaluate("S.open"), f"[{mode}] 有附件时空回车不收起（照常发送）")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1300)
    # 等确认：点开立即出卡；收起后小球、「!」都在（审计 s15b）
    await pg.evaluate("__mock.progressProbe = { limit: 10 }")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.fill("#ask", "写周报")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("!!__mock.progressRuns?.length")
    await pg.evaluate("__mock.progressRuns.at(-1).ask()")
    await pg.wait_for_function("orb.classList.contains('need')")
    if mode == "window":
        await pg.evaluate("__mock.winHang = true")  # 程序主线程被占住、窗口调用迟迟不返回
        await pg.evaluate("__mock.hitLag = 900")  # 「藏」的区域比「露」晚落地：不排队的话小球一直藏着（真机 s15b）
    ORB_AT = "(() => { const r = orb.getBoundingClientRect(); return [Math.round(__mock.pos.x + r.left), Math.round(__mock.pos.y + r.top)]; })()"
    await pg.evaluate("void collapse()"); await pg.wait_for_timeout(2600)
    if mode == "window":
        r = await pg.evaluate("__mock.hitRegion")
        check(r != {"top": 0, "bottom": 1}, f"[{mode}] 等确认时收起：窗口区域最后不是「藏着」 {r}")
        hang = await pg.evaluate(ORB_AT)
        vis = await pg.evaluate("[document.body.className.includes('resizing'), +getComputedStyle(orb.querySelector('.glass')).opacity]")
        await pg.evaluate("__mock.hitLag = 0")
        await pg.evaluate("__mock.winHang = false")
        await pg.wait_for_timeout(1200)
        after = await pg.evaluate(ORB_AT)
        check(hang == after and not vis[0] and vis[1] > 0.99,
              f"[{mode}] 窗口调用一直不回时小球留在原处看得见（不被排到没挪动的大窗口左上角），回来后不跳 {hang} → {after} {vis}")
    v = await pg.evaluate("""(() => { const o = document.querySelector('#orb');
        return { cls: document.body.className, app: getComputedStyle(document.querySelector('#app')).opacity,
                 glass: getComputedStyle(o.querySelector('.glass')).opacity, need: getComputedStyle(o.querySelector('.need')).opacity, morphing }; })()""")
    check("collapsed" in v["cls"] and "resizing" not in v["cls"] and v["app"] == "1" and float(v["glass"]) > 0.99 and not v["morphing"],
          f"[{mode}] 等确认时收起后小球看得见、没卡在藏着的状态 {v}")
    await pg.evaluate("__mock.winHang = false")
    await pg.evaluate("__mock.hitRegion = null")
    await pg.click("#orb"); await pg.wait_for_timeout(300)
    check(await pg.evaluate("document.body.classList.contains('card')"), f"[{mode}] 有等你确认的事：点开立即出卡")
    await pg.evaluate("__mock.progressRuns.at(-1).done(); __mock.progressProbe = null")


async def test_peek_handoff_and_stationary_collapse(orb_page):
    """s03 / s04：小泡直接交接，换窗时用的是旧窗口里的球框，不是新窗口左上角。"""
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("showPeek('后台任务完成')")
    await pg.wait_for_function("document.body.classList.contains('peeking') && !morphing")
    state = await pg.evaluate("""async () => {
        const {M} = await import('./app/morph.js');
        const {peekBox} = await import('./app/peek.js');
        const anchor = {...peekBox.p};
        __mock.bridgeLog = []; __mock.posLog = []; __mock.winDelay = 45;
        const fading = hidePeek(); // 已经在淡出的旧 timer 不能在打开后再缩窗
        const opening = expand();
        const first = M.anim;
        await opening;
        const sameClock = !!first && M.anim === first;
        await fading;
        __mock.winDelay = 0;
        const lens = __mock.lensArgs.findLast(a => a.w > a.h);
        return {anchor, sameClock, open: S.open, positions: __mock.posLog, lens,
            padding: document.querySelector('#app').style.padding, peeking: document.body.classList.contains('peeking')};
    }""")
    assert state['sameClock'] and state['open'] and not state['peeking'] and not state['padding'], state
    assert len(state['positions']) == 1, state
    x, y = state['anchor']['x'], state['anchor']['y']
    lens = state['lens']
    assert lens['keepVisible'] and [lens[k] for k in ('wx', 'wy', 'ww', 'wh')] == [2*x, 2*y, 240, 240]
    await pg.wait_for_function("S.open && !morphing")
    result = await pg.evaluate("""async () => {
        const {hvTrack} = await import('./app/hover.js');
        const move = x => orb.dispatchEvent(new PointerEvent('pointermove', {bubbles:true, screenX:x, screenY:370}));
        move(922);
        await collapse();
        move(922); hvTrack(true);
        const still = !hv.t && !hv.shown;
        move(923);
        const real = !!hv.t;
        hvTrack(false);
        return {still, real, bridge: __mock.bridge, log: __mock.bridgeLog, pos: __mock.pos, region: __mock.hitRegion};
    }""")
    assert result['still'] and result['real'] and not result['bridge'], result
    assert result['log'] == [[x + 12, y + 12, 96]] * 2, result
    assert result['pos'] == state['anchor'] and result['region'] == {'top': 0, 'bottom': 0}, result
    assert not errs, errs


@pytest.mark.parametrize("size,x,y", [(96, 24, 25), (64, 1328, 812)])
async def test_clamped_window_collapse_keeps_anchor(orb_page, size, x, y):
    """左上与右下角：大窗被工作区推开，挂起时及复位后都应回到同一锚点。"""
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("size => { __mock.cfg.orb_size = size; __emit('config'); }", size)
    await pg.wait_for_function("size => innerWidth === size + 24 && !morphing", arg=size)
    await pg.evaluate("([x, y]) => { __mock.pos = {x, y}; return expand('chat'); }", [x, y])
    await pg.wait_for_function("S.open && !morphing")
    at = "() => { const r = orb.getBoundingClientRect(); return [__mock.pos.x + r.left, __mock.pos.y + r.top]; }"
    await pg.evaluate("() => { __mock.hitRegionLog = []; __mock.winHang = true; void collapse(); }")
    try:
        await pg.wait_for_function("__mock.hitRegionLog.some(r => r.bottom === 1) && __mock.hitRegion.bottom === 0")
        assert await pg.evaluate("document.body.classList.contains('big') && !document.body.classList.contains('resizing')")
        assert await pg.evaluate(at) == [x + 12, y + 12]
    finally:
        await pg.evaluate("__mock.winHang = false")
    await pg.wait_for_function("!morphing && !document.body.classList.contains('big')")
    assert await pg.evaluate(at) == [x + 12, y + 12]
    assert not errs


@pytest.mark.parametrize("size", [60, 84, 96])
async def test_capsule_fixed_any_orb_size(morph_page, size):
    pg, shot, errs, mode = morph_page
    await pg.evaluate(f"Object.assign(__mock.cfg, {{ orb_size: {size} }}); __emit('config')")
    await pg.wait_for_timeout(500)
    await pg.evaluate("expand('chat')"); await pg.wait_for_timeout(1700)
    cg = await sample_cap_geom(pg)
    ex = 37  # 照原型：两条路径、往哪边长，眼睛都在胶囊左端圆帽中心
    check(abs(cg["cap"][2] - 288) < 0.6 and abs(cg["cap"][3] - 74) < 0.6 and abs(cg["capCy"] - cg["orbCy"]) < 0.6, f"[{mode}] 球 {size}：胶囊 288×74、同一条中线 {cg}")
    check(all(abs(a - 8) < 0.3 and abs(b - 18) < 0.3 for a, b in cg["eyes"]) and abs(cg["eyeCx"] - ex) < 0.8, f"[{mode}] 球 {size}：眼睛 8×18 在圆帽中心 {cg}")
    g = await pg.evaluate(FRAME_AT, [550, size, -1])
    check(abs(size * 0.97 * g["sy"] - 74) < 0.1, f"球 {size}：拉伸末纵向压到胶囊高 74 sy={g['sy']:.3f}")
    gap = await pg.evaluate("""(() => { const c = document.querySelector('#bar .cap').getBoundingClientRect(), k = document.querySelector('#card').getBoundingClientRect();
        return k.top >= c.bottom ? k.top - c.bottom : c.top - k.bottom; })()""")
    check(abs(gap - 8) < 0.6, f"[{mode}] 球 {size}：卡片离胶囊边 8 {gap}")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1300)


ESC_REC = """async () => {
    const { M } = await import('./app/morph.js');
    const q = (s) => document.querySelector(s), orb = q('#orb'), bar = q('#bar'), glass = orb.querySelector('.glass'),
        cap = q('#bar .cap'), card = q('#card');
    const rec = window.__escRec = { keyAt: null, started: false, samples: [], stopped: false, off: null };
    const onKeyCapture = (e) => { if (e.key === 'Escape' && rec.keyAt === null) rec.keyAt = performance.now(); };
    const onKeyBubble = (e) => {
        if (e.key !== 'Escape' || rec.keyAt === null || rec.started) return;
        // 文档的 keydown 处理（collapse -> morphTo）已同步排好 morph 的 rAF；同一轮再排观察 rAF，
        // 让每帧先跑 morph 的 tick/apply，再采样，T、样式与 rAF 帧时间属于同一帧。
        rec.started = true;
        requestAnimationFrame(sample);
    };
    addEventListener('keydown', onKeyCapture, true);
    addEventListener('keydown', onKeyBubble, false);
    rec.off = () => {
        removeEventListener('keydown', onKeyCapture, true);
        removeEventListener('keydown', onKeyBubble, false);
    };
    const sample = (now) => {
        if (rec.stopped) return;
        const g = glass.getBoundingClientRect(), c = cap.getBoundingClientRect(), o = orb.getBoundingClientRect(), b = bar.getBoundingClientRect();
        rec.samples.push({
            dt: now - rec.keyAt, T: M.T, anim: !!M.anim, open: S.open,
            glassOp: +getComputedStyle(glass).opacity, capOp: +getComputedStyle(cap).opacity,
            glassW: g.width, glassH: g.height, capW: c.width, orbW: o.width, orbH: o.height, barW: b.width,
            cardOp: +getComputedStyle(card).opacity, cardOn: document.body.classList.contains('card'),
            collapsed: document.body.classList.contains('collapsed'),
        });
        requestAnimationFrame(sample);
    };
}"""
ESC_STOP = """() => {
    const rec = window.__escRec;
    if (!rec) return null;
    rec.stopped = true;
    rec.off?.();
    delete window.__escRec;
    return { keyAt: rec.keyAt, samples: rec.samples };
}"""


async def record_esc_collapse(pg, with_card):
    """展开后按实际 Escape 键，按页面收到 keydown 的时刻录制倒放帧。"""
    await pg.evaluate("async () => { if (S.open) await collapse(); }")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.evaluate("newChat()")
    await pg.evaluate("expand('chat')" if with_card else "expand()")
    await pg.wait_for_function("S.open && !morphing")
    if with_card:
        check(await pg.evaluate("document.body.classList.contains('card') && S.card"), "Esc 前卡片已展开")
    else:
        check(await pg.evaluate("!document.body.classList.contains('card') && !S.card"), "Esc 前只有胶囊")
    await pg.wait_for_timeout(120)
    await pg.evaluate(ESC_REC)
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')", timeout=3000)
    await pg.wait_for_timeout(120)
    rec = await pg.evaluate(ESC_STOP)
    check(rec and rec["keyAt"] is not None, "收到实际 Escape keydown")
    assert rec is not None
    return rec


@pytest.mark.parametrize("with_card", [False, True])
async def test_esc_collapse_from_keydown(morph_page, with_card):
    """Esc 实际按键起算：卡片与仅胶囊路径都应立刻按 1.5 倍速倒放，+450ms 近球、+650ms 成球。"""
    pg, shot, errs, mode = morph_page
    rec = await record_esc_collapse(pg, with_card)
    samples = rec["samples"]
    check(len(samples) > 10, f"[{mode}/{with_card}] 录到 Esc 收起帧 {len(samples)}")
    first = next((s for s in samples if s["T"] < 900), None)
    check(first is not None and 0 <= first["dt"] <= 120,
          f"[{mode}/{with_card}] 按下 Esc 后一两帧内开始倒放 {first and round(first['dt'])}ms")
    assert first is not None
    # 每帧都在 morph tick/apply 之后采样：T 必须跟 rAF 帧时间（按原型 1.5 倍速）对得上，透明度也跟同一个 T 对得上。
    for s in samples:
        if not s["anim"] or s["T"] <= 0:
            continue
        want_T = max(0.0, min(900.0, 900.0 - 1.5 * s["dt"]))
        xf = max(0.0, min(1.0, (s["T"] - 430.0) / 120.0))
        check(abs(s["T"] - want_T) <= 18,
              f"[{mode}/{with_card}] Esc 后 T 与帧时间匹配 dt={s['dt']:.1f} T={s['T']:.1f} 期望 {want_T:.1f}")
        check(abs(s["glassOp"] - (1 - xf)) <= 0.03 and abs(s["capOp"] - xf) <= 0.03,
              f"[{mode}/{with_card}] 透明度与 T 同一帧 dt={s['dt']:.1f} T={s['T']:.1f} 玻璃/胶囊 {s['glassOp']:.2f}/{s['capOp']:.2f} 期望 {1 - xf:.2f}/{xf:.2f}")
    end = next((s for s in samples if s["dt"] >= first["dt"] and not s["anim"] and s["T"] == 0), None)
    dur = round(end["dt"]) if end else None
    check(end is not None and dur is not None and 550 <= dur <= 700, f"[{mode}/{with_card}] Esc 起算 1.5 倍速倒放约 600ms 走完 {dur}ms")
    assert end is not None and dur is not None
    after = lambda ms, max_delay: next((s for s in samples if ms <= s["dt"] <= ms + max_delay), None)
    s300 = after(300, 35)
    check(s300 is not None, f"[{mode}/{with_card}] 录到 Esc+300ms 到点帧（不拿更早帧冒充）")
    assert s300 is not None
    asp300 = s300["glassW"] / s300["glassH"]
    check(s300["glassOp"] >= 0.5 and s300["capOp"] <= 0.5 and 112 <= s300["glassW"] <= 185 and 1.35 <= asp300 <= 2.5,
          f"[{mode}/{with_card}] Esc+300ms 仍是拉长的小胶囊（玻璃交叉淡入） {s300['glassW']:.1f}×{s300['glassH']:.1f} 宽高比 {asp300:.2f} 透明度 {s300['glassOp']:.2f}/{s300['capOp']:.2f}")
    s450 = after(450, 35)
    check(s450 is not None, f"[{mode}/{with_card}] 录到 Esc+450ms 到点帧")
    assert s450 is not None
    asp450 = s450["glassW"] / s450["glassH"]
    check(s450["glassOp"] >= 0.8 and s450["capOp"] <= 0.2 and s450["glassW"] <= 120 and s450["glassH"] >= 72 and asp450 <= 1.38,
          f"[{mode}/{with_card}] Esc+450ms 已近球 {s450['glassW']:.1f}×{s450['glassH']:.1f} 宽高比 {asp450:.2f} 透明度 {s450['glassOp']:.2f}/{s450['capOp']:.2f}")
    if with_card and mode == "window":
        check(s450["cardOp"] <= 0.05, f"[{mode}] Esc 时卡片立刻随倒放收回 透明度 {s450['cardOp']:.2f}")
    if not with_card:
        check(not s450["cardOn"], f"[{mode}] 仅胶囊路径 Esc 不冒出卡片")
    done = [s for s in samples if s["dt"] >= end["dt"] and not s["anim"] and s["T"] == 0]
    s650 = next((s for s in done if 650 <= s["dt"] <= 720), None)
    check(s650 is not None, f"[{mode}/{with_card}] 录到 Esc+650ms 附近成球帧")
    assert s650 is not None
    asp650 = s650["glassW"] / s650["glassH"]
    check(s650["glassOp"] >= 0.8 and 85 <= s650["glassW"] <= 118 and 0.78 <= asp650 <= 1.32,
          f"[{mode}/{with_card}] Esc+650ms 已成球 {s650['glassW']:.1f}×{s650['glassH']:.1f} 宽高比 {asp650:.2f}")
    if with_card and mode == "window":
        check(s650["cardOp"] <= 0.05, f"[{mode}] Esc 后卡片保持收起 透明度 {s650['cardOp']:.2f}")
    st = await pg.evaluate("[S.open, morphing, document.body.classList.contains('collapsed'), document.body.classList.contains('big'), S.card]")
    check(st[0] is False and st[1] is False and st[2] and not st[3] and not st[4],
          f"[{mode}/{with_card}] Esc 收起完成：小球态、无卡片 {st}")
    await shot(f"esc_{mode}_{'card' if with_card else 'capsule'}")
    check(not errs, f"[{mode}/{with_card}] 没有前端报错 {errs}")
