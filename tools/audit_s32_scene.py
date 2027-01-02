"""s32 原型场景（替换原文 · 撤销条）：仅在显式 Only 别名 d1undo 时由 audit_proto.py 调度。

只操作原型自己的示例备忘录，不复制录制脚本；窗口和计时由 audit_proto.py 统一处理。
"""

S32_ID = "s32_替换原文撤销条"


async def prep_s32(r):
    # 只改原型自己的示例备忘录。拖选首行一段（>=2 字），原型按整行提供改写。
    line = r.page.locator("#appWin li").first
    await line.wait_for(state="visible", timeout=3000)
    box = await line.bounding_box()
    if not box:
        raise RuntimeError("没有可见的备忘录首行")
    x, y = box["x"] + 3, box["y"] + box["height"] / 2
    await r.move(x, y)
    await r.page.mouse.down()
    await r.glide(x, y, x + 55, y, 300)
    await r.page.mouse.up()
    rew = r.page.locator('#selBar.on [data-a="rew"]')
    await rew.wait_for(state="visible", timeout=3000)
    await rew.click(timeout=3000)
    target = r.page.locator("#msgs .x-sel-alt").get_by_role("button", name="替换原文", exact=True).first
    await target.wait_for(state="visible", timeout=8000)
    return target


async def s32(r):
    line = r.page.locator("#appWin li").first
    original = await line.inner_text()
    replacement = await r.target.locator("..").locator("span").inner_text()
    if original == replacement:
        raise RuntimeError("改写未产生不同的文本")
    r.mark("replace")
    await r.target.click(timeout=2000)
    await r.page.wait_for_function(
        """(args) => {
          const li = document.querySelector('#appWin li');
          const t = document.querySelector('#undoToast');
          return li && t && t.classList.contains('on') && li.innerText === args[0]
            && document.querySelector('#undoMsg').textContent === '已替换原文';
        }""",
        arg=[replacement],
        timeout=2000,
    )
    await r.sleep(550)
    r.mark("bar")
    await r.sleep(30)
    r.mark("undo")
    await r.page.locator("#undoToast.on #undoBtn").click(timeout=2000)
    await r.page.wait_for_function(
        """(args) => {
          const li = document.querySelector('#appWin li');
          const t = document.querySelector('#undoToast');
          const b = document.querySelector('#undoBtn');
          return li && t && li.innerText === args[0]
            && document.querySelector('#undoMsg').textContent === '已撤销'
            && b && b.hidden;
        }""",
        arg=[original],
        timeout=2000,
    )
    await r.sleep(450)
    r.mark("restored")


S32_PREP = {"s32": prep_s32}
S32_SCENE = (S32_ID, "full", 300, s32, False)
