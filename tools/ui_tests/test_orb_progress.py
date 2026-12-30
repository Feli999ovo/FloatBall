from ui_support import check, enable_model

RING = """(() => { const o = document.querySelector('#orb'), r = o.querySelector('.prog'), v = o.querySelector('.prog-v'), n = o.querySelector('.prog-n');
    const cs = getComputedStyle(r), vs = getComputedStyle(v);
    return { op: cs.opacity, anim: cs.animationName, play: cs.animationPlayState, prog: o.dataset.prog || '', off: vs.strokeDashoffset,
             stroke: vs.stroke, so: vs.strokeOpacity, title: o.getAttribute('title') || '', nOp: getComputedStyle(n).opacity, n: n.dataset.n || '' }; })()"""

# 环的内沿到球心的距离，要比眼睛、「!」、左上完成数离球心最远的点都远；任务数小点不和「!」/ 完成数重叠
GEOM = """(() => { const o = document.querySelector('#orb'), c = o.getBoundingClientRect(), cx = c.left + c.width / 2, cy = c.top + c.height / 2;
    const ring = o.querySelector('.prog').getBoundingClientRect(), inner = ring.width / 2 * 40 / 42;
    const far = (el) => { const r = el.getBoundingClientRect();
        if (el.matches('.need, .dn')) return Math.hypot(r.left + r.width / 2 - cx, r.top + r.height / 2 - cy) + r.height / 2;
        return Math.max(...[[r.left, r.top], [r.right, r.top], [r.left, r.bottom], [r.right, r.bottom]].map(([x, y]) => Math.hypot(x - cx, y - cy))); };
    const hit = (a, b) => { a = a.getBoundingClientRect(); b = b.getBoundingClientRect(); return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom; };
    const n = o.querySelector('.prog-n'), need = o.querySelector('.need'), dn = o.querySelector('.dn');
    return { inner, eyes: Math.max(...[...o.querySelectorAll('.eye')].map(far)), need: far(need), dn: far(dn),
             nHit: hit(n, need) || hit(n, dn), nIn: n.getBoundingClientRect().bottom <= innerHeight }; })()"""


async def start(pg, q):
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.fill("#ask", q)
    await pg.press("#ask", "Enter")
    await pg.wait_for_timeout(200)


async def test_orb_progress_ring(orb_page):
    """收起时环出现、进度随步数变、等确认时变色、完成后补满淡出、展开时不显示；几个任务取最慢的，任务数在环底部"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.progressProbe = { limit: 10 }")
    await start(pg, "进度一")
    await pg.evaluate("__mock.progressRuns[0].step(1)")
    await pg.wait_for_timeout(500)
    g = await pg.evaluate(RING)
    check(g["prog"] == "run" and g["op"] == "0", f"展开时不显示进度环 {g}")

    await pg.evaluate("collapse()"); await pg.wait_for_timeout(800)
    await pg.evaluate("__mock.progressRuns[0].step(3)"); await pg.wait_for_timeout(500)
    g = await pg.evaluate(RING)
    check(g["op"] == "1" and g["anim"] == "none" and g["off"] == "70px", f"收起后环出现，第 3/10 步填 30% {g}")
    check(g["title"] == "1 个任务在跑 · 第 3/10 步", f"悬停提示写任务数和步数 {g['title']!r}")
    check(g["nOp"] == "0", f"只有 1 个任务时不显示数字 {g}")
    check("255, 241, 220" in g["stroke"] and abs(float(g["so"]) - 0.72) < 0.01, f"环用眼睛色带透明度 {g}")
    await pg.evaluate("__mock.progressRuns[0].step(6)"); await pg.wait_for_timeout(500)
    g = await pg.evaluate(RING)
    check(g["off"] == "40px" and g["title"].endswith("第 6/10 步"), f"进度随步数变 {g}")
    await pg.evaluate("__mock.progressRuns[0].step(10)"); await pg.wait_for_timeout(500)
    g = await pg.evaluate(RING)
    check(g["off"] == "10px", f"走满上限也最多填到 90%（不假装做完） {g}")

    # 第二个任务：取最慢的那个，任务数小点在环底部
    await start(pg, "进度二")
    await pg.evaluate("__mock.progressRuns[1].step(2)")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(800)
    g = await pg.evaluate(RING)
    check(g["off"] == "80px" and g["title"] == "2 个任务在跑 · 第 2/10 步", f"两个任务一起跑取最慢的 {g}")
    check(g["nOp"] == "1" and g["n"] == "2", f"环底部显示任务数 {g}")

    # 等确认：环停住，换成「!」那套颜色
    await pg.evaluate("__mock.progressRuns[1].ask()"); await pg.wait_for_timeout(300)
    await pg.evaluate("hidePeek()"); await pg.wait_for_timeout(500)
    g = await pg.evaluate(RING)
    cls = await pg.get_attribute("#orb", "class")
    check("need" in cls and g["op"] == "1" and "255, 241, 220" in g["stroke"] and g["so"] == "1", f"等确认时环换成「!」的颜色 {cls} {g}")
    await pg.evaluate("document.querySelector('#orb').dataset.done = 1")
    geo = await pg.evaluate(GEOM)
    check(geo["eyes"] < geo["inner"] and geo["need"] < geo["inner"] and geo["dn"] < geo["inner"], f"环不压住眼睛、「!」和左上完成数 {geo}")
    check(not geo["nHit"] and geo["nIn"], f"任务数小点不和「!」/ 完成数重叠，也不出窗口 {geo}")
    await shot("orb_progress_wait")
    await pg.evaluate("document.querySelector('#orb').dataset.edge = 'r'"); await pg.wait_for_timeout(300)
    geo = await pg.evaluate(GEOM)
    check(geo["need"] < geo["inner"] and geo["dn"] < geo["inner"] and not geo["nHit"], f"贴右边时也不重叠 {geo}")
    await pg.evaluate("document.querySelector('#orb').dataset.edge = ''; delete document.querySelector('#orb').dataset.done")
    await pg.evaluate("__TAURI__.core.invoke('answer_ask', { ask: 96, answer: { allow: true, always: false, reason: '', edit: '' } })")
    await pg.wait_for_timeout(300)
    g = await pg.evaluate(RING)
    check("need" not in await pg.get_attribute("#orb", "class") and abs(float(g["so"]) - 0.72) < 0.01, f"确认后环回到平时的颜色 {g}")

    # 完成：一个做完只剩一个时照常显示，最后一个做完补满再淡出，和完成数衔接
    await pg.evaluate("__mock.progressRuns[1].done()"); await pg.wait_for_timeout(600)
    g = await pg.evaluate(RING)
    check(g["op"] == "1" and g["off"] == "10px" and g["nOp"] == "0" and g["title"].startswith("1 个任务在跑"), f"还有任务在跑时环留着 {g}")
    await pg.evaluate("__mock.progressRuns[0].done()"); await pg.wait_for_timeout(120)
    g = await pg.evaluate(RING)
    cls = await pg.get_attribute("#orb", "class")
    check(g["prog"] == "full" and g["op"] == "1" and "s-done" in cls, f"完成时环补满、小球开心 {cls} {g}")
    await pg.wait_for_timeout(1200)
    g = await pg.evaluate(RING)
    dn = await pg.evaluate("document.querySelector('#orb').dataset.done || ''")
    check(g["prog"] == "" and g["op"] == "0" and g["title"] == "" and dn != "", f"补满后淡出，左上角记完成数 {g} done={dn!r}")
    check(not errs, f"没有前端报错 {errs}")


async def test_orb_budget_warning_is_separate_from_done(orb_page):
    pg, _, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.progressProbe = { limit: 10 }")
    await start(pg, "观察预算预警")
    badge = pg.locator("#orbBudget")
    await pg.evaluate("__mock.progressRuns[0].step(7)")
    check(await badge.inner_text() == "", "预警事件到达前不显示预警")

    await pg.evaluate("__mock.progressRuns[0].budgetWarning('steps', 8, 10)")
    check(await badge.inner_text() == "步数 ≥80%" and await badge.is_visible(), "展开时球上也显示预警")
    check(await pg.locator("#stopBtn").is_visible() and not await pg.locator(".x-ap").count(), "预警不暂停任务、不出审批卡")
    await pg.evaluate("collapse()")
    await pg.evaluate("__mock.progressRuns[0].done()")
    await pg.wait_for_selector("#peek.on", timeout=3000)
    check(await badge.inner_text() == "步数 ≥80%" and await pg.inner_text("#peek") == "做完了", "预警不抢完成气泡，也不被完成事件立刻抹掉")
    check(await pg.evaluate("orb.classList.contains('s-done')"), "预警不改变完成表情")
    check(not errs, f"没有前端报错 {errs}")


async def test_orb_progress_indeterminate(orb_page):
    """拿不到步数时转圈、不写步数；reduced-motion 下不转，只显示静态半环；睡觉时不显示；mock 能自己跑完一轮"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.progressProbe = { limit: 0 }")
    await start(pg, "不知道几步")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(800)
    g = await pg.evaluate(RING)
    check(g["prog"] == "spin" and g["op"] == "1" and g["anim"] == "prog-spin" and g["off"] == "75px", f"拿不到步数时环缓慢旋转 {g}")
    check(g["title"] == "1 个任务在跑", f"拿不到步数时只写任务数 {g['title']!r}")
    await shot("orb_progress_spin")
    await pg.evaluate("__mock.progressRuns[0].ask()"); await pg.wait_for_timeout(400)
    g = await pg.evaluate(RING)
    check(g["play"] == "paused" and g["so"] == "1", f"等确认时转圈停住并变色 {g}")
    await pg.emulate_media(reduced_motion="reduce"); await pg.wait_for_timeout(200)
    g = await pg.evaluate(RING)
    check(g["anim"] == "none" and g["off"] == "50px" and g["op"] == "1", f"reduced-motion 下不旋转，只显示静态半环 {g}")
    await pg.emulate_media(reduced_motion="no-preference")
    await pg.evaluate("mood('sleep')"); await pg.wait_for_timeout(500)
    g = await pg.evaluate(RING)
    check(g["op"] == "0", f"睡觉时不显示进度环 {g}")
    await pg.evaluate("mood('idle')")
    await pg.evaluate("__mock.progressRuns[0].done()"); await pg.wait_for_timeout(1200)
    g = await pg.evaluate(RING)
    check(g["prog"] == "" and g["op"] == "0", f"做完后环消失 {g}")

    # mock 自己跑一轮：开始 → 走 3 步 → 完成
    await pg.evaluate("__mock.progressProbe = { limit: 10, auto: true }")
    await start(pg, "自己跑")
    await pg.evaluate("""(() => { const o = document.querySelector('#orb'), v = o.querySelector('.prog-v'), s = (window.__progSeen = []);
        const t = setInterval(() => { const x = v.style.strokeDashoffset; if (x && s.at(-1) !== x) s.push(x); if (s.length && !o.dataset.prog) { clearInterval(t); window.__progEnd = true; } }, 20); })()""")
    await pg.evaluate("collapse()")
    await pg.wait_for_function("window.__progEnd === true", timeout=5000)
    seen = await pg.evaluate("__progSeen")
    check(seen[:3] == ["90", "80", "70"] and seen[-1] == "0", f"mock 一轮：步数 1→2→3 环变满，完成补满后消失 {seen}")
    check(not errs, f"没有前端报错 {errs}")
