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
    await pg.wait_for_function("""() => {
        const r = document.querySelector('#slash').getBoundingClientRect();
        return __mock.hitRegion && __mock.hitRegion.top <= r.top && __mock.hitRegion.bottom >= r.bottom;
    }""")
    region = await pg.evaluate("""() => {
        const r = document.querySelector('#slash').getBoundingClientRect();
        return { hit: __mock.hitRegion, top: r.top, bottom: r.bottom };
    }""")
    check(region["hit"]["top"] <= region["top"] and region["hit"]["bottom"] >= region["bottom"],
          "候选菜单在窗口命中区内")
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
    check(probe["q"] == "试一下" and probe["skill"] == "s1", "用户再次明确回车才发送可见的默认文字，并带独立技能 id")
    check(last_user_content(await pg.evaluate("__mock.lastMessages")) == "试一下",
          "发送给模型前不改写用户文字")
    await pg.wait_for_function("__mock.convs.length === 1 && __mock.convs[0].msgs.length === 1")
    check(await pg.evaluate("__mock.convs[0].msgs[0].content") == "试一下",
          "历史记录只保存用户原文，不写技能标记")
    check(await pg.locator("#skillPill").count() == 0, "发送后药丸清除，不留给下一条")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy")

    await pg.fill("#ask", "普通下一条")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 2")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "普通下一条" and probe["skill"] is None, "上一轮技能不带到下一条普通消息")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy")

    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_function("!document.querySelector('#skillPill')")
    await pg.fill("#ask", "/周报写法 帮我写")
    check(await pg.is_hidden("#slash"), "未选中的 /name text 不弹候选菜单")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 3")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "/周报写法 帮我写" and probe["skill"] is None, "未选 /name text 按原文发送且不带技能")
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
    check((await pg.evaluate("__mock.chatProbe.at(-1).skill")) is None, "普通消息不带技能 id")
    await pg.fill("#ask", "/")
    await pg.wait_for_function("!document.querySelector('#slash').hidden")
    check(await menu_labels(pg) == ["周报写法", "代码审查"], "发送动画期间立即输入也能打开候选菜单")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.fill("#ask", "第二条")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("S.conv.queue.length === 1")
    item = await pg.evaluate("({ text: S.conv.queue[0].text, skill: S.conv.queue[0].skill })")
    check(item == {"text": "第二条", "skill": "s1"}, "排队消息保留独立技能 id")
    check(await pg.locator("#skillPill").count() == 0, "排队发送后药丸清除")

    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("__mock.chatProbe.length === 2")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "第二条" and probe["skill"] == "s1", "队列出队后仍按原文发送并携带有效技能")

    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="代码审查").click()
    await pg.fill("#ask", "第三条")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("S.conv.queue.length === 1")
    check((await pg.evaluate("S.conv.queue[0].skill")) == "s4", "第二条排队消息保留技能 s4")
    await pg.evaluate("""() => {
        __mock.cfg.skills = __mock.cfg.skills.map(s => s.id === 's4' ? { ...s, on: false } : s);
        __emit('skills:changed');
    }""")
    await pg.wait_for_function("S.cfg.skills.find(s => s.id === 's4').on === false")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("__mock.chatProbe.length === 3")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "第三条" and probe["skill"] is None, "出队时技能已停用则丢弃技能 id，仍按原文发送")
    await pg.evaluate("__mock.finishChatProbe()")
    check(not errs, "排队技能消息无页面错误 " + "; ".join(errs))


async def test_slash_retry_preserves_skill_and_revalidates(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.fill("#ask", "重试带技能")
    await pg.evaluate("__mock.chatProbeFail = true")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 1 && !S.busy && document.querySelector('.m.ai.err .meta button')")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "重试带技能" and probe["skill"] == "s1", "首次发送带独立技能 id")
    check(await pg.locator("#skillPill").count() == 0, "出错后药丸不回填")
    await pg.locator(".m.ai.err").get_by_role("button", name="重试", exact=True).click()
    await pg.wait_for_function("__mock.chatProbe.length === 2")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "重试带技能" and probe["skill"] == "s1", "重试仍携带同一独立技能")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy")

    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="代码审查").click()
    await pg.fill("#ask", "重试停用技能")
    await pg.evaluate("__mock.chatProbeFail = true")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 3 && !S.busy && document.querySelector('.m.ai.err .meta button')")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["skill"] == "s4", "停用前重试轮携带技能")
    await pg.evaluate("""() => {
        __mock.cfg.skills = __mock.cfg.skills.map(s => s.id === 's4' ? { ...s, on: false } : s);
        __emit('skills:changed');
    }""")
    await pg.wait_for_function("S.cfg.skills.find(s => s.id === 's4').on === false")
    await pg.locator(".m.ai.err").get_by_role("button", name="重试", exact=True).click()
    await pg.wait_for_function("__mock.chatProbe.length === 4")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "重试停用技能" and probe["skill"] is None, "技能停用后重试按当前配置丢弃技能 id")
    await pg.evaluate("__mock.finishChatProbe()")
    check(not errs, "重试技能消息无页面错误 " + "; ".join(errs))


async def test_slash_skill_does_not_leak_to_other_conversation(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.fill("#ask", "带技能的消息")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 1")
    check((await pg.evaluate("__mock.chatProbe.at(-1).skill")) == "s1", "带技能消息传给后端")
    await pg.evaluate("__mock.finishChatProbe()")
    await pg.wait_for_function("!S.busy")
    await pg.evaluate("window.__convA = S.conv")
    await pg.locator("#newBtn").click()
    await pg.wait_for_function("S.conv !== window.__convA")
    await pg.fill("#ask", "新会话普通消息")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("__mock.chatProbe.length === 2")
    probe = await pg.evaluate("__mock.chatProbe.at(-1)")
    check(probe["q"] == "新会话普通消息" and probe["skill"] is None, "新会话普通消息不带上一会话的技能")
    await pg.evaluate("__mock.finishChatProbe()")
    check(not errs, "跨会话技能隔离无页面错误 " + "; ".join(errs))


async def test_slash_review_does_not_carry_skill(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.evaluate("""() => {
        delete __mock.chatProbe;
        __mock.receiptProbe = 'changes';
        S.cfg.agents = [S.cfg.agents[0], {id: 'same', name: '同模型', model: 0, tools: []}, {id: 'reviewer', name: '审查员', model: 2, tools: []}];
        S.cfg.models.push({id: 2, name: '审查模型', model: 'test-review'});
    }""")
    await pg.fill("#ask", "/")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.fill("#ask", "整理项目文件")
    await pg.press("#ask", "Enter")
    await pg.get_by_role("button", name="允许一次", exact=True).click()
    await pg.wait_for_function("!S.busy")
    await pg.get_by_role("button", name="这一轮改了 3 个文件 · 查看", exact=True).click()
    await pg.get_by_role("button", name="请别的 Agent 审查").click()
    await pg.get_by_role("button", name="开始审查").click()
    await pg.wait_for_function("!S.busy && __mock.reviewRequest")
    request = await pg.evaluate("__mock.reviewRequest")
    check(request["reviewAgent"] == "reviewer" and request["skill"] is None, "审查请求不带上一轮技能")
    check(not errs, "审查请求技能隔离无页面错误 " + "; ".join(errs))


async def test_slash_menu_stage_hit_region(orb_page_72):
    pg, _, errs = orb_page_72
    await pg.add_init_script("window.__stageV2 = true")
    await pg.reload()
    await pg.wait_for_function("__mock.layout?.frame && __mock.cfg.position && !morphing")
    await setup(pg)
    await pg.fill("#ask", "/")
    await pg.wait_for_function("!document.querySelector('#slash').hidden")
    await pg.wait_for_function("""() => {
        const r = document.querySelector('#slash').getBoundingClientRect();
        if (!r.width || !r.height) return false;
        return __mock.layout?.hit?.some(([x, y, w, h]) =>
            x <= r.left + 0.5 && y <= r.top + 0.5 && x + w >= r.right - 0.5 && y + h >= r.bottom - 0.5);
    }""")
    covered = await pg.evaluate("""() => {
        const r = document.querySelector('#slash').getBoundingClientRect();
        return __mock.layout.hit.some(([x, y, w, h]) =>
            x <= r.left + 0.5 && y <= r.top + 0.5 && x + w >= r.right - 0.5 && y + h >= r.bottom - 0.5);
    }""")
    check(covered, "舞台命中区包含斜杠候选菜单矩形")
    rect = await pg.evaluate("""() => {
        const r = document.querySelector('#slash').getBoundingClientRect();
        return [r.left, r.top, r.width, r.height];
    }""")
    await pg.press("#ask", "Escape")
    await pg.wait_for_function("""rect => !(__mock.layout?.hit || []).some(([x, y, w, h]) =>
        Math.abs(x - rect[0]) < 1 && Math.abs(y - rect[1]) < 1 &&
        Math.abs(w - rect[2]) < 1 && Math.abs(h - rect[3]) < 1)""", arg=rect)
    check(True, "关闭候选菜单后舞台命中区移除菜单矩形")
    check(not errs, "舞台候选菜单命中区无页面错误 " + "; ".join(errs))


async def pill_geometry(pg):
    return await pg.evaluate("""() => {
        const q = (s) => document.querySelector(s);
        const box = (el) => { const r = el.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height }; };
        const capsuleEl = q('#capsule'), pillEl = q('#skillPill'), nameEl = q('#skillPill .fb-skpill-name'),
            removeEl = q('#skillPill .fb-skpill-x'), askEl = q('#ask'), micEl = q('#vcMic'), execEl = q('#execToggle');
        const cs = getComputedStyle(askEl), ns = getComputedStyle(nameEl), after = getComputedStyle(removeEl, '::after');
        return {
            barWidth: q('#bar').offsetWidth,
            capsule: box(capsuleEl), pill: box(pillEl), name: box(nameEl), remove: box(removeEl),
            ask: box(askEl), mic: box(micEl), exec: box(execEl),
            nameScrollWidth: nameEl.scrollWidth, nameClientWidth: nameEl.clientWidth,
            removeAfter: { top: after.top, right: after.right, bottom: after.bottom, left: after.left },
            askScrollHeight: askEl.scrollHeight, askClientHeight: askEl.clientHeight,
            askWhiteSpace: cs.whiteSpace, askOverflowX: cs.overflowX, askTextOverflow: cs.textOverflow,
            askLineHeight: parseFloat(cs.lineHeight), placeholder: askEl.placeholder,
            pillText: nameEl.textContent, pillHasClass: askEl.classList.contains('fb-has-pill'),
            nameTextOverflow: ns.textOverflow, micWidth: micEl.offsetWidth, execWidth: execEl.offsetWidth,
            micDisplay: getComputedStyle(micEl).display, execDisplay: getComputedStyle(execEl).display,
        };
    }""")


async def test_slash_pill_default_geometry_and_long_name(orb_page):
    pg, _, errs = orb_page
    await setup(pg)
    await pg.fill("#ask", "/")
    await pg.wait_for_function("!document.querySelector('#slash').hidden")
    await pg.locator("#slash button", has_text="周报写法").click()
    await pg.wait_for_function("""() => {
        const c = getComputedStyle(document.querySelector('#capsule'));
        const p = document.querySelector('#skillPill');
        return document.body.classList.contains('big') && document.querySelector('#bar').offsetWidth === 288 &&
            c.opacity === '1' && c.transform === 'none' && p && !p.hidden;
    }""")
    await pg.evaluate("() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))")
    g = await pill_geometry(pg)
    eps = 0.75
    check(g["barWidth"] == 288, f"默认胶囊保持 288px（{g['barWidth']}）")
    check(g["pillText"] == "✦ 周报写法", "默认短技能名完整显示")
    check(g["nameScrollWidth"] <= g["nameClientWidth"] + 1,
          f"默认短技能名文本无溢出 {g['nameScrollWidth']}/{g['nameClientWidth']}")
    check(g["name"]["left"] >= g["pill"]["left"] - eps and g["name"]["right"] <= g["pill"]["right"] + eps and
          g["name"]["top"] >= g["pill"]["top"] - eps and g["name"]["bottom"] <= g["pill"]["bottom"] + eps,
          "默认短技能名可见框完整落在药丸内")
    check(g["pill"]["right"] <= g["capsule"]["right"] + eps, "药丸可见框不越过胶囊右边")
    check(g["placeholder"] == "有什么可以帮你？", "占位中文文案保持不变")
    check(g["pillHasClass"] and g["askWhiteSpace"] == "nowrap" and g["askOverflowX"] == "hidden",
          f"有药丸且空输入时占位单行裁切 {g['askWhiteSpace']} {g['askOverflowX']}")
    check(g["ask"]["height"] <= g["askLineHeight"] + 1 and g["askScrollHeight"] <= g["askClientHeight"] + 1,
          f"空输入占位保持单行高度 {g['ask']['height']} line={g['askLineHeight']} scroll={g['askScrollHeight']}/{g['askClientHeight']}")
    check(g["ask"]["width"] >= 15.5, f"空输入框仍有可见宽度 {g['ask']['width']}")
    check(g["pill"]["left"] >= g["capsule"]["left"] - eps and g["pill"]["right"] <= g["ask"]["left"] + eps and
          g["ask"]["right"] <= g["mic"]["left"] + eps and g["mic"]["right"] <= g["exec"]["left"] + eps and
          g["exec"]["right"] <= g["capsule"]["right"] + eps,
          "药丸、输入框、麦克风、执行钮依次排列且不溢出胶囊")
    check(g["pill"]["top"] >= g["capsule"]["top"] - eps and g["pill"]["bottom"] <= g["capsule"]["bottom"] + eps,
          "药丸垂直方向不溢出胶囊")
    check(g["micWidth"] >= 24 and g["execWidth"] >= 24 and g["micDisplay"] != "none" and g["execDisplay"] != "none",
          "麦克风和执行钮保持可见")
    check(g["remove"]["width"] >= 21.5 and g["remove"]["height"] >= 21.5 and
          g["remove"]["left"] >= g["pill"]["left"] - eps and g["remove"]["right"] <= g["pill"]["right"] + eps and
          g["remove"]["top"] >= g["pill"]["top"] - eps and g["remove"]["bottom"] <= g["pill"]["bottom"] + eps,
          "移除按钮完整留在药丸内")
    after = g["removeAfter"]
    inset = {k: float(v.replace("px", "")) for k, v in after.items() if isinstance(v, str) and v.endswith("px")}
    check(set(inset) == {"top", "right", "bottom", "left"} and all(v == -11 for v in inset.values()),
          f"移除按钮 ::after 命中区仍为 -11px {after}")
    hit = {
        "left": g["remove"]["left"] + inset["left"],
        "right": g["remove"]["right"] - inset["right"],
        "top": g["remove"]["top"] + inset["top"],
        "bottom": g["remove"]["bottom"] - inset["bottom"],
    }
    def center(b):
        return ((b["left"] + b["right"]) / 2, (b["top"] + b["bottom"]) / 2)
    def covers(p):
        return hit["left"] <= p[0] <= hit["right"] and hit["top"] <= p[1] <= hit["bottom"]
    check(covers(center(g["remove"])), "移除按钮命中区覆盖按钮中心")
    check(not covers(center(g["mic"])) and not covers(center(g["exec"])),
          "移除按钮扩展命中区不遮住麦克风和执行钮点击中心")

    await pg.fill("#ask", "第一行\n第二行")
    await pg.wait_for_function("document.querySelector('#ask').value === '第一行\\n第二行'")
    await pg.evaluate("() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))")
    g = await pill_geometry(pg)
    check(g["askWhiteSpace"] != "nowrap" and g["ask"]["height"] > g["askLineHeight"] + 1,
          f"有文字输入时仍按多行换行 {g['askWhiteSpace']} {g['ask']['height']}")
    await pg.fill("#ask", "")
    await pg.wait_for_function("document.querySelector('#ask').value === ''")

    long_name = "周报写法与项目进度整理归档超长技能名称"
    await pg.evaluate("""name => {
        __mock.cfg.skills = __mock.cfg.skills.map((s) => s.id === 's1' ? { ...s, name } : s);
        __emit('skills:changed');
    }""", long_name)
    await pg.wait_for_function("name => S.cfg.skills.find((s) => s.id === 's1').name === name && document.querySelector('#skillPill .fb-skpill-name').textContent === '✦ ' + name", arg=long_name)
    await pg.evaluate("() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))")
    g = await pill_geometry(pg)
    check(g["pillText"] == "✦ " + long_name, "长名仍写入同一药丸")
    check(g["nameScrollWidth"] > g["nameClientWidth"] + 1 and g["nameTextOverflow"] == "ellipsis",
          f"长名在窄容器内省略 {g['nameScrollWidth']}/{g['nameClientWidth']} {g['nameTextOverflow']}")
    check(g["pill"]["right"] <= g["ask"]["left"] + eps and g["ask"]["right"] <= g["mic"]["left"] + eps and
          g["mic"]["right"] <= g["exec"]["left"] + eps and g["exec"]["right"] <= g["capsule"]["right"] + eps and
          g["ask"]["width"] >= 15.5,
          "长名仍不溢出胶囊和右侧按钮")
    check(g["remove"]["width"] >= 21.5 and g["remove"]["height"] >= 21.5 and
          g["remove"]["left"] >= g["pill"]["left"] - eps and g["remove"]["right"] <= g["pill"]["right"] + eps,
          "长名时移除按钮仍完整留在药丸内")
    await pg.locator("#skillPill button").click()
    await pg.wait_for_function("!document.querySelector('#skillPill') && !document.querySelector('#ask').classList.contains('fb-has-pill')")
    check(True, "长名药丸的移除按钮仍可命中并移除")
    check(not errs, "药丸窄容器几何无页面错误 " + "; ".join(errs))
