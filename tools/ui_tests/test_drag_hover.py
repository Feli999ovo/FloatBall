from datetime import datetime, timedelta, timezone


async def test_drag_hover(orb_page):
    pg, _, errs = orb_page
    # 重载前安装时钟；用真实鼠标命中球，按录制脚本的顺序单步推进悬停计时器，不采样动画帧。
    start = datetime(2026, 1, 1, tzinfo=timezone.utc)
    await pg.clock.install(time=start)
    await pg.reload()
    await pg.wait_for_function("S.cfg && !morphing && __mock.cfg.position")
    size = await pg.evaluate("innerWidth")
    c = size / 2
    await pg.mouse.move(c, c)
    await pg.mouse.down()
    await pg.mouse.move(c + 8, c)
    await pg.wait_for_function("orbPress?.dragged")
    await pg.evaluate("__mock.pos = {x: __mock.mon.w - innerWidth, y: 300}")
    await pg.mouse.up()
    await pg.wait_for_function("__mock.dragEnded && orb.classList.contains('docked') && !morphing")
    tucked = await pg.evaluate("__mock.pos.x")
    await pg.clock.pause_at(start + timedelta(seconds=30))
    assert await pg.evaluate("hv.block && !hv.t && !hv.shown"), "松手仍在球上，不自动弹出"

    # 先移开再回来：没到配置时间又离开就取消；重入后到点时若正忙也不弹。
    await pg.mouse.move(2, 2)
    await pg.evaluate("S.cfg.hover.delay = 200")
    await pg.mouse.move(c, c)
    await pg.clock.run_for(199)
    assert await pg.evaluate("hv.t && !hv.shown && orb.classList.contains('peel')")
    await pg.mouse.move(2, 2)
    await pg.clock.run_for(100)
    assert await pg.evaluate("!hv.t && !morphing && !hv.shown")
    await pg.mouse.move(c, c)
    assert await pg.evaluate("hv.t")
    await pg.evaluate("S.busy = 'test'")
    await pg.clock.run_for(200)
    assert await pg.evaluate("!hv.t && !morphing && !hv.shown"), "到点复查忙碌状态"
    await pg.mouse.move(2, 2)
    await pg.evaluate("S.busy = null; S.cfg.hover.delay = 350")
    await pg.clock.run_for(700)

    # record-drag-proto.py:65–76、164–166：1700ms 进球，2050ms 同一帧先到点再移开。
    # Windows 的 orb-hover 稍早，网页 pointerenter 不应重启计时，也不能等滑出完成。
    await pg.evaluate("__emit('orb-hover', {on: true, x: innerWidth / 2, y: innerHeight / 2})")
    await pg.clock.run_for(30)
    await pg.mouse.move(c, c)
    await pg.clock.run_for(319)
    assert await pg.evaluate("hv.t && !morphing && !hv.shown")
    await pg.clock.run_for(1)
    assert await pg.evaluate("!hv.t && morphing"), "贴边也只等 350ms 就开始扩窗"
    await pg.mouse.move(2, 2)
    await pg.evaluate("document.documentElement.dispatchEvent(new PointerEvent('pointerleave'))")
    await pg.clock.resume()
    await pg.wait_for_function("hv.shown && document.querySelector('#hvq.on .x-hvb')", timeout=3000)
    await pg.wait_for_function("!hv.shown && !hv.hiding && !morphing && !orb.classList.contains('peel')", timeout=3000)
    await pg.wait_for_function("x => Math.abs(__mock.pos.x - x) < 0.01", arg=tucked, timeout=2000)
    assert await pg.evaluate("innerWidth") == size
    assert not errs, errs
