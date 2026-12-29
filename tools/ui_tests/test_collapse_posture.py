"""s04：收起时窗口移到静止的指针下面，不是用户移进了球。"""

from ui_support import enable_model


async def check_stationary_hover(pg):
    await enable_model(pg)
    await pg.evaluate("expand()")
    await pg.wait_for_function("S.open && !morphing")

    # 同一屏幕点，换窗前后 clientX 不同。重排可反复触发进出和 mousemove。
    states = await pg.evaluate("""async () => {
        const send = (type, screenX = 922, clientX = 48) => {
            orb.dispatchEvent(new MouseEvent(type, {
                bubbles: type === 'mousemove', screenX, screenY: 370, clientX, clientY: 48
            }));
            return orb.className;
        };
        send('mousemove', 922, 320);
        await collapse();
        return [orb.className, send('mouseenter'), send('mousemove'), send('mouseleave'),
                send('mouseenter'), send('mousemove', 923, 49), send('mouseleave', 968, 94),
                send('mouseenter', 922), send('mouseleave', 968, 94)];
    }""")
    assert all('s-idle' in cls for cls in states[:5]), states
    assert 's-curious' in states[5] and 's-idle' in states[6], states  # 球内真移动 1px、移出
    assert 's-curious' in states[7] and 's-idle' in states[8], states  # 真移回原点仍能悬停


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
