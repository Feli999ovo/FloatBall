"""s33 原型场景（斜杠技能药丸）：仅在显式 Only 别名 d1slash 时由 audit_proto.py 调度。

只操作原型自己的输入框与技能药丸，不发送消息、不调用模型。
"""

S33_ID = "s33_斜杠技能药丸"
BX, BY = 922, 370


async def prep_s33(r):
    await r.click(BX, BY)
    await r.sleep(1400)
    # 原型 expand() 在 750ms 后自然聚焦；胶囊持续形变，不能等 #ask 的位置静止。
    box = r.page.locator("#orb.open #ask")
    await box.wait_for(state="visible", timeout=3000)
    await r.page.wait_for_function(
        "() => document.querySelector('#orb.open #ask') === document.activeElement",
        timeout=3000,
    )
    await r.page.wait_for_function(
        "() => document.querySelector('#orb.open #ask')?.value === ''",
        timeout=3000,
    )
    return box


async def s33(r):
    focused = await r.target.evaluate("(el) => el === document.activeElement")
    if not focused:
        raise RuntimeError("斜杠输入框没有自然聚焦")
    r.mark("slash")
    await r.key("/")
    option = r.page.locator('#slash [role="option"]').filter(has_text="周报写法")
    await option.wait_for(state="visible", timeout=3000)
    await r.sleep(450)
    r.mark("options")
    r.mark("select_skill")
    await option.click(timeout=2000)
    remove = r.page.get_by_role("button", name="移除技能「周报写法」", exact=True)
    await remove.wait_for(state="visible", timeout=2000)
    await r.page.wait_for_function("() => document.querySelector('#slash')?.hidden === true")
    await r.page.wait_for_function("() => document.querySelector('#orb.open #ask')?.value === ''")
    await r.sleep(450)
    r.mark("pill")
    # × 也随胶囊运动。像 s29 那样核对实测中心的命中，再用鼠标按下、松手。
    box = await remove.bounding_box(timeout=2000)
    if not box:
        raise RuntimeError("没有可见的周报写法移除按钮")
    x, y = round(box["x"] + box["width"] / 2), round(box["y"] + box["height"] / 2)
    await r.move(x, y)
    await r.sleep(120)
    if not await remove.evaluate(
        "(b, [x, y]) => !b.disabled && b.contains(document.elementFromPoint(x, y))",
        [x, y],
    ):
        raise RuntimeError(f"移除技能落点 ({x},{y}) 未命中周报写法的 ×")
    await r.page.mouse.down()
    await r.sleep(90)
    r.mark("remove_skill")
    await r.page.mouse.up()
    await remove.wait_for(state="hidden", timeout=2000)
    await r.page.wait_for_function(
        "() => document.querySelector('#orb.open #ask')?.getAttribute('aria-label') === '输入问题'"
    )
    await r.sleep(450)
    r.mark("removed")


S33_PREP = {"s33": prep_s33}
S33_SCENE = (S33_ID, "full", 300, s33, False)
