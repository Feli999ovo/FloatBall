from ui_support import check, enable_model

EYES = """(() => {
    const o = document.querySelector('#orb');
    const op = (s) => +getComputedStyle(o.querySelector(s)).opacity;
    const r = o.querySelector('.eye.l').getBoundingClientRect();
    const rr = o.querySelector('.eye.r').getBoundingClientRect();
    return { cls: o.className, open: S.open, eyes: [op('.eye.l'), op('.eye.r')], pbar: op('.pbar'),
             tall: r.height > r.width * 1.5 && rr.height > rr.width * 1.5 };
})()"""


async def test_team_run_expanded_eyes_collapsed_progress_and_reexpand(orb_page):
    """s16：团队运行中展开保留双眼；收起显示进度条；重新展开恢复双眼；完成时用量照常累计。"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("""() => {
        const A = (id, name, role, tint, tools) => ({ id, name, role, tint, emoji: "", tools, prompt: "", model: 0, fallback: 0, auto: false });
        __mock.cfg.agents = [__mock.cfg.agents[0], A("research", "研究员", "搜索与阅读", "#A9BEDB", ["读文件"]),
            A("organize", "整理员", "文件与表格", "#AECDB6", ["读文件", "写文件"]),
            A("writer", "写手", "起草与润色", "#DCC0A8", ["读文件", "写文件"])];
        __mock.holdTeam = true;
        __emit("config");
    }""")
    await pg.wait_for_timeout(200)
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_function("S.open && !morphing")
    await pg.fill("#ask", "帮我调研三款降噪耳机并写个对比报告")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function(
        "document.querySelectorAll('.m.ai:last-of-type .x-plan .x-ps').length === 3 && "
        "document.querySelector('.m.ai:last-of-type .x-ps[data-call=t1]').dataset.st === 'run'",
        timeout=5000,
    )

    # 展开：团队事件到达后回待机双眼，不在胶囊左端显示工作中的横向进度条
    await pg.wait_for_function(
        "(() => { const o = document.querySelector('#orb'); return o.classList.contains('s-idle') && "
        "+getComputedStyle(o.querySelector('.eye.l')).opacity > 0.95 && "
        "+getComputedStyle(o.querySelector('.eye.r')).opacity > 0.95 && "
        "+getComputedStyle(o.querySelector('.pbar')).opacity < 0.05; })()",
        timeout=3000,
    )
    g = await pg.evaluate(EYES)
    check(g["open"] and "s-idle" in g["cls"] and "s-work" not in g["cls"] and g["eyes"][0] > 0.95 and
          g["eyes"][1] > 0.95 and g["pbar"] < 0.05 and g["tall"], f"展开团队运行中保留两只竖眼 {g}")
    await shot("team_orb_expanded")

    # 收起：工作进度条出现，双眼让位（s16b 语义不变）
    await pg.evaluate("collapse()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_function(
        "(() => { const o = document.querySelector('#orb'); return o.classList.contains('s-work') && "
        "+getComputedStyle(o.querySelector('.pbar')).opacity > 0.95 && "
        "+getComputedStyle(o.querySelector('.eye.l')).opacity < 0.05; })()",
        timeout=3000,
    )
    g = await pg.evaluate(EYES)
    check(not g["open"] and "s-work" in g["cls"] and g["pbar"] > 0.95 and g["eyes"][0] < 0.05, f"收起团队运行中显示工作进度条 {g}")
    await shot("team_orb_collapsed")

    # 重新展开：恢复双眼，不残留进度条
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("S.open && !morphing")
    await pg.wait_for_function(
        "(() => { const o = document.querySelector('#orb'); return o.classList.contains('s-idle') && "
        "+getComputedStyle(o.querySelector('.eye.l')).opacity > 0.95 && "
        "+getComputedStyle(o.querySelector('.eye.r')).opacity > 0.95 && "
        "+getComputedStyle(o.querySelector('.pbar')).opacity < 0.05; })()",
        timeout=3000,
    )
    g = await pg.evaluate(EYES)
    check(g["open"] and "s-idle" in g["cls"] and "s-work" not in g["cls"] and g["eyes"][0] > 0.95 and
          g["eyes"][1] > 0.95 and g["pbar"] < 0.05 and g["tall"], f"重新展开恢复双眼 {g}")
    await shot("team_orb_reexpanded")

    # 完成：步骤用量和总用量照常累计，不把未知写成 0
    await pg.evaluate("__mock.teamNext()")
    await pg.wait_for_function("!S.busy && document.querySelector('.m.ai:last-of-type .meta') && !document.querySelector('.m.ai:last-of-type .meta').hidden", timeout=5000)
    fin = await pg.evaluate("""(() => { const c = document.querySelector('.m.ai:last-of-type .x-plan');
        return [[...c.querySelectorAll('.x-ps')].map((r) => r.dataset.st), c.querySelector('.x-plf').textContent]; })()""")
    check(fin[0] == ["done", "done", "done"] and fin[1] == "共 18.4K tokens · 约 ¥0.17（默认汇率）", f"团队完成后照常累计各步用量 {fin}")
    check(not errs, f"没有前端报错 {errs}")
