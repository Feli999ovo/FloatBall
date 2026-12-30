"""s31：预算卡在 AI 消息内，仍要保留原型的卡间距和标题间距。"""
import asyncio

from ui_support import enable_model


async def _pause(pg, prompt):
    await pg.emulate_media(reduced_motion="reduce")
    await enable_model(pg)
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.fill("#ask", prompt)
    await pg.press("#ask", "Enter")
    card = pg.get_by_role("group", name="预算已用完", exact=True)
    await card.wait_for(timeout=5000)
    return card


async def test_budget_after_plan(orb_page):
    pg, _, errors = orb_page
    await pg.evaluate("__mock.budgetTeam = true")
    card = await _pause(pg, "调研三款降噪耳机")
    # 计划和预算之间隔着隐藏的 .txt.cursor，测可见边界而非相邻 DOM 节点。
    gap, margin, inner = await card.evaluate("""card => {
        const plan = card.parentElement.querySelector('.x-plan');
        const title = card.querySelector('.x-aph'), desc = card.querySelector('.x-apd');
        const box = el => el.getBoundingClientRect();
        return [box(card).top - box(plan).bottom, getComputedStyle(title).marginBottom,
                box(desc).top - box(title).bottom];
    }""")
    assert gap == 6  # 原型 .x-msgs gap 10px + .x-ap margin-top -4px
    assert (margin, inner) == ("0px", 6)
    assert not errors


async def test_budget_without_plan(orb_page):
    pg, _, errors = orb_page
    await pg.evaluate("__mock.pendingProbe = true")
    card = await _pause(pg, "待办用例 预算")
    # 只有预算卡时，空光标不应撑出一行；继续后同一个文本节点会填入回复。
    assert await card.evaluate("c => c.getBoundingClientRect().top - c.parentElement.getBoundingClientRect().top") == 0
    await card.locator(".x-pri").click()
    await pg.locator(".m.ai > .txt:not(:empty)").wait_for(timeout=5000)
    # reduce 仍可能有短暂过渡；只等这张卡的上边距过渡结束，再读实际间距。
    gap = await asyncio.wait_for(
        card.evaluate("""async card => {
            const transitions = card.getAnimations().filter(a => a.transitionProperty === 'margin-top');
            await Promise.all(transitions.map(a => a.finished));
            const text = card.parentElement.querySelector('.txt');
            return card.getBoundingClientRect().top - text.getBoundingClientRect().bottom;
        }"""),
        timeout=5,
    )
    assert gap == 6
    assert not errors
