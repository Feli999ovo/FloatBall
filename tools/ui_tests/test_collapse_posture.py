"""s04：收起时窗口移到静止的指针下面，不是用户移进了球。"""

from ui_support import enable_model


async def check_stationary_hover(pg):
    await enable_model(pg)
    await pg.evaluate("expand()")
    await pg.wait_for_function("S.open && !morphing")

    # 同一屏幕点，换窗前后 clientX 不同。重排可反复触发进出和 mousemove。
    states, follow = await pg.evaluate("""async () => {
        const { followTarget } = await import('./app/orb.js');
        const send = (type, screenX = 922, clientX = 48, clientY = 48) => {
            orb.dispatchEvent(new MouseEvent(type, {
                bubbles: type === 'mousemove', screenX, screenY: 370, clientX, clientY
            }));
            return orb.className;
        };
        send('mousemove', 922, 320);
        await collapse();
        const states = [orb.className, send('mouseenter'), send('mousemove'), send('mouseleave'),
                        send('mouseenter'), send('mousemove', 923, 49), send('mouseleave', 968, 94),
                        send('mouseenter', 922), send('mouseleave', 968, 94)];
        // 两种窗口的球心不同。重入后在球心附近真移动 1px，不能把跟随一起屏蔽掉。
        const r = orb.getBoundingClientRect(), x = Math.round(r.left + r.width / 2), y = Math.round(r.top + r.height / 2);
        const gaze = dx => {
            send('mousemove', 922 + dx, x + dx, y);
            return followTarget().ex;
        };
        return [states, [gaze(0), gaze(1), gaze(0)]];
    }""")
    assert all('s-idle' in cls for cls in states[:5]), states
    # 原型 index.html:2426–2431、2465–2473、2685–2695：真移动也只更新视线，进出不选好奇；
    # 待机 eA = 2.5 / fsc × prox，lean = 0。保留真移动、移出和重入原点的逐步检查。
    assert 's-idle' in states[5] and 's-idle' in states[6], states  # 球内真移动 1px、移出
    assert 's-idle' in states[7] and 's-idle' in states[8], states  # 真移回原点、再移出
    assert all('s-curious' not in cls for cls in states), states
    # 球心 60px 内 prox = d / 60，96px 球每移动 1px，水平跟随目标改变 2.5 / 60。
    assert abs(follow[1] - follow[0] - 2.5 / 60) < 1e-6 and follow[2] == follow[0], follow


async def test_collapse_stationary_hover(orb_page):
    pg, _, errs = orb_page
    await check_stationary_hover(pg)
    assert not errs, errs


async def test_collapse_stationary_hover_stage_v2(orb_page):
    pg, _, errs = orb_page
    await pg.add_init_script("window.__stageV2 = true")
    await pg.reload()
    await pg.wait_for_function("__mock.layout?.frame && __mock.cfg.position && !morphing")
    assert await pg.evaluate("(async () => !!(await import('./app/stage.js')).host)()")
    await check_stationary_hover(pg)
    assert not errs, errs
