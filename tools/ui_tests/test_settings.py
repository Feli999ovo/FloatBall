import base64
import json
import os

import pytest

from ui_support import check, OUT, ROOT, WALL


@pytest.mark.parametrize("motion", ["normal", "reduce", "calm"])
async def test_settings_open(b, base_url, motion):
    # 在原生 show 边界取样，不按页面加载时间猜动画进度。停住 show，确认不会提前抢焦点。
    ctx = await b.new_context(viewport={"width": 480, "height": 600},
                              reduced_motion="reduce" if motion == "reduce" else "no-preference")
    try:
        sp = await ctx.new_page()
        with open(os.path.join(ROOT, "tools", "mock-tauri.js"), encoding="utf-8") as f:
            mock = f.read()
        await sp.add_init_script(mock + "\n__mock.cfg.calm = " + json.dumps(motion == "calm") + ";" + """
          const win = __TAURI__.window.getCurrentWindow(), show = win.show;
          win.show = async () => {
            await new Promise(resolve => window.releaseShow = resolve);
            return show();
          };
        """)
        await sp.goto(base_url + "/settings.html")
        await sp.wait_for_function("!!window.releaseShow")
        first = await sp.evaluate("""() => {
          const panel = document.querySelector('.x-win.x-setw'), style = getComputedStyle(panel);
          const [a] = panel.getAnimations();
          return { alpha: +style.opacity, scale: panel.getBoundingClientRect().width / panel.offsetWidth,
                   radius: style.borderRadius, focused: !!__mock.focused, state: a?.playState,
                   duration: a?.effect.getTiming().duration, ready: !document.querySelector('#paneModel').hidden };
        }""")
        assert first["ready"] and not first["focused"] and first["radius"] == "20px"
        if motion == "normal":
            assert first["state"] == "paused" and first["duration"] == 180
            assert 0 < first["alpha"] < 1 and first["scale"] == pytest.approx(.94 + .06 * first["alpha"], abs=.001)
        else:
            assert not first.get("state") and first["alpha"] == first["scale"] == 1
        await sp.evaluate("releaseShow()")
        await sp.wait_for_function("""() => {
          const panel = document.querySelector('.x-win.x-setw'), style = getComputedStyle(panel);
          return __mock.focused && __mock.shown === 1 && !panel.getAnimations().length &&
                 style.opacity === '1' && style.transform === 'none';
        }""")
    finally:
        await ctx.close()


@pytest.mark.parametrize("platform", ["macos", "windows"])
async def test_settings(b, base_url, platform):
    saved_skill = {"id": "skill-review", "name": "核对出处", "when": "查资料时", "steps": "先找原文，再核对数字"}
    # ───────── 设置窗口（单独的窗口，照原型的七个分类，加上通用、模型库 / 添加模型；能力标签查 models.dev） ─────────
    wall = WALL or os.path.join(ROOT, "design-reference", "wallpaper.jpg")
    wu = "data:image/jpeg;base64," + base64.b64encode(open(wall, "rb").read()).decode()
    from PIL import Image, ImageFilter, ImageEnhance
    import io
    _im = Image.open(wall).convert("RGB"); _k = max(1440 / _im.width, 900 / _im.height)
    _im = _im.resize((round(_im.width * _k), round(_im.height * _k))); _x, _y = (_im.width - 1440) // 2, (_im.height - 900) // 2
    _im = ImageEnhance.Color(_im.crop((_x, _y, _x + 1440, _y + 900)).resize((360, 225)).filter(ImageFilter.GaussianBlur(2.5))).enhance(1.65)
    _b = io.BytesIO(); _im.save(_b, "JPEG", quality=85)
    sbd_url = "data:image/jpeg;base64," + base64.b64encode(_b.getvalue()).decode()
    # 模拟系统亚克力：窗口身后的桌面（原型里设置窗口在 1440×900 的 480,150）模糊后垫在下面，再盖原型舞台的那层暗色
    wall_css = "html{background:#111} body::before{content:'';position:fixed;inset:-40px;background:url(" + wu + ") -440px -110px/1440px 900px no-repeat;filter:blur(24px) saturate(165%);z-index:-1} body::after{content:'';position:fixed;inset:0;background:rgba(6,4,24,.4);z-index:-1}"
    for plat in [platform]:
        ctx2 = await b.new_context(viewport={"width": 480, "height": 600}, device_scale_factor=2)
        sp = await ctx2.new_page()
        serrs = []
        sp.on("pageerror", lambda e: serrs.append(str(e)))
        sp.on("console", lambda m: m.type == "error" and serrs.append(m.text))
        await sp.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
        await sp.add_init_script(f"window.__mock.cfg.platform = '{plat}'; window.__mock.cfg.fx = {'true' if plat == 'macos' else 'false'}")
        if plat == "windows":
            # Windows 不用亚克力：程序在窗口出现前截下整块屏幕（缩小 8 倍、模糊），页面按窗口位置垫在墨层下面。
            # 这里拿同一张壁纸做一张同样的小图，屏幕 1440×900（2 倍像素），窗口在 480,150
            await sp.add_init_script("window.__mock.settingsBd = { url: " + json.dumps(sbd_url) + ", x: 0, y: 0, w: 2880, h: 1800 }; window.__mock.pos = { x: 480, y: 150 };")
        await sp.goto(base_url + "/settings.html")
        await sp.add_style_tag(content=wall_css)
        await sp.wait_for_timeout(400)
        async def sp_shot(n):
            await sp.wait_for_timeout(250)
            await sp.screenshot(path=f"{OUT}/{n}.png")
        vis = lambda sel: sp.is_visible(sel)
        txt = lambda sel: sp.inner_text(sel)
        mock = lambda: sp.evaluate("__mock")
        P = f"[{plat}] "
        bc = await sp.get_attribute("body", "class") or ""
        check((("fx" in bc.split()) == (plat == "macos")) and (("win" in bc) == (plat == "windows")), P + f"平台样式 ({bc})")
        sh = await sp.evaluate("[__mock.shown, !!document.querySelector('#paneModel:not([hidden]), #paneAdd:not([hidden])'), getComputedStyle(document.documentElement).getPropertyValue('--sbd').length > 0]")
        check(sh[0] == 1 and sh[1] and sh[2] == (plat == "windows"), P + f"第一页和玻璃底图画好后才露出窗口，只露一次 {sh}")
        if plat == "windows":
            g = await sp.evaluate("[document.body.className, getComputedStyle(document.querySelector('.x-win.x-setw')).backgroundImage, getComputedStyle(document.querySelector('.x-win.x-setw')).backgroundPosition]")
            check("bd" in g[0].split() and "url(" in g[1] and "-480px -150px" in g[2], P + f"设置窗口用截图玻璃，按窗口位置对齐 {g[2]}")
            # 拖到别的地方：底图跟着挪；挪出这块屏幕就用不透明的墨色底
            await sp.evaluate("__mock.moved.forEach(f => f({ payload: { x: 400, y: 200 } }))"); await sp.wait_for_timeout(150)
            g = await sp.evaluate("getComputedStyle(document.querySelector('.x-win.x-setw')).backgroundPosition")
            check("-200px -100px" in g, P + f"拖动设置窗口时玻璃底图跟着挪 {g}")
            await sp.evaluate("__mock.moved.forEach(f => f({ payload: { x: 4000, y: 200 } }))"); await sp.wait_for_timeout(150)
            g = await sp.evaluate("[document.body.className, getComputedStyle(document.querySelector('.x-win.x-setw')).backgroundImage]")
            check("bd" not in g[0].split() and "url(" not in g[1] and "linear-gradient" in g[1], P + f"挪到没截过的屏幕上用不透明底 {g[0]}")
            await sp.evaluate("__mock.moved.forEach(f => f({ payload: { x: 960, y: 300 } }))"); await sp.wait_for_timeout(150)
        check(await sp.get_attribute(".x-wh", "data-tauri-drag-region") is not None, P + "去掉系统标题栏后自己画了一条可拖动的标题栏")
        check((await mock()).get("catalogRefresh") == 1, P + "打开设置时检查模型资料更新")
        # S1 模型库是空的：直接进「添加模型」（原型：首次引导 → 去设置）
        check(await vis("#paneModel") and not await vis("#paneLib") and await txt("#fTitle") == "添加模型", P + "空模型库直接打开添加模型")
        check(await sp.input_value("#fBase") == "https://api.openai.com/v1", P + "OpenAI 默认接口地址")
        check(not await vis("#fCaps"), P + "没填模型名时不显示能力")
        tabs = await sp.eval_on_selector_all(".x-tabs button", "bs => bs.map(b => b.textContent)")
        check(tabs == ["模型", "Agents", "权限", "外观", "快捷键", "划词", "语音", "通用"], P + f"原型的七个分类加上通用 {tabs}")
        await sp_shot(f"20_settings_add_{plat}")
        # S2 输入模型名 → 查 models.dev
        await sp.fill("#fModel", "gpt-4o-mini"); await sp.wait_for_timeout(450)
        caps = await txt("#fCapList")
        check(await vis("#fCaps") and all(t in caps for t in ["工具调用 ✓", "视觉 ✓", "推理 ✗", "上下文 128K"]), P + f"能力标签（含推理）{caps!r}")
        check("models.dev" in await txt("#fCapSrc"), P + "标明资料来源")
        # S3 获取列表 → 选一个资料里没有的
        await sp.click("#fFetch"); await sp.wait_for_timeout(200)
        check(await vis("#fList") and (await sp.eval_on_selector_all("#fList button", "bs => bs.length")) == 3, P + "获取列表显示接口返回的模型")
        await sp_shot(f"21_settings_list_{plat}")
        await sp.evaluate("__mock.listFails = true"); await sp.click("#fFetch"); await sp.wait_for_timeout(200)
        check("连不上" in await txt("#fRes") and not await vis("#fList"), P + "获取列表失败时说明原因")
        await sp.evaluate("__mock.listFails = false"); await sp.click("#fFetch"); await sp.wait_for_timeout(200)
        await sp.click("#fList button:has-text('deepseek-reasoner')"); await sp.wait_for_timeout(300)
        check(await sp.input_value("#fModel") == "deepseek-reasoner" and not await vis("#fList"), P + "点列表填入模型名")
        check("推理 ✓" in await txt("#fCapList"), P + "推理模型标出推理")
        await sp.fill("#fModel", "my-model"); await sp.wait_for_timeout(400)
        caps = await txt("#fCapList")
        check("工具调用 未知" in caps and "上下文 未知" in caps and "没有这个模型" in await txt("#fCapSrc"), P + f"资料里没有的模型显示未知 {caps!r}")
        await sp.click("#fCapList [data-k=tools]"); await sp.click("#fCapList [data-k=ctx]")
        caps = await txt("#fCapList")
        check("工具调用 ✓" in caps and "上下文 8K" in caps and "手动" in await txt("#fCapSrc"), P + f"点标签手动改 {caps!r}")
        # S4 测试连接
        await sp.fill("#fModel", "gpt-4o-mini"); await sp.wait_for_timeout(400)
        await sp.fill("#fKey", "sk-test")
        await sp.click("#fEye"); check(await sp.get_attribute("#fKey", "type") == "text", P + "眼睛按钮显示 Key"); await sp.click("#fEye")
        await sp.click("#fTest"); await sp.wait_for_timeout(200)
        m = await mock()
        check("连接成功 · 412 毫秒" in await txt("#fRes") and await vis("#fRes .x-ok") and m["testArgs"]["apiKey"] == "sk-test", P + "测试连接成功，用的是表单里填的 Key")
        check(["main", "ball-state", "done"] in (m.get("emitted") or []), P + "测试成功时小球开心一下")
        await sp_shot(f"22_settings_test_ok_{plat}")
        await sp.fill("#fBase", "https://bad.example/v1"); await sp.click("#fTest"); await sp.wait_for_timeout(200)
        rh = await sp.evaluate("document.getElementById('fRes').getBoundingClientRect().height")
        check("401" in await txt("#fRes") and "bad" in (await sp.get_attribute("#fRes", "class")) and rh <= 40, P + f"测试失败显示原因（最多两行 {rh}）")
        await sp.fill("#fBase", "ftp://x"); await sp.click("#fSave"); await sp.wait_for_timeout(150)
        check("http" in await txt("#fRes") and not (await mock())["cfg"]["models"], P + "接口地址校验")
        await sp.select_option("#fProv", "OpenAI"); await sp.wait_for_timeout(50)
        await sp.fill("#fModel", ""); await sp.click("#fSave"); await sp.wait_for_timeout(100)
        check("模型名" in await txt("#fRes"), P + "模型名不能为空")
        await sp.fill("#fModel", "gpt-4o-mini"); await sp.fill("#fKey", "sk-test"); await sp.wait_for_timeout(350)
        # S5 保存：首次引导打开的，保存后关掉设置（原型同款）
        await sp.click("#fSave"); await sp.wait_for_timeout(200)
        m = await mock(); ms = m["cfg"]["models"]
        check(len(ms) == 1 and ms[0]["model"] == "gpt-4o-mini" and ms[0]["tools"] is True and ms[0]["reasoning"] is False and ms[0]["ctx"] == 128000
              and ms[0]["vision"] is True and ms[0]["vision_known"] is True and ms[0]["logo"] == "openai" and ms[0]["provider"] == "OpenAI" and ms[0]["no_key"] is False, P + f"保存进模型库 {ms}")
        check(m["cfg"]["default_model"] == ms[0]["id"] and ms[0]["has_key"] and m["lastKey"] == "sk-test", P + "第一个模型成为默认，Key 已存")
        check(m.get("closed") == 1, P + "首次设置保存后关闭窗口")
        # S6 模型库
        await sp.click(".x-tabs button:has-text('模型')"); await sp.wait_for_timeout(100)
        check(await vis("#paneLib") and await sp.eval_on_selector_all(".x-mc", "x => x.length") == 1, P + "模型库显示一条")
        check("★ 默认" in await txt(".x-mc.def") and "推理 ✗" in await txt(".x-mc"), P + "默认标记和能力标签")
        lg = await sp.evaluate("getComputedStyle(document.querySelector('.x-logo')).getPropertyValue('--logo')")
        check("openai.svg" in lg, P + f"服务商 logo {lg}")
        check("2026-11-14" in await txt("#libSrc"), P + "模型库标明资料日期")
        check(await sp.get_attribute("#libAuto", "aria-checked") == "false" and "自带" in await txt("#libSrc") and "IP" in await txt("#libAutoL"), P + "模型资料：默认不联网更新，写明会暴露 IP")
        await sp.click("#libAuto"); await sp.wait_for_timeout(200)
        check((await mock())["cfg"]["catalog_auto"] is True and "每天自动更新" in await txt("#libSrc"), P + "打开自动更新并保存")
        await sp.click("#libAuto"); await sp.wait_for_timeout(200)
        check((await mock())["cfg"]["catalog_auto"] is False, P + "关掉自动更新")
        # 再加两个：DeepSeek（不填 Key）、Ollama 本地
        await sp.click("#libAdd"); await sp.select_option("#fProv", "DeepSeek")
        check(await sp.input_value("#fBase") == "https://api.deepseek.com/v1" and await sp.get_attribute("#fModel", "placeholder") == "如 deepseek-chat", P + "换服务商填入接口地址")
        await sp.fill("#fModel", "deepseek-chat"); await sp.wait_for_timeout(350); await sp.click("#fSave"); await sp.wait_for_timeout(200)
        m = await mock()
        check(await vis("#paneLib") and m.get("closed") == 1, P + "之后保存回到模型库，不关窗口")
        check(m["cfg"]["models"][1]["vision"] is False and m["cfg"]["models"][1]["vision_known"], P + "不支持图片的模型存成不支持（截屏提问不发图）")
        await sp.click("#libAdd"); await sp.select_option("#fProv", "Ollama（本地）")
        check(await vis("#fHint"), P + "本地模型提示可不填 Key")
        await sp.fill("#fModel", "qwen2.5:7b"); await sp.wait_for_timeout(350)
        check("本地 · 免费" in await txt("#fCapList") and "推断" in await txt("#fCapSrc"), P + "本地模型：本地·免费、按相近模型推断")
        await sp.click("#fSave"); await sp.wait_for_timeout(200)
        m = await mock()
        check(m["cfg"]["models"][2]["no_key"] is True, P + "本地模型存成不需要 Key")
        cards = await sp.eval_on_selector_all(".x-mcp", "x => x.map(e => e.textContent)")
        check(len(cards) == 3 and "还没填 Key" in cards[1] and "还没填 Key" not in cards[2] and "还没填 Key" not in cards[0], P + f"模型库三条，没 Key 的标出来 {cards}")
        ov = await sp.evaluate("[document.documentElement.scrollWidth, innerWidth, document.getElementById('paneLib').scrollWidth, document.getElementById('paneLib').clientWidth]")
        check(ov[0] <= ov[1] and ov[2] <= ov[3], P + f"不横向溢出 {ov}")
        await sp_shot(f"23_settings_lib_{plat}")
        # 设为默认 / 编辑 / 删除
        await sp.click(".x-mc:nth-child(2) [data-a=def]"); await sp.wait_for_timeout(150)
        m = await mock()
        check(m["cfg"]["default_model"] == m["cfg"]["models"][1]["id"] and "★ 默认" in await txt(".x-mc:nth-child(2)") and "默认模型" in await txt("#toast"), P + "设为默认")
        await sp.click(".x-mc:nth-child(1) [data-a=edit]")
        check(await txt("#fTitle") == "编辑模型" and await sp.input_value("#fModel") == "gpt-4o-mini" and "已保存" in (await sp.get_attribute("#fKey", "placeholder")), P + "编辑：带出原来的值，Key 留空不改")
        await sp.click("#fFetch"); await sp.wait_for_timeout(150)
        m = await mock()
        check(m["listArgs"]["id"] == m["cfg"]["models"][0]["id"] and not m["listArgs"]["apiKey"], P + "编辑时获取列表用已存的 Key")
        await sp.keyboard.press("Escape"); check(not await vis("#fList") and (await mock()).get("closed") == 1, P + "Esc 先收起列表")
        await sp.fill("#fModel", "gpt-4o"); await sp.wait_for_timeout(350); await sp.click("#fSave"); await sp.wait_for_timeout(200)
        m = await mock()
        check(m["cfg"]["models"][0]["model"] == "gpt-4o" and m["cfg"]["models"][0]["has_key"] and m["lastKey"] is None and len(m["cfg"]["models"]) == 3, P + "编辑后 Key 没动，也没多出一个")
        await sp.click(".x-mc:nth-child(2) [data-a=del]"); await sp.wait_for_timeout(100)
        check(len((await mock())["cfg"]["models"]) == 3 and await txt(".x-mc:nth-child(2) [data-a=del]") == "确认删除", P + "删除要再点一次确认")
        await sp.click(".x-mc:nth-child(2) [data-a=del]"); await sp.wait_for_timeout(150)
        m = await mock()
        check(await sp.eval_on_selector_all(".x-mc", "x => x.length") == 2 and len(m["cfg"]["models"]) == 2 and m["cfg"]["default_model"] == m["cfg"]["models"][0]["id"], P + "删掉默认模型后默认换成剩下的")
        # S7 其余分类
        for name, pane in [("Agents", "#paneAgents"), ("权限", "#panePerm"), ("外观", "#paneLook"), ("快捷键", "#paneKeys"), ("划词", "#paneSel"), ("语音", "#paneVoice"), ("通用", "#paneGen")]:
            await sp.click(f".x-tabs button:has-text('{name}')")
            check(await vis(pane) and not await vis("#paneLib") and "on" in (await sp.get_attribute(f".x-tabs button:has-text('{name}')", "class")), P + f"切到{name}")
        # S7a Agents（原型：卡片列表 → 模板 → 编辑器；主控就是提问时用的）
        await sp.click(".x-tabs button:has-text('Agents')"); await sp.wait_for_timeout(100)
        cards = await sp.eval_on_selector_all("#agList .x-agc", "x => x.map(e => e.textContent)")
        check(len(cards) == 1 and "主控" in cards[0] and "拆解与分派" in cards[0] and "（默认）" in cards[0] and "工具 2" in cards[0], P + f"Agents 列表有主控 {cards}")
        check(await sp.get_attribute("#memoryAsk", "aria-checked") == "false" and "关着时 Agent 会自动记，回复里能看到记了什么，随时可以撤销" in await txt("#memoryAskN"), P + "Agents 记忆块有「记住前先问我」开关，默认关且说明自动记忆可撤销")
        await sp.click("#memoryAsk")
        await sp.wait_for_function("__mock.cfg.memory_ask === true && !document.querySelector('#memoryAsk').disabled")
        check(await sp.get_attribute("#memoryAsk", "aria-checked") == "true" and "save_memory_prefs" in (await mock())["calls"], P + "记忆确认开关通过独立命令保存为开启")
        await sp.click("#memoryAsk")
        await sp.wait_for_function("__mock.cfg.memory_ask === false && !document.querySelector('#memoryAsk').disabled")
        check(await sp.get_attribute("#memoryAsk", "aria-checked") == "false", P + "可关闭记忆确认，恢复自动记住")
        check(await sp.input_value("#bTok") == "50000" and await sp.input_value("#bStep") == "50" and await sp.input_value("#bPar") == "3", P + "预算显示当前值")
        check(await sp.input_value("#usdCny") == "7.2", P + "默认汇率为 7.2")
        await sp.fill("#usdCny", "8")
        await sp.locator("#usdCny").dispatch_event("change")
        await sp.wait_for_function("__mock.cfg.usd_cny === 8")
        check((await mock())["cfg"]["usd_cny"] == 8, P + "可修改默认汇率")
        await sp.fill("#usdCny", "7.2")
        await sp.locator("#usdCny").dispatch_event("change")
        await sp.wait_for_function("__mock.cfg.usd_cny === 7.2")
        check((await mock())["cfg"]["usd_cny"] == 7.2, P + "可恢复默认汇率")
        await sp_shot(f"30_agents_{plat}")
        await sp.select_option("#bTok", "100000"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["limits"] == {"tokens": 100000, "steps": 50, "parallel": 3}, P + "改预算就保存")
        # B8：Agents 底部只读扫描与独立偏好保存
        await sp.wait_for_function("!document.querySelector('#hoReScan').disabled")
        check(await vis("#hoSettings") and await sp.get_attribute("#hoDefHint", "aria-checked") == "true" and "未找到" in await txt("#hoScanR"), P + "Agents 底部有扫描块，旧偏好默认开启提示，无工具时有说明")
        await sp.evaluate("""() => {
            __mock.hoScan = {tools: [{id:'codex', name:'Codex', bin:'codex', direct:true}, {id:'claude', name:'Claude Code', bin:'claude', direct:false}], terms:[]};
            __mock.cfg.handoff = {tool:'codex', term:'wt', dirs:['C:/demo'], save:false, custom:'old-agent {file}'};
            __emit('config');
        }""")
        await sp.wait_for_function("document.querySelector('#hoDefCmd').value === 'old-agent {file}'")
        scans_before = await sp.evaluate("__mock.calls.filter(x => x === 'handoff_scan').length")
        await sp.click("#hoReScan")
        await sp.wait_for_function("document.querySelectorAll('#hoTools li').length === 2 && !document.querySelector('#hoReScan').disabled")
        rows = await sp.locator("#hoTools li").all_inner_texts()
        check(await sp.evaluate("__mock.calls.filter(x => x === 'handoff_scan').length") == scans_before + 1 and "Codex" in rows[0] and "codex" in rows[0] and "可直接带入说明" in rows[0] and "打开后粘贴说明" in rows[1], P + f"重新扫描显示名字、命令与能否直接带入 {rows}")
        await sp.locator("#hoSettings").scroll_into_view_if_needed()
        g = await sp.evaluate("[document.querySelector('#hoCmdN').getBoundingClientRect().top - document.querySelector('#hoDefCmd').getBoundingClientRect().bottom, document.querySelector('#hoTools').scrollWidth <= document.querySelector('#hoTools').clientWidth]")
        check(g[0] >= 4 and g[1], P + f"命令说明不压住输入框，工具列表不横向溢出 {g}")
        await sp_shot(f"30b_handoff_{plat}")
        await sp.fill("#hoDefCmd", "draft-kept")
        await sp.evaluate("__mock.cfg.handoff.hint = false; __emit('config')")
        await sp.wait_for_function("document.querySelector('#hoDefHint').getAttribute('aria-checked') === 'false'")
        check(await sp.input_value("#hoDefCmd") == "draft-kept", P + "后台配置刷新不覆盖正在编辑的自定义命令草稿")
        await sp.evaluate("__mock.cfg.handoff.hint = true; __emit('config')")
        await sp.wait_for_function("document.querySelector('#hoDefHint').getAttribute('aria-checked') === 'true'")
        await sp.fill("#hoDefCmd", "my-agent --prompt {file}")
        await sp.click("#hoDefHint")  # blur 保存命令与点击开关紧接着发生，最后两个偏好都要保留
        await sp.wait_for_function("__mock.cfg.handoff.custom === 'my-agent --prompt {file}' && __mock.cfg.handoff.hint === false")
        h = (await mock())["cfg"]["handoff"]
        check(h["tool"] == "codex" and h["term"] == "wt" and h["dirs"] == ["C:/demo"] and h["save"] is False and not (await mock()).get("hoGo"), P + "保存自定义命令及提示开关，不覆盖原选择，也不启动终端")
        await sp.evaluate("__mock.hoPrefsFail = '保存失败（模拟）'")
        await sp.fill("#hoDefCmd", "should-not-save"); await sp.press("#hoDefCmd", "Tab")
        await sp.wait_for_function("document.querySelector('#toast').textContent.includes('保存失败')")
        check((await mock())["cfg"]["handoff"]["custom"] == "my-agent --prompt {file}" and await sp.input_value("#hoDefCmd") == "my-agent --prompt {file}", P + "保存失败有提示，恢复已保存值而不假装成功")
        await sp.evaluate("delete __mock.hoPrefsFail; __mock.hoScanFail = '路径检查失败（模拟）'")
        await sp.click("#hoReScan")
        await sp.wait_for_function("document.querySelector('#hoScanR').textContent.includes('扫描失败') && !document.querySelector('#hoReScan').disabled")
        check(await sp.locator("#hoTools li").count() == 0, P + "扫描失败显示原因且可重试，不保留过时清单")
        await sp.evaluate("delete __mock.hoScanFail")
        await sp.click("#hoReScan")
        await sp.wait_for_function("document.querySelectorAll('#hoTools li').length === 2")
        check(not (await mock()).get("hoGo"), P + "重试扫描恢复清单，全程没有启动工具")
        await sp.evaluate("s => { __mock.cfg.skills = [s]; __mock.cfg.agents.push({id:'research', name:'研究员', role:'搜索与阅读', tint:'#A9BEDB', emoji:'', tools:['读文件'], prompt:'查找资料', model:0, fallback:0, auto:false, skills:[]}); __emit('skills:changed'); }", saved_skill)
        await sp.click("#agList [data-ag=research]")
        await sp.locator("#aeSkills .x-lbtl").click()
        check(await sp.get_attribute("#aeSkills .x-lbtl", "aria-pressed") == "true", P + "可把技能勾给研究员")
        await sp_shot(f"30c_agent_skill_{plat}")
        # 原型：「会的技能」末尾「技能库 ›」打开技能库窗口，选中勾上的第一个
        await sp.locator("#aeSkills .x-agx").click()
        check((await mock()).get("skillsId") == "skill-review", P + "「技能库 ›」打开技能库并选中这个技能")
        await sp.click(".x-aef .x-pri")
        await sp.wait_for_function("document.querySelector('#paneAgEd').hidden && __mock.cfg.agents.some(a => a.id === 'research' && a.skills.length === 1)")
        check(await sp.locator("#skillLibrary").count() == 0, P + "设置里不再放技能库（原型的技能库是右键「技能」打开的单独窗口）")
        await sp.evaluate("__mock.cfg.skills = []; __mock.cfg.agents.forEach(a => a.skills = []); __emit('skills:changed')")
        await sp.wait_for_timeout(200)
        await sp.click("#agList [data-ag=research]")
        check(await sp.locator("#aeSkills .x-lbtl").count() == 0 and "技能库里还没有技能" in await sp.inner_text("#aeSkills"), P + "技能库为空时「会的技能」显示原型的空状态")
        await sp.evaluate("__mock.memories = {research:[{id:2, text:'用户喜欢用中文'},{id:1, text:'常用表格'}], lead:[{id:3, text:'主控自己的记忆'}]}; __emit('memory:changed','research')")
        await sp.locator(".x-mem").get_by_role("button", name="查看").click()
        check(await sp.locator(".x-memlist li span").all_text_contents() == ["用户喜欢用中文", "常用表格"], P + "可查看当前 Agent 的两条记忆")
        await sp_shot(f"30e_memory_{plat}")
        await sp.get_by_role("button", name="删除记忆：常用表格").click()
        await sp.wait_for_function("document.querySelector('.x-mem').textContent.includes('1 条')")
        check(await sp.locator(".x-memlist li span").all_text_contents() == ["用户喜欢用中文"], P + "可删除单条记忆")
        await sp.locator(".x-mem").get_by_role("button", name="清空", exact=True).click()
        check(await sp.evaluate("__mock.memories.research.length === 1"), P + "清空前需要确认")
        await sp.get_by_role("button", name="确认清空").click()
        await sp.wait_for_function("document.querySelector('.x-mem').textContent.includes('还没有记忆')")
        check(await sp.evaluate("__mock.memories.lead.length === 1"), P + "清空只影响当前 Agent")
        await sp.evaluate("__mock.memories.research = [{id:4, text:'随 Agent 删除'}]")
        await sp.keyboard.press("Escape")
        await sp.evaluate("__TAURI__.core.invoke('delete_agent', {id:'research'})")
        await sp.wait_for_function("!document.querySelector('#agList [data-ag=research]')")
        check(await sp.evaluate("!__mock.memories.research && __mock.memories.lead.length === 1"), P + "删除 Agent 清理它的记忆")
        # 编辑主控：改指令、选模型；读文件锁住
        await sp.click("#agList [data-ag=lead]"); await sp.wait_for_timeout(100)
        check(await vis("#paneAgEd") and not await vis("#paneAgents") and await sp.input_value("#aeName") == "主控", P + "打开主控编辑器")
        check(not await sp.is_visible(".x-aef .x-lbq:has-text('删除 Agent')"), P + "主控不能删")
        await sp.dispatch_event("[data-tool='读文件']", "click"); await sp.wait_for_timeout(100)
        check(await sp.get_attribute("[data-tool='读文件']", "aria-pressed") == "true" and "读文件" in await txt("#toast"), P + "主控的读文件去不掉")
        opts = await sp.eval_on_selector_all("#aeModel option", "o => o.map(x => x.textContent)")
        check(opts[0] == "跟随默认" and len(opts) == 3, P + f"模型下拉是模型库 {opts}")
        await sp.fill("#aePrompt", "只用中文回答"); await sp.select_option("#aeModel", index=2); await sp.select_option("#aeFallback", index=1)
        await sp_shot(f"31_agent_edit_{plat}")
        await sp.click(".x-aef .x-pri"); await sp.wait_for_timeout(150)
        m = await mock(); lead = m["cfg"]["agents"][0]
        check(lead["prompt"] == "只用中文回答" and lead["model"] == m["cfg"]["models"][1]["id"] and lead["fallback"] == m["cfg"]["models"][0]["id"] and len(m["cfg"]["models"]) == 2, P + f"主控的指令、模型、备用模型存上 {lead}")
        check(await vis("#paneAgents") and m["cfg"]["models"][1]["model"] in await txt("#agList [data-ag=lead] >> xpath=.."), P + "保存后回到列表，卡片显示选的模型")
        # 从模板新建：审查员
        await sp.click("#agAdd"); check(await vis("#agTpl") and await sp.eval_on_selector_all("#agTpl .x-agtb", "x => x.length") == 3, P + "新建 Agent 显示三个模板")
        await sp.click("#agTpl .x-agtb:has-text('审查员')"); await sp.wait_for_timeout(100)
        check(await sp.input_value("#aeName") == "审查员" and await sp.get_attribute("[data-tool='读文件']", "aria-pressed") == "true" and await sp.get_attribute("[data-tool='写文件']", "aria-pressed") == "false", P + "模板带出名字和工具")
        await sp.fill("#aeTry", "帮我检查这份报告的错别字"); await sp.wait_for_timeout(100)
        t = await txt("#aeTryR")
        check("主控会交给：审查员" in t and "会用 读文件" in t, P + f"试一试 {t!r}")
        await sp.fill("#aeTry", "帮我删除旧文件"); await sp.wait_for_timeout(100)
        t = await txt("#aeTryR")
        check("不会交给它" in t, P + f"试一试：不相关的不交给它 {t!r}")
        await sp.fill(".x-emo", "审"); await sp.wait_for_timeout(50)
        await sp.click(".x-aeav .x-dot:nth-child(2)")
        await sp_shot(f"32_agent_new_{plat}")
        await sp.click(".x-aef .x-pri"); await sp.wait_for_timeout(150)
        m = await mock(); ag = m["cfg"]["agents"]
        check(len(ag) == 2 and ag[1]["name"] == "审查员" and ag[1]["emoji"] == "审" and ag[1]["tint"] == "#A9BEDB" and ag[1]["tools"] == ["读文件"] and ag[1]["model"] == 0, P + f"新建的 Agent 存上 {ag[1] if len(ag) > 1 else ag}")
        check("已新建 Agent：审查员" in await txt("#toast") and await sp.eval_on_selector_all("#agList .x-agc", "x => x.length") == 2, P + "列表里多了一个")
        # 改名、Esc 返回、删除要确认
        await sp.click(f"#agList [data-ag={ag[1]['id']}]"); await sp.fill("#aeName", "小审"); await sp.click(".x-aef .x-pri"); await sp.wait_for_timeout(150)
        check("已改名：审查员 → 小审" in await txt("#toast") and (await mock())["cfg"]["agents"][1]["name"] == "小审", P + "改名")
        await sp.click(f"#agList [data-ag={ag[1]['id']}]"); await sp.keyboard.press("Escape"); await sp.wait_for_timeout(50)
        check(await vis("#paneAgents") and (await mock()).get("closed") == 1, P + "编辑器里 Esc 返回列表，不关窗口")
        await sp.click(f"#agList [data-ag={ag[1]['id']}]"); await sp.click(".x-aef .x-lbq:has-text('删除 Agent')")
        check("删除「小审」" in await txt(".x-aef") and len((await mock())["cfg"]["agents"]) == 2, P + "删除先确认")
        await sp.click(".x-aef .x-lbx"); await sp.wait_for_timeout(150)
        check(len((await mock())["cfg"]["agents"]) == 1 and await vis("#paneAgents"), P + "删除 Agent")
        hz = await sp.evaluate("[document.getElementById('paneAgEd').scrollWidth, document.getElementById('paneAgEd').clientWidth]")
        check(hz[0] <= hz[1], P + f"编辑器不横向溢出 {hz}")
        # S7b 权限：已总是允许（对话里点「总是允许」会加进来）、撤销、离开时暂停
        await sp.evaluate("__mock.cfg.always_allow = [{kind: '删除', scope: 'Downloads'}, {kind: '写入', scope: '周报'}]; __emit('config')"); await sp.wait_for_timeout(150)
        await sp.click(".x-tabs button:has-text('权限')"); await sp.wait_for_timeout(100)
        items = await sp.eval_on_selector_all("#alList li", "x => x.map(e => e.querySelector('b').textContent + '|' + e.querySelector('small').textContent)")
        check(items == ["删除|范围：Downloads", "写入|范围：周报"] and not await vis("#alEmpty"), P + f"权限页列出总是允许 {items}")
        check(await sp.get_attribute("#awaySw", "aria-checked") == "true", P + "离开时暂停默认开")
        await sp.evaluate("document.getElementById('toast').classList.remove('on')"); await sp.wait_for_timeout(300)
        await sp_shot(f"33_perm_{plat}")
        await sp.click("#alList li:first-child button"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["always_allow"] == [{"kind": "写入", "scope": "周报"}] and "已撤销：删除 · Downloads" in await txt("#toast"), P + "撤销一条")
        await sp.click("#alList li button"); await sp.wait_for_timeout(150)
        check(await vis("#alEmpty") and (await mock())["cfg"]["always_allow"] == [], P + "全撤销后显示空状态")
        await sp.click("#awaySw"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["pause_away"] is False and await sp.get_attribute("#awaySw", "aria-checked") == "false", P + "关掉离开时暂停")
        # S8 外观
        await sp.click(".x-tabs button:has-text('外观')")
        check(await vis("#lkGlassF") == (plat == "windows"), P + "玻璃通透度只在 Windows 显示")
        await sp.click("#lkSize button:has-text('大')"); await sp.wait_for_timeout(150)
        await sp.click("#lkEye [aria-label='蜜桃']"); await sp.wait_for_timeout(150)
        if plat == "windows":
            await sp.evaluate("""() => { const r = document.querySelector('#lkGlass'); r.value = 40; r.dispatchEvent(new Event('input')); r.dispatchEvent(new Event('change')); }""")
            await sp.wait_for_timeout(150)
        c = (await mock())["cfg"]
        check(c["orb_size"] == 84 and c["eye"] == "#FFC9A6" and c["glass"] == (40 if plat == "windows" else 25), P + f"外观改了就保存 {c['orb_size']} {c['eye']} {c['glass']}")
        check(await sp.get_attribute("#lkSize button:has-text('大')", "aria-checked") == "true" and await sp.get_attribute("#lkEye [aria-label='蜜桃']", "aria-checked") == "true", P + "外观显示当前选中")
        check(await sp.eval_on_selector("#lkIdle", "e => e.value") == "600000" and await sp.get_attribute("#lkDock", "aria-checked") == "true", P + "睡觉时间、贴边开关显示当前值")
        await sp.select_option("#lkIdle", "0"); await sp.wait_for_timeout(150)
        for i in ("#lkSys", "#lkDock", "#lkCalm"): await sp.click(i); await sp.wait_for_timeout(120)
        c = (await mock())["cfg"]
        check(c["idle_ms"] == 0 and c["follow_system"] is True and c["auto_dock"] is False and c["calm"] is True, P + f"睡觉时间和三个开关改了就保存 {c['idle_ms']} {c['follow_system']} {c['auto_dock']} {c['calm']}")
        for i in ("#lkSys", "#lkDock", "#lkCalm"): await sp.click(i); await sp.wait_for_timeout(120)
        await sp.select_option("#lkIdle", "600000"); await sp.wait_for_timeout(150)
        # 悬停快捷入口：开关、速度、勾选、排序
        await sp.click("#hvSpd button:has-text('快')"); await sp.wait_for_timeout(150)
        await sp.click("#hvList [data-id=tasks] [data-d=up]"); await sp.wait_for_timeout(150)
        check(await sp.eval_on_selector("#hvList [data-id=tasks] [data-d=up]", "e => !!(document.activeElement.closest && document.activeElement.closest('li') && document.activeElement.closest('li').dataset.id === 'tasks')"), P + "排序后焦点跟着这一项")
        await sp.click("#hvList [data-id=shot] input"); await sp.wait_for_timeout(150)
        h = (await mock())["cfg"]["hover"]
        check(h["delay"] == 200 and [o["id"] for o in h["order"]] == ["shot", "new", "tasks", "hist"] and not h["order"][0]["show"], P + f"悬停入口：速度、排序、勾选都保存 {h}")
        await sp.click("#hvOn"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["hover"]["on"] is False and await sp.eval_on_selector("#hvSet", "e => e.classList.contains('x-hvdis')"), P + "关掉悬停入口")
        # 多显示器
        await sp.click("#mdsWhere button:has-text('固定在主屏幕')"); await sp.click("#mdsSlide"); await sp.wait_for_timeout(200)
        c = (await mock())["cfg"]
        check(c["screen"] == "main" and c["screen_slide"] is False and "主屏" in await sp.text_content("#mdsCap"), P + f"多显示器：位置和滑动都保存 {c['screen']} {c['screen_slide']}")
        await sp.click("#mdsWhere button:has-text('鼠标所在的屏幕')"); await sp.click("#mdsSlide"); await sp.wait_for_timeout(200)
        await sp.click("#hvOn"); await sp.click("#hvList [data-id=shot] input"); await sp.click("#hvList [data-id=tasks] [data-d=dn]"); await sp.click("#hvSpd button:has-text('中')"); await sp.wait_for_timeout(200)
        await sp.evaluate("document.getElementById('toast').classList.remove('on')"); await sp.wait_for_timeout(300)
        await sp_shot(f"24_settings_look_{plat}")
        # S10 划词（原型 paneSel）
        await sp.click(".x-tabs button:has-text('划词')"); await sp.wait_for_timeout(200)
        await sp_shot(f"27a_settings_sel_{plat}")
        check(await sp.get_attribute("#selOn", "aria-checked") == "false" and await txt("#selModeAlt") == ("按住 ⌥ 再选中" if plat == "macos" else "按住 Alt 再选中"), P + "划词：默认关闭，Alt 写法随系统")
        check(await vis("#selMacNote") == (plat == "macos") and await vis("#selWinNote") == (plat == "windows") and not await vis("#selNo"), P + "说明随系统")
        clip = await txt("#selClip")
        check(await vis("#selClip") == (plat == "windows") and all(w in clip for w in ("不碰剪贴板", "复制", "文件", "格式")), P + "Windows：开关下写明一般不碰剪贴板、退到复制时哪些放不回")
        if plat == "windows":
            cb = await sp.eval_on_selector("#selOn", "e => e.closest('.x-ar').getBoundingClientRect().bottom"); nt = await sp.eval_on_selector("#selClip", "e => e.getBoundingClientRect().top")
            check(0 <= nt - cb < 20, P + f"剪贴板说明紧挨开关 {cb} {nt}")
        await sp.click("#selOn"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["sel"]["on"] is True and await sp.get_attribute("#selOn", "aria-checked") == "true", P + "手动打开划词并保存")
        ords = await sp.eval_on_selector_all("#selOrd li", "x => x.map(l => l.querySelector('b').firstChild.textContent + (l.querySelector('input').checked ? '✓' : ''))")
        check(ords == ["问问它✓", "解释✓", "翻译✓", "总结✓", "改写✓", "复制✓", "朗读", "搜索", "扩写", "缩写"], P + f"工具栏按钮列表同原型 {ords}")
        await sp.click("#selOrd [data-id=read] input"); await sp.wait_for_timeout(150)
        check("放在「⋯」" in await txt("#selOrd [data-id=read] b") and (await mock())["cfg"]["sel"]["order"][6] == {"id": "read", "show": True}, P + "勾第 7 个：标「放在⋯」并保存")
        await sp.click("#selOrd [data-id=read] [data-d=up]"); await sp.wait_for_timeout(150)
        o = [x["id"] for x in (await mock())["cfg"]["sel"]["order"]]
        check(o[5] == "read" and o[6] == "copy" and "放在「⋯」" in await txt("#selOrd [data-id=copy] b") and await sp.evaluate("document.activeElement.dataset.d") == "up", P + "上移：保存顺序，焦点留在上移按钮")
        await sp.evaluate("document.getElementById('selOrd').scrollIntoView({ block: 'start' })"); await sp.wait_for_timeout(100)
        h = await sp.query_selector("#selOrd [data-id=shrink] .x-selh"); bb = await h.bounding_box()
        t = await (await sp.query_selector("#selOrd [data-id=ask]")).bounding_box()
        await sp.mouse.move(bb["x"] + 10, bb["y"] + 10); await sp.mouse.down(); await sp.mouse.move(bb["x"] + 10, t["y"] + 3, steps=6); await sp.mouse.up(); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["sel"]["order"][0]["id"] == "shrink", P + "拖动把手排序")
        await sp.click("#selMode [data-v=alt]"); await sp.select_option("#selTr", "ja"); await sp.wait_for_timeout(150)
        c = (await mock())["cfg"]["sel"]
        check(c["mode"] == "alt" and c["tr"] == "ja", P + "出现方式、翻译成：保存")
        await sp.click("#selApps [aria-label='移除 KeePass']"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["sel"]["apps"] == ["1Password", "Bitwarden"] and await sp.evaluate("document.activeElement.id") == "selAdd", P + "移除排除的应用")
        await sp.click("#selAdd"); await sp.wait_for_timeout(100)
        check(await sp.evaluate("[...document.querySelectorAll('#selRecent option')].map(o => o.value).join()") == "微信,Microsoft Edge", P + "添加应用：候选是最近划过词的应用")
        await sp.keyboard.type("微信"); await sp.keyboard.press("Enter"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["sel"]["apps"] == ["1Password", "Bitwarden", "微信"], P + "输入应用名回车添加")
        await sp.click("#selAdd"); await sp.keyboard.type("微信"); await sp.keyboard.press("Enter"); await sp.wait_for_timeout(150)
        check(len((await mock())["cfg"]["sel"]["apps"]) == 3 and "已在列表里" in await txt("#toast"), P + "重复的不加")
        await sp.click("#selAdd"); await sp.keyboard.type("abc"); await sp.keyboard.press("Escape"); await sp.wait_for_timeout(150)
        check(len((await mock())["cfg"]["sel"]["apps"]) == 3 and (await mock()).get("closed") == 1 and await vis("#selAdd"), P + "Esc 取消添加，不关窗口")
        await sp_shot(f"27_settings_sel_{plat}")
        await sp.click("#selOn"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["sel"]["on"] is False, P + "关掉划词")

        # S11 语音（原型 paneVoice）
        await sp.click(".x-tabs button:has-text('语音')"); await sp.wait_for_timeout(200)
        await sp_shot(f"28_settings_voice_{plat}")
        check(await sp.input_value("#vcLang") == "auto" and await sp.get_attribute("#vcAfter [data-v=send]", "aria-checked") == "true" and await sp.get_attribute("#vcTts", "aria-checked") == "false", P + "语音：默认值同原型（自动、直接发送、不朗读）")
        note = await txt("#vcSysNote")
        check(await sp.get_attribute("#vcEng [data-v=system]", "aria-checked") == "true" and not await vis(".x-vcsvc") and not await vis("#vcSvcNote")
              and (("微软云端" in note and "联机语音识别" in note) if plat == "windows" else ("本机" in note and "授权" in note)), P + f"识别方式默认系统自带，如实写明去向 {note}")
        await sp.click("#vcEng [data-v=provider]"); await sp.wait_for_timeout(200)
        check((await mock())["cfg"]["voice"]["engine"] == "provider" and await vis(".x-vcsvc") and await vis("#vcSvcNote"), P + "改用服务商：保存，出现服务商和识别模型")
        check(await sp.is_disabled("#vcWake") and "还没做" in await txt("#vcWakeL"), P + "唤醒词：如实标出还没做，开关不能点")
        opts = await sp.eval_on_selector_all("#vcModel option", "x => x.map(o => o.textContent)")
        check(len(opts) >= 2 and opts[0].startswith("默认模型") and await sp.input_value("#vcStt") == "whisper-1", P + f"识别服务商列出模型库，识别模型默认 whisper-1 {opts}")
        await sp.select_option("#vcLang", "yue"); await sp.click("#vcAfter [data-v=box]"); await sp.click("#vcTts")
        await sp.select_option("#vcModel", index=1)
        await sp.fill("#vcStt", "whisper-large-v3"); await sp.press("#vcStt", "Enter"); await sp.wait_for_timeout(200)
        v = (await mock())["cfg"]["voice"]
        check(v["lang"] == "yue" and v["after"] == "box" and v["tts"] is True and v["model"] > 0 and v["stt"] == "whisper-large-v3", P + f"改了就保存 {v}")
        await sp.fill("#vcStt", ""); await sp.press("#vcStt", "Enter"); await sp.wait_for_timeout(150)
        check(await sp.input_value("#vcStt") == "whisper-large-v3" and (await mock())["cfg"]["voice"]["stt"] == "whisper-large-v3", P + "识别模型清空不保存")
        check(await txt("#vcAltK") == ("⌥" if plat == "macos" else "Alt"), P + "说明里的 Alt 写法随系统")
        await sp.evaluate("__mock.cfg.voice = { lang: 'auto', after: 'send', tts: false, model: 0, stt: 'whisper-1', engine: 'system' }; __emit('config')"); await sp.wait_for_timeout(200)

        # S9 快捷键：点「录制」再按组合键
        await sp.click(".x-tabs button:has-text('快捷键')")
        kc = lambda k: txt(f"#keyList [data-k={k}] .x-kc")
        check(await kc("shortcut") == ("⌥ Space" if False else "Alt+Space"), P + f"显示当前快捷键 {await kc('shortcut')}")
        rows = await sp.eval_on_selector_all("#keyList li", "x => x.map(l => l.dataset.k + ':' + l.querySelector('b').textContent + ':' + l.querySelector('.x-kc').textContent)")
        check(rows == ["shortcut:唤起/收起:Alt+Space", "new_shortcut:新对话:Alt+N", "capture_shortcut:截屏提问:Alt+S",
                       "win_shortcut:发送当前窗口:Alt+W", "share_shortcut:开始/停止共享:Alt+Shift+S",
                       "feed_shortcut:喂当前选中的文字:Alt+C", "tasks_shortcut:打开任务:Alt+T", "talk_shortcut:按住说话:右 Alt（按住）"], P + f"快捷键含发送窗口和共享{rows}")
        await sp.click("#keyList [data-k=share_shortcut] .x-sb"); await sp.keyboard.press("Alt+KeyW")
        check("发送当前窗口" in await txt("#keyList [data-k=share_shortcut] .x-kw") and await kc("win_shortcut") == "Alt+W", P + "共享快捷键也检查冲突")
        await sp.keyboard.press("Escape")
        await sp.click("#keyList [data-k=shortcut] .x-sb")
        check("按下新的组合键" in await kc("shortcut"), P + "点录制进入录入")
        await sp.keyboard.press("KeyK")
        check("至少带一个" in await txt("#keyList [data-k=shortcut] .x-kw") and (await mock())["cfg"]["shortcut"] == "Alt+Space", P + "不带修饰键的不接受")
        await sp.keyboard.press("Control+Shift+KeyK"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["shortcut"] == "Control+Shift+K" and await kc("shortcut") == "Ctrl+Shift+K", P + "录入新的快捷键")
        await sp.click("#keyList [data-k=capture_shortcut] .x-sb"); await sp.keyboard.press("Control+Shift+KeyK"); await sp.wait_for_timeout(150)
        check("相同" in await txt("#keyList [data-k=capture_shortcut] .x-kw") and (await mock())["cfg"]["capture_shortcut"] == "Alt+S", P + "两个快捷键不能一样")
        await sp.keyboard.press("Escape")
        check(await kc("capture_shortcut") == "Alt+S" and (await mock()).get("closed") == 1, P + "录快捷键时 Esc 只取消录入，不关窗口")
        await sp.evaluate("__mock.shortcutBusy = true")
        await sp.click("#keyList [data-k=shortcut] .x-sb"); await sp.keyboard.press("Alt+KeyJ"); await sp.wait_for_timeout(150)
        w = await txt("#keyList [data-k=shortcut] .x-kw")
        check((await mock())["cfg"]["shortcut"] == "Alt+J" and "占用" in w and "占用" in await txt("#toast"), P + f"快捷键被占用时提示换一个（{w}）")
        await sp_shot(f"25_settings_keys_{plat}")
        await sp.evaluate("__mock.shortcutBusy = false")
        await sp.click("#keyList [data-k=shortcut] .x-sb"); await sp.keyboard.press("Alt+Space"); await sp.wait_for_timeout(150)
        check(await txt("#keyList [data-k=shortcut] .x-kw") == "" and (await mock())["cfg"]["shortcut"] == "Alt+Space", P + "快捷键没被占用时不再提示")
        await sp.click("#keyList [data-k=tasks_shortcut] .x-sb"); await sp.keyboard.press("Alt+KeyN"); await sp.wait_for_timeout(150)
        check("新对话" in await txt("#keyList [data-k=tasks_shortcut] .x-kw") and (await mock())["cfg"]["tasks_shortcut"] == "Alt+T", P + "和别的快捷键重复：说出是哪个")
        await sp.keyboard.press("Alt+KeyY"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["tasks_shortcut"] == "Alt+Y" and await kc("tasks_shortcut") == "Alt+Y", P + "录入「打开任务」")
        await sp.click("#keyList [data-k=feed_shortcut] .x-sb"); await sp.keyboard.press("Alt+KeyX"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["feed_shortcut"] == "Alt+X", P + "保存喂选中文字的新快捷键")
        await sp.click("#keyList [data-k=talk_shortcut] .x-sb"); await sp.keyboard.press("Alt+KeyV"); await sp.wait_for_timeout(150)
        check((await mock())["cfg"]["talk_shortcut"] == "Alt+V" and await kc("talk_shortcut") == "Alt+V", P + "「按住说话」也能改成组合键")
        await sp.click("#keyReset"); await sp.wait_for_timeout(200)
        c = (await mock())["cfg"]
        check(c["talk_shortcut"] == "RightAlt" and c["feed_shortcut"] == "Alt+C", P + "恢复默认：按住说话回到右 Alt，划词快捷键回到 Alt+C")
        check([c["shortcut"], c["new_shortcut"], c["capture_shortcut"], c["tasks_shortcut"], c["win_shortcut"], c["share_shortcut"]] == ["Alt+Space", "Alt+N", "Alt+S", "Alt+T", "Alt+W", "Alt+Shift+S"] and "恢复默认" in await txt("#toast"), P + "恢复默认（同原型）")
        await sp.keyboard.press("Escape")
        check((await mock()).get("closed") == 2, P + "Esc 关闭设置窗口")
        await sp.click("#setClose")
        check((await mock()).get("closed") == 3, P + "标题栏的 × 关闭设置窗口")
        check(not serrs, P + "设置窗口无 JS 错误 " + "; ".join(serrs))
        await ctx2.close()
