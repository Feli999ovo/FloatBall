import os

from ui_support import check, ROOT


async def test_context_menu_open_first_item_and_layout(b, base_url):
    # s08 同一场景：收到 ctx:show 后菜单立即进入打开态，首项「新对话」和整张菜单都在窗口内。
    ctxm = await b.new_context(viewport={"width": 216, "height": 533}, device_scale_factor=2)
    mp = await ctxm.new_page()
    errs = []
    mp.on("pageerror", lambda e: errs.append(str(e)))
    await mp.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
    await mp.goto(base_url + "/ctxmenu.html")
    await mp.wait_for_timeout(200)
    items = [
        {"id": "new_chat", "label": "新对话", "check": None, "sep": False},
        {"id": "new_tmp", "label": "新临时对话", "check": None, "sep": False},
        {"id": "history", "label": "历史记录", "check": None, "sep": False},
        {"id": "capture", "label": "截屏提问", "check": None, "sep": False},
        {"id": "capture_window", "label": "发送当前窗口", "check": None, "sep": False},
        {"id": "share", "label": "共享屏幕", "check": None, "sep": False},
        {"id": "skills", "label": "技能", "check": None, "sep": False},
        {"id": "routines", "label": "定时任务", "check": None, "sep": False},
        {"id": "settings", "label": "设置", "check": None, "sep": False},
        {"id": "sleep", "label": "睡眠", "check": None, "sep": False},
        {"id": "toggle_ball", "label": "隐藏小球", "check": None, "sep": False},
        {"id": "autostart", "label": "开机启动", "check": True, "sep": False},
        {"id": "quit", "label": "退出", "check": None, "sep": True},
    ]
    hide_items = [
        {"id": "hide_hour", "label": "隐藏 1 小时", "check": None, "sep": False},
        {"id": "hide_today", "label": "今天不再显示", "check": None, "sep": False},
        {"id": "hide_boot", "label": "直到下次重启", "check": None, "sep": False},
        {"id": "hide_call", "label": "隐藏，直到我叫它", "check": None, "sep": False},
    ]
    # 同一个 evaluate 里 emit 并立即确认同步加 on（不等下一帧）。
    opened = await mp.evaluate(
        """payload => {
        __emit('ctx:show', payload);
        return { on: document.querySelector('#menu').classList.contains('on') };
    }""",
        {"items": items, "bd": None, "hide_items": hide_items, "origin": "100% 100%", "menu_left": 8},
    )
    check(opened["on"], "收到 ctx:show 同一轮就加 on（不再等 rAF，过渡从同一刻开始）")
    # 等 .12s 打开动画真正结束再量完成态几何：动画起点是 scale(.96)、宽 192 的中间帧。
    await mp.wait_for_function(
        """() => {
        const m = document.querySelector('#menu'), s = getComputedStyle(m), t = s.transform;
        if (s.opacity !== '1') return false;
        if (t === 'none') return true;
        const d = new DOMMatrix(t);
        return Math.abs(d.a - 1) < 0.001 && Math.abs(d.d - 1) < 0.001;
    }""",
        timeout=500,
    )
    opened = await mp.evaluate(
        """(() => {
        const m = document.querySelector('#menu'), first = m.querySelector('button');
        const r = m.getBoundingClientRect(), f = first.getBoundingClientRect();
        return { on: m.classList.contains('on'), label: first.textContent, count: m.querySelectorAll('button').length,
                 left: r.left, width: r.width, top: r.top, firstTop: f.top, firstHeight: f.height, firstWidth: f.width,
                 bottom: innerHeight - r.bottom, transition: getComputedStyle(m).transitionDuration };
    })()"""
    )
    check(opened["label"] == "新对话" and opened["count"] == 13, f"右键菜单首项为「新对话」，共 13 项 {opened}")
    check(
        abs(opened["firstTop"] - (opened["top"] + 6)) <= 1 and opened["firstHeight"] >= 38 and opened["firstWidth"] > 0,
        f"首项完整落在菜单内（顶边 6px 内边距、38px 高，不被裁切）{opened}",
    )
    check(
        opened["left"] == 8 and opened["width"] == 200 and abs(opened["bottom"] - 8) <= 1,
        f"菜单 200 宽、上下留 8px 阴影、13 项和分隔线整高不溢出 {opened}",
    )
    check("0.12s" in opened["transition"], f"打开过渡仍为原型的 .12s {opened['transition']}")
    check(not errs, "菜单打开无 JS 错误 " + "; ".join(errs))
    await ctxm.close()
