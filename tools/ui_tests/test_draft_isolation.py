import pytest

from ui_support import check, enable_model, last_user_content


# 用现有 chatProbe 显式结束回复；lastMessages 是实际 chat IPC 的 messages。
async def wait_chat(pg, count):
    await pg.wait_for_function("n => __mock.chatProbe.length >= n", arg=count)
    probe = await pg.evaluate("__mock.chatProbe")
    check(len(probe) == count, f"只发出了预期的 {count} 条 chat 请求")
    return last_user_content(await pg.evaluate("__mock.lastMessages")), probe[-1]["temporary"]


async def finish_chat(pg):
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.locator("#stopRow").wait_for(state="hidden")


async def type_and_send(pg, text):
    await pg.locator("#ask").fill(text)
    await pg.locator("#ask").press("Enter")


async def drop_file(pg, name):
    # 模拟原生拖放事件；文件名和正文只由 read_text_file 内存桩返回。
    await pg.evaluate("""name => {
        const r = document.querySelector('#orb').getBoundingClientRect();
        const position = {
            x: (r.left + r.width / 2) * devicePixelRatio,
            y: (r.top + r.height / 2) * devicePixelRatio,
        };
        const payload = {paths: ['/fixtures/' + name], position};
        __emit('filedrop', {...payload, type: 'enter'});
        __emit('filedrop', {...payload, type: 'drop'});
    }""", name)
    await pg.locator("#attach").get_by_text(name, exact=True).wait_for()


async def check_draft(pg, text, name):
    chips = await pg.locator("#attach .chip span").all_text_contents()
    check(await pg.locator("#ask").input_value() == text and chips == [name],
          f"输入框及附件栏只保留本会话的草稿与 {name}")


async def open_task(pg, title):
    await pg.locator("#tabTask").click()
    await pg.locator("#tasks .tk").get_by_text(title, exact=True).click()
    await pg.locator("#vChat").wait_for()


async def test_draft_isolation_between_conversations(orb_page):
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.chatProbe = []; __emit('menu', 'new_tmp')")
    await pg.locator("#tmpBanner").wait_for()

    # 各发一轮，后面通过任务列表回到对应会话（临时对话不在历史里）。
    tmp_title, normal_title = "临时星球问候", "普通星球问候"
    tmp_name, normal_name = "临时星球.txt", "普通星球.txt"
    tmp_draft, normal_draft = "临时蓝星草稿\n第二段", "普通红星草稿\n另一段"
    await type_and_send(pg, tmp_title)
    check(await wait_chat(pg, 1) == (tmp_title, True), "临时入口的首问发为临时请求")
    await finish_chat(pg)
    await drop_file(pg, tmp_name)
    await pg.locator("#ask").fill(tmp_draft)

    await pg.locator("#newBtn").click()
    await pg.locator("#tmpBanner").wait_for(state="hidden")
    blank = await pg.locator("#ask").input_value() == "" and await pg.locator("#attach").is_hidden()
    await type_and_send(pg, normal_title)
    check(await wait_chat(pg, 2) == (normal_title, False), "普通首问不携带临时文件或临时草稿")
    check(blank, "切到普通对话时输入框和附件栏均为空")
    await finish_chat(pg)
    await drop_file(pg, normal_name)
    await pg.locator("#ask").fill(normal_draft)

    await open_task(pg, tmp_title)
    check(await pg.locator("#tmpBanner").is_visible(), "从任务列表回到原临时对话")
    await check_draft(pg, tmp_draft, tmp_name)
    await open_task(pg, normal_title)
    check(await pg.locator("#tmpBanner").is_hidden(), "从任务列表回到原普通对话")
    await check_draft(pg, normal_draft, normal_name)
    check(await pg.evaluate("__mock.chatProbe.length") == 2, "切换时没有额外发送草稿")

    await pg.locator("#ask").press("Enter")
    content, temporary = await wait_chat(pg, 3)
    check(not temporary and normal_name in content and normal_draft in content
          and tmp_name not in content and tmp_draft not in content,
          "恢复普通草稿后发送只带自己的附件和文字")
    await finish_chat(pg)
    await open_task(pg, tmp_title)
    await pg.locator("#ask").press("Enter")
    content, temporary = await wait_chat(pg, 4)
    check(temporary and tmp_name in content and tmp_draft in content
          and normal_name not in content and normal_draft not in content,
          "普通发送不清掉原临时草稿，临时发送只带自己的附件和文字")
    await finish_chat(pg)
    check(not errs, "切换草稿时页面无 JS 错误 " + "; ".join(errs))


@pytest.mark.parametrize("act,prompt", [("ocr", "提取文字"), ("tr", "翻译成英文")])
@pytest.mark.parametrize("busy", [False, True], ids=["idle", "queued"])
async def test_draft_isolation_screenshot_action(orb_page, act, prompt, busy):
    pg, _, errs = orb_page
    await enable_model(pg)
    # 排队分支也验证临时对话语义。
    await pg.evaluate("entry => { __mock.chatProbe = []; __emit('menu', entry); }",
                      "new_tmp" if busy else "new_chat")
    await pg.locator("#ask").wait_for()
    await pg.evaluate("__emit('menu', 'share')")
    await pg.locator("#shareList").get_by_role("button", name="整个屏幕").click()
    await pg.locator("#shareBanner").wait_for()

    # 正向对照：共享已开启、模型支持图片，普通提问确实会附上共享图。
    question = "请看看虚构的星图"
    await type_and_send(pg, question)
    control, temporary = await wait_chat(pg, 1)
    check(isinstance(control, list) and len(control) == 2
          and control[0] == {"type": "text", "text": question}
          and control[1]["type"] == "image_url" and temporary == busy,
          "普通提问确实发送共享图片")
    if not busy:
        await finish_chat(pg)

    name, draft = "星图草案.txt", "这是未发出的星图说明\n保留这一行"
    await drop_file(pg, name)
    await pg.locator("#ask").fill(draft)
    await pg.evaluate("__emit('menu', 'capture')")
    await pg.wait_for_function("__mock.grabStarted === 1")
    # 原生选区窗口完成动作后会发 grab:done；此处只回传内存里的合成图。
    url = await pg.evaluate("document.createElement('canvas').toDataURL('image/png')")
    check(url != control[1]["image_url"]["url"], "选区与共享图是不同的测试图片")
    await pg.evaluate("([act, url]) => __emit('grab:done', {act, url, w: 300, h: 150, fly: false})",
                      [act, url])

    if busy:
        queued = pg.locator(".m.user.queued").filter(has_text=prompt)
        await queued.wait_for(state="attached")
        check(await pg.evaluate("__mock.chatProbe.length") == 1, "上一条未完成，截图请求只排队不抢跑")
        await check_draft(pg, draft, name)
        draft += "\n排队期间补写"
        await pg.locator("#ask").fill(draft)
        await pg.evaluate("__mock.finishChatProbe()")

    content, temporary = await wait_chat(pg, 2)
    check(content == [{"type": "text", "text": prompt},
                      {"type": "image_url", "image_url": {"url": url}}] and temporary == busy,
          "截图请求只发明确指令和本次选区图，不混入文件、旧文字或全屏图，且保持临时模式")
    await finish_chat(pg)
    await pg.locator("#shareBanner").wait_for()
    check(await pg.evaluate("__mock.calls.filter(cmd => cmd === 'capture_shared').length") == 1,
          "截图动作没有额外发起共享采集")
    await check_draft(pg, draft, name)

    await pg.locator("#shareStop").click()
    await pg.locator("#ask").press("Enter")
    content, temporary = await wait_chat(pg, 3)
    check(isinstance(content, str) and name in content and "第一行\n第二行" in content
          and draft in content and temporary == busy,
          "保留的草稿仍可连同旧文件正文手动发出，且不带选区图片")
    await finish_chat(pg)
    check(not errs, "截图草稿场景无 JS 错误 " + "; ".join(errs))
