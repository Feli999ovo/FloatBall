import math

from ui_support import enable_model


async def test_hover_defaults_and_window_action(orb_page):
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("""() => {
        const q = document.querySelector('#hvq'), tip = document.querySelector('#hvTip');
        const opened = new MutationObserver(() => {
            if (!q.classList.contains('on')) return;
            opened.disconnect();
            const r = orb.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
            const hit = document.elementFromPoint(x, y)?.closest('.x-hvb');
            // 重现扩窗/飞入时静止鼠标收到的边界事件。
            q.lastElementChild.dispatchEvent(new PointerEvent('pointerenter', {clientX: x, clientY: y}));
            window.hoverOpening = {hitsBubble: !!hit, showsTip: tip.classList.contains('on')};
        });
        opened.observe(q, {attributes: true, attributeFilter: ['class']});
    }""")
    await pg.mouse.move(2, 2)
    await pg.hover("#orb")
    await pg.wait_for_function("hv.shown && !morphing")
    buttons = pg.locator("#hvq .x-hvb")
    assert await buttons.evaluate_all("bs => bs.map(b => [b.dataset.id, b.getAttribute('aria-label')])") == [
        ["shot", "截屏提问"], ["win", "发送当前窗口"], ["voice", "语音输入"], ["new", "新对话"],
    ]
    offsets = await buttons.evaluate_all("bs => bs.map(b => ['--dx', '--dy'].map(k => parseFloat(b.style.getPropertyValue(k))))")
    assert all(x < 0 for x, _ in offsets)  # 球在屏幕右边，小泡朝内
    assert [y for _, y in offsets] == sorted(y for _, y in offsets)
    # 原型 s17：ring = R + 12 + 34 / 2，R = 48 × orbK；默认 96px 球（#114）R = 48 → 77。
    assert all(abs(math.hypot(*p) - 77) < 0.1 for p in offsets)
    assert all(abs(math.dist(a, b) - 42) < 0.2 for a, b in zip(offsets, offsets[1:]))

    assert await pg.evaluate("window.hoverOpening") == {"hitsBubble": False, "showsTip": False}
    # 指针从外面回到悬停桥时取消收起计时，但这里不是按钮点击区。
    await pg.wait_for_function("""() => hv.shown &&
        document.querySelector('#hvq').getAnimations({subtree: true})
            .every(a => a.playState !== 'running' && !a.pending)""")
    tip = pg.locator("#hvTip")
    assert not await tip.evaluate("t => t.classList.contains('on')")

    async def assert_tip(bubble, label):
        await pg.wait_for_function("label => { const t = document.querySelector('#hvTip'); return t.classList.contains('on') && t.textContent === label; }", arg=label)
        assert await tip.evaluate("""(t, id) => {
            const a = t.getBoundingClientRect();
            const b = document.querySelector(`#hvq [data-id="${id}"]`).getBoundingClientRect();
            return (a.right <= b.left || a.left >= b.right || a.bottom <= b.top || a.top >= b.bottom)
                && a.left >= 0 && a.top >= 0 && a.right <= innerWidth && a.bottom <= innerHeight;
        }""", bubble)

    await buttons.last.focus()
    await pg.keyboard.press("Shift+Tab")
    await pg.keyboard.press("Tab")
    await assert_tip("new", "新对话")
    await pg.evaluate("orb.focus()")
    assert not await tip.evaluate("t => t.classList.contains('on')")

    bridge = await pg.evaluate("""() => {
        const r = orb.getBoundingClientRect();
        const x = r.left + r.width / 2 - 44, y = r.top + r.height / 2;
        return [x, y, !document.elementFromPoint(x, y)?.closest('button')];
    }""")
    assert bridge[2]
    await pg.mouse.move(2, 2)
    assert await pg.evaluate("hv.hideT !== 0")
    await pg.mouse.move(*bridge[:2])
    await pg.wait_for_timeout(500)  # 超过原型离开悬停区的 400 ms
    assert await pg.evaluate("hv.shown")
    await pg.locator('#hvq [data-id="win"]').hover()
    await assert_tip("win", "发送当前窗口")
    await pg.locator('#hvq [data-id="win"]').click()
    await pg.wait_for_function("S.open && !hv.shown && document.querySelector('#attach img')")
    assert await pg.evaluate("__mock.ctxActs.at(-1)") == "capture_window"
    assert not errs
