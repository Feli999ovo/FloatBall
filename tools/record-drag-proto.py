"""在原型（design-reference/index.html）里做和 tools/record-drag-windows.ps1 一模一样的两段手势，录成帧序列，好逐帧对比。

用法：python3 tools/record-drag-proto.py <输出目录>

为什么不直接用 Playwright 挪鼠标、screencast 录：原型的弹簧是按帧写的（60Hz 下调的参数），慢机器上（沙箱、CI）
一帧要 30–50ms，弹簧在真实时间里就慢了一半；Playwright 每挪一次鼠标也要几十毫秒，「13ms 一步」会变成「40ms 一步」，
录出来的速度和拉伸都不是原型在普通 60Hz 屏上的样子。所以这里用虚拟时钟一帧一帧推进：
- 页面里的 performance.now / Date.now / setTimeout / requestAnimationFrame 换成虚拟时钟，每帧前进 1000/60 ms；
- CSS 动画和过渡（呼吸、贴边裁切过渡、滑出过渡、剥离挤压）全部暂停，每帧按虚拟时间设 currentTime；
- 光标计划（毫秒、动作、x、y）与 Windows 脚本逐点相同，按虚拟时间派发 PointerEvent：同一帧里的多次挪动合成一次
  （浏览器的 pointermove 也是按帧合并的），按下后 setPointerCapture 让后续事件都给小球，进出小球时补 pointerenter/leave；
- 每 1/60 秒（Windows 录制的目标帧率；它截不过来时帧间隔不均，tools/measure-drag.py 按毫秒对齐）截一帧，裁同一块区域。
视口 1024×768、1 倍像素（和 GitHub windows-latest 的桌面一样大）；原型用 tools/local_http 起的 http 服务打开
（file:// 下壁纸画进 canvas 会污染画布，玻璃退成纯深蓝）。
输出：<out>/f000.png… + frames.csv + probe.csv（每个虚拟帧玻璃的 scaleX/scaleY 和小球位置）；<out>/dock/ 同样的贴边段。
"""
import asyncio, os, re, sys
from playwright.async_api import async_playwright

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
VW, VH = 1024, 768
FRAME = 1000 / 60
FPS = 60  # 截帧频率

VCLOCK = r"""
(() => {
  const realNow = performance.now.bind(performance), realDate = Date.now;
  const oRAF = window.requestAnimationFrame.bind(window), oST = window.setTimeout.bind(window), oCT = window.clearTimeout.bind(window);
  let on = false, vnow = 0, dateOff = 0, raf = [], rid = 0, timers = new Map(), tid = 1e7, cap = null, down = false, inOrb = false, mx = 0, my = 0;
  performance.now = () => (on ? vnow : realNow());
  Date.now = () => (on ? Math.round(vnow + dateOff) : realDate());
  window.requestAnimationFrame = (f) => { if (!on) return oRAF(f); raf.push([++rid, f]); return rid; };
  const oCAF = window.cancelAnimationFrame.bind(window);
  window.cancelAnimationFrame = (i) => { raf = raf.filter((r) => r[0] !== i); oCAF(i); };
  window.setTimeout = (f, ms, ...a) => { if (!on) return oST(f, ms, ...a); const i = ++tid; timers.set(i, [vnow + (+ms || 0), f, a]); return i; };
  window.clearTimeout = (i) => { if (timers.has(i)) timers.delete(i); else oCT(i); };
  Element.prototype.setPointerCapture = function () { cap = this; };
  Element.prototype.releasePointerCapture = function () { cap = null; };
  Element.prototype.hasPointerCapture = function () { return cap === this; };
  const orb = () => document.getElementById("orb");
  function anims() {
    for (const a of document.getAnimations()) {
      if (a.__v === undefined) { a.__v = vnow - (a.currentTime || 0); a.pause(); }
      a.currentTime = Math.max(0, vnow - a.__v);
    }
  }
  function fire(type, x, y) {
    mx = x; my = y;
    const under = document.elementFromPoint(x, y) || document.body;
    const t = cap && type !== "pointerdown" ? cap : under;
    const init = { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, screenX: x, screenY: y, pointerId: 1, pointerType: "mouse", isPrimary: true, button: type === "pointermove" ? -1 : 0, buttons: down ? 1 : 0 };
    t.dispatchEvent(new PointerEvent(type, init));
    if (type === "pointerup") cap = null;
    boundary();
  }
  function boundary() {
    const o = orb(), el = document.elementFromPoint(mx, my), now = !!(o && ((cap && cap === o) || (el && o.contains(el))));
    if (now !== inOrb) {
      inOrb = now;
      o.dispatchEvent(new PointerEvent(now ? "pointerenter" : "pointerleave", { bubbles: false, clientX: mx, clientY: my, pointerId: 1, pointerType: "mouse", isPrimary: true }));
    }
  }
  window.__vt = {
    start() { on = true; vnow = realNow(); dateOff = realDate() - vnow; return vnow; },
    // 推进一帧：到点的定时器 → 输入事件（同帧的挪动合成一次）→ 动画帧回调 → CSS 动画
    step(events) {
      vnow += 1000 / 60;
      for (const [i, [t, f, a]] of [...timers].sort((p, q) => p[1][0] - q[1][0])) if (t <= vnow) { timers.delete(i); try { f(...a); } catch (e) {} }
      let mv = null;
      for (const [a, x, y] of events) {
        if (a === 0) { mv = [x, y]; continue; }
        if (mv) { fire("pointermove", mv[0], mv[1]); mv = null; }
        if (a === 1) { fire("pointermove", x, y); down = true; fire("pointerdown", x, y); }
        else { fire("pointermove", x, y); down = false; fire("pointerup", x, y); }
      }
      if (mv) fire("pointermove", mv[0], mv[1]);
      else boundary(); // 小球自己滑到光标下面 / 离开光标
      const q = raf; raf = [];
      for (const [, f] of q) { try { f(vnow); } catch (e) {} }
      anims();
      const g = document.querySelector("#orb .x-glass"), o = orb(), r = o.getBoundingClientRect();
      return [vnow, g ? g.style.transform : "", r.left, r.top, r.width, o.className, o.dataset.edge || ""];
    },
  };
})();
"""


def scale_of(tr):
    """从原型玻璃的 transform 里读出总的 scaleX / scaleY（落定晃动 × 速度拉伸 × 戳一下，戳一下这里恒为 1）"""
    sx = sy = 1.0
    w = re.match(r"translate\(([-\d.]+)px, ?0px\) scale\(([-\d.e]+), ?([-\d.e]+)\)", tr)
    if w:
        sx *= float(w.group(2)); sy *= float(w.group(3))
    m = re.search(r"rotate\(([-\d.e]+)rad\) scale\(([-\d.e]+), ?([-\d.e]+)\) rotate", tr)
    if m:
        sx *= float(m.group(2)); sy *= float(m.group(3))
    return sx, sy


async def record(page, plan, total_ms, region, d, prefix):
    """plan: [(毫秒, 动作 0 挪 / 1 按下 / 2 松开, x, y)]；按虚拟时钟一帧一帧推进，每 1/FPS 秒截一帧"""
    os.makedirs(d, exist_ok=True)
    await page.evaluate("window.__vt.start()")
    k, shot, done, rows, probe = 0, 0, 0, [], []
    while True:
        t = (k + 1) * FRAME
        if t > total_ms + 1:
            break
        evs = []
        while done < len(plan) and plan[done][0] <= t:
            evs.append([plan[done][1], plan[done][2], plan[done][3]])
            done += 1
        r = await page.evaluate("(e) => window.__vt.step(e)", evs)
        sx, sy = scale_of(r[1])
        probe.append(f"{t - FRAME:.1f},{r[2]:.1f},{r[3]:.1f},{sx:.4f},{sy:.4f},{r[6]},{r[5]}")
        # 截帧时刻：0, 17, 33… 毫秒（和 Windows 录制同一时间轴）；取该时刻已经画好的那一帧
        while region and shot * 1000 / FPS <= t - FRAME + 1e-6:
            x, y, w, h = region
            await page.screenshot(path=os.path.join(d, f"{prefix}{shot:03d}.png"), clip={"x": x, "y": y, "width": w, "height": h})
            ev = max([i for i, p in enumerate(plan) if p[0] <= t - FRAME] or [-1])
            rows.append(f"{shot},{round(shot * 1000 / FPS)},{ev},{sx:.4f},{sy:.4f}")
            shot += 1
        k += 1
    open(os.path.join(d, "frames.csv"), "w").write("frame,ms,ev,scale_x,scale_y\n" + "\n".join(rows) + "\n")
    open(os.path.join(d, "probe.csv"), "w").write("ms,orb_left,orb_top,scale_x,scale_y,edge,class\n" + "\n".join(probe) + "\n")
    return shot


async def main():
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from local_http import serve

    with serve(os.path.join(ROOT, "design-reference")) as base:
        async with async_playwright() as p:
            b = await p.chromium.launch()
            ctx = await b.new_context(viewport={"width": VW, "height": VH}, device_scale_factor=1)
            await ctx.add_init_script(VCLOCK)
            page = await ctx.new_page()
            await page.goto(base + "/index.html")
            await page.wait_for_timeout(1800)
            await page.evaluate("document.getElementById('pnlTog').click()")  # 收起状态预览，免得挡住
            await page.wait_for_timeout(800)

            # 先慢慢把小球挪到和 Windows 录制开始时同样的位置（球心 287,346），停稳
            c = await page.evaluate("(() => { const r = document.querySelector('#orb').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()")
            pre = [(0, 0, c[0], c[1]), (60, 1, c[0], c[1])]
            pre += [(140 + 16 * i, 0, c[0] + (287 - c[0]) * i / 60, c[1] + (346 - c[1]) * i / 60) for i in range(1, 61)]
            pre += [(140 + 16 * 60 + 200, 2, 287, 346), (1600, 0, 20, 20)]
            await record(page, pre, 3400, None, os.path.join(out, "_pre"), "p")

            # 一、甩：和 record-drag-windows.ps1 的 Record(…, x0=307, y0=346, dx=400, n=20, stepMs=13, downAt=200) 逐点相同，
            # 区域也相同（窗口左边 −80、上边 −70，宽 696、高 236）
            x0, y0, n, step, dn = 307, 346, 20, 13, 200
            plan = [(0, 0, x0, y0), (dn, 1, x0, y0)] + [(dn + 80 + i * step, 2 if i == n else 0, x0 + 400 * i // n, y0) for i in range(1, n + 1)]
            k1 = await record(page, plan, 2200, (159, 228, 696, 236), out, "f")

            # 二、贴边 → 移开 → 移到贴边的球上 → 350ms 后移开：和 Windows 脚本第二段的计划逐点相同（球心 687,346，屏宽 1024）
            gx, gy, SW = 687, 346, VW
            ex = SW - 60
            plan2 = [(0, 0, gx, gy), (150, 1, gx, gy)] + [(230 + 15 * i, 0, int(gx + (ex - gx) * i / 20), gy) for i in range(1, 21)]
            plan2 += [(560, 2, ex, gy), (900, 0, SW - 360, gy - 160)]
            plan2 += [(1610 + 15 * i, 0, round((SW - 360) + 330 * i / 6), round((gy - 160) + 160 * i / 6)) for i in range(1, 7)]  # 6 步滑到球上，1700ms 到
            plan2 += [(2050, 0, SW - 360, gy - 160)]
            k2 = await record(page, plan2, 3200, (SW - 320, max(0, gy - 110), 320, 220), os.path.join(out, "dock"), "d")
            print(f"甩：{k1} 帧；贴边段：{k2} 帧")
            await b.close()
    import shutil
    shutil.rmtree(os.path.join(out, "_pre"), ignore_errors=True)


if __name__ == "__main__":
    asyncio.run(main())
