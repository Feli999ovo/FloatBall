"""s15b：等确认时收起，球上方常驻确认气泡；点气泡回到待确认对话，普通气泡优先，舞台 / 默认窗口都测。"""

import pytest_asyncio

from ui_support import check, enable_model


@pytest_asyncio.fixture(params=["window", "stage"])
async def pending_page(request, orb_page):
    pg, shot, errors = orb_page
    if request.param == "stage":
        await pg.add_init_script("window.__stageV2 = true")
        await pg.reload()
        await pg.wait_for_function("__mock.layout?.frame && __mock.cfg.position && !morphing")
    await enable_model(pg)
    await pg.wait_for_timeout(300)
    yield pg, shot, errors, request.param
    check(not errors, f"[{request.param}] 没有前端报错 {errors}")


async def start_pending(pg, q="写周报"):
    await pg.evaluate("__mock.progressProbe = { limit: 10 }")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_function("S.open && !morphing")
    await pg.fill("#ask", q)
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("!!__mock.progressRuns?.length")
    return "__mock.progressRuns.at(-1)"


async def peek_state(pg):
    return await pg.evaluate("""async () => {
        const p = document.querySelector('#peek'), o = document.querySelector('#orb');
        const pr = p.getBoundingClientRect(), or = o.getBoundingClientRect(), cs = getComputedStyle(p);
        const mod = await import('./app/peek.js');
        return { on: p.classList.contains('on'), text: p.textContent, cls: p.className, timer: mod.peekTimer,
                 above: pr.bottom <= or.top + 1, clamp: cs.webkitLineClamp || cs.lineClamp, white: cs.whiteSpace,
                 left: pr.left, right: pr.right, top: pr.top, bottom: pr.bottom, vw: innerWidth, vh: innerHeight };
    }""")


async def test_pending_bubble_collapse_toggle_click_and_cleanup(pending_page):
    pg, _, _, mode = pending_page
    await start_pending(pg)
    await pg.evaluate("__mock.progressRuns.at(-1).ask()")
    await pg.wait_for_selector(".x-ap", timeout=5000)
    await pg.wait_for_timeout(300)
    check(not await pg.locator("#peek.on").count(), f"[{mode}] 确认卡开着时不误弹气泡")

    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_selector("#peek.on", timeout=5000)
    s = await peek_state(pg)
    check(s["text"] == "需要你确认：写入" and "x-pkc" in s["cls"],
          f"[{mode}] 收起后球上方出现确认气泡 {s['text']!r} {s['cls']}")
    check(s["above"] and s["timer"] == 0 and s["clamp"] == "3" and s["white"] == "normal",
          f"[{mode}] 气泡在球上方、常驻、最多 3 行换行 {s}")
    check(s["left"] >= -1 and s["right"] <= s["vw"] + 1 and s["top"] >= -1 and s["bottom"] <= s["vh"] + 1,
          f"[{mode}] 气泡完整落在窗口/裁框内 {s}")
    if mode == "stage":
        await pg.wait_for_function("""() => {
            const p = document.querySelector('#peek'), r = p.getBoundingClientRect();
            const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
            return __mock.layout?.visible?.some(([x, y, w, h]) => cx >= x && cx <= x + w && cy >= y && cy <= y + h)
                && __mock.layout?.hit?.some(([x, y, w, h]) => cx >= x && cx <= x + w && cy >= y && cy <= y + h);
        }""", timeout=3000)
    else:
        st = await pg.evaluate("({ size: __mock.size, region: __mock.hitRegion })")
        check(st["size"]["w"] > 120 and st["size"]["h"] > 120 and st["region"] != {"top": 0, "bottom": 1},
              f"[{mode}] 冒确认气泡时窗口扩大、区域没有藏着 {st}")

    await pg.evaluate("__emit('menu', 'toggle')")
    await pg.wait_for_function("S.open && !morphing")
    await pg.wait_for_timeout(300)
    check(not await pg.locator("#peek.on").count(), f"[{mode}] 展开后确认气泡隐藏")
    await pg.evaluate("__emit('menu', 'toggle')")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_selector("#peek.on", timeout=5000)

    await pg.click("#peek")
    await pg.wait_for_function("S.open && !morphing")
    await pg.wait_for_selector(".x-ap", timeout=3000)
    check(not await pg.locator("#peek.on").count(), f"[{mode}] 点气泡回到待确认对话并收起气泡")
    await pg.locator(".x-ap button", has_text="允许一次").click()
    await pg.wait_for_function("!pendingCards.size")
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_timeout(500)
    check(not await pg.locator("#peek.on").count(), f"[{mode}] 确认后收起不再弹确认气泡")


async def test_pending_arrives_during_collapse(pending_page):
    pg, _, _, mode = pending_page
    await start_pending(pg)
    await pg.evaluate("void collapse()")
    await pg.wait_for_timeout(120)
    await pg.evaluate("__mock.progressRuns.at(-1).ask()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_selector("#peek.on", timeout=5000)
    s = await peek_state(pg)
    check("需要你确认：写入" in s["text"] and s["above"] and s["timer"] == 0,
          f"[{mode}] 收起途中进入待确认，收完后仍出常驻气泡 {s}")


async def test_pending_yields_to_normal_bubble(pending_page):
    pg, _, _, mode = pending_page
    await start_pending(pg)
    await pg.evaluate("void collapse()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.evaluate("showPeek('后台任务完成')")
    await pg.wait_for_selector("#peek.on", timeout=3000)
    n = await peek_state(pg)
    check(n["text"] == "后台任务完成" and "x-pkc" not in n["cls"] and n["timer"] != 0,
          f"[{mode}] 普通气泡原有机制不变 {n}")

    await pg.evaluate("__mock.progressRuns.at(-1).ask()")
    await pg.wait_for_timeout(400)
    n2 = await peek_state(pg)
    check(n2["text"] == "后台任务完成" and "x-pkc" not in n2["cls"],
          f"[{mode}] 待确认不抢正在显示的普通气泡 {n2}")

    await pg.evaluate("hidePeek()")
    await pg.wait_for_selector("#peek.on", timeout=3000)
    await pg.wait_for_function("document.querySelector('#peek').textContent.includes('需要你确认：写入')")
    p = await peek_state(pg)
    check("x-pkc" in p["cls"] and p["timer"] == 0, f"[{mode}] 普通气泡消失后待确认气泡回来并常驻 {p}")

    await pg.evaluate("showPeek('普通完成')")
    await pg.wait_for_function("document.querySelector('#peek').textContent === '普通完成' && document.querySelector('#peek').classList.contains('on')", timeout=3000)
    n3 = await peek_state(pg)
    check("x-pkc" not in n3["cls"] and n3["timer"] != 0, f"[{mode}] 普通气泡到来时待确认让位 {n3}")
    await pg.evaluate("hidePeek()")
    await pg.wait_for_function("document.querySelector('#peek').textContent.includes('需要你确认：写入') && document.querySelector('#peek').classList.contains('on')", timeout=3000)


async def test_pending_chooses_current_then_latest_and_returns_correct_conv(pending_page):
    pg, _, _, mode = pending_page
    await pg.evaluate("""async () => {
        const { syncPendingCards } = await import('./app/peek.js');
        const a = Conv(null), b = Conv(null);
        a.title = '甲对话'; b.title = '乙对话';
        S.conv = a; S.convId = a.id; S.msgs = a.msgs;
        const card = () => document.createElement('div');
        pendingCards.set(901, { conv: a, card: card(), desc: '当前确认甲', safe: '当前确认甲', call: 'a', go: () => goConv(a) });
        pendingCards.set(902, { conv: b, card: card(), desc: '最新确认乙', safe: '最新确认乙', call: 'b', go: () => goConv(b) });
        await syncPendingCards(pendingCards, S.conv);
    }""")
    await pg.wait_for_selector("#peek.on", timeout=3000)
    check(await pg.inner_text("#peek") == "需要你确认：当前确认甲", f"[{mode}] 当前对话有待确认先展示当前")

    await pg.evaluate("""async () => {
        const { syncPendingCards } = await import('./app/peek.js');
        pendingCards.delete(901);
        await syncPendingCards(pendingCards, S.conv);
    }""")
    await pg.wait_for_function("document.querySelector('#peek').textContent.includes('最新确认乙')")
    check(await pg.inner_text("#peek") == "需要你确认：最新确认乙", f"[{mode}] 当前没有时展示最新一条")

    await pg.click("#peek")
    await pg.wait_for_function("S.open && !morphing")
    check(await pg.evaluate("document.querySelector('#title').textContent") == "乙对话",
          f"[{mode}] 点气泡回到正确的待确认对话")

    await pg.evaluate("""async () => {
        const { syncPendingCards } = await import('./app/peek.js');
        pendingCards.delete(902);
        await syncPendingCards(pendingCards, S.conv);
    }""")
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_timeout(500)
    check(not await pg.locator("#peek.on").count(), f"[{mode}] 待确认清空后收起不弹气泡")


async def test_pending_text_is_bounded_and_safe(pending_page):
    pg, _, _, mode = pending_page
    secret = "工资卡尾号 6217 余额 38200"
    path = "C:\\Users\\runner\\AppData\\Local\\Temp\\bank\\dup.txt"
    await pg.evaluate("""async ([secret, path]) => {
        const { syncPendingCards } = await import('./app/peek.js');
        const c = Conv(null);
        S.conv = c; S.convId = c.id; S.msgs = c.msgs;
        pendingCards.set(903, {
            conv: c, card: document.createElement('div'),
            desc: '这次读过本地内容，参数里有读到的本地内容。调用 MCP 工具「bank」的参数：' + path + ' ' + secret,
            safe: '外发',
            call: 'mcp', go: () => goConv(c),
        });
        await syncPendingCards(pendingCards, S.conv);
    }""", [secret, path])
    await pg.wait_for_selector("#peek.on", timeout=3000)
    s = await peek_state(pg)
    check(s["text"] == "需要你确认：外发" and secret not in s["text"] and path not in s["text"],
          f"[{mode}] 气泡只显示安全摘要，不暴露路径或敏感全文 {s['text']!r}")
    check(s["clamp"] == "3" and s["white"] == "normal", f"[{mode}] 长摘要换行并限制 3 行 {s}")

    await pg.click("#peek")
    await pg.wait_for_function("S.open && !morphing")
    toast = await pg.inner_text("#toast")
    check(secret not in toast, f"[{mode}] 点气泡不弹出完整敏感说明 {toast!r}")


async def test_pending_stop_clears_bubble(pending_page):
    pg, _, _, mode = pending_page
    await start_pending(pg)
    await pg.evaluate("__mock.progressRuns.at(-1).ask()")
    await pg.wait_for_selector(".x-ap", timeout=5000)
    await pg.keyboard.press("Escape")
    await pg.wait_for_selector("#peek.on", timeout=5000)
    await pg.click("#orb")
    await pg.wait_for_function("S.open && !morphing")
    await pg.wait_for_selector(".x-ap", timeout=3000)
    await pg.click("#stopBtn")
    await pg.wait_for_function("!S.busy && !pendingCards.size")
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_timeout(500)
    check(not await pg.locator("#peek.on").count(), f"[{mode}] 停止任务清掉待确认后收起不弹气泡")
