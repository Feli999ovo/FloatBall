import os

from ui_support import (
    OUT, ROOT, capsule_action as _act, capsule_sent as _sent, check, enable_model,
    ready_capsule as _ready_capsule,
)


async def _enable_share_model(pg):
    await enable_model(pg)
    # 严格金额模式的可信假价格、目录来源的完整上下文上限与费用回报（离线 mock，不连真实模型）。
    await pg.evaluate('''() => {
        const m = __mock.cfg.models[0];
        m.input_cost = 0.01;
        m.output_cost = 0.02;
        m.ctx = 128000;
        m.caps_src = "exact";
        __mock.mockCost = 0.01;
        __emit("config");
    }''')
    await pg.wait_for_function(
        "S.cfg.models[0].ctx === 128000 && S.cfg.models[0].input_cost === 0.01 && S.cfg.models[0].caps_src === 'exact'"
    )


async def _start_share(pg):
    await _enable_share_model(pg)
    await pg.evaluate("newChat()")
    await pg.evaluate("__emit('menu', 'share')")
    await pg.wait_for_selector("#shareList button:nth-child(2)")
    await pg.click("#shareList button:nth-child(2)")
    await pg.wait_for_function("document.body.classList.contains('collapsed') || S.open")


async def test_share_capsule_window(orb_page):
    """收起时球旁的共享控制胶囊（原型 shareToggle 的 .x-shpill）：小球窗口算位置、发状态、接按钮。"""
    pg, shot, errs = orb_page
    await _start_share(pg)
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && document.body.classList.contains('collapsed')")
    await pg.wait_for_function("!morphing")
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(st and st["text"].startswith("共享中 · 记事本 0:0") and st["title"] == "项目笔记 · 记事本" and st["mode"] == "ask" and not st["paused"],
          f"开始共享后把「共享中 · 应用短名 计时」发给胶囊窗口（原型只写短名，完整标题放悬停提示） {st}")
    check(await pg.evaluate(f"{_sent('cap:show')}.length") == 1, "胶囊窗口收到出现的通知")
    # 胶囊窗口量好自己的大小发回来：摆到球旁离屏幕边远的一侧（球在屏幕右半边 → 左边），垂直居中
    await _ready_capsule(pg)
    await pg.wait_for_timeout(700)
    w = await pg.evaluate("__mock.wins.sharecap")
    o = await pg.evaluate("(() => { const r = orb.getBoundingClientRect(); return {l: __mock.pos.x + r.left, t: __mock.pos.y + r.top, h: r.height}; })()")
    pl = await pg.evaluate(f"{_sent('cap:place')}.at(-1)")
    pill_x, pill_y = w["pos"]["x"] + pl["ox"], w["pos"]["y"] + pl["oy"]
    check(abs(pill_x + 330 - (o["l"] - 10)) <= 1 and abs(pill_y + 19 - (o["t"] + o["h"] / 2)) <= 1,
          f"胶囊在球左侧 10px、和球垂直居中 {pill_x},{pill_y} 球 {o}")
    check(w["pos"]["x"] + w["size"]["w"] <= o["l"] - 1, "胶囊窗口的透明边不盖到球上（不挡点击和拖动）")
    check(await pg.evaluate(f"{_sent('cap:in')}.length") >= 1, "摆好后淡入")
    await pg.wait_for_timeout(1100)
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(st["text"].endswith("0:01") or st["text"].endswith("0:02"), f"计时一秒走一格 {st['text']}")
    # 小球被拖走：胶囊跟着走（按原型 .28s 的过渡挪过去）
    await pg.evaluate("__mock.pos = {x: 300, y: 380}; __mock.moved.forEach(f => f())")
    await pg.wait_for_timeout(450)
    w2 = await pg.evaluate("__mock.wins.sharecap")
    o2 = await pg.evaluate("(() => { const r = orb.getBoundingClientRect(); return {r: __mock.pos.x + r.right}; })()")
    pl = await pg.evaluate(f"{_sent('cap:place')}.at(-1)")
    check(abs(w2["pos"]["x"] + pl["ox"] - (o2["r"] + 10)) <= 1 and len([x for x in w2["log"] if x[0] == "pos"]) > 3,
          "球拖到屏幕左半边：胶囊一路跟过去，停在球右侧 10px")
    check(w2["pos"]["x"] >= o2["r"] + 1, "换到右侧后，朝球那边也不盖住球")
    # 暂停：提问不截图，计时停住；继续后恢复
    await _act(pg, "pause")
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(st["paused"] and st["text"].startswith("已暂停 · "), "暂停：胶囊显示「已暂停」")
    caps = "__mock.calls.filter(x => x === 'capture_shared').length"
    n = await pg.evaluate(caps)
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("S.open")
    check("已暂停" in await pg.text_content("#shareName"), "卡片里的共享条也显示已暂停")
    await pg.fill("#ask", "暂停时的一问")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("!S.busy && __mock.lastMessages?.at(-1)?.content === '暂停时的一问'")
    check(await pg.evaluate(caps) == n, "暂停时提问不截图")
    t1 = (await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["text"]
    await pg.wait_for_timeout(1200)
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["text"] == t1, "暂停时计时不走")
    # 展开时胶囊到屏幕上方中间
    await pg.wait_for_timeout(400)
    w3 = await pg.evaluate("__mock.wins.sharecap")
    pl = await pg.evaluate(f"{_sent('cap:place')}.at(-1)")
    check(abs(w3["pos"]["x"] + pl["ox"] + 165 - 720) <= 1, "卡片展开时胶囊挪到屏幕上方中间")
    await _act(pg, "pause")
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(not st["paused"] and st["text"].startswith("共享中"), "继续：回到共享中")
    # 自动提问：文字模型不能开
    await pg.evaluate("__mock.cfg.models[0].vision = false; __emit('config')")
    await pg.wait_for_function("S.cfg.lead_vision === false")
    await _act(pg, "auto", "盯着数字")
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "ask" and "不支持图片" in await pg.text_content("#toast"),
          "当前模型不支持图片：不开自动提问并说明原因")
    await pg.evaluate("__mock.cfg.models[0].vision = true; __emit('config')")
    await pg.wait_for_function("S.cfg.lead_vision === true")
    await pg.evaluate("__mock.sig = new Array(576).fill(100)")
    await _act(pg, "auto", "盯着数字，不对就提醒我")
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(st["mode"] == "auto" and "自动提问已开启" in await pg.text_content("#toast"), "开启自动提问")
    await pg.wait_for_timeout(1700)
    n = await pg.evaluate(caps)
    check(await pg.evaluate("(__mock.probes || []).length") >= 1 and await pg.evaluate(caps) == n, "自动提问：只看一眼（缩略灰度），画面没变不提问、不截图")
    await pg.evaluate("__mock.sig = new Array(576).fill(100).map((v, i) => i < 40 ? 200 : v)")
    await pg.wait_for_function("__mock.lastMessages?.some(m => m.role === 'user' && JSON.stringify(m.content).includes('盯着数字，不对就提醒我'))", timeout=8000)
    await pg.wait_for_function("!S.busy")
    check(await pg.evaluate("__mock.lastMessages?.at(-1)?.content?.some?.(p => p?.type === 'fb_auto_share' && p.max_output_tokens === 512 && p.remaining_cny <= 1)"),
          "自动提问请求带后端复核标记、输出上限和本次剩余额度")
    check(await pg.evaluate(caps) == n + 1 and await pg.evaluate("[...document.querySelectorAll('#msgs .shauto')].length") == 1,
          "画面变了并停稳：截一张、按指令自动问一次，前面有「自动 · 画面变化」小签")
    await shot("share_capsule_auto_reply")
    await pg.wait_for_timeout(3200)
    check(await pg.evaluate(caps) == n + 1, "画面不再变：不会重复自动提问")
    await _act(pg, "ask")
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "ask" and "自动提问已关闭" in await pg.text_content("#toast"), "切回「我问才看」")
    # 停止：胶囊缩进球心，然后窗口藏起来
    await _act(pg, "stop")
    await pg.wait_for_function(f"{_sent('cap:bye')}.length === 1")
    bye = await pg.evaluate(f"{_sent('cap:bye')}.at(-1)")
    w4 = await pg.evaluate("__mock.wins.sharecap")
    check(w4["pos"]["x"] <= bye["cx"] <= w4["pos"]["x"] + w4["size"]["w"] and w4["pos"]["y"] <= bye["cy"] <= w4["pos"]["y"] + w4["size"]["h"],
          "停止时胶囊窗口长到包住球心，胶囊能一路缩进球里")
    check(not await pg.evaluate("orb.classList.contains('sharing')") and "已停止共享" in await pg.text_content("#toast"), "停止共享：光弧和共享标记都没了")
    await pg.evaluate("binding => __emit('cap:gone', {binding})", bye["binding"])
    await pg.wait_for_function("!__mock.wins.sharecap.shown")
    check(True, "缩完后藏起胶囊窗口")
    check(not errs, "页面无 JS 错误 " + "; ".join(errs))


async def test_share_capsule_handoff_and_stale_exit(orb_page):
    """A 自动共享 → B 共享 → 停 B：原窗交回 A，等新绑定就绪再探测。"""
    pg, _, errs = orb_page
    await _enable_share_model(pg)
    await pg.evaluate("""async () => {
      const at = await import('./app/attach.js'), sc = await import('./app/sharecap.js');
      window.startMockShare = (conv, title, id) => at.startSharing(conv, {title, target: {kind: 'screen', id}});
      window.askMockShare = conv => sc.autoAsk(conv, at.activeShare(conv));
      window.shareA = S.conv;
      __mock.sig = Array(576).fill(100);
      startMockShare(shareA, 'A', 1);
    }""")
    await _act(pg, "auto", "虚拟画面 A")
    await pg.evaluate("askMockShare(shareA)")
    check(await pg.evaluate("!__mock.wins?.sharecap?.shown && !cap.probe && !__mock.calls.includes('share_probe') && !__mock.calls.includes('capture_shared')"),
          "无胶囊窗口就绪回执时不启动探测，也不截图")
    a = await _ready_capsule(pg)
    await pg.wait_for_function("__mock.probes?.length > 0")
    await pg.evaluate("cap.win.hide()")
    await pg.evaluate("askMockShare(shareA)")
    check(await pg.evaluate("!__mock.wins.sharecap.shown && !__mock.calls.includes('capture_shared')"),
          "胶囊已就绪但窗口被隐藏时也不截图")
    await pg.evaluate("__emit('ball:shown')")
    await pg.wait_for_function("__mock.wins.sharecap.shown")
    await pg.evaluate("() => { __mock.holdCapture = true; window.oldCapture = askMockShare(shareA); }")
    await pg.wait_for_function("!!__mock.finishCapture")

    await pg.evaluate("newChat(); window.shareB = S.conv; startMockShare(shareB, 'B', 2)")
    b = await _ready_capsule(pg)
    await _act(pg, "stop")
    after_b = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(after_b["title"] == "A" and after_b["mode"] == "auto" and after_b["binding"] not in (a, b),
          "停止 B 后胶囊换绑回 A，保留 A 原先的主动授权")
    check(await pg.evaluate(f"{_sent('cap:bye')}.length === 0 && __mock.wins.sharecap.shown && !cap.probe"),
          "换绑时窗口不退场；新胶囊还没确认就绪，不恢复探测")
    await pg.evaluate("binding => { __emit('cap:ready', {binding}); __emit('cap:act', {a:'pause', binding}); }", b)
    await pg.evaluate("askMockShare(shareA)")
    check(await pg.evaluate("!cap.probe && !cap.share.paused && __mock.calls.filter(c => c === 'capture_shared').length === 1"),
          "忽略错绑的就绪和暂停事件；确认新控件前不再截图")

    a2 = await _ready_capsule(pg)
    await pg.wait_for_function("cap.probe > 0")
    await pg.evaluate("async () => { __mock.holdCapture = false; __mock.finishCapture(); await oldCapture; }")
    check(await pg.evaluate("!__mock.calls.includes('chat') && !cap.share.autoAsks"),
          "即使 A 已重新就绪，也丢弃上次绑定的截图，不提交亦不计预算")
    await _act(pg, "pause")
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["paused"] and not await pg.evaluate("cap.probe"),
          "换绑后可暂停 A，探测随即停止")
    await _act(pg, "stop")
    await pg.wait_for_function(f"{_sent('cap:bye')}.at(-1)?.binding === {a2}")

    # 在旧退出进行中重开共享：迟到的动画完成以及原超时不能关闭新胶囊。
    await pg.evaluate("startMockShare(shareB, 'B 重开', 2)")
    b2 = await _ready_capsule(pg)
    await pg.evaluate("binding => __emit('cap:gone', {binding})", a2)
    await pg.wait_for_timeout(600)  # 跨过旧退场的 520ms 兜底
    check(await pg.evaluate("__mock.wins.sharecap.shown && cap.ready"), "旧退场完成/超时不关闭新胶囊")
    await _act(pg, "stop")
    await pg.wait_for_function(f"{_sent('cap:bye')}.at(-1)?.binding === {b2}")
    # 不发 cap:gone：模拟另一窗口没回消息，仍应可靠隐藏。
    await pg.wait_for_function("!__mock.wins.sharecap.shown", timeout=3000)
    check(await pg.evaluate("!cap.probe && !orb.classList.contains('sharing')"), "最后一条共享没有动画回执也会退场")
    check(not errs, "胶囊交接无 JS 错误 " + "; ".join(errs))


async def test_share_capsule_page(b, base_url):
    """胶囊窗口本身（sharecap.html）：结构、样式照原型 .x-shpill；按钮发回小球窗口。"""
    ctx = await b.new_context(viewport={"width": 420, "height": 230}, device_scale_factor=2)
    try:
        pg = await ctx.new_page()
        errs = []
        pg.on("pageerror", lambda e: errs.append(str(e)))
        pg.on("console", lambda m: m.type == "error" and errs.append(m.text))
        await pg.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
        await pg.goto(base_url + "/sharecap.html")
        await pg.wait_for_timeout(200)
        sent = lambda: pg.evaluate("(__mock.emitted || []).filter(e => e[0] === 'main')")
        await pg.evaluate("__emit('cap:show', {bd: null, tint: '0.58'})")
        await pg.evaluate("__emit('cap:state', {binding: 1, text: '共享中 · 记事本 0:12', paused: false, mode: 'ask', instr: ''})")
        await pg.evaluate("__emit('cap:place', {binding: 1, ox: 36, oy: 150, qx: 36, qy: 0, x: 0, y: 0}); __emit('cap:in', {binding: 1})")
        await pg.wait_for_function("__mock.emitted.some(e => e[1] === 'cap:ready' && e[2].binding === 1)")
        await pg.wait_for_timeout(300)
        size = [e[2] for e in await sent() if e[1] == "cap:size"][-1]
        check(size["ph"] == 38 and 300 < size["pw"] < 420 and size["qw"] == 0, f"药丸高 38（4px 内边距 + 30px 按钮），宽按内容 {size}")
        txt = await pg.evaluate("[...document.querySelectorAll('#pill > *')].map(e => e.textContent.trim())")
        check(txt == ["共享中 · 记事本 0:12", "我问才看自动提问", "暂停", "停止"], f"药丸：状态 / 提问方式 / 暂停 / 停止 {txt}")
        cs = await pg.evaluate("""(() => { const s = getComputedStyle(document.querySelector('[data-a=stop]')), p = getComputedStyle(pill), d = getComputedStyle(document.querySelector('.x-shpill-t'), '::before');
            return [s.backgroundColor, s.color, p.borderRadius, p.opacity, d.backgroundColor, d.width]; })()""")
        check(cs[0] == "rgba(255, 255, 255, 0.9)" and cs[1] == "rgb(23, 20, 42)" and cs[2] == "100px" and cs[3] == "1" and cs[4] == "rgb(255, 138, 107)" and cs[5] == "8px",
              f"样式照原型：停止是白底墨字、整条胶囊圆角、红点 8px {cs}")
        await pg.screenshot(path=f"{OUT}/share_capsule_pill.png", omit_background=True)
        await pg.click("[data-a=pause]")
        check(any(e[1] == "cap:act" and e[2] == {"a": "pause", "binding": 1} for e in await sent()), "点暂停：通知小球窗口")
        await pg.evaluate("__emit('cap:state', {binding: 1, text: '已暂停 · 记事本 0:15', paused: true, mode: 'ask'})")
        check(await pg.text_content("[data-a=pause]") == "继续" and await pg.evaluate("pill.classList.contains('x-shpause')"), "暂停后按钮变「继续」，红点变灰")
        await pg.click("[data-m=auto]")
        check(await pg.is_visible("#pop") and await pg.evaluate("document.activeElement.id") == "shInstr", "点自动提问：弹出指令小浮窗，光标在输入框")
        await pg.wait_for_timeout(100)
        size = [e[2] for e in await sent() if e[1] == "cap:size"][-1]
        check(size["qw"] == 300 and size["qh"] > 100, f"浮窗大小报给小球窗口，好把窗口长高放下它 {size}")
        await pg.evaluate("__emit('cap:place', {binding: 1, ox: 36, oy: 150, qx: 36, qy: 8, x: 0, y: 0})")
        await pg.screenshot(path=f"{OUT}/share_capsule_pop.png", omit_background=True)
        await pg.keyboard.press("Escape")
        check(not await pg.is_visible("#pop") and not any(e[1] == "cap:act" and e[2].get("a") == "auto" for e in await sent()), "Esc 关掉浮窗，留在我问才看")
        await pg.click("[data-m=auto]")
        await pg.fill("#shInstr", "盯着数字")
        await pg.click("#pop [data-b=go]")
        check(any(e[1] == "cap:act" and e[2] == {"a": "auto", "instr": "盯着数字", "binding": 1} for e in await sent()) and not await pg.is_visible("#pop"), "填好点「开始」：开启自动提问")
        await pg.click("[data-a=stop]")
        check(any(e[1] == "cap:act" and e[2] == {"a": "stop", "binding": 1} for e in await sent()), "点停止：通知小球窗口")
        await pg.evaluate("__emit('cap:bye', {binding: 1, x: 0, y: 0, cx: 0, cy: 170})")
        await pg.wait_for_timeout(600)
        check(any(e[1] == "cap:gone" and e[2] == {"binding": 1} for e in await sent()) and await pg.evaluate("getComputedStyle(pill).opacity") == "0", "缩进球心淡出后告诉小球窗口可以藏起来")
        check(not errs, "页面无 JS 错误 " + "; ".join(errs))
    finally:
        await ctx.close()


async def _run_auto_once(pg):
    await pg.evaluate(
        "async () => { const sc = await import('./app/sharecap.js'), at = await import('./app/attach.js'); await sc.autoAsk(S.conv, at.activeShare(S.conv)); }"
    )
    await pg.wait_for_function("!S.busy", timeout=8000)


async def _restart_share(pg):
    await _act(pg, "stop")
    await pg.wait_for_function("!orb.classList.contains('sharing')")
    bye = await pg.evaluate(f"{_sent('cap:state')}.at(-1).binding")
    await pg.evaluate("binding => __emit('cap:gone', {binding})", bye)
    await pg.evaluate("__emit('menu', 'share')")
    await pg.wait_for_selector("#shareList button:nth-child(2)")
    await pg.click("#shareList button:nth-child(2)")
    await pg.wait_for_function("orb.classList.contains('sharing')")
    await _ready_capsule(pg)


async def test_share_auto_default_and_limits(orb_page):
    """自动提问默认关闭（不记住上次开启状态），并受单次共享严格金额上限约束：20 次 / ¥1.00；无价格资料时在发送前拦截（不再靠 100k Token 兜底），且不计手动提问。"""
    pg, shot, errs = orb_page
    await _start_share(pg)
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("S.open")
    await _ready_capsule(pg)
    await pg.evaluate("__mock.replyText = '好'")

    # 1. 开始共享默认关闭；开启自动提问 → 停止 → 再开始共享，仍默认关闭
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(st and st["mode"] == "ask", f"开始共享时默认我问才看（关闭自动提问） {st}")
    await pg.evaluate("__mock.sig = new Array(576).fill(100)")
    await _act(pg, "auto", "盯着变化")
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "auto", "手动开启自动提问")
    await _restart_share(pg)
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(st and st["mode"] == "ask", f"停止后重新开始共享：不记住上次的自动提问，仍为 ask {st}")

    # 2. 次数上限：20 次（先手动问 2 次，不计入自动提问次数）
    await pg.evaluate("__mock.mockCost = 0.01; __mock.mockUsage = { prompt: 100, completion: 50 }")
    await _act(pg, "auto", "自动次数测试")
    for k in range(2):
        await pg.fill("#ask", f"手动提问 {k}")
        await pg.press("#ask", "Enter")
        await pg.wait_for_function("!S.busy", timeout=8000)
    check(await pg.evaluate("!JSON.stringify(__mock.lastMessages?.at(-1)?.content).includes('fb_auto_share')"),
          "手动提问不带自动提问标记（手动路径不变）")
    for _ in range(19):
        await _run_auto_once(pg)
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "auto", "第 19 次自动提问后仍保持开启")
    await _run_auto_once(pg)
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    tt = await pg.text_content("#toast")
    check(st["mode"] == "ask" and "20 次" in tt, f"第 20 次自动提问后自动切回 ask 并提示次数上限 {st} {tt!r}")
    # 同一次共享里达到上限后，再次尝试开启仍保持 ask
    await _act(pg, "auto", "再开一次")
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "ask", "达上限后同一次共享不能再绕过开启")

    # 3. 预估花费上限：¥1.00（复用后端 cost 事件的 CNY 估算；手动提问的花费不计入）
    await _restart_share(pg)
    await pg.evaluate("__mock.mockCost = 0.4; __mock.mockUsage = { prompt: 200, completion: 100 }")
    await _act(pg, "auto", "自动花费测试")
    for k in range(3):
        await pg.fill("#ask", f"手动高花费 {k}")
        await pg.press("#ask", "Enter")
        await pg.wait_for_function("!S.busy", timeout=8000)
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "auto", "手动提问累计超过 ¥1.00 不触发自动提问上限")
    await _run_auto_once(pg)
    await _run_auto_once(pg)
    check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "auto", "自动提问累计 ¥0.80 未到上限")
    await _run_auto_once(pg)
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    tt = await pg.text_content("#toast")
    check(st["mode"] == "ask" and "¥1.00" in tt, f"自动提问预估花费到 ¥1.00 自动停并提示 {st} {tt!r}")

    # 4. 无价格资料：新规格要求比旧 100k Token 更严——发送前就拦下，不截图、不发请求、不计自动次数。
    # 保留旧场景的 80k / 100k 与“手动提问不计入”测试力度：手动先走到 80k，再走过 100k，自动仍保持 ask。
    await _restart_share(pg)
    await pg.evaluate('''() => {
        const m = __mock.cfg.models[0];
        delete m.input_cost;
        delete m.output_cost;
        delete m.ctx;
        delete m.caps_src;
        __emit("config");
    }''')
    await pg.wait_for_function(
        "S.cfg.models[0].input_cost === undefined && S.cfg.models[0].ctx === undefined && S.cfg.models[0].caps_src === undefined"
    )
    await pg.evaluate("__mock.mockCost = null; __mock.mockUsage = { prompt: 30000, completion: 10000 }")
    chats = "__mock.calls.filter(x => x === 'chat').length"
    caps = "__mock.calls.filter(x => x === 'capture_shared').length"
    c0, n0 = await pg.evaluate(chats), await pg.evaluate(caps)
    await _act(pg, "auto", "自动 Token 测试")
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    tt = await pg.text_content("#toast")
    check(st["mode"] == "ask" and ("没有可靠价格资料" in tt or "不能自动提问" in tt),
          f"无价格资料：开启自动提问前就拦截并说明原因 {st} {tt!r}")
    check(await pg.evaluate(chats) == c0 and await pg.evaluate(caps) == n0,
          "无价格资料：拦截后不截图也不发模型请求")
    # 中间 3 次是纯手动提问：每次都要等真正完成，且 chat / capture_shared 各严格 +1、请求不带自动标记。
    for k in range(3):
        text = f"手动大 Token {k}"
        bchat, bcap = await pg.evaluate(chats), await pg.evaluate(caps)
        await pg.fill("#ask", text)
        await pg.press("#ask", "Enter")
        await pg.wait_for_function(
            """([text, wantChat]) => {
                const c = __mock.lastMessages?.at(-1)?.content;
                const t = typeof c === 'string' ? c : c?.[0]?.text;
                return !S.busy && t === text && __mock.calls.filter(x => x === 'chat').length === wantChat;
            }""",
            arg=[text, bchat + 1],
            timeout=8000,
        )
        marker_free = await pg.evaluate(
            """([text]) => {
                const last = __mock.lastMessages?.at(-1);
                const c = last?.content;
                const parts = Array.isArray(c) ? c : [{ type: 'text', text: c }];
                return last?.role === 'user' && parts.some(p => p?.type === 'text' && p.text === text) &&
                    parts.every(p => p?.type !== 'fb_auto_share');
            }""",
            [text],
        )
        check(await pg.evaluate(chats) == bchat + 1,
              f"手动第 {k + 1} 次：chat 严格 +1（{bchat}→{bchat + 1}）")
        check(await pg.evaluate(caps) == bcap + 1,
              f"手动第 {k + 1} 次：capture_shared 严格 +1（{bcap}→{bcap + 1}）")
        check(marker_free, f"手动第 {k + 1} 次：请求是手动路径，不带 fb_auto_share 标记")
        if k == 1:
            check((await pg.evaluate(f"{_sent('cap:state')}.at(-1)"))["mode"] == "ask",
                  "手动提问累计 80k 不计入自动提问，也不会放行无价自动请求")
    check(await pg.evaluate(chats) == c0 + 3 and await pg.evaluate(caps) == n0 + 3,
          "三次手动提问后总增量严格为 3 次手动 chat 与 3 次手动 capture_shared")
    c_before, n_before = await pg.evaluate(chats), await pg.evaluate(caps)
    await _act(pg, "auto", "自动 Token 测试 2")
    st = await pg.evaluate(f"{_sent('cap:state')}.at(-1)")
    check(st["mode"] == "ask", "手动提问累计超过 100k 仍不计入自动提问，无价自动请求继续被拦")
    check(await pg.evaluate(chats) == c_before and await pg.evaluate(caps) == n_before,
          "无价自动尝试（紧邻点击前基线）：没有新增 chat 或 capture_shared")
    check(await pg.evaluate(chats) == c0 + 3 and await pg.evaluate(caps) == n0 + 3,
          "总增量严格等于那 3 次手动提问，没有额外自动发送或自动截图")
    check(await pg.evaluate("!JSON.stringify(__mock.lastMessages?.at(-1)?.content).includes('fb_auto_share')"),
          "最后一次请求仍是手动提问，自动标记为空（无自动请求发出）")
    await pg.evaluate("delete __mock.mockCost; delete __mock.mockUsage; __mock.replyText = ''")
    check(not errs, "自动提问上限测试无 JS 错误 " + "; ".join(errs))
