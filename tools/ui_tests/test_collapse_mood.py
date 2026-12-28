"""审计 s14：收起不能盖掉出错 / 完成表情（带计时的表情到点自己回待机），只把聆听 / 好奇收回待机。
旧路径（collapse 里 reshape）和舞台 V2（changeStage）各测一遍。"""

from ui_support import check, enable_model


async def run_case(pg, label):
    # 真实出错：模型返回错误，表情 error 4 秒，收起后仍是出错
    await enable_model(pg)
    await pg.evaluate("expand()")
    await pg.wait_for_function("S.open && !morphing")
    await pg.fill("#ask", "制造一个错误")
    await pg.press("#ask", "Enter")
    await pg.wait_for_selector(".m.ai.err", timeout=5000)
    check("s-error" in await pg.get_attribute("#orb", "class"), f"{label}：出错时是出错表情")
    await pg.evaluate("collapse()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    cls = await pg.get_attribute("#orb", "class")
    check("s-error" in cls, f"{label}：收起后出错表情还在 ({cls})")

    # 完成表情（1.5 秒计时）同样保留，到点自己回待机
    await pg.evaluate("expand()")
    await pg.wait_for_function("S.open && !morphing")
    await pg.evaluate("(async () => (await import('./app/orb.js')).mood('done', 1500))()")
    await pg.evaluate("collapse()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    cls = await pg.get_attribute("#orb", "class")
    check("s-done" in cls, f"{label}：收起后完成表情还在 ({cls})")
    await pg.wait_for_function("document.querySelector('#orb').className.includes('s-idle')", timeout=3000)
    check(True, f"{label}：完成表情到点回待机")

    # 聆听 / 好奇：收起就回待机
    for name in ("listen", "curious"):
        await pg.evaluate("expand()")
        await pg.wait_for_function("S.open && !morphing")
        await pg.evaluate(f"(async () => (await import('./app/orb.js')).mood('{name}'))()")
        await pg.evaluate("collapse()")
        await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
        cls = await pg.get_attribute("#orb", "class")
        check("s-idle" in cls and f"s-{name}" not in cls, f"{label}：{name} 收起后回待机 ({cls})")


async def test_collapse_keeps_timed_mood(orb_page):
    pg, _, errs = orb_page
    await run_case(pg, "旧路径")
    assert not errs, errs


async def test_collapse_keeps_timed_mood_stage_v2(orb_page):
    pg, _, errs = orb_page
    await pg.add_init_script("window.__stageV2 = true")
    await pg.reload()
    await pg.wait_for_function("__mock.layout?.frame && __mock.cfg.position && !morphing")
    check(await pg.evaluate("(async () => !!(await import('./app/stage.js')).host)()"), "舞台 V2 已启用")
    await run_case(pg, "舞台 V2")
    assert not errs, errs
