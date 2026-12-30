"""短屏的两条展开路径：按胶囊直边量间距，不把球框、圆角或阴影当成边。"""

import pytest

from ui_support import enable_model


@pytest.mark.parametrize('stage', [False, True], ids=['window', 'stage'])
@pytest.mark.parametrize('y, up', [(380, True), (40, False)], ids=['bottom', 'top'])
async def test_chat_gap(orb_page, stage, y, up):
    pg, _, errors = orb_page
    if stage:
        await pg.add_init_script('window.__stageV2 = true')
        await pg.reload()
        await pg.wait_for_function('__mock.layout?.frame && __mock.cfg.position && !morphing')
    await enable_model(pg)
    await pg.evaluate('''async y => {
        __mock.mon.h = 520;
        if (__mock.host) await (await import('./app/stage.js')).move([720, 2 * (y + 60)]);
        else __mock.pos = {x: 300, y};
        __mock.replyText = '你好！这是审计用的本地假模型。\\n\\n1. 第一项\\n2. 第二项';
        await expand('chat');
    }''', y)
    await pg.fill('#ask', 'hello')
    await pg.press('#ask', 'Enter')
    await pg.wait_for_function('!S.busy && document.querySelector(".m.ai .meta button")')
    # 落定晃动会短暂缩放胶囊，等它还原再量。末行生成后还要等两帧收回预放开的命中区。
    await pg.wait_for_function('!document.querySelector("#bar .cap").style.transformOrigin')

    # 原型 placeChat：96 × .1146 ≈ 11，故胶囊半高 37。工作区 [25, 520]，外沿留 4，卡片外再留 12。
    center = y + 60
    gap = 12 if up else 8
    limit = (center - 25 if up else 520 - center) - 4 - 12 - 37 - gap
    for full in (False, True):
        if full:
            await pg.click('#tabTask')
            await pg.wait_for_function('document.querySelector("#card").offsetHeight === S.cardMax')
        g = await pg.evaluate('''async () => {
            const stage = await import('./app/stage.js');
            for (let i = 0; i < 4; i++) await new Promise(requestAnimationFrame);
            await stage.settled();
            const rect = s => document.querySelector(s).getBoundingClientRect();
            const cap = rect('#bar .cap'), c = rect('#card'), up = document.body.classList.contains('flip-y');
            const meta = rect('.m.ai .meta'), msgs = rect('#msgs'), layout = __mock.layout;
            return {stage: !!stage.host, up, max: S.cardMax, h: c.height, box: rect('#app').height,
                center: __mock.pos.y + (cap.top + cap.bottom) / 2, gap: up ? cap.top - c.bottom : c.top - cap.bottom,
                tail: meta.height > 0 && msgs.top <= meta.top && meta.bottom <= msgs.bottom && msgs.bottom <= c.bottom,
                card: [c.left, c.top, c.width, c.height, 22], hit: layout?.hit, visible: layout?.visible,
                strip: __mock.hitRegion, top: c.top, bottom: c.bottom};
        }''')
        assert (g['stage'], g['up'], g['center'], g['gap']) == (stage, up, center, gap), g
        assert g['max'] == limit and g['box'] == 60 + 37 + gap + limit + 12, g
        if stage:
            assert g['card'] in g['hit'] and g['card'] in g['visible'], g
        else:
            assert g['strip'] == {'top': g['top'] - 12 if up else 0, 'bottom': g['box'] if up else g['bottom'] + 12}, g
        if full:
            assert g['h'] == limit, g
        else:
            assert g['h'] < limit and g['tail'], g
            await pg.locator('.m.ai .meta button:has-text("复制")').click(trial=True)
    await pg.evaluate('collapse()')
    assert await pg.evaluate('''async () => {
        const p = await (await import('./app/window.js')).winPos();
        return [p.x, p.y];
    }''') == [300, y]
    assert not errors
