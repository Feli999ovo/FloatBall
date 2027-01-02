"""s34b 原型场景（回答收藏与只读卡）：仅在显式 Only 别名 d1fav 时由 audit_proto.py 调度。

只操作原型自己的对话、收藏按钮、历史筛选和收藏条目；不复制录制脚本。
"""

S34B_ID = "s34b_回答收藏与只读卡"
BX, BY = 922, 370
QUERY = "d1 history"


async def _answer(r):
    await r.click(BX, BY)
    await r.sleep(1400)
    await r.page.keyboard.type(QUERY, delay=30)
    await r.sleep(300)
    await r.key("Enter")
    await r.page.locator("#msgs .x-mm").wait_for(state="visible", timeout=8000)
    await r.page.wait_for_function(
        "(q) => document.querySelector('#chatTitle')?.textContent === q", arg=QUERY, timeout=3000
    )


async def prep_s34b(r):
    await _answer(r)
    answer = r.page.locator("#msgs .x-ma")
    await answer.hover(timeout=2000)
    star = r.page.locator('#msgs [data-f="star"][aria-pressed="false"]')
    await star.wait_for(state="visible", timeout=3000)
    return star


async def s34b(r):
    answer = await r.page.locator("#msgs .x-ma").inner_text()
    r.mark("star")
    await r.target.click(timeout=2000)
    await r.page.wait_for_function(
        "() => document.querySelector('#msgs [data-f=\"star\"]')?.getAttribute('aria-pressed') === 'true'",
        timeout=2000,
    )
    await r.sleep(600)
    r.mark("starred")
    r.mark("history")
    await r.page.locator("#chatHist").click(timeout=2000)
    tab = r.page.locator('#hist.on [data-fv="fav"]')
    await tab.wait_for(state="visible", timeout=3000)
    await r.sleep(450)
    r.mark("favorites")
    await tab.click(timeout=2000)
    await r.page.wait_for_function(
        "() => document.querySelector('#hist.on [data-fv=\"fav\"]')?.getAttribute('aria-selected') === 'true'",
        timeout=2000,
    )
    source = r.page.locator("#histList .x-fvh").get_by_text(f"来自「{QUERY}」", exact=True)
    await source.wait_for(state="visible", timeout=3000)
    await r.sleep(450)
    r.mark("listed")
    r.mark("read_fav")
    await source.click(timeout=2000)
    await r.page.locator("#favRo").wait_for(state="visible", timeout=3000)
    await r.page.wait_for_function(
        "(a) => document.querySelector('#favRoTxt')?.textContent === a", arg=answer, timeout=3000
    )
    await r.sleep(450)
    r.mark("readonly")


S34B_PREP = {"s34b": prep_s34b}
S34B_SCENE = (S34B_ID, "full", 300, s34b, False)
