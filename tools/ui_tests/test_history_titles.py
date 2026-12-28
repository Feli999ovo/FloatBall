import pytest

from ui_support import check, enable_model


@pytest.mark.parametrize(
    ("source", "expected_title"),
    [
        ("region", "截图 640×360"),
        ("window", "季度复盘会议纪要（第三版）— 记…"),
        ("selection", "解释：新用户留存：41% → 4…"),
    ],
)
async def test_first_message_title_survives_restart(orb_page, source, expected_title):
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.chatProbe = []; __emit('menu', 'new_chat')")
    title, ask = pg.locator("#title"), pg.locator("#ask")
    await ask.wait_for()

    if source == "selection":
        text = "新用户留存：41% → 47%"
        await pg.evaluate("text => __emit('sel:act', {act: 'explain', text})", text)
        first_body = "解释 · " + text
    else:
        window = "季度复盘会议纪要（第三版）— 记事本" if source == "window" else ""
        await pg.evaluate("__emit('menu', 'capture')")
        await pg.wait_for_function("__mock.grabStarted === 1")
        await pg.evaluate("""title => __emit('grab:done', {
            url: document.createElement('canvas').toDataURL(),
            act: 'ask', w: 640, h: 360, title, fly: false
        })""", window)
        await pg.locator(".m.user.stage img").wait_for()
        text = "这张图里有哪些待办？"
        await ask.fill(text)
        await ask.press("Enter")
        label = await pg.locator(".m.user:not(.stage) .x-grab-q").text_content()
        check(label == ("窗口 · " + window if window else "截图 640×360"), "首条截图的附件标签不变")
        first_body = "[截图] " + text

    await pg.wait_for_function("__mock.chatProbe.length === 1 && __mock.convs[0]?.msgs.length === 1")
    check(await title.text_content() == expected_title, "首条发送后的卡片标题与原型一致")
    hist_button = pg.locator("#histBtn")
    row = pg.locator("#histList li")
    await hist_button.click()
    initial_title = await row.locator(".t").text_content()
    await hist_button.click()
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy && __mock.convs[0]?.msgs.length === 2")
    check(await title.text_content() == expected_title, "首个回答不改变卡片标题")

    follow_up = "再给我一个例子"
    await ask.fill(follow_up)
    await ask.press("Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 2")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy && __mock.convs[0]?.msgs.length === 4")
    check(await title.text_content() == expected_title, "追问及其回答不改变卡片标题")

    # 只保留内存后端已写入的历史，重载丢弃前端 liveById，不能切回原卡片。
    saved = await pg.evaluate("({convs: __mock.convs, nextId: __mock.nextId})")
    await pg.reload()
    await pg.evaluate("saved => Object.assign(__mock, saved)", saved)
    await pg.evaluate("expand('chat')")
    await hist_button.click()
    listed_title = await row.locator(".t").text_content()
    await row.click()
    await pg.locator("#vChat").wait_for()
    check(await pg.evaluate("__mock.calls.includes('history_load')"), "重载后点击历史确实读取了存档")
    check(await pg.locator(".m.user").all_text_contents() == [first_body, follow_up] and
          await pg.locator(".m.ai .txt").all_text_contents() == ["已给出方案", "已给出方案"],
          "重新打开后，两轮正文与截图历史标签保持不变")
    titles = (initial_title, listed_title, await title.text_content())
    check(titles == (expected_title,) * 3, f"首次历史、重载列表、重新打开的标题均一致：{titles!r}")
    check(not errs, f"无页面错误 {errs}")
