from ui_support import check, enable_model

EYES = """(() => {
    const o = document.querySelector('#orb');
    const op = (s) => +getComputedStyle(o.querySelector(s)).opacity;
    const r = o.querySelector('.eye.l').getBoundingClientRect();
    const rr = o.querySelector('.eye.r').getBoundingClientRect();
    return { cls: o.className, open: S.open, eyes: [op('.eye.l'), op('.eye.r')], pbar: op('.pbar'),
             tall: r.height > r.width * 1.5 && rr.height > rr.width * 1.5 };
})()"""

AGENTS = """() => {
    const A = (id, name, role, tint, tools) => ({ id, name, role, tint, emoji: "", tools, prompt: "", model: 0, fallback: 0, auto: false });
    __mock.cfg.agents = [__mock.cfg.agents[0], A("research", "研究员", "搜索与阅读", "#A9BEDB", ["读文件"]),
        A("organize", "整理员", "文件与表格", "#AECDB6", ["读文件", "写文件"]),
        A("writer", "写手", "起草与润色", "#DCC0A8", ["读文件", "写文件"])];
    __emit("config");
}"""

# 收起/展开后 .face.squint 移除或 s-work/s-idle 切换会触发 .eye/.pbar 的 CSS 过渡（0.42s）；
# 采样前有界等到这些元素自身的动画/过渡真正结束，避免读到过渡中途的同帧值。
SETTLE = """async (timeout) => {
    const o = document.querySelector('#orb');
    const els = [o.querySelector('.face'), ...o.querySelectorAll('.eye'), o.querySelector('.pbar')].filter(Boolean);
    const idle = () => els.every((el) => el.getAnimations().every((a) => a.playState !== 'running' && a.playState !== 'pending'));
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    const end = performance.now() + timeout;
    while (!idle() && performance.now() < end) await new Promise((r) => requestAnimationFrame(r));
}"""


async def settle_orb(pg, timeout=2000):
    await pg.evaluate(SETTLE, timeout)


async def test_team_run_expanded_eyes_collapsed_progress_and_reexpand(orb_page):
    """s16：团队未回报用量不显示 0；展开保留双眼；收起显示进度条；重新展开恢复双眼；完成时照常累计。"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate(AGENTS)
    await pg.evaluate("() => { __mock.slow = true; __mock.holdTeam = true; }")
    await pg.wait_for_timeout(200)
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_function("S.open && !morphing")
    await pg.fill("#ask", "帮我调研三款降噪耳机并写个对比报告")
    await pg.press("#ask", "Enter")
    # 慢速假模型：子 Agent 还在跑，尚未回报任何用量
    await pg.wait_for_function(
        "document.querySelectorAll('.m.ai:last-of-type .x-plan .x-ps').length === 3 && "
        "document.querySelector('.m.ai:last-of-type .x-ps[data-call=t0]').dataset.st === 'run'",
        timeout=5000,
    )
    pending = await pg.evaluate("document.querySelector('.m.ai:last-of-type .x-plan .x-plf').textContent")
    check(pending == "用量待回报" and "共 0 tokens" not in pending, f"未回报用量时不显示「共 0 tokens」 {pending!r}")
    # 第一步回报后正常累计，后续步骤仍在跑
    await pg.wait_for_function(
        "document.querySelector('.m.ai:last-of-type .x-ps[data-call=t1]').dataset.st === 'run'",
        timeout=3000,
    )
    partial = await pg.evaluate("document.querySelector('.m.ai:last-of-type .x-plan .x-plf').textContent")
    check(partial == "共 6.1K tokens", f"已有真实用量时照常累计 {partial!r}")

    # 展开：团队事件到达后回待机双眼，不在胶囊左端显示工作中的横向进度条
    await pg.wait_for_function(
        "(() => { const o = document.querySelector('#orb'); return o.classList.contains('s-idle') && "
        "+getComputedStyle(o.querySelector('.eye.l')).opacity > 0.95 && "
        "+getComputedStyle(o.querySelector('.eye.r')).opacity > 0.95 && "
        "+getComputedStyle(o.querySelector('.pbar')).opacity < 0.05; })()",
        timeout=3000,
    )
    await settle_orb(pg)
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
    await settle_orb(pg)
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
    await settle_orb(pg)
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


async def test_team_tokens_unknown_and_reported_accumulation(orb_page):
    """合计区：未回报显示待回报，终态无回报显示未知，任何阶段都不显示假 0；真实用量正常累计。"""
    pg, _, errs = orb_page
    g = await pg.evaluate("""async () => {
        const { teamRow } = await import('./app/team.js');
        const make = () => { const el = document.createElement('div'); el.innerHTML = '<div class="meta"></div>'; return el; };
        const ev = (call, status, tokens, cost = null) => ({ type: 'team', call, agent_id: 'research', agent: '研究员', task: '测试', model: 'gpt-4o-mini', status, tokens, cost });
        const a = make();
        teamRow(a, ev('a1', 'run', 0));
        const pending = a.querySelector('.x-plf').textContent;
        teamRow(a, ev('a1', 'done', 0));
        const terminal = a.querySelector('.x-plf').textContent;
        const b = make();
        teamRow(b, ev('b1', 'wait', 0));
        const queued = b.querySelector('.x-plf').textContent;
        teamRow(b, ev('b1', 'run', 0));
        teamRow(b, ev('b2', 'wait', 0));
        teamRow(b, ev('b1', 'done', 6100, 0.05));
        const partial = b.querySelector('.x-plf').textContent;
        teamRow(b, ev('b2', 'done', 3800, 0.04));
        const total = b.querySelector('.x-plf').textContent;
        return { pending, terminal, queued, partial, total };
    }""")
    check(g["pending"] == "用量待回报" and "共 0 tokens" not in g["pending"], f"运行中未回报显示待回报 {g['pending']!r}")
    check(g["terminal"] == "用量未知" and "共 0 tokens" not in g["terminal"], f"终态无回报显示未知、不编数字 {g['terminal']!r}")
    check(g["queued"] == "用量待回报", f"等待中未回报显示待回报 {g['queued']!r}")
    check(g["partial"] == "共 6.1K tokens", f"部分步骤回报后累计已回报用量 {g['partial']!r}")
    check(g["total"] == "共 9.9K tokens · 约 ¥0.09（默认汇率）", f"全部回报后累计总量和花费 {g['total']!r}")
    check(not errs, f"没有前端报错 {errs}")


async def test_team_state_scoped_to_current_conversation_and_team(orb_page):
    """团队收起/展开状态只跟当前对话的团队任务走：其他对话的任务不显示横条，普通工具任务保持工具语义。"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate(AGENTS)
    await pg.evaluate("() => { __mock.holdTeam = true; }")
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

    # 切到另一个对话：旧对话的团队任务仍在跑，新对话收起不能冒出工作横条
    await pg.evaluate("window.__teamConv = S.conv; newChat()")
    await pg.wait_for_timeout(100)
    await pg.evaluate("collapse()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await settle_orb(pg)
    g = await pg.evaluate(EYES)
    check("s-idle" in g["cls"] and "s-work" not in g["cls"] and g["eyes"][0] > 0.95 and g["pbar"] < 0.05,
          f"其他对话有团队任务运行时，当前新对话收起保持待机 {g}")
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("S.open && !morphing")
    await settle_orb(pg)
    g = await pg.evaluate(EYES)
    check("s-idle" in g["cls"] and "s-work" not in g["cls"], f"当前新对话展开也不受其他对话团队任务影响 {g}")

    # 当前对话起一个非团队任务（progressProbe）：模拟普通工具运行中的 work，收起/展开都保持普通工具语义
    await pg.evaluate("__mock.progressProbe = { limit: 10 }")
    await pg.fill("#ask", "普通任务")
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("S.busy && S.conv.task && S.conv.task.st === 'run' && !S.conv.task.team")
    await pg.evaluate("mood('work')")
    await pg.evaluate("collapse()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await pg.wait_for_function("(() => { const o = document.querySelector('#orb'); return o.classList.contains('s-work') && +getComputedStyle(o.querySelector('.pbar')).opacity > 0.95; })()", timeout=3000)
    await settle_orb(pg)
    g = await pg.evaluate(EYES)
    check("s-work" in g["cls"] and g["pbar"] > 0.95, f"普通工具任务收起保持工作进度条 {g}")
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("S.open && !morphing")
    await settle_orb(pg)
    g = await pg.evaluate(EYES)
    check("s-work" in g["cls"] and "s-idle" not in g["cls"], f"普通工具任务展开不被团队逻辑切回待机 {g}")

    # 非团队任务运行但当前是待机时，收起也不能凭空显示团队工作横条
    await pg.evaluate("mood('idle')")
    await pg.evaluate("collapse()")
    await pg.wait_for_function("!S.open && !morphing && document.body.classList.contains('collapsed')")
    await settle_orb(pg)
    g = await pg.evaluate(EYES)
    check("s-idle" in g["cls"] and "s-work" not in g["cls"], f"非团队任务运行收起不显示团队工作横条 {g}")
    check(not errs, f"没有前端报错 {errs}")
