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


async def start_grab(pg, count):
    await pg.evaluate("__emit('menu', 'capture')")
    await pg.wait_for_function("n => __mock.grabStarted >= n", arg=count)
    check(await pg.evaluate("__mock.grabStarted") == count, f"原生选区共启动 {count} 次")


async def capture_fixture(pg, color):
    return await pg.evaluate("""color => {
        const c = document.createElement('canvas'), g = c.getContext('2d');
        g.fillStyle = color;
        g.fillRect(0, 0, c.width, c.height);
        return c.toDataURL('image/png');
    }""", color)


async def finish_grab(pg, act, url):
    # 原生选区窗口完成动作后会发 grab:done；此处只回传内存里的合成图。
    await pg.evaluate("([act, url]) => __emit('grab:done', {act, url, w: 300, h: 150, fly: false})",
                      [act, url])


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


async def check_screenshot_action(orb_page, act, prompt, busy):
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
    await start_grab(pg, 1)
    url = await capture_fixture(pg, "#247dbc")
    check(url != control[1]["image_url"]["url"], "选区与共享图是不同的测试图片")
    await finish_grab(pg, act, url)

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


async def test_draft_isolation_screenshot_action_ocr_idle(orb_page):
    await check_screenshot_action(orb_page, "ocr", "提取文字", busy=False)


async def test_draft_isolation_screenshot_action_translate_idle(orb_page):
    await check_screenshot_action(orb_page, "tr", "翻译成英文", busy=False)


async def test_draft_isolation_screenshot_action_ocr_queued(orb_page):
    await check_screenshot_action(orb_page, "ocr", "提取文字", busy=True)


async def test_draft_isolation_screenshot_action_translate_queued(orb_page):
    await check_screenshot_action(orb_page, "tr", "翻译成英文", busy=True)


async def check_grab_owner_on_switch(orb_page, act):
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.chatProbe = []; __emit('menu', 'new_chat')")
    titles = ["木星对话", "海王星对话"]
    for i, title in enumerate(titles, start=1):
        if i > 1:
            await pg.locator("#newBtn").click()
        await type_and_send(pg, title)
        await wait_chat(pg, i)
        await finish_chat(pg)

    name, draft = "海王星备忘.txt", "海王星待发草稿"
    await drop_file(pg, name)
    ask = pg.locator("#ask")
    remove = pg.locator("#attach").get_by_role("button", name="移除", exact=True)
    check(await ask.is_visible() and await ask.evaluate("el => el.getBoundingClientRect().width > 0")
          and await remove.is_visible() and await remove.is_enabled(),
          "附件显示时输入框仍有可见宽度，移除按钮仍可用")
    await remove.click(trial=True)
    await ask.fill(draft)
    await open_task(pg, titles[0])
    a_draft = "木星待发草稿"
    await pg.locator("#ask").fill(a_draft)
    await start_grab(pg, 1)
    a_url = await capture_fixture(pg, "#9c571c")

    # 模拟原生结果尚未返回时用户从任务页切到 B，再用原生菜单请求截屏。
    await pg.evaluate("__emit('menu', 'tasks')")
    await pg.locator("#tasks .tk").get_by_text(titles[1], exact=True).click()
    await check_draft(pg, draft, name)
    # 从收起的小球请求第二次，让请求不需要等待收起动画；再展开 B，继续接原选区的结果。
    await pg.evaluate("__emit('menu', 'toggle')")
    await pg.locator("body.collapsed:not(.big)").wait_for(state="attached")
    await pg.evaluate("__emit('menu', 'capture'); __emit('menu', 'open')")
    await pg.locator("#ask").wait_for()
    check(await pg.evaluate("__mock.grabStarted") == 1, "B 不会另开选区或抢走 A 的选区")
    await finish_grab(pg, act, a_url)
    if act != "ask":
        await pg.locator("#toast.on").filter(has_text="切换对话").wait_for()
    await check_draft(pg, draft, name)
    staged = pg.locator(".m.user.stage img")
    check(await staged.count() == 0, "B 不会收到 A 的截图附件")
    check(await pg.evaluate("__mock.chatProbe.length") == 2, "切走后没有自动发送 A 的截图")

    await open_task(pg, titles[0])
    check(await pg.locator("#ask").input_value() == a_draft, "A 的草稿仍在原对话")
    calls = 2
    if act == "ask":
        await staged.wait_for()
        check(await staged.get_attribute("src") == a_url, "问问它的截图只回填到 A")
        await pg.locator("#ask").press("Enter")
        calls += 1
        content, _ = await wait_chat(pg, calls)
        check(content == [{"type": "text", "text": a_draft},
                          {"type": "image_url", "image_url": {"url": a_url}}],
              "A 可以手动发出自己的截图和原草稿")
        await finish_chat(pg)
    else:
        check(await staged.count() == 0, "切走时被取消的自动操作也不留待发图片")

    # A 和 B 后续在各自对话合法发起选区，都能拿到新结果；B 发送时仍只带自己的附件。
    await start_grab(pg, 2)
    retry_url = await capture_fixture(pg, "#724ea1")
    await finish_grab(pg, "ask", retry_url)
    await staged.wait_for()
    check(await staged.get_attribute("src") == retry_url, "A 可正常开始下一次选区")
    await open_task(pg, titles[1])
    await start_grab(pg, 3)
    b_url = await capture_fixture(pg, "#2a9c87")
    await finish_grab(pg, "ask", b_url)
    await staged.wait_for()
    await check_draft(pg, draft, name)
    await pg.locator("#ask").press("Enter")
    content, _ = await wait_chat(pg, calls + 1)
    images = [p["image_url"]["url"] for p in content if p["type"] == "image_url"] if isinstance(content, list) else []
    check(images == [b_url] and name in content[0]["text"] and draft in content[0]["text"],
          "B 后续发送只带本次选区图和自己的文件、草稿")
    await finish_chat(pg)
    check(not errs, "切换对话期间截屏没有 JS 错误 " + "; ".join(errs))


async def test_draft_isolation_grab_owner_on_switch_ask(orb_page):
    await check_grab_owner_on_switch(orb_page, "ask")


async def test_draft_isolation_grab_owner_on_switch_ocr(orb_page):
    await check_grab_owner_on_switch(orb_page, "ocr")


async def test_draft_isolation_grab_owner_on_switch_translate(orb_page):
    await check_grab_owner_on_switch(orb_page, "tr")


async def test_draft_isolation_grab_retry_after_cancel(orb_page):
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.chatProbe = []; __emit('menu', 'new_chat')")
    draft = "乌云里的星星"
    await pg.locator("#ask").fill(draft)
    await start_grab(pg, 1)
    await pg.evaluate("__emit('grab:cancelled')")
    await start_grab(pg, 2)
    url = await capture_fixture(pg, "#247dbc")
    await finish_grab(pg, "ask", url)
    await pg.locator(".m.user.stage img").wait_for()
    check(await pg.evaluate("__mock.chatProbe.length") == 0, "取消和重新选区都没有自动发送")
    await pg.locator("#ask").press("Enter")
    content, _ = await wait_chat(pg, 1)
    check(content == [{"type": "text", "text": draft},
                      {"type": "image_url", "image_url": {"url": url}}],
          "取消后可重新截屏，发送只带重截图片和原草稿")
    await finish_chat(pg)
    check(not errs, "取消后重新截屏没有 JS 错误 " + "; ".join(errs))
