"""启动时设置文件损坏已备份：小球收起时冒泡提示，点气泡或展开卡片、打开设置窗口都能看到完整说明。"""
import asyncio
import json
import os

from ui_support import check, ROOT

NOTICE = "设置文件读不出来，已备份到 C:\\cfg\\config.json.bad-20261224-120000，现在用的是默认设置"


async def _open_orb_with_notice(b, base_url, config=None):
    ctx = await b.new_context(viewport={"width": 120, "height": 120}, device_scale_factor=2)
    pg = await ctx.new_page()
    errs = []
    pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.on("console", lambda m: m.type == "error" and errs.append(m.text))
    await pg.expose_function(
        "__resize",
        lambda w, h: asyncio.ensure_future(pg.set_viewport_size({"width": int(w), "height": int(h)})),
    )
    await pg.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
    config = {"config_notice": NOTICE} if config is None else config
    await pg.add_init_script(f"Object.assign(window.__mock.cfg, {json.dumps(config)});")
    await pg.goto(base_url + "/index.html")
    return ctx, pg, errs


async def test_config_notice_peek_and_expand(b, base_url):
    ctx, pg, errs = await _open_orb_with_notice(b, base_url)
    try:
        await pg.wait_for_selector("#peek.on", timeout=3000)
        pk = await pg.inner_text("#peek")
        check("设置文件读不出来" in pk, f"启动时小球旁冒泡提示配置损坏 {pk!r}")
        await pg.click("#peek")
        await pg.wait_for_function("!document.body.classList.contains('collapsed') && document.querySelector('#toast').classList.contains('on')")
        tt = await pg.inner_text("#toast")
        check(tt == NOTICE, f"点开气泡后完整展示备份路径提示 {tt!r}")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()

    ctx, pg, errs = await _open_orb_with_notice(b, base_url)
    try:
        await pg.wait_for_selector("#peek.on", timeout=3000)
        await pg.evaluate("hidePeek()")
        await pg.wait_for_function("!document.body.classList.contains('peeking') && !morphing")
        await pg.click("#orb")
        await pg.wait_for_function("!document.body.classList.contains('collapsed') && document.querySelector('#toast').classList.contains('on')")
        tt = await pg.inner_text("#toast")
        check(tt == NOTICE, f"气泡消失后再展开卡片仍展示完整提示 {tt!r}")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_default_shortcut_and_mic_stay_quiet_on_first_open_and_escape(b, base_url):
    ctx, pg, errs = await _open_orb_with_notice(
        b, base_url, {
            "shortcut_notice": True, "platform": "windows", "capture_shortcut": "Alt+S",
            # s03 展开的是胶囊，不是尚未配置模型时的引导卡片。
            "models": [{"id": 1, "model": "mock", "no_key": True}], "default_model": 1,
        },
    )
    try:
        await pg.wait_for_function("S.cfg?.shortcut_notice && !morphing")
        await pg.click("#orb")
        await pg.wait_for_function("S.open && !S.card && !morphing")
        mic = pg.locator("#vcMic")
        # s04：展开后静止的指针可能落在麦克风上，WebView 的原生 title 会一直显示到收起。
        check(await mic.get_attribute("title") is None, "麦克风不触发原生提示")
        check(await mic.get_attribute("aria-label") == "语音输入：听写到输入框", "保留听写按钮的无障碍名称")
        await pg.keyboard.press("Escape")
        await pg.wait_for_function("!S.open && !morphing")
        check(await mic.get_attribute("title") is None, "Esc 收起后不恢复原生提示")
        # peek 和 toast 隐藏后仍保留文本，能捕获 s03 短暂冒泡或展开后补弹的提示。
        check(not await pg.text_content("#peek") and not await pg.text_content("#toast"), "默认截屏键首次启动静默")
        check(await pg.evaluate("S.cfg.capture_shortcut") == "Alt+S", "静默启动不改默认绑定")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_shortcut_conflict_still_notifies_with_default_capture_key(b, base_url):
    ctx, pg, errs = await _open_orb_with_notice(
        b, base_url, {
            "shortcut_notice": True, "platform": "windows", "capture_shortcut": "Alt+S",
            "shortcut_warning": "Alt+S 被别的程序占用了",
        },
    )
    try:
        await pg.wait_for_selector("#peek.on", timeout=3000)
        check(await pg.inner_text("#peek") == "截屏默认 Alt+S，原设置不变", "注册冲突时仍说明默认键，不宣称绑定成功")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_shortcut_notice_does_not_repeat_when_opening(b, base_url):
    ctx, pg, errs = await _open_orb_with_notice(
        b, base_url, {"shortcut_notice": True, "platform": "macos", "shortcut": "Alt+S", "capture_shortcut": ""},
    )
    try:
        await pg.wait_for_selector("#peek.on", timeout=3000)
        pk = await pg.inner_text("#peek")
        check(pk == "截屏默认 ⌥ S，原设置不变", f"首次提示 Mac 默认键，不把它说成旧用户的当前键 {pk!r}")
        await pg.click("#peek")
        await pg.wait_for_function("!document.body.classList.contains('collapsed') && !morphing")
        check(pk not in await pg.inner_text("#toast"), "点开气泡不再重复提示")
        cfg = await pg.evaluate("__mock.cfg")
        check(cfg["shortcut"] == "Alt+S" and cfg["capture_shortcut"] == "", "首次提示不改旧绑定")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_shortcut_fallback_in_settings(b, base_url):
    ctx = await b.new_context(viewport={"width": 480, "height": 600}, device_scale_factor=2)
    try:
        sp = await ctx.new_page()
        await sp.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
        await sp.add_init_script("window.__mock.cfg.shortcut_fallback = 'Alt+J';")
        await sp.goto(base_url + "/settings.html")
        await sp.click(".x-tabs button:has-text('快捷键')")
        status = sp.locator("#keyStatus")
        await status.wait_for(state="visible")
        msg = await status.inner_text()
        check(msg.endswith(("暂用 Alt+J 唤起/收起", "暂用 ⌥ J 唤起/收起")), f"快捷键设置显示临时回退键 {msg!r}")
        check(await sp.evaluate("__mock.cfg.shortcut") == "Alt+Space", "唤起键的配置仍是 Alt+Space")
        await sp.evaluate("delete __mock.cfg.shortcut_fallback; __mock.cfg.shortcut_warning = 'Alt+J 也被占用'; __emit('config')")
        await sp.wait_for_function("document.querySelector('#keyStatus').textContent === 'Alt+J 也被占用'")
        await sp.evaluate("delete __mock.cfg.shortcut_warning; __emit('config')")
        await status.wait_for(state="hidden")
    finally:
        await ctx.close()


async def test_config_notice_in_settings(b, base_url):
    ctx = await b.new_context(viewport={"width": 480, "height": 600}, device_scale_factor=2)
    try:
        sp = await ctx.new_page()
        errs = []
        sp.on("pageerror", lambda e: errs.append(str(e)))
        sp.on("console", lambda m: m.type == "error" and errs.append(m.text))
        await sp.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
        await sp.add_init_script(f"window.__mock.cfg.config_notice = {json.dumps(NOTICE)};")
        await sp.goto(base_url + "/settings.html")
        await sp.wait_for_selector("#toast.on", timeout=3000)
        tt = await sp.inner_text("#toast")
        check(tt == NOTICE, f"设置窗口启动时也展示配置备份提示 {tt!r}")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()
