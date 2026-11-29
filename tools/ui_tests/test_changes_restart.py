from ui_support import check, enable_model


async def test_changes_survive_restart(orb_page):
    """改动清单持久化：重启（页面重新加载、只留下后端保存的历史和改动记录）后，历史对话的收据里仍能撤回。"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("async () => { newChat(); __mock.receiptProbe = 'changes'; await expand('chat'); }")
    await pg.fill("#ask", "整理项目文件")
    await pg.press("#ask", "Enter")
    await pg.get_by_role("button", name="允许一次", exact=True).click()
    await pg.wait_for_function("!S.busy && __mock.convs.length && __mock.convs[0].msgs.length === 2")
    saved = await pg.evaluate("({ convs: __mock.convs, changes: __mock.changesByTask, nextId: __mock.nextId })")
    reply = saved["convs"][0]["msgs"][1]
    check(reply["role"] == "assistant" and reply["task"] in saved["changes"], "改过文件的回复存进历史时带上任务 id")
    check(saved["convs"][0]["msgs"][0].get("task") is None, "用户消息不带任务 id")

    # 模拟重启：页面重新加载，前端内存全部丢失；后端的历史库和改动记录还在。
    # 一条已撤回、一条超过 7 天已清理，另一条仍可撤回
    task = reply["task"]
    for c in saved["changes"][task]:
        c["status"] = {"new": "undone", "delete": "expired"}.get(c["id"], "active")
        if c["id"] == "delete":
            c["backup"] = None
    await pg.reload()
    await pg.wait_for_timeout(400)
    await pg.evaluate("(saved) => { Object.assign(__mock, { convs: saved.convs, changesByTask: saved.changes, nextId: saved.nextId }); }", saved)
    await enable_model(pg)
    await pg.evaluate("expand('chat')")
    await pg.wait_for_timeout(300)
    check(await pg.locator(".file-changes").count() == 0, "重启后的新对话里没有旧收据")
    await pg.click("#histBtn")
    await pg.wait_for_timeout(300)
    await pg.locator("#histList li").filter(has_text="整理项目文件").click()
    toggle = pg.get_by_role("button", name="这一轮改了 3 个文件 · 查看", exact=True)
    await toggle.wait_for()
    check("list_changes" in await pg.evaluate("__mock.calls"), "打开历史对话时按任务 id 向后端取改动清单")
    await toggle.click()
    rows = pg.locator(".file-changes > div")
    check(await rows.count() == 3, "历史对话里的改动清单有三条")
    # 清单倒序：删、改、新
    expired, active, undone = rows.nth(0), rows.nth(1), rows.nth(2)
    check(await expired.get_by_role("button", name="不可撤回", exact=True).is_disabled(), "超过 7 天的显示不可撤回")
    check("超过 7 天" in await expired.locator("span").inner_text(), "不可撤回时说明原因")
    check(await undone.get_by_role("button", name="已撤回", exact=True).is_disabled(), "已撤回的显示已撤回")
    await shot("changes_persist")
    undo = active.get_by_role("button", name="撤回", exact=True)
    check(await undo.is_enabled(), "仍可撤回的按钮可用")
    await pg.evaluate("__mock.undoResults = []")
    await undo.click()
    check(await pg.is_visible("#changeQ"), "撤回前先确认")
    await pg.click("#changeOk")
    await pg.wait_for_function("document.querySelector('#changeOk').textContent === '仍要撤回'")
    await shot("changes_persist_confirm")
    await pg.click("#changeOk")
    await active.get_by_role("button", name="已撤回", exact=True).wait_for()
    check(await pg.evaluate("__mock.undoResults.map(a => [a.id, a.confirmChanged])") == [["modify", False], ["modify", True]], "重启后撤回走同一个后端命令，之后又被改过时再确认")
    check(await pg.evaluate(f"__mock.changesByTask['{task}'].find(c => c.id === 'modify').status") == "undone", "撤回后状态记在后端")
    await shot("changes_persist_undone")
    check(not errs, f"没有页面错误 {errs}")
