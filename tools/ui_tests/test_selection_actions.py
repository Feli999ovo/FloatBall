from ui_support import check, enable_model, last_user_content as lu


async def test_selection_actions(orb_page):
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("newChat()")
    # 划词：工具栏上点了动作，小球展开对话并发出去
    await pg.evaluate("__emit('sel:act', {act: 'explain', text: '新用户留存：41% → 47%'})")
    await pg.wait_for_function("__mock.lastMessages?.length")
    lm = (await pg.evaluate("__mock")).get("lastMessages") or []
    q = await pg.evaluate("(() => { const m = [...document.querySelectorAll('.m.user')].pop(); return m && [m.querySelector('.x-sel-q')?.textContent, m.querySelector('.x-sel-qa')?.textContent]; })()")
    check(q == ["新用户留存：41% → 47%", "解释"] and lm and "解释下面这段文字" in lu(lm) and "41% → 47%" in lu(lm), f"划词「解释」：引用块 + 动作名，发给模型的是解释提示 {q}")
    t = await pg.text_content("#title")
    check(t == "解释：新用户留存：41% → 4…", f"划词对话的标题照原型是「动作：原文」，最多 16 个字加「…」 {t}")
    await pg.wait_for_timeout(1500)
    await pg.evaluate("__emit('sel:act', {act: 'tr', text: '旧版小程序是否下线'})"); await pg.wait_for_timeout(1500)
    lm = (await pg.evaluate("__mock")).get("lastMessages") or []
    check("翻译成英文" in lu(lm), "划词「翻译」：自动模式下中文译成英文")
    await pg.wait_for_timeout(1500)
    await pg.evaluate("__emit('sel:act', {act: 'ask', text: '海外支付'})"); await pg.wait_for_timeout(900)
    check(await pg.input_value("#ask") == "「海外支付」 " and await pg.evaluate("document.activeElement.id") == "ask", "划词「问问它」：引用放进输入框，不自动发送")
    await pg.fill("#ask", "")
    await shot("15_sel_reply")

    check(not errs, "页面无 JS 错误 " + "; ".join(errs))

    await pg.evaluate("__mock.cfg.sel.on = false")
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && document.body.classList.contains('collapsed')")
    feed_calls = await pg.evaluate("__mock.calls.filter(c => c === 'chat').length")
    selected = "项目选中文字\n第二行"
    await pg.evaluate("text => __emit('sel:feed', {Ok: text})", selected)
    await pg.wait_for_function("document.querySelector('#ask').value.includes('第二行')")
    check(await pg.input_value("#ask") == selected and await pg.evaluate("S.open && document.activeElement === ask && ask.selectionStart === ask.value.length"), "关闭划词时也能用快捷键展开、放入选中文字，光标在末尾")
    check(await pg.evaluate("__mock.calls.filter(c => c === 'chat').length") == feed_calls, "喂选中文字不会发送")
    await shot("15b_feed_selection")
    await pg.evaluate("__emit('sel:feed', {Ok: '继续选中'})")
    await pg.wait_for_function("document.querySelector('#ask').value.endsWith('继续选中')")
    draft = selected + "\n继续选中"
    check(await pg.input_value("#ask") == draft, "喂选中文字保留已有草稿")
    await pg.evaluate("__emit('sel:feed', {Err: 'empty'})")
    await pg.wait_for_function("document.querySelector('#toast').textContent === '没读到选中的文字'")
    check(await pg.input_value("#ask") == draft, "没读到文字时提示并保留草稿")
    await pg.evaluate("__emit('sel:feed', {Err: 'permission'})")
    await pg.click("#feedSettings")
    check(await pg.evaluate("__mock.privacy === 1 && document.querySelector('#feedPermission').hidden"), "缺少辅助功能权限时可打开系统设置")
    await pg.fill("#ask", "")

    # B6 使用独立对话，测试共享只在明确提问时采集。
    await pg.evaluate("__emit('menu', 'new_chat'); __emit('menu', 'capture_window')")
    await pg.wait_for_selector("#attach img")
    check(await pg.locator("#attach img").count() == 1, "发送当前窗口：附件栏有一张截图")
    await pg.click("#attach button")
    await pg.evaluate("__mock.captureError = '这个窗口截不了，改用截屏提问'; __emit('menu', 'capture_window')")
    await pg.wait_for_function("document.querySelector('#toast').textContent.includes('这个窗口截不了')")
    check(await pg.locator("#attach img").count() == 0, "截不到当前窗口时提示改用截屏提问")
    await pg.wait_for_function("!document.querySelector('#toast').classList.contains('on')")
    await pg.evaluate("delete __mock.captureError; __emit('menu', 'share')")
    await pg.wait_for_selector("#shareList button:nth-child(2)")
    check(await pg.locator("#shareList button").all_text_contents() == ["整个屏幕", "项目笔记 · 记事本"] and await pg.is_visible("#shareList img"), "选择器列出屏幕及带缩略图的窗口")
    await shot("14f_share_picker")
    await pg.click("#shareList button:nth-child(2)")
    check(await pg.is_visible("#shareBanner") and await pg.is_visible("#orb.sharing .share-arc") and "项目笔记" in await pg.text_content("#shareName"), "选中窗口后显示共享标记、来源和停止按钮")
    await shot("14g_share_active")
    await pg.evaluate("window.__sharedConv = S.conv")
    captures = lambda: pg.evaluate("__mock.calls.filter(x => x === 'capture_shared').length")
    async def shared_question(question):
        await pg.fill("#ask", question)
        await pg.press("#ask", "Enter")
        await pg.wait_for_function("q => { const last = __mock.lastMessages?.at(-1)?.content; return (typeof last === 'string' ? last : last?.[0]?.text) === q; }", arg=question)
        await pg.wait_for_function("!S.busy")
        return await pg.evaluate("__mock.lastMessages.map(m => Array.isArray(m.content) ? m.content.filter(p => p.type === 'image_url').length : 0)")
    n = await captures()
    await pg.wait_for_timeout(300)
    check(await captures() == n, "共享空闲期间不截图")
    first = await shared_question("共享期间第一问")
    second = await shared_question("共享期间第二问")
    check(sum(first) == sum(second) == 1 and first[-1] == second[-1] == 1 and await captures() == n + 2, "连续两次提问各截一张，只在本轮附上")
    check(await pg.evaluate("__mock.sharedTarget") == {"kind": "window", "key": {"id": 7, "pid": 11}}, "按选择的窗口截图")
    await pg.locator("#orb").click(button="right")
    check(await pg.evaluate("__mock.menuSharing"), "共享时右键菜单收到停止状态")
    await pg.evaluate("__emit('menu', 'new_chat')")
    check(sum(await shared_question("另一条对话")) == 0 and await captures() == n + 2, "切换对话不继承共享内容")
    await pg.evaluate("goConv(__sharedConv); __mock.cfg.models[0].vision = false; __emit('config')")
    await pg.wait_for_function("S.cfg.lead_vision === false")
    check(sum(await shared_question("文本模型的一问")) == 0 and await captures() == n + 2 and "不支持图片" in await pg.text_content("#toast"), "文字模型不截图，并提示原因")
    await pg.evaluate("__mock.cfg.models[0].vision = true; __emit('config'); __mock.holdCapture = true")
    await pg.wait_for_function("S.cfg.lead_vision === true")
    await pg.fill("#ask", "截图时停止共享"); await pg.press("#ask", "Enter")
    await pg.wait_for_function("typeof __mock.finishCapture === 'function'")
    await pg.click("#shareStop")
    await pg.evaluate("__mock.holdCapture = false; __mock.finishCapture(); delete __mock.finishCapture")
    await pg.wait_for_function("__mock.lastMessages.at(-1).content === '截图时停止共享' && !S.busy")
    check(not await pg.is_visible("#orb.sharing .share-arc"), "停止时丢弃正在返回的共享截图")
    check(sum(await shared_question("停止后的一问")) == 0 and await captures() == n + 3, "停止后继续提问不截图")
    await pg.evaluate("window.__timer = window.setTimeout; window.setTimeout = (f, ms, ...args) => __timer(f, ms === 600000 ? 350 : ms, ...args); __emit('menu', 'share')")
    await pg.click("#shareList button:first-child")
    await pg.wait_for_function("document.querySelector('#shareBanner').hidden && document.querySelector('#toast').textContent.includes('10 分钟')")
    check(await captures() == n + 3, "满 10 分钟自动停止并提示，期间没有额外截图")
    await pg.evaluate("window.setTimeout = __timer; delete window.__sharedConv; __mock.captureError = 'screen_permission'; __emit('menu', 'share')")
    await pg.click("#shareSettings")
    check(await pg.evaluate("__mock.screenPrivacyOpened") and "屏幕录制" in await pg.text_content("#shareStatus"), "权限不足时说明怎么授权，按钮打开系统页")
    await pg.keyboard.press("Escape")
    await pg.evaluate("delete __mock.captureError")
    check(not errs, "B6 界面无 JS 错误 " + "; ".join(errs))


async def check_inflight_shared_capture(orb_page, change):
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("async () => { newChat(); await expand('chat'); __mock.chatProbe = []; __mock.holdCapture = true; }")
    await pg.evaluate("__emit('menu', 'share')")
    await pg.click("#shareList button:first-child")
    question = "截图时" + change
    expected = question
    if change == "暂停后恢复":
        # 明确选择的附件与共享桩返回的画面不同，不能一起丢掉或被替换。
        url = await pg.evaluate("document.createElement('canvas').toDataURL()")
        await pg.evaluate("__emit('menu', 'capture')")
        await pg.wait_for_function("__mock.grabStarted === 1")
        await pg.evaluate("url => __emit('grab:done', {act: 'ask', url, w: 300, h: 150, fly: false})", url)
        await pg.locator(".m.user.stage img").wait_for()
        expected = [{"type": "text", "text": question}, {"type": "image_url", "image_url": {"url": url}}]
    await pg.fill("#ask", question)
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("typeof __mock.finishCapture === 'function'")
    paused = await pg.evaluate("""async change => {
        const {activeShare, pauseShare, startSharing} = await import('./app/attach.js');
        if (change === '换目标') startSharing(S.conv, {title: '另一窗口', target: {kind: 'window', key: {id: 7, pid: 11}}});
        else if (change === '过期') activeShare(S.conv).until = Date.now() - 1;
        else {
            pauseShare(S.conv);
            if (change === '暂停后恢复') pauseShare(S.conv);
        }
        __mock.holdCapture = false;
        __mock.finishCapture();
        return activeShare(S.conv)?.paused;
    }""", change)
    if change.startswith("暂停"):
        check(paused is (change == "暂停"), f"{change}：截图返回前共享状态已切换")
    await pg.wait_for_function("__mock.chatProbe.length === 1")
    check(lu(await pg.evaluate("__mock.lastMessages")) == expected, f"{change}：只发本次确认的文字和附件，不带在途共享图")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy")
    check(await pg.evaluate("__mock.calls.filter(c => c === 'capture_shared').length === 1 && __mock.chatProbe.length === 1"),
          f"{change}：不再截图或重复发送")
    check(not errs, "在途截图无 JS 错误 " + "; ".join(errs))


async def test_inflight_shared_capture_pause(orb_page):
    await check_inflight_shared_capture(orb_page, "暂停")


async def test_inflight_shared_capture_resume(orb_page):
    await check_inflight_shared_capture(orb_page, "暂停后恢复")


async def test_inflight_shared_capture_switch(orb_page):
    await check_inflight_shared_capture(orb_page, "换目标")


async def test_inflight_shared_capture_expired(orb_page):
    await check_inflight_shared_capture(orb_page, "过期")
