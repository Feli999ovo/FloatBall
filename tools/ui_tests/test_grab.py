from pathlib import Path

from ui_support import check, OUT, ROOT

# 一张 1280×800 的假截图（渐变），当作 Rust 截下的整块屏幕
MKSHOT = """() => { const c = document.createElement('canvas'); c.width = 1280; c.height = 800; const g = c.getContext('2d');
    const gr = g.createLinearGradient(0, 0, 1280, 800); gr.addColorStop(0, '#3a6ea5'); gr.addColorStop(1, '#a5513a'); g.fillStyle = gr; g.fillRect(0, 0, 1280, 800);
    g.fillStyle = '#eee'; g.fillRect(200, 150, 500, 360); return c.toDataURL('image/jpeg'); }"""
WINS = [{"l": 200, "t": 150, "w": 500, "h": 360, "title": "记事本"}, {"l": 0, "t": 0, "w": 1280, "h": 760, "title": "桌面窗口"}]


async def test_grab(b, base_url):
    # ───────── 截屏提问的选区窗口（原型 openGrab） ─────────
    ctx = await b.new_context(viewport={"width": 1280, "height": 800}, device_scale_factor=1)
    pg = await ctx.new_page(); errs = []
    pg.on("pageerror", lambda e: errs.append(str(e)))
    mock = Path(ROOT, "tools", "mock-tauri.js").read_text(encoding="utf-8")
    await pg.add_init_script(mock + """
    (() => {
        const invoke = __TAURI__.core.invoke;
        __TAURI__.core.invoke = async (cmd, args) => {
            if (cmd === __mock.hold) await new Promise((resolve, reject) => { window.settleGrab = {resolve, reject}; });
            return invoke(cmd, args);
        };
    })();""")
    await pg.goto(base_url + "/grab.html"); await pg.wait_for_timeout(300)
    m = lambda: pg.evaluate("__mock")
    url = await pg.evaluate(MKSHOT)

    async def open_(orb=None):
        await pg.evaluate("([u, w, o]) => __emit('grab:show', {url: u, windows: w, orb: o})", [url, WINS, orb])
        await pg.wait_for_timeout(250)

    await open_({"x": 1180, "y": 700})
    st = await m()
    check(st.get("grabShown") == 1, f"截图画上去后通知程序露出窗口 {st.get('grabShown')}")
    bg = await pg.evaluate("[getComputedStyle(document.getElementById('shot')).backgroundImage, getComputedStyle(document.getElementById('grab')).backgroundColor]")
    check(bg[0].startswith('url("data:image/jpeg') and bg[1] == "rgba(0, 0, 0, 0)", f"整块屏幕的截图垫在遮罩底下（窗口本身透明）{bg[0][:30]} {bg[1]}")
    check(await pg.is_visible("#hint") and await pg.is_hidden("#bar") and await pg.is_hidden("#box"), "一开始只有提示，没有选框和动作栏")
    hint = await pg.inner_text("#hint")
    check(hint == "拖动框选要问的区域 · 单击窗口截整个窗口 · Esc 取消", f"提示文字同原型 {hint}")
    dim = await pg.evaluate("getComputedStyle(document.getElementById('grab'), '::before').backgroundColor")
    check(dim == "rgba(0, 0, 0, 0.35)", f"整屏变暗 35%（小球在截图里一起变暗）{dim}")

    # 悬停窗口：高亮最上面的窗口（列表第一个）
    await pg.mouse.move(400, 300); await pg.wait_for_timeout(80)
    hv = await pg.evaluate("(() => { const b = document.getElementById('box'); return [b.hidden, b.classList.contains('x-grab-win'), b.style.left, b.style.width]; })()")
    check(hv == [False, True, "200px", "500px"], f"悬停窗口：高亮最上面那个窗口 {hv}")
    await pg.screenshot(path=f"{OUT}/27_grab_hover.png")

    # 拖框
    await pg.mouse.move(100, 100); await pg.mouse.down(); await pg.mouse.move(250, 160, steps=4); await pg.mouse.move(420, 330, steps=6)
    await pg.wait_for_timeout(60)
    szt = await pg.inner_text("#sz")
    check(szt == "320 × 230" and not await pg.evaluate("document.getElementById('box').classList.contains('x-grab-win')"), f"拖动中显示选框和尺寸 {szt}")
    await pg.mouse.up(); await pg.wait_for_timeout(100)
    labels = await pg.eval_on_selector_all("#bar button", "x => x.map(b => b.textContent)")
    check(labels == ["问问它", "提取文字", "翻译", "取消"] and await pg.is_hidden("#hint"), f"松手弹出动作栏（同原型）{labels}")
    bb = await pg.evaluate("(() => { const r = document.getElementById('bar').getBoundingClientRect(); return [Math.round(r.right), Math.round(r.top)]; })()")
    check(bb == [420, 338], f"动作栏右对齐选框、在下方 8px {bb}")
    check(await pg.evaluate("document.activeElement.dataset.g") == "ask", "焦点在「问问它」")
    await pg.screenshot(path=f"{OUT}/27_grab_box.png")

    # 太小的拖动不算框选：落在窗口上就截窗口，空白处继续等
    await pg.keyboard.press("Escape"); await pg.wait_for_timeout(80)
    check((await m()).get("grabCancel") == 1, "Esc 取消")
    await open_({"x": 1180, "y": 700})
    await pg.mouse.move(1000, 780); await pg.mouse.down(); await pg.mouse.move(1010, 790, steps=3); await pg.mouse.up(); await pg.wait_for_timeout(80)
    check(await pg.is_hidden("#bar") and await pg.is_hidden("#box"), "空白处拖一小下：不选，继续等")
    await pg.mouse.click(400, 300); await pg.wait_for_timeout(100)
    check(await pg.is_visible("#bar") and await pg.is_hidden("#sz"), "单击窗口：选中整个窗口（不显示尺寸）")
    await pg.mouse.click(1000, 790, button="right"); await pg.wait_for_timeout(80)
    check((await m()).get("grabCancel") == 2, "右键取消")
    await open_({"x": 1180, "y": 700})
    await pg.mouse.click(400, 300); await pg.wait_for_timeout(80)
    await pg.click("#bar [data-g=no]"); await pg.wait_for_timeout(80)
    check((await m()).get("grabCancel") == 3 and not (await m()).get("grabDone"), "点「取消」不交给小球")

    # 问问它：缩略图飞向小球，飞完才交给小球
    await open_({"x": 1180, "y": 700})
    await pg.mouse.move(100, 100); await pg.mouse.down(); await pg.mouse.move(420, 330, steps=8); await pg.mouse.up(); await pg.wait_for_timeout(80)
    await pg.click("#bar [data-g=ask]"); await pg.wait_for_timeout(200)
    st = await m()
    check(st.get("grabFly") == {"x": 100, "y": 100, "w": 320, "h": 230} and not st.get("grabDone"), f"先请程序裁好缩略图、叫回小球（grab_fly），还没交 {st.get('grabFly')}")
    fl = await pg.evaluate("(() => { const f = document.querySelector('.x-grab-fly'); return [!!f, document.getElementById('grab').classList.contains('x-grab-flying'), f && f.querySelector('.x-grab-lbl') && f.querySelector('.x-grab-lbl').textContent]; })()")
    check(fl == [True, True, "截图 320×230"], f"飞行中：缩略图带「截图 W×H」标签 {fl}")
    fb = await pg.evaluate("(() => { const s = getComputedStyle(document.getElementById('grab')); return [getComputedStyle(document.getElementById('shot')).display, s.backgroundColor, document.getElementById('hint').hidden]; })()")
    check(fb == ["none", "rgba(0, 0, 0, 0)", True], f"飞行中撤掉截图底和黑底（Windows 真机上曾是黑屏），露出真小球的表情、不再显示提示 {fb}")
    await pg.screenshot(path=f"{OUT}/27_grab_fly.png")
    rp = await pg.evaluate("(() => { const r = document.querySelector('.x-grab-rip'); return r && [r.style.transform, r.children.length]; })()")
    check(rp == ["translate(1180px, 700px)", 2], f"球周围两圈涟漪画在选区窗口里（小球窗口放不下）{rp}")
    looks = [e for e in (await m()).get("emitted", []) if e[1] == "grab:look"]
    check(looks and looks[-1][0] == "main" and looks[-1][2]["dx"] < 0 and looks[-1][2]["dy"] < 0, f"每帧把缩略图离球心多远发给小球（眼睛跟着看）{looks[-1:] if looks else None}")
    await pg.wait_for_timeout(900)
    st = await m()
    check(st.get("grabDone") == {"x": 100, "y": 100, "w": 320, "h": 230, "act": "ask", "title": ""}, f"飞完（约 620+450ms）交给小球 grab_finish {st.get('grabDone')}")
    check(not await pg.query_selector(".x-grab-fly,.x-grab-card,.x-grab-rip"), "飞行用的缩略图、小卡片和涟漪都已清掉")
    ev = [e[1] for e in st.get("emitted", []) if e[1] != "grab:look"]
    check(ev == ["grab:cancelled", "grab:cancelled", "grab:cancelled", "grab:swallow"],
          f"Esc、右键、点取消各通知一次，换成小卡片往球心飞时通知小球开始吞 {ev}")

    # 小球原本藏着：不飞，直接交
    await pg.evaluate("delete __mock.grabDone; delete __mock.grabFly")
    await open_(None)
    await pg.mouse.click(400, 300); await pg.wait_for_timeout(80)
    await pg.click("#bar [data-g=tr]"); await pg.wait_for_timeout(100)
    st = await m()
    check(st.get("grabDone") == {"x": 200, "y": 150, "w": 500, "h": 360, "act": "tr", "title": "记事本"} and not st.get("grabFly"), f"没有小球：跳过飞行直接交，窗口带标题 {st.get('grabDone')}")

    # Windows：窗口先露出来（截图还没到，压暗的是真桌面），球那一圈挖空透出真小球；截图随后 grab:shot 垫上
    await pg.evaluate("delete __mock.grabDone; delete __mock.grabFly; __mock.grabShown = 0")
    await pg.evaluate("([w, o]) => __emit('grab:show', {url: null, live: true, windows: w, orb: o})", [WINS, {"x": 1180, "y": 700}])
    await pg.wait_for_timeout(120)
    lv = await pg.evaluate("(() => { const s = getComputedStyle(document.getElementById('shot')); return [__mock.grabShown, s.backgroundImage, s.maskImage || s.webkitMaskImage, getComputedStyle(document.getElementById('grab'), '::before').backgroundColor]; })()")
    check(lv[0] == 1 and lv[1] == "none" and "1180px 700px" in lv[2] and lv[3] == "rgba(0, 0, 0, 0.35)", f"截图没到就露出窗口、整屏压暗，球那一圈挖空 {lv}")
    await pg.mouse.move(100, 100); await pg.mouse.down(); await pg.mouse.move(420, 330, steps=8); await pg.mouse.up(); await pg.wait_for_timeout(80)
    await pg.click("#bar [data-g=ask]"); await pg.wait_for_timeout(150)
    check(not (await m()).get("grabFly") and not await pg.query_selector(".x-grab-fly"), "截图还没到就点「问问它」：等截图，先不飞")
    await pg.evaluate("u => __emit('grab:shot', {url: u})", url); await pg.wait_for_timeout(200)
    st = await m()
    check(st.get("grabFly") == {"x": 100, "y": 100, "w": 320, "h": 230} and await pg.query_selector(".x-grab-fly"), f"截图到了接着飞 {st.get('grabFly')}")
    await pg.wait_for_timeout(1200)
    check((await m()).get("grabDone", {}).get("act") == "ask", "飞完交给小球")

    # B3：grab:shot 报告编码失败时，立刻取消选区、调 grab_cancel 并通知主窗口
    await pg.evaluate("delete __mock.grabDone; delete __mock.grabFly; __mock.grabCancel = 0; __mock.emitted = []")
    await pg.evaluate("([w, o]) => __emit('grab:show', {url: null, live: true, windows: w, orb: o})", [WINS, {"x": 1180, "y": 700}])
    await pg.wait_for_timeout(120)
    await pg.mouse.move(100, 100); await pg.mouse.down(); await pg.mouse.move(420, 330, steps=6); await pg.mouse.up(); await pg.wait_for_timeout(80)
    await pg.click("#bar [data-g=ask]"); await pg.wait_for_timeout(80)
    await pg.evaluate("__mock.hold = 'grab_cancel'; __emit('grab:shot', {url: null, error: 'PNG 编码失败'})")
    await pg.wait_for_function("!!window.settleGrab", timeout=2000)
    check(not (await m())["emitted"], "编码失败时等 grab_cancel 完成后才通知主窗口")
    await pg.evaluate("__mock.hold = null; settleGrab.resolve()")
    await pg.wait_for_function("__mock.grabCancel === 1", timeout=2000)
    st = await m()
    gerr = [e for e in st.get("emitted", []) if e[0] == "main" and e[1] == "grab:error"]
    check(st.get("grabCancel") == 1 and not st.get("grabFly") and len(gerr) == 1 and st["emitted"] == gerr and "PNG 编码失败" in gerr[-1][2]["message"],
          f"截图编码失败时取消选区并通知主窗口 {st.get('grabCancel')} {gerr}")

    # B3：等待截图期间按 Esc 仍能立即取消（不会出现 on=false 遮罩卡死）
    await pg.evaluate("__mock.grabCancel = 0; __mock.emitted = []")
    await pg.evaluate("([w, o]) => __emit('grab:show', {url: null, live: true, windows: w, orb: o})", [WINS, {"x": 1180, "y": 700}])
    await pg.wait_for_timeout(120)
    await pg.mouse.move(100, 100); await pg.mouse.down(); await pg.mouse.move(420, 330, steps=6); await pg.mouse.up(); await pg.wait_for_timeout(80)
    await pg.click("#bar [data-g=ask]"); await pg.wait_for_timeout(120)
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("__mock.grabCancel === 1", timeout=1000)
    check((await m()).get("grabCancel") == 1, "等待截图期间按 Esc 立刻取消，不卡死")

    # B3：grab:shot 一直不来时，3 秒超时自动取消选区并提示
    await pg.evaluate("__mock.grabCancel = 0; __mock.emitted = []")
    await pg.evaluate("([w, o]) => __emit('grab:show', {url: null, live: true, windows: w, orb: o})", [WINS, {"x": 1180, "y": 700}])
    await pg.wait_for_timeout(120)
    await pg.mouse.move(100, 100); await pg.mouse.down(); await pg.mouse.move(420, 330, steps=6); await pg.mouse.up(); await pg.wait_for_timeout(80)
    await pg.click("#bar [data-g=ask]")
    await pg.wait_for_function("__mock.grabCancel === 1", timeout=5000)
    st = await m()
    gerr = [e for e in st.get("emitted", []) if e[0] == "main" and e[1] == "grab:error"]
    check(st.get("grabCancel") == 1 and not st.get("grabFly") and gerr and "超时" in gerr[-1][2]["message"],
          f"grab:shot 一直不来时 3 秒超时自动取消并提示 {st.get('grabCancel')} {gerr}")

    # 取消或提交命令失败也要释放主窗口的在途选区，不能提前通知或重复通知。
    for cmd in ("grab_cancel", "grab_finish"):
        await pg.evaluate("cmd => { __mock.emitted = []; __mock.hold = cmd; window.settleGrab = null; }", cmd)
        await open_()
        if cmd == "grab_cancel":
            await pg.keyboard.press("Escape")
        else:
            await pg.mouse.click(400, 300)
            await pg.click("#bar [data-g=ask]")
        await pg.wait_for_function("!!window.settleGrab", timeout=2000)
        check(not (await m())["emitted"], f"{cmd} 尚未完成，不提前通知主窗口")
        await pg.evaluate("settleGrab.reject('模拟失败')")
        ev = (await m())["emitted"]
        check(len(ev) == 1 and ev[0][:2] == ["main", "grab:error"] and "模拟失败" in ev[0][2]["message"],
              f"{cmd} 失败只通知主窗口一次 {ev}")

    check(not errs, "选区页面无 JS 错误 " + "; ".join(errs))
    await ctx.close()
