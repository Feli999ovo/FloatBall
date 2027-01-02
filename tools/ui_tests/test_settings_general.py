"""设置「通用」页：自动更新（有更新 / 无更新 / 检查失败 / 安装失败）、悬浮球回收站和导出诊断包。"""
import os

import pytest

from ui_support import check, OUT, ROOT


async def open_general(b, base_url, setup=""):
    ctx = await b.new_context(viewport={"width": 480, "height": 600}, device_scale_factor=2)
    sp = await ctx.new_page()
    errs = []
    sp.on("pageerror", lambda e: errs.append(str(e)))
    sp.on("console", lambda m: m.type == "error" and errs.append(m.text))
    await sp.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
    # 已经有一个模型，打开设置时停在模型库，不进「添加模型」
    await sp.add_init_script(
        "window.__mock.cfg.platform = 'macos'; window.__mock.cfg.fx = true;"
        "window.__mock.cfg.models = [{ id: 1, name: '', base_url: 'https://api.openai.com/v1', model: 'gpt-4o-mini', vision: true, no_key: false, has_key: true }];"
        "window.__mock.cfg.default_model = 1;" + setup
    )
    await sp.goto(base_url + "/settings.html")
    await sp.add_style_tag(content="html{background:linear-gradient(160deg,#3a4a7a,#1d2244)}")
    await sp.wait_for_timeout(300)
    await sp.click(".x-tabs button:has-text('通用')")
    await sp.wait_for_timeout(150)
    return ctx, sp, errs


async def test_update_available_then_install(b, base_url):
    ctx, sp, errs = await open_general(b, base_url, "window.__mock.update = 'available';")
    try:
        mock = lambda: sp.evaluate("__mock")
        check(await sp.is_visible("#paneGen") and not await sp.is_visible("#paneLib"), "切到通用")
        check(await sp.get_attribute("#updAuto", "aria-checked") == "true", "自动检查更新默认打开")
        check(not await sp.is_visible("#updNew"), "还没查到新版本时不显示更新提示")
        check("当前版本 0.2.0" in await sp.inner_text("#updRes"), "显示当前版本")
        await sp.click("#updCheck"); await sp.wait_for_timeout(150)
        check(await sp.is_visible("#updNew"), "查到新版本后显示提示")
        line = " ".join((await sp.inner_text("#updNew")).split())
        check("有新版本 0.3.0" in line and "更新说明" in line and "立即更新" in line, f"「有新版本 x.y.z · 更新说明 · 立即更新」{line!r}")
        check((await mock()).get("installs") is None, "只检查，不自动下载安装")
        await sp.screenshot(path=f"{OUT}/27_settings_general_update.png")
        await sp.click("#updNotes"); await sp.wait_for_timeout(100)
        m = await mock()
        check(m.get("opened") == "https://github.com/Feli999ovo/FloatBall/releases/tag/v0.3.0", "更新说明打开这个版本的 Release 页面")
        await sp.click("#updGo"); await sp.wait_for_timeout(150)
        m = await mock()
        check(m.get("installs") == 1 and "update_install" in m["calls"], "点了「立即更新」才下载安装")
        check("42%" in await sp.inner_text("#updRes") and await sp.is_disabled("#updGo"), "安装时显示下载进度，按钮不能再点")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_update_none_and_toggle(b, base_url):
    ctx, sp, errs = await open_general(b, base_url, "window.__mock.update = 'none';")
    try:
        await sp.click("#updCheck"); await sp.wait_for_timeout(150)
        check(not await sp.is_visible("#updNew") and "已是最新版本" in await sp.inner_text("#updRes"), "没有新版本时只显示已是最新")
        await sp.screenshot(path=f"{OUT}/29_settings_general_latest.png")
        await sp.click("#updAuto"); await sp.wait_for_timeout(100)
        m = await sp.evaluate("__mock")
        check(await sp.get_attribute("#updAuto", "aria-checked") == "false" and m["cfg"]["update_check"] is False, "关掉自动检查更新并保存")
        await sp.click("#updAuto"); await sp.wait_for_timeout(100)
        check((await sp.evaluate("__mock.cfg.update_check")) is True, "再打开")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_update_check_fails_quietly(b, base_url):
    ctx, sp, errs = await open_general(b, base_url, "window.__mock.update = 'fail';")
    try:
        await sp.click("#updCheck"); await sp.wait_for_timeout(150)
        check(not await sp.is_visible("#updNew"), "检查失败时不显示更新提示")
        res = await sp.inner_text("#updRes")
        check("检查失败" in res and "bad" in (await sp.get_attribute("#updRes", "class") or ""), f"手动检查失败时那一行小字说明 {res!r}")
        check(not await sp.is_visible("#toast.on"), "检查失败不弹提示条")
        await sp.screenshot(path=f"{OUT}/30_settings_general_failed.png")
        check(not await sp.is_disabled("#updCheck"), "失败后可以再查")
        await sp.click("#updAuto"); await sp.click("#updCheck"); await sp.wait_for_timeout(150)
        res = await sp.inner_text("#updRes")
        check("检查失败" in res and "自动再试" not in res, f"关了自动检查时不说「稍后会自动再试」{res!r}")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_update_install_failure_keeps_offer(b, base_url):
    ctx, sp, errs = await open_general(
        b, base_url,
        "window.__mock.updateInfo = { current: '0.2.0', state: 'available', version: '0.3.0', notes: 'x', page: 'https://github.com/Feli999ovo/FloatBall/releases/tag/v0.3.0', progress: null };"
        "window.__mock.installFail = '更新没装上：签名不对';",
    )
    try:
        check(await sp.is_visible("#updNew") and await sp.inner_text("#updVer") == "0.3.0", "后台查到的新版本，打开通用页就能看到")
        await sp.click("#updGo"); await sp.wait_for_timeout(200)
        check("签名不对" in await sp.inner_text("#toast"), "安装失败时说明原因")
        check(await sp.is_visible("#updNew") and not await sp.is_disabled("#updGo"), "失败后还能再点立即更新")
        # 后台检查推来的状态（update 事件）
        await sp.evaluate("__emit('update', { current: '0.2.0', state: 'latest', version: null, notes: null, page: null, progress: null })"); await sp.wait_for_timeout(100)
        check(not await sp.is_visible("#updNew"), "收到已是最新的事件后收起提示")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_export_diagnostics(b, base_url):
    ctx, sp, errs = await open_general(b, base_url)
    try:
        check(await sp.inner_text("#diagGo") == "导出诊断包", "有「导出诊断包」按钮")
        await sp.click("#diagGo"); await sp.wait_for_timeout(150)
        check((await sp.evaluate("__mock.diagExports")) == 1, "点了才导出")
        res = await sp.inner_text("#diagRes")
        check("floatball-diagnostics-" in res and res.endswith(".zip"), f"显示保存位置 {res!r}")
        await sp.screenshot(path=f"{OUT}/28_settings_general_diag.png")
        await sp.evaluate("__mock.diagFail = '建不了文件'"); await sp.click("#diagGo"); await sp.wait_for_timeout(150)
        check("导出失败" in await sp.inner_text("#toast") and not await sp.is_disabled("#diagGo"), "导出失败时说明，按钮恢复")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_trash_size_and_open_folder(b, base_url):
    ctx, sp, errs = await open_general(b, base_url, "window.__mock.trash = { files: 12, bytes: 3565158 };")
    try:
        check(await sp.inner_text("#trashT") == "悬浮球回收站", "有「悬浮球回收站」块")
        check("Agent 删除的文件放在这里，不会自动清空" in await sp.inner_text("#trashL"), "说明回收站放什么、不会自动清空")
        size = await sp.inner_text("#trashSize")
        check(size == "12 个文件 · 3.4 MB", f"打开通用页时显示大小 {size!r}")
        check((await sp.evaluate("__mock.calls")).count("trash_info") == 1, "打开通用页时读一次大小")
        box = await sp.locator("section[aria-labelledby=trashT]").bounding_box()
        await sp.screenshot(path=f"{OUT}/43_settings_general_trash.png", clip={"x": 0, "y": box["y"] - 12, "width": 480, "height": box["height"] + 24})
        check(await sp.inner_text("#trashGo") == "打开文件夹", "有「打开文件夹」按钮")
        check((await sp.evaluate("__mock.trashOpens")) is None, "没点不打开")
        await sp.click("#trashGo"); await sp.wait_for_timeout(100)
        check((await sp.evaluate("__mock.trashOpens")) == 1, "点「打开文件夹」调 open_trash")
        await sp.evaluate("__mock.trash = { files: 0, bytes: 0 }")
        await sp.click(".x-tabs button:has-text('外观')"); await sp.click(".x-tabs button:has-text('通用')"); await sp.wait_for_timeout(150)
        check(await sp.inner_text("#trashSize") == "空", "回收站没有文件时写「空」")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_wipe_all_data_requires_second_confirmation(b, base_url):
    ctx, sp, errs = await open_general(b, base_url)
    try:
        check(await sp.inner_text("#wipeT") == "清除所有数据和密钥", "通用页有清除所有数据和密钥")
        section = await sp.inner_text("section[aria-labelledby=wipeT]")
        check("卸载前" in section and "系统回收站" in section and ".floatball/handoff.md" in section, "说明卸载前点、系统回收站和外部交接边界")
        check("WebView 本地配置和界面缓存会保留" in section and "残留" in section and "退出应用" in section, "提前说明保留 WebView 配置和界面缓存及失败残留可重试或退出")
        check("…" not in section, "新界面文案不带省略号")
        check("x-pri" not in (await sp.get_attribute("#wipeGo", "class") or ""), "清除按钮不用高亮橙色样式")
        check(await sp.inner_text("#wipeGo") == "清除所有数据和密钥", "有清除按钮")
        check(not await sp.is_visible("#wipeConfirm"), "第一次点击前不显示二次确认")
        await sp.click("#wipeGo"); await sp.wait_for_timeout(150)
        m = await sp.evaluate("__mock")
        check(m.get("wipePrepares") == 1 and m.get("wipes") is None, "第一次点击只拿确认口令，不执行清除")
        check(await sp.is_visible("#wipeConfirm"), "第一次点击后出现二次确认")
        confirm_text = await sp.inner_text("#wipeConfirmN")
        check("WebView 本地配置和界面缓存会保留" in confirm_text and "重试" in confirm_text and "退出应用" in confirm_text, f"二次确认说明保留缓存和重试/退出 {confirm_text!r}")
        check((await sp.evaluate("document.activeElement && document.activeElement.id")) == "wipeCancel", "二次确认出现时焦点先给取消")
        await sp.click("#wipeCancel"); await sp.wait_for_timeout(100)
        check(not await sp.is_visible("#wipeConfirm") and (await sp.evaluate("__mock.wipes")) is None, "取消不执行清除")
        await sp.click("#wipeGo"); await sp.wait_for_timeout(150)
        await sp.click("#wipeConfirmGo"); await sp.wait_for_timeout(200)
        m = await sp.evaluate("__mock")
        check(m.get("wipePrepares") == 2 and m.get("wipes") == 1, "二次确认后才调用清除")
        check("已清除" in await sp.inner_text("#wipeRes"), "成功时提示应用将退出")
        check(not await sp.is_visible("#wipeExitRow"), "无残留成功时不显示退出按钮")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_wipe_failure_can_retry_and_reports_residual(b, base_url):
    ctx, sp, errs = await open_general(
        b,
        base_url,
        "window.__mock.wipeReport = { complete: false, deleted: 0, trashed: 0, residual: ['界面缓存'], failures: ['系统凭据中的 API Key 未能全部删除'] };",
    )
    try:
        await sp.click("#wipeGo"); await sp.wait_for_timeout(150)
        await sp.click("#wipeConfirmGo"); await sp.wait_for_timeout(200)
        res = await sp.inner_text("#wipeRes")
        check("清除未完成" in res and "API Key" in res and "写入已停止" in res and "bad" in (await sp.get_attribute("#wipeRes", "class") or ""), f"失败时说明原因和停写副作用 {res!r}")
        check(await sp.is_visible("#wipeGo") and not await sp.is_disabled("#wipeGo"), "失败后可以重试")
        check(await sp.is_visible("#wipeExitRow"), "失败后显示退出应用")
        check(not await sp.is_visible("#wipeConfirm"), "失败后收起二次确认")
        await sp.evaluate("__mock.wipeReport = { complete: true, deleted: 3, trashed: 1, residual: ['界面缓存'], failures: [] }")
        await sp.click("#wipeGo"); await sp.wait_for_timeout(150)
        await sp.click("#wipeConfirmGo"); await sp.wait_for_timeout(200)
        m = await sp.evaluate("__mock")
        check(m.get("wipePrepares") == 2 and m.get("wipes") == 2, "重试重新走两步确认")
        res = await sp.inner_text("#wipeRes")
        check("已清除" in res and "缓存未清理" in res and "界面缓存" in res and "写入已停止" in res, f"有残留时诚实提示且不自动退出 {res!r}")
        check(await sp.is_visible("#wipeExitRow"), "有残留时可手动退出应用")
        await sp.click("#wipeExit"); await sp.wait_for_timeout(100)
        check((await sp.evaluate("__mock.wipeExits")) == 1, "点退出应用调 wipe_exit")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_wipe_errors_distinguish_not_started_from_stopped(b, base_url):
    ctx, sp, errs = await open_general(
        b,
        base_url,
        "window.__mock.wipeFail = '确认已过期，请重新确认';",
    )
    try:
        await sp.click("#wipeGo"); await sp.wait_for_timeout(150)
        await sp.click("#wipeConfirmGo"); await sp.wait_for_timeout(200)
        res = await sp.inner_text("#wipeRes")
        check("确认已过期" in res and "写入已停止" not in res, f"未开始的错误不能说已停写 {res!r}")
        check(not await sp.is_visible("#wipeExitRow"), "未开始清除不显示退出应用")
        check(await sp.is_visible("#wipeGo") and not await sp.is_disabled("#wipeGo"), "过期后可以重新确认")

        await sp.evaluate("__mock.wipeFail = '写入已停止：MCP 子进程未能停止，应用数据尚未删除，请重试或重启应用'")
        await sp.click("#wipeGo"); await sp.wait_for_timeout(150)
        await sp.click("#wipeConfirmGo"); await sp.wait_for_timeout(200)
        res = await sp.inner_text("#wipeRes")
        check("MCP 子进程未能停止" in res and "写入已停止" in res, f"已停写的错误保留真实回执 {res!r}")
        check(await sp.is_visible("#wipeExitRow"), "已停写后显示退出应用")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()
