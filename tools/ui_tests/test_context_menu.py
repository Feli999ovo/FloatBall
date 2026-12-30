import base64
import os

from ui_support import check, OUT, ROOT


async def test_context_menu(b, base_url):
    # ───────── 右键菜单窗口（原型 #menu） ─────────
    # 底图：壁纸（铺满 1440×900）里菜单将要盖住的那块（小球旁 1180,420），和 capture.rs 一样缩小 8 倍、模糊、提饱和度
    from PIL import Image as _I, ImageFilter, ImageEnhance
    import io
    _w = _I.open(os.path.join(ROOT, "design-reference", "wallpaper.jpg")).convert("RGB"); _k = max(1440 / _w.width, 900 / _w.height)
    _w = _w.resize((round(_w.width * _k), round(_w.height * _k))); _ox, _oy = (_w.width - 1440) // 2, (_w.height - 900) // 2
    _c = ImageEnhance.Color(_w.crop((_ox + 1180, _oy + 420, _ox + 1396, _oy + 953)).resize((54, 133)).filter(ImageFilter.GaussianBlur(2.5))).enhance(1.65)
    _bb = io.BytesIO(); _c.save(_bb, "JPEG", quality=85)
    sbd_url_small = "data:image/jpeg;base64," + base64.b64encode(_bb.getvalue()).decode()
    ctxm = await b.new_context(viewport={"width": 216, "height": 533}, device_scale_factor=2)
    mp = await ctxm.new_page(); merrs = []
    mp.on("pageerror", lambda e: merrs.append(str(e)))
    await mp.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
    await mp.goto(base_url + "/ctxmenu.html"); await mp.wait_for_timeout(200)
    items = [{"id": "new_chat", "label": "新对话", "check": None, "sep": False}, {"id": "new_tmp", "label": "新临时对话", "check": None, "sep": False},
             {"id": "history", "label": "历史记录", "check": None, "sep": False}, {"id": "capture", "label": "截屏提问", "check": None, "sep": False},
             {"id": "capture_window", "label": "发送当前窗口", "check": None, "sep": False}, {"id": "share", "label": "共享屏幕", "check": None, "sep": False},
             {"id": "skills", "label": "技能", "check": None, "sep": False}, {"id": "routines", "label": "定时任务", "check": None, "sep": False},
             {"id": "settings", "label": "设置", "check": None, "sep": False}, {"id": "sleep", "label": "睡眠", "check": None, "sep": False},
             {"id": "toggle_ball", "label": "隐藏小球", "check": None, "sep": False}, {"id": "autostart", "label": "开机启动", "check": True, "sep": False},
             {"id": "quit", "label": "退出", "check": None, "sep": True}]
    hide_items = [{"id": "hide_" + mode, "label": label, "check": None, "sep": False} for mode, label in [
        ("hour", "隐藏 1 小时"), ("today", "今天不再显示"), ("boot", "直到下次重启"), ("call", "隐藏，直到我叫它")]]
    await mp.evaluate("([it, bd, hide_items]) => __emit('ctx:show', { items: it, bd, hide_items, origin: '100% 100%' })", [items, sbd_url_small, hide_items])
    await mp.wait_for_timeout(300)
    g = await mp.evaluate("""(() => { const m = document.querySelector('#menu'), r = m.getBoundingClientRect();
        return { labels: [...m.querySelectorAll('button')].map(b => b.firstChild.textContent), hr: m.querySelectorAll('hr').length,
                 ck: m.querySelector('[data-id=autostart]').getAttribute('aria-checked'), glassy: m.classList.contains('glassy'),
                 x: r.x, y: r.y, w: r.width, h: Math.round(r.height), bottom: innerHeight - r.bottom, focus: document.activeElement.id }; })()""")
    check(g["labels"] == ["新对话", "新临时对话", "历史记录", "截屏提问", "发送当前窗口", "共享屏幕", "技能", "定时任务", "设置", "睡眠", "隐藏小球", "开机启动", "退出"] and g["hr"] == 1, f"右键菜单：13 项和一条分隔线照原型顺序（有「技能」，「交给终端」在对话卡片的「⋯」里）{g['labels']}")
    check(await mp.evaluate("getComputedStyle(document.querySelector('#menu')).transformOrigin") == "200px " + str(g["h"]) + "px", "菜单在球左边、向上翻时从右下角长出来（原型 transformOrigin）")
    check(g["ck"] == "true", "开机启动打勾")
    check(g["glassy"] and g["x"] == 8 and g["y"] == 8 and g["w"] == 200 and abs(g["bottom"] - 8) <= 1, f"菜单 200 宽、四周留 8 给阴影、窗口大小正好（和 Rust ctx_size 一致）{g}")
    check(g["focus"] == "menu", "打开后焦点在菜单上，不预先高亮任何一项（同原型）")
    await mp.screenshot(path=f"{OUT}/14_ctx_menu.png", omit_background=True)
    await mp.keyboard.press("ArrowDown"); await mp.keyboard.press("ArrowDown"); await mp.keyboard.press("ArrowDown"); await mp.keyboard.press("ArrowDown")
    check(await mp.evaluate("document.activeElement.dataset.id") == "capture", "方向键在菜单里移动")
    await mp.click("[data-id=settings]"); await mp.wait_for_timeout(100)
    calls = (await mp.evaluate("__mock")).get("ctxActs") or []
    check(calls == ["settings"], f"点一项：关掉菜单并执行 {calls}")
    for mid in ["capture_window", "share", "new_tmp", "skills", "routines", "sleep"]:
        await mp.evaluate("it => __emit('ctx:show', { items: it, bd: null })", items); await mp.wait_for_timeout(150)
        await mp.click(f"[data-id={mid}]")
    check((await mp.evaluate("__mock")).get("ctxActs") == ["settings", "capture_window", "share", "new_tmp", "skills", "routines", "sleep"], "点击后传回正确的菜单 id")
    await mp.evaluate("([it, bd]) => __emit('ctx:show', { items: it, bd: null })", [items, None]); await mp.wait_for_timeout(200)
    check(not await mp.evaluate("document.querySelector('#menu').classList.contains('glassy')"), "拿不到底图：用卡片同款不透明底")
    await mp.keyboard.press("Escape"); await mp.wait_for_timeout(100)
    check((await mp.evaluate("__mock")).get("ctxActs") == ["settings", "capture_window", "share", "new_tmp", "skills", "routines", "sleep", ""], "Esc 关掉菜单，什么也不做")
    # 原型 openMenu：睡着时第 10 项是「唤醒」，方向键录制用的第 7、8 项仍为技能、定时任务。
    wake_items = [dict(x) for x in items]
    wake_items[9].update(id="wake", label="唤醒")
    await mp.evaluate("it => __emit('ctx:show', { items: it })", wake_items)
    for index in range(1, 11):
        await mp.keyboard.press("ArrowDown")
        if index in (7, 8, 10):
            check(await mp.evaluate("document.activeElement.dataset.id") == wake_items[index - 1]["id"], f"菜单第 {index} 项键盘定位正确")
    check(await mp.get_by_role("menuitem", name="唤醒").count() == 1, "睡眠时菜单提供可访问的唤醒入口")
    await mp.keyboard.press("Enter")
    check(await mp.evaluate("__mock.ctxActs.at(-1)") == "wake", "键盘确认唤醒而不是再次切换睡眠")
    for event in ("wheel", "pointerdown"):
        await mp.evaluate("it => __emit('ctx:show', { items: it })", wake_items)
        await mp.dispatch_event("body", event)
    check(await mp.evaluate("__mock.ctxActs.slice(-3)") == ["wake", "", ""], "滚轮、点击菜单外阴影均只收起，不执行菜单动作")
    # 与原生 ctx_envelope 一致：主菜单不挪，窗口扩 180，靠右边缘时子菜单翻到左边。
    await mp.set_viewport_size({"width": 396, "height": 533})
    parent = mp.locator("[data-id=toggle_ball]")
    sub = mp.locator("#hzSub")
    before = await mp.evaluate("__mock.ctxActs")
    for left in [8, 188]:
        await mp.evaluate("payload => __emit('ctx:show', payload)", {"items": items, "hide_items": hide_items, "menu_left": left})
        await parent.hover()
        await mp.wait_for_selector("#hzSub.on")
        check(await parent.get_attribute("aria-expanded") == "true" and await parent.text_content() == "隐藏小球›",
              "悬停展开，父项显示箭头")
        check(await sub.locator("button").all_text_contents() == [it["label"] for it in hide_items], "隐藏期限和原型顺序一致")
        check(await sub.evaluate("m => [m.offsetLeft, m.offsetWidth, m.offsetTop + m.offsetHeight]") == [204 if left == 8 else 8, 184, 525],
              "子菜单重叠 4px，底部不裁切")
        await mp.hover("[data-id=sleep]")
        check(await parent.get_attribute("aria-expanded") == "false", "滑向其他父项时收起子菜单")
        await parent.click()
        check(await sub.evaluate("m => !m.inert"), "点击父项只展开")
        await mp.keyboard.press("Escape")
        check(await mp.evaluate("document.activeElement.dataset.id") == "toggle_ball" and await sub.evaluate("m => m.inert"),
              "第一次 Esc 仅收子菜单，焦点回父项")
        await mp.keyboard.press("ArrowRight")
        await mp.keyboard.press("ArrowUp")
        check(await mp.evaluate("document.activeElement.dataset.id") == "hide_call", "方向键进入、向上循环")
        await mp.keyboard.press("ArrowLeft")
        check(await mp.evaluate("__mock.ctxActs") == before, "展开、返回不会执行隐藏或关闭父菜单")
        await mp.keyboard.press("Enter")
        await mp.keyboard.press("ArrowDown")
        await mp.keyboard.press("Enter")
        before.append("hide_today")
        check(await mp.evaluate("__mock.ctxActs") == before and await sub.evaluate("m => m.inert"), "选期限只发一次并关闭两层")
    check(not merrs, "菜单窗口无 JS 错误 " + "; ".join(merrs))
    await ctxm.close()


async def test_hide_asks_before_stopping_share(orb_page):
    pg, _, errs = orb_page
    await pg.evaluate("""async () => {
        const at = await import('./app/attach.js');
        at.startSharing(S.conv, {target: {kind: 'screen', id: 1}, title: '测试窗口'});
        at.pauseShare(S.conv);
        window.shares = at.sharingConvs;
        __emit('menu', 'hide_hour');
    }""")
    await pg.wait_for_selector("#hideQ")
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("document.querySelector('#hideQ').hidden && !S.open && !morphing")
    check(await pg.evaluate("shares.size === 1 && !__mock.ballHidden"), "取消隐藏保留暂停中的共享")
    await pg.evaluate("__emit('menu', 'hide_call')")
    await pg.click("#hideOk")
    await pg.wait_for_function("__mock.ballHidden")
    check(await pg.evaluate("!shares.size && !S.open && __mock.hideMode === 'hide_call'"), "确认后才停止共享、收起并隐藏")
    check(not errs, "隐藏共享确认无 JS 错误 " + "; ".join(errs))
