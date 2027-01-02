from ui_support import check, enable_model


async def send_rewrite(pg, text, rewrite, reply):
    await pg.evaluate("r => { __mock.replyText = r; }", reply)
    n = await pg.locator(".m.ai").count()
    await pg.evaluate("p => __emit('sel:act', p)", {"act": "rew", "text": text, "rewrite": rewrite})
    await pg.wait_for_function("n => document.querySelectorAll('.m.ai').length > n", arg=n)
    await pg.wait_for_function(
        "n => { const ai = document.querySelectorAll('.m.ai')[n]; return ai && !ai.querySelector('.meta').hidden && !S.busy; }",
        arg=n,
    )
    return n


async def test_rewrite_undo_synthetic(orb_page):
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("newChat()")

    # 不支持（非 Windows / 非结构化控件）：明确提示，不出现替换按钮，不调用替换
    await send_rewrite(
        pg,
        "合成原文甲",
        {"supported": False, "message": "这个系统或控件暂不支持安全替换原文"},
        "合成改写结果甲",
    )
    hint = await pg.locator(".m.ai .rw-hint").last.text_content()
    check("暂不支持" in (hint or ""), f"不支持的选区明确提示 {hint}")
    check(await pg.locator(".m.ai .rw-replace").count() == 0, "不支持时不出现替换按钮")
    check("暂不支持" in (await pg.text_content("#toast")), "不支持时同时提示 toast")
    check(not await pg.evaluate("__mock.selReplaceCalls?.length"), "不支持时没有调用替换")

    # 跨行改写结果：安全退路只给提示，不激活替换
    await send_rewrite(pg, "合成原文乙", {"supported": True, "requestId": 11, "expiresInMs": 6000}, "合成第一行\n合成第二行")
    hint = await pg.locator(".m.ai .rw-hint").last.text_content()
    check("跨行" in (hint or ""), f"跨行改写结果明确提示 {hint}")
    check(await pg.locator(".m.ai .rw-replace").count() == 0, "跨行结果不出现替换按钮")
    check(not await pg.evaluate("__mock.selReplaceCalls?.length"), "跨行结果没有调用替换")

    # 支持：回复完成后出现替换按钮；点击前绝不自动执行
    await send_rewrite(pg, "合成原文丙", {"supported": True, "requestId": 21, "expiresInMs": 6000}, "合成改写结果丙")
    buttons = pg.locator(".m.ai .rw-replace")
    button0 = buttons.nth(0)
    check(await button0.text_content() == "替换原文", "改写回答出现「替换原文」按钮")
    check(not await pg.evaluate("__mock.selReplaceCalls?.length"), "回答完成但未点击时不自动替换")
    await button0.click()
    await pg.wait_for_selector("#undoToast.on")
    calls = await pg.evaluate("__mock.selReplaceCalls || []")
    check(
        calls == [{"requestId": 21, "candidate": "合成改写结果丙"}],
        f"点击后按绑定的请求与生成结果替换，不带原文 {calls}",
    )
    check(await button0.text_content() == "已替换 · 撤销" and not await button0.is_disabled(), "替换后按钮变成栈顶可撤销")
    check(await pg.text_content("#undoMsg") == "已替换原文", "对话卡片撤销条显示已替换原文")
    check(await pg.is_visible("#undoBtn") and await pg.is_visible("#undoKbd"), "撤销条显示撤销按钮与快捷键提示")

    # 第二次替换：只允许栈顶撤销，旧按钮禁用
    await send_rewrite(pg, "合成原文丁", {"supported": True, "requestId": 22, "expiresInMs": 6000}, "合成改写结果丁")
    button1 = buttons.nth(1)
    await button1.click()
    await pg.wait_for_function("__mock.selReplaceCalls?.length === 2 && document.querySelectorAll('.m.ai .rw-replace')[1].textContent === '已替换 · 撤销'")
    check(await button0.is_disabled() and await button0.get_attribute("title") == "之后又改过这行", "新替换后旧按钮禁用并标明之后又改过")
    check(not await button1.is_disabled(), "最新替换按钮仍是栈顶可撤销")
    await pg.evaluate("document.querySelectorAll('.m.ai .rw-replace')[0].click()")
    await pg.wait_for_timeout(80)
    check(not await pg.evaluate("__mock.selUndoCalls?.length"), "点击非栈顶按钮不会撤销")

    # 撤销条只撤销栈顶
    await pg.click("#undoBtn")
    await pg.wait_for_function("document.querySelector('#undoMsg').textContent === '已撤销'")
    undo_calls = await pg.evaluate("__mock.selUndoCalls || []")
    check(undo_calls == [{"undoId": 2}], f"撤销条只撤销栈顶的第二次替换 {undo_calls}")
    check(await pg.is_hidden("#undoBtn") and await pg.is_hidden("#undoKbd"), "已撤销时撤销条不再显示按钮和快捷键")
    check(await pg.evaluate("document.querySelector('#undoToast').classList.contains('x-ut-plain')"), "已撤销使用无按钮的纯提示条")
    check(await button1.text_content() == "替换原文" and await button1.is_disabled(), "撤销后的按钮不重复使用同一次请求")
    check(not await button0.is_disabled(), "撤销栈顶后旧栈顶按钮恢复")

    # 悬停暂停/移开恢复：通知后端对齐撤销窗口
    await send_rewrite(pg, "合成原文戊", {"supported": True, "requestId": 23, "expiresInMs": 6000}, "合成改写结果戊")
    button2 = buttons.nth(2)
    await button2.click()
    await pg.wait_for_function("__mock.selReplaceCalls?.length === 3")
    await pg.dispatch_event("#undoToast", "pointerenter")
    await pg.wait_for_function("__mock.selExtendCalls?.some(c => c.remainingMs === 60000)")
    await pg.dispatch_event("#undoToast", "pointerleave")
    await pg.wait_for_function("__mock.selExtendCalls?.some(c => c.remainingMs >= 800 && c.remainingMs < 60000)")
    check(True, "悬停暂停并延长撤销窗口，移开后恢复剩余倒计时")

    # 过期状态：倒计时结束撤销条消失，按钮失效
    await pg.evaluate("__mock.selUndoMs = 120")
    await send_rewrite(pg, "合成原文己", {"supported": True, "requestId": 24, "expiresInMs": 120}, "合成改写结果己")
    button3 = buttons.nth(3)
    await button3.click()
    await pg.wait_for_function("__mock.selReplaceCalls?.length === 4")
    await pg.wait_for_timeout(260)
    check(await pg.is_hidden("#undoToast"), "倒计时结束后撤销条收起")
    check(
        await button3.is_disabled() and await button3.get_attribute("title") == "撤销已过期",
        "过期后替换按钮禁用并标明撤销已过期",
    )

    # 替换失败：提示原因，按钮不保留可重试的伪状态，不出现撤销条
    await pg.evaluate("__mock.selReplaceError = '原文已变化，没法替换'")
    await send_rewrite(pg, "合成原文庚", {"supported": True, "requestId": 25, "expiresInMs": 6000}, "合成改写结果庚")
    button4 = buttons.nth(4)
    await button4.click()
    await pg.wait_for_function("document.querySelector('#toast').textContent.includes('原文已变化')")
    check(await button4.is_disabled() and await button4.get_attribute("title") == "原文已变化，没法替换", "替换失败后按钮禁用并说明原因")
    check(await pg.is_hidden("#undoToast"), "替换失败不出现撤销条")
    await pg.evaluate("delete __mock.selReplaceError")

    check(not errs, "页面无 JS 错误 " + "; ".join(errs))
    await shot("rewrite_undo_synthetic")


async def test_rewrite_undo_cold_start(orb_page):
    pg, shot, errs = orb_page
    await enable_model(pg)
    # 不先调用 newChat()：覆盖真实冷启动时 S.conv 由 initConversation 建好的初始态。
    initial = await pg.evaluate(
        "({same: S.msgs === S.conv.msgs, count: S.conv.msgs.length, ai: document.querySelectorAll('.m.ai').length})"
    )
    check(initial == {"same": True, "count": 0, "ai": 0}, f"冷启动初始会话与消息数组已对齐 {initial}")

    await pg.evaluate("r => { __mock.replyText = r; }", "冷启动改写结果")
    await pg.evaluate(
        "p => __emit('sel:act', p)",
        {
            "act": "rew",
            "text": "冷启动原文",
            "rewrite": {"supported": True, "requestId": 77, "expiresInMs": 6000},
        },
    )
    await pg.wait_for_function(
        "() => { const b = document.querySelector('.m.ai .rw-replace'); return !!(b && !S.busy); }",
        timeout=8000,
    )
    state = await pg.evaluate(
        "({same: S.msgs === S.conv.msgs, roles: S.conv.msgs.map(m => m.role), user: S.conv.msgs.at(-2)?.content, ai: S.conv.msgs.at(-1)?.content})"
    )
    check(
        state["same"]
        and state["roles"] == ["user", "assistant"]
        and "冷启动原文" in str(state["user"])
        and state["ai"] == "冷启动改写结果",
        f"冷启动 sel:act 消息进入当前会话并产生改写结果 {state}",
    )
    button = pg.locator(".m.ai .rw-replace")
    check(
        await button.count() == 1 and await button.text_content() == "替换原文",
        "冷启动改写回答产生可用的「替换原文」按钮",
    )
    await button.click()
    await pg.wait_for_selector("#undoToast.on")
    calls = await pg.evaluate("__mock.selReplaceCalls || []")
    check(
        calls == [{"requestId": 77, "candidate": "冷启动改写结果"}],
        f"冷启动替换绑定正确请求与候选 {calls}",
    )
    check(await pg.text_content("#undoMsg") == "已替换原文", "冷启动替换后出现撤销条")
    check(not errs, "冷启动页面无 JS 错误 " + "; ".join(errs))
    await shot("rewrite_undo_cold_start")
