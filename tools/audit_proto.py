"""交互审计：在原型（design-reference/index.html）里做和 tools/audit-windows.ps1 一样的动作，录成帧序列。

用法：python3 tools/audit_proto.py <输出目录> [只录的场景前缀,逗号分隔]
- D1 仅显式单独调度 s31,s32,s33,s34；s34 自动附带 s34b（原型收藏），s32/s33/s34b 无 Windows 对应物。
- 视口 1024×768、1 倍像素（和 GitHub windows-latest 的桌面一样大），小球中心在 (922,370)，和 Windows 那边对齐。
- 用 Chrome 的 screencast 拿每一帧（带时间戳），再按 30 帧/秒重采样、裁出和 Windows 同一块区域。
- 页面里加一个假指针（截图里没有系统指针），跟着 pointermove 走。
- 状态预览面板先收起成底部药丸，免得挡住；要演示的状态（审批、多 Agent、共享……）用面板按钮的 click() 触发。
输出：<out>/<场景>/f_0000.jpg… + frames.tsv + marks.tsv + meta.json，格式同 Windows。
"""
import asyncio, base64, io, json, os, sys, time
from PIL import Image
from playwright.async_api import CDPSession, Locator, Page, async_playwright, expect

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
VW, VH = 1024, 768
BX, BY = 922, 370
REG = {"orb": (704, 210, 320, 320), "drag": (544, 210, 480, 320), "wide": (384, 40, 640, 640), "full": (0, 0, VW, VH), "sel": (100, 100, 640, 360)}

CURSOR = """
addEventListener('DOMContentLoaded', () => {
  const c = document.createElement('div');
  c.id = '__cur';
  c.style.cssText = 'position:fixed;left:0;top:0;width:14px;height:21px;z-index:2147483647;pointer-events:none;transform:translate(-100px,-100px)';
  c.innerHTML = '<svg width="14" height="21" viewBox="0 0 14 21"><path d="M1 1v16l4-4 3 7 2.5-1-3-6.5h5.5z" fill="#fff" stroke="#000" stroke-width="1.2" stroke-linejoin="round"/></svg>';
  document.documentElement.appendChild(c);
  const mv = (e) => { c.style.transform = `translate(${e.clientX}px,${e.clientY}px)`; };
  addEventListener('pointermove', mv, true); addEventListener('mousemove', mv, true); addEventListener('dragover', mv, true);
});
// 页面自己收到输入的时刻（墙钟秒，和 screencast 帧的时间戳、Python 的 time.time() 同一把尺；
// 不用 performance.timeOrigin：它和墙钟能差出上百毫秒）：动作标记按它校正，消掉 Python 发指令到页面收到之间的延迟
window.__ev = [];
for (const t of ['pointerdown', 'pointerup', 'keydown'])
  addEventListener(t, (e) => __ev.push([(Date.now() - (performance.now() - e.timeStamp)) / 1000, t, e.button ?? -1, e.key || '']), true);
"""
# 动作标记 → 页面里对应的第一个输入事件（标记之后 1 秒内）。click 之后另记一个 up（页面收到松手的时刻，展开从这一刻起）。
# Windows 那边 M 'click' 紧挨着 SendInput 按下，M 'up' 紧挨着松开，两边这样才对得上
EV_MARK = {"click": ("pointerdown", 0), "down": ("pointerdown", 0), "rclick": ("pointerdown", 2), "dbl": ("pointerdown", 0),
           "release": ("pointerup", 0), "up": ("pointerup", 0), "open_skill": ("pointerup", 0),
           "esc": ("keydown", "Escape"), "enter": ("keydown", "Enter"),
           "moreDown": ("pointerdown", 0), "moreOpen": ("pointerup", 0), "againDown": ("pointerdown", 0), "moreClose": ("pointerup", 0)}


D1_EVENTS: dict[str, tuple[str, int | str]] = {k: ("pointerup", 0) for k in (
    "demo", "extend", "replace", "undo", "select_skill", "remove_skill", "history", "reopen", "star", "favorites", "read_fav",
)}
D1_EVENTS["slash"] = ("keydown", "/")
EV_MARK.update(D1_EVENTS)


def fix_marks(run, ev):
    used = set()
    for i, (t, s) in enumerate(run.marks):
        want = EV_MARK.get(s)
        if not want:
            continue
        typ, arg = want
        hit = next((j for j, e in enumerate(ev) if j not in used and e[1] == typ and t - 0.05 <= e[0] <= t + 1
                    and (e[3] == arg if isinstance(arg, str) else e[2] == arg)), None)
        if hit is None:
            if s in D1_EVENTS:
                raise RuntimeError(f"未观察到页面输入事件：{s}")
            continue
        used.add(hit)
        run.marks[i] = (ev[hit][0], s)
        if s == "click":   # 松手
            up = next((e for e in ev if e[1] == "pointerup" and e[0] >= ev[hit][0] and e[2] == 0), None)
            if up:
                run.marks.append((up[0], "up"))
    end = [m for m in run.marks if m[1] == "end"]   # end 留在最后（save 用最后一个标记当录制结束）
    run.marks[:] = sorted((m for m in run.marks if m[1] != "end"), key=lambda m: m[0]) + end


class Run:
    def __init__(self, page, cdp):
        self.page, self.cdp, self.frames, self.marks, self.t0 = page, cdp, [], [], None
        self.mx, self.my = 0, 0
        self.answer = ""  # s34 重新打开后核对同一条历史回答
        self.target: Locator | None = None  # D2：准备就绪的真实可见控件

    def now(self):
        return time.time()

    def mark(self, s):
        self.marks.append((self.now(), s))

    async def on_frame(self, p):
        self.frames.append((p["metadata"]["timestamp"], p["data"]))
        try:
            await self.cdp.send("Page.screencastFrameAck", {"sessionId": p["sessionId"]})
        except Exception:
            pass

    async def move(self, x, y):
        self.mx, self.my = x, y
        await self.page.mouse.move(x, y)

    async def glide(self, x0, y0, x1, y1, ms):
        n = max(1, ms // 15)
        for i in range(1, n + 1):
            k = i / n; e = 1 - (1 - k) ** 2
            await self.move(x0 + (x1 - x0) * e, y0 + (y1 - y0) * e)
            await asyncio.sleep(0.015)

    async def click(self, x, y, button="left"):
        await self.move(x, y); await asyncio.sleep(0.12)
        await self.page.mouse.down(button=button); await asyncio.sleep(0.09); await self.page.mouse.up(button=button)

    async def key(self, k):
        await self.page.keyboard.press(k)

    async def js_click(self, sel):
        await self.page.evaluate("(s) => document.querySelector(s).click()", sel)

    async def sleep(self, ms):
        await asyncio.sleep(ms / 1000)


async def ask(r, q):
    await r.click(BX, BY); await r.sleep(1400)
    await r.page.keyboard.type(q, delay=30); await r.sleep(300); await r.key("Enter")


# 场景：id, 标题, 区域, 收尾毫秒, 动作（async）。和 audit-windows.ps1 一一对应
async def s01(r): await r.move(120, 700)
async def s02(r):
    import math
    await r.move(BX - 150, BY); r.mark("circle")
    for i in range(61):
        a = math.pi * 2 * i / 60 + math.pi
        await r.move(BX + 140 * math.cos(a), BY + 140 * math.sin(a)); await r.sleep(30)
    r.mark("onto"); await r.glide(BX - 140, BY, BX, BY, 400)
async def s03(r):
    await r.move(BX, BY); await r.sleep(100); r.mark("click")
    await r.page.mouse.down(); await r.sleep(90); await r.page.mouse.up()
async def s04(r): r.mark("esc"); await r.key("Escape")
async def s05(r):
    await r.move(BX, BY); await r.sleep(150); r.mark("down"); await r.page.mouse.down(); await r.sleep(60)
    await r.glide(BX, BY, 700, 400, 300); r.mark("fling")
    await r.glide(700, 400, 780, 330, 150); await r.glide(780, 330, 720, 380, 150)
    await r.sleep(120); r.mark("release"); await r.page.mouse.up()
async def ball(r):
    b = await r.page.evaluate("(() => { const q = document.querySelector('#orb').getBoundingClientRect(); return [q.left + q.width / 2, q.top + q.height / 2]; })()")
    return b
async def s06(r):
    bx, by = await ball(r)
    await r.move(bx, by); await r.sleep(150); r.mark("down"); await r.page.mouse.down(); await r.sleep(60)
    await r.glide(bx, by, VW - 8, by, 450); await r.sleep(100); r.mark("release"); await r.page.mouse.up()
async def s07(r):
    bx, by = await ball(r)
    await r.move(VW - 200, by); await r.sleep(300); r.mark("onto"); await r.glide(VW - 200, by, VW - 12, by, 300)
    await r.sleep(1500); r.mark("leave"); await r.glide(VW - 12, by, VW - 220, by, 300)
async def s08(r): r.mark("rclick"); await r.click(BX, BY, "right")
async def s09(r):
    await r.move(BX, BY); await r.sleep(150); r.mark("down"); await r.page.mouse.down(); await r.sleep(2500); r.mark("up"); await r.page.mouse.up()
async def s10(r): r.mark("down"); await r.js_click("#feedBtn")   # 原型的演示：文件卡从左下飞来（网页里没法真的拖系统文件）
async def s11(r):
    await r.click(BX, BY, "right"); await r.sleep(900)
    r.mark("sleep"); await r.js_click("#menu [data-act=sleep]"); await r.move(120, 700); await r.sleep(3000)
    r.mark("wake"); await r.glide(120, 700, BX, BY, 600)
async def s12(r): await ask(r, "hello"); r.mark("sent")
async def s13(r):   # 原型收起状态下的「思考 → 完成」用状态预览按钮（和程序的时间线对齐：收起后约 4.7 秒吐完）
    r.mark("collapsed"); await r.js_click("#btns [data-s=think]"); await r.sleep(4700); await r.js_click("#btns [data-s=done]")
async def s15(r): r.mark("sent"); await r.js_click("#apprBtn")
async def s15b(r): r.mark("esc"); await r.key("Escape")
async def s16(r): r.mark("sent"); await r.js_click("#teamBtn")
async def s16b(r): r.mark("esc"); await r.key("Escape"); await r.js_click("#btns [data-s=work]")   # 原型：工作中 4 秒 → 完成
async def s17(r): await r.move(BX - 200, BY); await r.sleep(200); r.mark("onto"); await r.glide(BX - 200, BY, BX, BY, 300)
async def s18(r):   # 和 audit-windows.ps1 一样：打开选区 → 拖框（250,200）→（650,480）
    await r.move(300, 300); await r.js_click("#shotBtn"); await r.sleep(50)
    # 原型先弹 macOS 的屏幕录制权限说明（Windows 无需授权，程序不弹）：直接「已开启，继续」
    await r.page.evaluate("document.querySelector('.x-grab-gate .x-pri')?.click()"); r.mark("key"); await r.sleep(1500)
    await r.move(250, 200); await r.sleep(150); r.mark("down"); await r.page.mouse.down()
    await r.glide(250, 200, 650, 480, 450); await r.sleep(80); await r.page.mouse.up(); r.mark("up")
async def s18b(r): r.mark("ask"); await r.key("Enter")   # 焦点在「问问它」上：回车 = 点它
async def s19(r):
    await r.js_click("#shareBtn"); await r.sleep(1200)
    r.mark("pick"); await r.js_click(".x-scp [data-b=screen]"); await r.move(120, 700)   # 原型模拟 macOS 系统选择器「共享整个屏幕」
    await r.sleep(600); r.mark("fold")
async def s20(r): await r.click(BX, BY, "right"); await r.sleep(900); r.mark("enter"); await r.js_click("#menu [data-act=routines]")
async def s21(r):
    await r.js_click("#chatBtn"); await r.sleep(1200); await r.js_click("#chatMore"); await r.sleep(400)
    r.mark("enter"); await r.js_click("#chatMoreDd [data-cm=ho]")
async def s22(r):
    p = await r.page.evaluate("(() => { const li = document.querySelector('#appWin li'); const q = li.getBoundingClientRect(); return [q.left + 30, q.top + q.height / 2]; })()")
    await r.move(*p); await r.sleep(200); r.mark("dbl"); await r.page.mouse.dblclick(*p)
async def s23(r): r.mark("open"); await r.js_click("#setBtn")
async def s24(r): await r.click(BX, BY, "right"); await r.sleep(900); r.mark("enter"); await r.js_click("#menu [data-act=skills]")


async def s29(r):
    # 原型自行流完预设短回复再量按钮（没有 Windows 假模型的 2 秒首字等待）。
    # 保留原型三项 pin/tmp/ho；不注入菜单，也不让 locator 自动重定位或重试点击。
    await ask(r, "slow please"); r.mark("sent"); await r.sleep(1900)
    btn = r.page.locator("#chatMore")
    box = await btn.bounding_box()
    if not box:
        raise RuntimeError("未找到短卡片标题「⋯」")
    x, y = round(box["x"] + box["width"] / 2), round(box["y"] + box["height"] / 2)
    await r.move(x, y); await r.sleep(150)
    for down, up, expanded in [("moreDown", "moreOpen", "true"), ("againDown", "moreClose", "false")]:
        if not await btn.evaluate("(b, [x, y]) => b.contains(document.elementFromPoint(x, y))", [x, y]):
            raise RuntimeError(f"{down} 原位 ({x},{y}) 未命中 #chatMore")
        r.mark(f"hit:{down} ({x},{y}) #chatMore")
        r.mark(down); await r.page.mouse.down(); await r.sleep(90)
        r.mark(up); await r.page.mouse.up()
        await r.sleep(520 if expanded == "true" else 200)
        if await btn.get_attribute("aria-expanded") != expanded:
            raise RuntimeError(f"{up} 后 #chatMore 状态不符")


# D2：预备步骤仍走可见控件，但不录等待菜单、滚动和假回复的时间；每条都从新页面开始。
D2_NAME = "D2 Audit Skill"


async def d2_menu(r, item):
    await r.click(BX, BY, "right")
    return r.page.locator(f"#menu.on [data-act={item}]")


async def prep_s25(r):
    return await d2_menu(r, "skills")


async def prep_s26(r):
    await (await d2_menu(r, "settings")).click(timeout=5000)
    await r.page.locator("#scrim.on [data-tab=agents]").click(timeout=5000)
    await r.page.locator('#agList [data-ag="lead"]').click(timeout=5000)
    return r.page.locator("#paneAgEd .x-agx").filter(has_text="技能库 ›")


async def prep_s27(r):
    # 原型只有至少两个模拟工具步骤的回复才提供「存为技能」；真机沿用仓内假模型。
    await r.click(BX, BY)
    await r.page.locator("#ask").fill("搜索并总结 PDF", timeout=5000)
    await r.key("Enter")
    await r.page.locator("#msgs .x-skb").click(timeout=12000)
    await r.page.locator("#skName").fill(D2_NAME, timeout=5000)
    return r.page.locator("#skSave")


async def prep_s28(r):
    await (await d2_menu(r, "routines")).click(timeout=5000)
    return r.page.locator("#tasks .x-lbgo")


async def d2_open(r, expected="周报写法"):
    assert r.target is not None
    r.mark("open_skill")
    await r.target.click(timeout=1500)
    await r.sleep(950)
    await r.page.locator("#lbScrim.on #lbRight").get_by_role("heading", name=expected, exact=True).wait_for(timeout=1500)
    await r.page.wait_for_function("getComputedStyle(document.querySelector('#lbScrim .x-win')).opacity === '1'", timeout=1500)
    r.mark("steady")


async def s25(r):
    await d2_open(r)
    await r.sleep(225)
    r.mark("esc"); await r.key("Escape")
    await r.sleep(800)
    await r.page.wait_for_function("!document.querySelector('#lbScrim').classList.contains('on') && getComputedStyle(document.querySelector('#lbScrim')).opacity === '0'", timeout=1500)
    r.mark("hidden")


async def s27(r):
    await d2_open(r, D2_NAME)


# D1：只走页面已有的入口。s34b 随 s34 补录，不能因 Windows 缺收藏而丢掉历史对拍。
D1_QUERY = "d1 history"


async def prep_s31(r):
    return r.page.locator("#budgetBtn")


async def s31(r):
    r.mark("demo"); await r.target.click(timeout=2000)
    # 预览在对话外，鼠标按下会同时收起对话；用真实按钮的键盘操作收回预览。
    toggle = r.page.locator('#pnlTog[aria-expanded="true"]')
    await expect(toggle).to_be_visible()
    await toggle.press("Enter", timeout=2000)
    await expect(r.page.locator("#pnlPill")).to_be_visible()
    card = r.page.get_by_role("group", name="预算已用完", exact=True)
    more = card.get_by_role("button", name="再给 2万", exact=True)
    await more.wait_for(timeout=15000)
    r.mark("paused")
    await expect(card.locator(".x-apd")).to_have_text("已用 5.0万 / 5万 tokens，已暂停")
    await expect(card.get_by_role("button", name="停止", exact=True)).to_be_enabled()
    await r.sleep(550)
    r.mark("extend"); await more.click(timeout=2000)
    await expect(card.locator(".x-apn")).to_have_text("上限加到 7万 tokens，继续")
    await expect(more).to_be_disabled()
    await expect(card.locator(".x-apn")).to_be_in_viewport()
    r.mark("continued")
    await r.sleep(650)


async def prep_s32(r):
    # 只改原型自己的示例备忘录。拖选首行一段（>=2 字），原型按整行提供改写。
    line = r.page.locator("#appWin li").first
    box = await line.bounding_box(timeout=3000)
    if not box:
        raise RuntimeError("没有可见的备忘录首行")
    x, y = box["x"] + 3, box["y"] + box["height"] / 2
    await r.move(x, y); await r.page.mouse.down()
    await r.glide(x, y, x + 55, y, 300); await r.page.mouse.up()
    await r.page.locator('#selBar.on [data-a="rew"]').click(timeout=3000)
    return r.page.locator("#msgs .x-sel-alt").get_by_role("button", name="替换原文", exact=True).first


async def s32(r):
    line = r.page.locator("#appWin li").first
    original = await line.inner_text()
    replacement = await r.target.locator("..").locator("span").inner_text()
    if original == replacement:
        raise RuntimeError("改写未产生不同的文本")
    r.mark("replace"); await r.target.click(timeout=2000)
    toast = r.page.locator("#undoToast.on")
    await expect(line).to_have_text(replacement)
    await expect(toast.locator("#undoMsg")).to_have_text("已替换原文")
    await r.sleep(550); r.mark("bar")
    r.mark("undo"); await toast.locator("#undoBtn").click(timeout=2000)
    await expect(line).to_have_text(original)
    await expect(toast.locator("#undoMsg")).to_have_text("已撤销")
    await expect(toast.locator("#undoBtn")).to_be_hidden()
    await r.sleep(450); r.mark("restored")


async def prep_s33(r):
    await r.click(BX, BY); await r.sleep(1400)
    # 原型 expand() 在 750ms 后自然聚焦；胶囊持续形变，不能等 #ask 的位置静止。
    box = r.page.locator("#orb.open #ask")
    await expect(box).to_be_visible()
    await expect(box).to_be_focused()
    await expect(box).to_have_value("")
    return box


async def s33(r):
    await expect(r.target).to_be_focused()
    r.mark("slash"); await r.key("/")
    option = r.page.locator('#slash [role="option"]').filter(has_text="周报写法")
    await expect(option).to_be_visible()
    await r.sleep(450); r.mark("options")
    r.mark("select_skill"); await option.click(timeout=2000)
    remove = r.page.get_by_role("button", name="移除技能「周报写法」", exact=True)
    await expect(remove).to_be_visible()
    await expect(r.page.locator("#slash")).to_be_hidden()
    await expect(r.target).to_have_value("")
    await r.sleep(450); r.mark("pill")
    # × 也随胶囊运动。像 s29 那样核对实测中心的命中，再用鼠标按下、松手。
    box = await remove.bounding_box(timeout=2000)
    if not box:
        raise RuntimeError("没有可见的周报写法移除按钮")
    x, y = round(box["x"] + box["width"] / 2), round(box["y"] + box["height"] / 2)
    await r.move(x, y); await r.sleep(120)
    if not await remove.evaluate("(b, [x, y]) => !b.disabled && b.contains(document.elementFromPoint(x, y))", [x, y]):
        raise RuntimeError(f"移除技能落点 ({x},{y}) 未命中周报写法的 ×")
    await r.page.mouse.down(); await r.sleep(90)
    r.mark("remove_skill"); await r.page.mouse.up()
    await expect(r.page.locator(".x-skpill")).to_be_hidden()
    await expect(r.target).to_have_attribute("aria-label", "输入问题")
    await r.sleep(450); r.mark("removed")


async def d1_answer(r):
    await ask(r, D1_QUERY)
    await r.page.locator("#msgs .x-mm").wait_for(timeout=8000)
    await expect(r.page.locator("#chatTitle")).to_have_text(D1_QUERY)


async def prep_s34(r):
    await d1_answer(r)
    r.answer = await r.page.locator("#msgs .x-ma").inner_text()
    await r.page.locator("#chatNew").click(timeout=3000)
    await expect(r.page.locator("#msgs .x-empty")).to_be_visible()
    await r.sleep(1800)  # 避开「已存入历史记录」提示
    return r.page.locator("#chatHist")


async def s34(r):
    r.mark("history"); await r.target.click(timeout=2000)
    title = r.page.locator("#hist.on #histList .x-hr b").get_by_text(D1_QUERY, exact=True)
    await expect(title).to_be_visible()
    await r.sleep(500); r.mark("listed")
    r.mark("reopen"); await title.click(timeout=2000)
    await expect(r.page.locator("#chatTitle")).to_have_text(D1_QUERY)
    await expect(r.page.locator("#msgs .x-ma")).to_have_text(r.answer)
    await r.sleep(500); r.mark("restored")


async def prep_s34b(r):
    await d1_answer(r)
    await r.page.locator("#msgs .x-ma").hover(timeout=2000)
    return r.page.locator('#msgs [data-f="star"][aria-pressed="false"]')


async def s34b(r):
    answer = await r.page.locator("#msgs .x-ma").inner_text()
    r.mark("star"); await r.target.click(timeout=2000)
    await expect(r.page.locator('#msgs [data-f="star"]')).to_have_attribute("aria-pressed", "true")
    await r.sleep(600); r.mark("starred")
    r.mark("history"); await r.page.locator("#chatHist").click(timeout=2000)
    tab = r.page.locator('#hist.on [data-fv="fav"]')
    await expect(tab).to_be_visible(); await r.sleep(450)
    r.mark("favorites"); await tab.click(timeout=2000)
    await expect(tab).to_have_attribute("aria-selected", "true")
    source = r.page.locator("#histList .x-fvh").get_by_text(f"来自「{D1_QUERY}」", exact=True)
    await expect(source).to_be_visible()
    await r.sleep(450); r.mark("listed")
    r.mark("read_fav"); await source.click(timeout=2000)
    await expect(r.page.locator("#favRo")).to_be_visible()
    await expect(r.page.locator("#favRoTxt")).to_have_text(answer)
    await r.sleep(450); r.mark("readonly")


D1_PREP = {"s31": prep_s31, "s32": prep_s32, "s33": prep_s33, "s34": prep_s34, "s34b": prep_s34b}
D2_PREP = {"s25": prep_s25, "s26": prep_s26, "s27": prep_s27, "s28": prep_s28}
SCENES = [
    ("s01_待机呼吸", "orb", 3000, s01, False), ("s02_悬停眼睛跟随", "orb", 1200, s02, False),
    ("s03_点击展开", "wide", 1800, s03, False), ("s04_收起倒放", "wide", 1400, s04, True),
    ("s05_拖动拉伸落定", "drag", 1500, s05, False), ("s06_贴边吸附", "drag", 1500, s06, True), ("s07_悬停剥离", "orb", 1300, s07, True),
    ("s08_右键菜单", "wide", 1600, s08, False), ("s09_长按说话", "wide", 1500, s09, False), ("s10_拖文件吞一口", "full", 2500, s10, False),
    ("s11_睡眠与唤醒", "orb", 1500, s11, False), ("s12_对话卡片回答", "wide", 3500, s12, False), ("s13_思考到完成", "orb", 2000, s13, False),
    ("s15_等确认_卡片", "wide", 3000, s15, False), ("s15b_等确认_小球", "orb", 3000, s15b, True),
    ("s16_多Agent卡", "wide", 4500, s16, False), ("s16b_工作与进度环", "orb", 9000, s16b, True),
    ("s17_悬停入口", "wide", 2500, s17, False), ("s18_截屏提问", "full", 900, s18, False), ("s18b_截屏飞行", "full", 3500, s18b, True), ("s19_共享屏幕弧", "orb", 3500, s19, False),
    ("s20_定时任务", "wide", 2500, s20, False), ("s21_交给终端", "wide", 3000, s21, False), ("s22_划词工具栏", "sel", 1800, s22, False),
    ("s23_设置窗口打开", "full", 2500, s23, False), ("s24_技能库", "full", 2500, s24, False),
    ("s29_短卡片更多菜单", "wide", 350, s29, False),
    ("s25_技能库预建与Esc关闭", "full", 225, s25, False), ("s26_设置入口开技能库", "full", 225, d2_open, False),
    ("s27_回答存为技能后开库", "full", 225, s27, False), ("s28_任务入口开技能库", "full", 225, d2_open, False),
    ("s31_超出预算卡", "full", 300, s31, False), ("s32_替换原文撤销条", "full", 300, s32, False),
    ("s33_斜杠技能药丸", "full", 300, s33, False), ("s34_历史记录", "full", 300, s34, False),
    ("s34b_回答收藏与只读卡", "full", 300, s34b, False),
]


async def main():
    out = sys.argv[1]; only = [s for s in (sys.argv[2] if len(sys.argv) > 2 else "").split(",") if s]
    os.makedirs(out, exist_ok=True)
    # 用本地 http 服务打开原型：file:// 下壁纸画进 canvas 会污染画布，折射读不到像素，玻璃退回纯色深蓝，和 J 看的托管版不一样
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from local_http import serve
    with serve(os.path.join(ROOT, "design-reference")) as base:
        await record(out, only, base + "/index.html")


def selected(key, sid, only):
    if key in D1_PREP:
        return key in only or (key == "s34b" and "s34" in only)
    return any(sid.startswith(o) for o in only) if only else key not in D2_PREP


async def record(out, only, url):
    async with async_playwright() as p:
        args = ["--disable-gpu-vsync"]
        if set(only) & D1_PREP.keys():
            if set(only) - D1_PREP.keys():
                raise ValueError("D1 请单独调度 s31,s32,s33,s34")
            # 原型含外部字体和 preconnect；D1 只允许本次 HTTP 原型源。
            args += ["--disable-background-networking", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"]
        b = await p.chromium.launch(args=args)
        page: Page | None = None
        cdp: CDPSession | None = None
        for sid, reg, tail, act, cont in SCENES:
            key = sid.split("_")[0]
            if not selected(key, sid, only):
                continue
            prep = D2_PREP.get(key) or D1_PREP.get(key)
            if not cont or page is None:
                if page is not None:
                    await page.context.close()
                ctx = await b.new_context(viewport={"width": VW, "height": VH}, device_scale_factor=1)
                if key in D1_PREP:
                    origin = url.rsplit("/", 1)[0] + "/"
                    await ctx.route("**/*", lambda route: route.continue_() if route.request.url.startswith(origin) else route.abort())
                await ctx.add_init_script(CURSOR)
                page = await ctx.new_page()
                await page.goto(url); await page.wait_for_timeout(1800)
                if key in D1_PREP:
                    if key != "s31":  # s31 从展开的预览面板点「超出预算」，随后收起
                        await page.locator("#pnlTog").click(timeout=5000)
                else:
                    await page.evaluate("document.getElementById('pnlTog').click()")   # 收起状态预览
                await page.mouse.move(120, 700); await page.wait_for_timeout(800)
                cdp = await ctx.new_cdp_session(page)
            if cdp is None or page is None:
                raise RuntimeError(f"{sid} 没有可用的 CDP 录制会话")
            run = Run(page, cdp)
            err = None
            if prep:
                try:
                    if key in D1_PREP:
                        await page.wait_for_function("document.querySelector('#wall').naturalWidth > 0", timeout=5000)
                    target = await asyncio.wait_for(prep(run), 30)
                    if key != "s33":  # s33 从自然聚焦的输入框直接按 /，不滚动或悬停胶囊
                        await target.scroll_into_view_if_needed(timeout=5000)
                        await target.hover(timeout=5000)
                    run.target = target
                except Exception as e:
                    err = f"准备实际入口失败：{type(e).__name__} {e}"[:300]
            cdp.on("Page.screencastFrame", run.on_frame)
            await cdp.send("Page.startScreencast", {"format": "jpeg", "quality": 92, "maxWidth": VW, "maxHeight": VH, "everyNthFrame": 1})
            await asyncio.sleep(0.3); run.mark("start")
            print("…", sid, flush=True)
            if not err:
                try:
                    await asyncio.wait_for(act(run), 30)
                except Exception as e:  # 原型里没有这个入口、超时等
                    err = str(e)[:300] or (type(e).__name__ if prep else "")
                    if not prep:
                        print("  动作出错", sid, err)
            if prep and err:
                print("  动作出错", sid, err)
            await asyncio.sleep(tail / 1000); run.mark("end")
            try:
                fix_marks(run, await page.evaluate("window.__ev.splice(0)"))
            except Exception as e:
                if key in D1_PREP and not err:
                    err = f"标记没校正：{e}"[:300]
                print("  标记没校正", sid, str(e)[:120])
            await cdp.send("Page.stopScreencast")
            await asyncio.sleep(0.2)
            cdp.remove_listener("Page.screencastFrame", run.on_frame)
            n = save(run, os.path.join(out, sid), sid, REG[reg], err)
            if sid.startswith("s23") and not err:   # 设置各页的静止截图
                tabs = await page.evaluate("[...document.querySelectorAll('.x-tabs [data-tab]')].map(b => b.dataset.tab)")
                os.makedirs(os.path.join(out, "shots"), exist_ok=True)
                await page.screenshot(path=os.path.join(out, "shots", "s23_设置_0.png"))
                for i, t in enumerate(tabs):
                    await page.evaluate("(t) => document.querySelector(`.x-tabs [data-tab=${t}]`).click()", t); await page.wait_for_timeout(700)
                    await page.screenshot(path=os.path.join(out, "shots", f"s23_设置_{i + 1}_{t}.png"))
            if sid.startswith("s24") and not err:   # 技能库：和 Windows 的 shots/ 一样，留列表和「+ 新建技能」两张静止截图
                os.makedirs(os.path.join(out, "shots"), exist_ok=True)
                await page.screenshot(path=os.path.join(out, "shots", "s24_技能库.png"))
                await page.evaluate("document.getElementById('lbNew').click()"); await page.wait_for_timeout(700)
                await page.screenshot(path=os.path.join(out, "shots", "s24_技能库_新建.png"))
            print("ok", sid, n, "帧", err or "", flush=True)
        await b.close()


def save(run, d, sid, reg, err):
    """按 30 帧/秒重采样：每个时间点取那一刻最新的 screencast 帧，裁出区域。"""
    os.makedirs(d, exist_ok=True)
    t0 = run.marks[0][0]; t1 = run.marks[-1][0]
    fr = sorted(run.frames, key=lambda f: f[0])
    x, y, w, h = reg
    rows, i, j, cache = [], 0, -1, {}
    k = 0
    t = t0
    while t <= t1 + 1e-6:
        while j + 1 < len(fr) and fr[j + 1][0] <= t: j += 1
        src = max(j, 0) if fr else None
        if src is None: break
        if src not in cache:
            cache = {src: Image.open(io.BytesIO(base64.b64decode(fr[src][1]))).convert("RGB")}
        im = cache[src]
        if im.size != (VW, VH): im = im.resize((VW, VH))
        im.crop((x, y, x + w, y + h)).save(os.path.join(d, f"f_{k:04d}.jpg"), quality=92)
        rows.append(f"{k}\t{round((t - t0) * 1000)}\t0\t0")
        k += 1; t += 1 / 30
    open(os.path.join(d, "frames.tsv"), "w").write("\n".join(rows) + "\n")
    open(os.path.join(d, "marks.tsv"), "w", encoding="utf-8").write("".join(f"{round((tm - t0) * 1000)}\t{s}\n" for tm, s in run.marks))
    real = [f[0] for f in fr if t0 <= f[0] <= t1]
    json.dump({"id": sid, "region": list(reg), "frames": k, "ms": round((t1 - t0) * 1000), "screencast_frames": len(real),
               "screencast_fps": round(len(real) / max(t1 - t0, 1e-3), 1), "error": err}, open(os.path.join(d, "meta.json"), "w"), ensure_ascii=False)
    return k


if __name__ == "__main__":
    asyncio.run(main())
