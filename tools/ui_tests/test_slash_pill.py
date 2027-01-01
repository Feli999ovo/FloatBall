from ui_support import check, enable_model, last_user_content

SKILLS = [
    {"id": "s1", "name": "周报写法", "when": "写周报时", "steps": "## 流程", "on": True, "icon": "write", "src": "mine"},
    {"id": "s2", "name": "停用技能", "when": "停用", "steps": "x", "on": False, "icon": "doc", "src": "mine"},
    {"id": "s3", "name": "仅研究员", "when": "研究员用", "steps": "y", "on": True, "icon": "pdf", "src": "mine"},
    {"id": "s4", "name": "代码审查", "when": "审查代码时", "steps": "z", "on": True, "icon": "code", "src": "mine"},
]


async def setup(pg):
    await enable_model(pg)
    await pg.evaluate("""skills => {
        __mock.chatProbe = [];
        __mock.cfg.skills = skills;
        __mock.cfg.agents[0].skills = ['s1', 's2', 's4'];
        __emit('skills:changed');
    }""", SKILLS)
    await pg.wait_for_function("S.cfg?.skills?.length === 4")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_function("S.open && !morphing")
    await pg.focus("#ask")


async def menu_labels(pg):
    return await pg.locator("#slash button b").all_text_contents()


async def test_slash_menu_keyboard_click_escape_ime(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.fill("#ask", "/")
    await pg.wait_for_function("!document.querySelector('#slash').hidden")
    check(await menu_labels(pg) == ["周报写法", "代码审查"], "药丸菜单只列已启用且主控有权用的技能")
    check(await pg.locator("#slash button svg").count() == 2, "菜单项用单线 SVG 图标")
    check(await pg.locator("#slash button[aria-selected=true] b").inner_text() == "周报写法",
          "菜单打开时默认选中第一项")

    await pg.press("#ask", "ArrowDown")
    check(await pg.locator("#slash button[aria-selected=true] b").inner_text() == "代码审查",
          "方向键移动选中项")
    await pg.press("#ask", "Enter")
    check(await pg.is_hidden("#slash") and await pg.input_value("#ask") == "", "回车选中后关闭菜单并清掉 / 查询")
    check(await pg.locator("#skillPill").is_visible() and "代码审查" in await pg.inner_text("#skillPill"),
          "选中后在输入框开头显示可移除药丸")
    check("用技能：代码审查" in await pg.get_attribute("#ask", "aria-label"), "输入框无障碍标签带上当前技能")

    await pg.locator("#skillPill button").click()
    check(await pg.locator("#skillPill").count() == 0 and await pg.evaluate("document.activeElement.id") == "ask",
          "点 × 移除药丸并把焦点还给输入框")

    await pg.fill("#ask", "/")
    await pg.wait_for_function("!document.querySelector('#slash').hidden")
    await pg.locator("#slash button", has_text="周报写法").click()
    check(await pg.locator("#skillPill").is_visible() and "周报写法" in await pg.inner_text("#skillPill"),
          "鼠标点击候选项也能选中技能")
    await pg.press("#ask", "Backspace")
    check(await pg.locator("#skillPill").count() == 0, "输入框开头按退格移除药丸")

    await pg.fill("#ask", "/")
    await pg.wait_for_function("!document.querySelector('#slash').hidden")
    await pg.evaluate("""() => {
        const a = document.querySelector('#ask');
        a.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', isComposing: true, bubbles: true, cancelable: true }));
        a.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', isComposing: true, bubbles: true, cancelable: true }));
    }""")
    check(await pg.is_visible("#slash") and await pg.locator("#slash button[aria-selected=true] b").inner_text() == "周报写法",
          "输入法组字期间不抢方向键和 Esc")
    await pg.press("#ask", "Escape")
    check(await pg.is_hidden("#slash") and await pg.evaluate("S.open && !document.body.classList.contains('collapsed')"),
          "Esc 只关候选菜单，不收起胶囊")
    check(not errs, "技能药丸菜单无页面错误 " + "; ".join(errs))


async def test_slash_pill_per_conversation_and_skill_refresh(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.fill("#ask", "A 的草稿")
    await pg.evaluate("window.__convA = S.conv")
    await pg.locator("#newBtn").click()
    await pg.wait_for_function("S.conv !== window.__convA && !document.querySelector('#skillPill')")
    check(await pg.input_value("#ask") == "", "新对话不继承上一会话的药丸和草稿")

    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="代码审查").click()
    await pg.fill("#ask", "B 的草稿")
    await pg.evaluate("""() => {
        __mock.cfg.skills = __mock.cfg.skills.map(s => s.id === 's4' ? { ...s, on: false } : s);
        __emit('skills:changed');
    }""")
    await pg.wait_for_function("S.cfg.skills.find(s => s.id === 's4').on === false && !document.querySelector('#skillPill')")
    check(await pg.locator("#skillPill").count() == 0, "技能被停用后当前药丸立即清除")
    await pg.fill("#ask", "/")
    await pg.wait_for_function("!document.querySelector('#slash').hidden")
    check(await menu_labels(pg) == ["周报写法"], "停用的技能从候选菜单消失")

    await pg.press("#ask", "Escape")
    await pg.evaluate("goConv(window.__convA)")
    await pg.wait_for_function("S.conv === window.__convA && !!document.querySelector('#skillPill')")
    check(await pg.locator("#skillPill").is_visible() and "周报写法" in await pg.inner_text("#skillPill"),
          "切回原会话恢复该会话的药丸")
    check(await pg.input_value("#ask") == "A 的草稿", "切回原会话保留原草稿")
    check(not errs, "药丸会话隔离与技能刷新无页面错误 " + "; ".join(errs))


async def test_slash_send_text_and_empty_default(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.press("#ask", "Enter")
    await pg.wait_for_timeout(100)
    check(await pg.evaluate("__mock.chatProbe.length") == 0 and await pg.input_value("#ask") == "试一下",
          "选中技能但空输入时先把默认文字放进可见输入框，不静默发送")
    check(await pg.evaluate("S.open"), "空输入首次回车不收起胶囊")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 1")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "试一下", "用户再次明确回车才发送可见的默认文字")
    check(last_user_content(await pg.evaluate("__mock.lastMessages")) == "试一下",
          "发送给模型前不改写用户文字")
    check(await pg.locator("#skillPill").count() == 0, "发送后药丸清除，不留给下一条")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy")

    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_function("!document.querySelector('#skillPill')")
    await pg.fill("#ask", "/周报写法 帮我写")
    check(await pg.is_hidden("#slash"), "未选中的 /name text 不弹候选菜单")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 2")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "/周报写法 帮我写", "未选 /name text 按原文发送")
    check(last_user_content(await pg.evaluate("__mock.lastMessages")) == "/周报写法 帮我写",
          "未选 /name text 不剥掉前缀或改写消息")
    await pg.evaluate("__mock.finishChatProbe()")
    check(not errs, "药丸发送原文无页面错误 " + "; ".join(errs))


async def test_slash_queue_carries_skill_and_clears_pill(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.fill("#ask", "第一条")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 1")
    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.fill("#ask", "第二条")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("S.conv.queue.length === 1")
    item = await pg.evaluate("({ text: S.conv.queue[0].text, skill: S.conv.queue[0].skill })")
    check(item == {"text": "第二条", "skill": "s1"}, "排队消息保留独立技能 id")
    check(await pg.locator("#skillPill").count() == 0, "排队发送后药丸清除")

    await pg.evaluate("""() => {
        __mock.cfg.skills = __mock.cfg.skills.map(s => s.id === 's1' ? { ...s, on: false } : s);
        __emit('skills:changed');
    }""")
    await pg.wait_for_function("S.cfg.skills.find(s => s.id === 's1').on === false")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("__mock.chatProbe.length === 2")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "第二条", "队列出队后仍按原文发送")
    await pg.evaluate("__mock.finishChatProbe()")
    check(not errs, "排队技能消息无页面错误 " + "; ".join(errs))
