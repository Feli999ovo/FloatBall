import math
import re
from datetime import datetime, timedelta, timezone

from ui_support import check, enable_model

# 拖动弹性：速度拉伸、高光滞后、拖动中眼睛不看指针、松手后落定晃动（照原型 design-reference/index.html 的动画循环）。
# 真程序里由拖动线程发 orb-drag；这里按下 + 移过 4 像素开始拖动后，直接发一串匀速的步子（mock 也会把真实的 pointermove 换成步子）。

# 发 n 步，每步 (dx, dy) 逻辑像素、间隔 ms 毫秒
STEPS = """([dx, dy, ms, n]) => new Promise((r) => {
    let i = 0;
    const t = setInterval(() => {
        __emit('orb-drag', { dx, dy, dt: ms });
        if (++i >= n) { clearInterval(t); r(); }
    }, ms);
})"""

# .jelly 当前的变换矩阵 [a, b, c, d]；空 = 没有变换
MATRIX = """() => {
    const t = getComputedStyle(document.querySelector('#orb .jelly')).transform;
    if (!t || t === 'none') return null;
    const m = t.match(/matrix\\(([^)]+)\\)/);
    return m ? m[1].split(',').slice(0, 4).map(Number) : null;
}"""


async def start_drag(pg):
    await pg.mouse.move(48, 48)
    await pg.mouse.down()
    await pg.mouse.move(56, 48, steps=2)
    await pg.wait_for_timeout(30)


async def reset(pg, pos):
    await pg.evaluate(f"__mock.pos = {{x: {pos[0]}, y: {pos[1]}}}; __mock.dragStarted = false; __mock.dragEnded = 0")
    await pg.wait_for_function("!jellyState().wob && !jellyState().drag && Math.abs(jellyState().st) < 1e-3", timeout=3000)


async def test_default_orb_drag_unclipped(orb_page):
    pg, _, errs = orb_page
    await pg.evaluate("__mock.cfg.hover.on = false; __emit('config')")
    await reset(pg, (700, 400))
    await pg.mouse.move(60, 60)
    await pg.mouse.down()
    await pg.mouse.move(68, 60)
    await pg.wait_for_function('jellyState().drag')
    await pg.evaluate(STEPS, [80, 0, 16, 30])
    mx = await pg.evaluate(MATRIX)
    assert mx and abs(mx[0] - 1.28) < 0.01 and abs(mx[3] - 0.832) < 0.01, mx
    assert await pg.evaluate("""() => {
        const g = orb.querySelector('.glass').getBoundingClientRect(), r = orb.getBoundingClientRect();
        return g.left >= 0 && g.right <= innerWidth && __mock.pos.x + r.left + 48 === 768 &&
               __mock.pos.y + r.top + 48 === 460;
    }""")
    await pg.mouse.up()
    await pg.wait_for_function('!jellyState().wob && !morphing')
    assert await pg.evaluate('[__mock.pos, __mock.cfg.position, innerWidth, innerHeight]') == [
        {'x': 708, 'y': 400}, [708, 400], 120, 120]
    assert not errs


async def test_drag_resize_failure_keeps_position(orb_page):
    pg, _, errs = orb_page
    await pg.evaluate("""() => {
        __mock.cfg.hover.on = false; __emit('config');
        const win = __TAURI__.window.getCurrentWindow(), resize = win.setSize;
        win.setSize = size => size.width > 120 ? Promise.reject('不能扩窗') : resize(size);
    }""")
    await reset(pg, (700, 400))
    await pg.mouse.move(60, 60)
    await pg.mouse.down()
    await pg.mouse.move(68, 60)
    await pg.mouse.up()
    await pg.wait_for_function('__mock.cfg.position?.[0] === 708')
    assert await pg.evaluate('[__mock.pos, __mock.cfg.position, orb.offsetWidth, innerWidth, __mock.dragMargin]') == [
        {'x': 708, 'y': 400}, [708, 400], 96, 120, 0]
    assert not errs


async def test_orb_drag(orb_page_72):
    pg, shot, errs = orb_page_72
    await pg.wait_for_function("!morphing")
    # 指针停在球上会弹出悬停菜单（窗口变大），这里只测拖动，先关掉
    await pg.evaluate("__mock.cfg.hover.on = false; __emit('config')")
    await reset(pg, (700, 400))

    # 1 水平快速拖动：沿运动方向拉长、垂直方向变窄；高光反向滞后；眼睛不看指针
    await start_drag(pg)
    m = await pg.evaluate("__mock")
    check(m.get("dragStarted") and m["dragGrab"] == {"x": 48, "y": 48}, f"越过 4 像素后由程序接管拖动，带上按下点 {m.get('dragGrab')}")
    check(await pg.evaluate("orb.classList.contains('dragging')"), "拖动中加 dragging（抓手光标、停浮动）")
    await pg.evaluate(STEPS, [24, 0, 16, 16])  # 1.5 px/ms，约 260ms
    js = await pg.evaluate("jellyState()")
    mx = await pg.evaluate(MATRIX)
    check(js["st"] > 0.12 and abs(js["ang"]) < 0.01, f"拉伸量随速度上来，方向朝右 st={js['st']:.3f} ang={js['ang']:.3f}")
    check(mx and mx[0] > 1.1 and mx[3] < 0.95 and abs(mx[1]) < 0.01, f"玻璃横向拉长、纵向变窄 {mx}")
    hx = await pg.evaluate("parseFloat(orb.style.getPropertyValue('--hx'))")
    check(hx < -1.5, f"高光按速度反向滞后 --hx={hx}")
    await pg.mouse.move(57, 49)
    await pg.wait_for_timeout(50)
    lx, ly = await pg.evaluate("[parseFloat(orb.style.getPropertyValue('--lx') || '0'), parseFloat(orb.style.getPropertyValue('--ly') || '0')]")
    check(abs(lx) < 0.05 and abs(ly) < 0.05, f"拖动中眼睛回到正中、不看指针 ({lx}, {ly})")
    await shot("drag_stretch")

    # 1b 数值校准在确定性时钟用例 test_orb_drag_60hz_peak；这里保留原水平匀速/高速输入轨迹，接着测转向和松手。
    await pg.mouse.up()
    await reset(pg, (700, 400))
    await start_drag(pg)
    await pg.evaluate(STEPS, [24, 0, 16, 45])
    await pg.evaluate(STEPS, [48, 0, 16, 30])

    # 2 斜着拖：拉伸方向跟着速度方向转
    await pg.evaluate(STEPS, [0, 24, 16, 16])
    await pg.evaluate(STEPS, [17, 17, 16, 14])
    js = await pg.evaluate("jellyState()")
    mx = await pg.evaluate(MATRIX)
    check(abs(js["ang"] - math.pi / 4) < 0.15 and mx and abs(mx[1]) > 0.03, f"斜向拖动时沿 45° 方向拉伸 ang={js['ang']:.2f} {mx}")

    # 3 松手：通知程序停下 → 马上吸边记住位置 → 形变弹回 + 落定晃动，约 650ms 后归零
    await pg.evaluate("""() => { window.__samp = []; const t0 = performance.now(); (function f() {
        const t = document.querySelector('#orb .jelly').style.transform;
        window.__samp.push([performance.now() - t0, t, jellyState().wob, jellyState().st]);
        if (performance.now() - t0 < 1300) requestAnimationFrame(f);
    })(); }""")
    await pg.mouse.up()
    await pg.wait_for_timeout(120)
    m = await pg.evaluate("__mock")
    check(m.get("dragEnded") == 1 and m["cfg"]["position"] is not None, "松手：程序停止跟随，马上吸边并记住位置")
    check(await pg.evaluate("jellyState().wob > 0"), "松手后开始落定晃动")
    await shot("drag_release_100ms")
    await pg.wait_for_timeout(1300)
    samp = await pg.evaluate("window.__samp")
    wob_end = max([s[0] for s in samp if s[2]] or [0])
    check(500 < wob_end < 760, f"落定晃动约 650ms 后结束（最后一帧 {wob_end:.0f}ms）")
    # 晃动段（最外层的 scale(1+a, 1−a)）：a 正负交替（反相）、逐渐衰减
    def wa(t):
        mm = re.match(r"translate\([^)]*\) scale\(([-\d.e]+), ?([-\d.e]+)\)", t or "")
        return float(mm.group(1)) - 1 if mm else None
    late = [(s[0], wa(s[1])) for s in samp if s[2] and wa(s[1]) is not None]
    vals = [v for _, v in late if abs(v) > 2e-4]
    signs = sum(1 for i in range(1, len(vals)) if (vals[i] > 0) != (vals[i - 1] > 0))
    check(signs >= 3, f"晃动有来回（scaleX/scaleY 反相）{signs} 次换向")
    early = max([abs(v) for t, v in late if t < 200] or [0])
    tail = max([abs(v) for t, v in late if t > 450] or [0])
    check(0.01 < early <= 0.04 and tail < early / 3, f"晃动幅度 4% 以内且指数衰减（前 200ms 峰值 {early:.4f}，450ms 后 {tail:.4f}）")
    check(await pg.evaluate(MATRIX) is None and await pg.evaluate("!jellyState().wob"), "约 1 秒后完全归零，不留变换")
    check(not await pg.evaluate("orb.classList.contains('dragging')") and (await pg.evaluate("__mock"))["size"]["w"] == 96, "拖动不会误触展开")

    # 4 拖到右边贴边：落定晃动以平边为支点
    await reset(pg, (1300, 300))
    await start_drag(pg)
    await pg.evaluate(STEPS, [12, 0, 16, 6])
    await pg.evaluate("__mock.pos = {x: 1365, y: 300}")
    await pg.mouse.up()
    await pg.wait_for_timeout(150)
    tr = await pg.evaluate("document.querySelector('#orb .jelly').style.transform")
    check(await pg.evaluate("orb.classList.contains('docked') && orb.dataset.edge === 'r'") and tr.startswith("translate(28.8px"), f"贴右边：晃动的支点在平边（+0.4 个小球） {tr[:40]}")
    await shot("drag_docked_wobble")

    # 4b 贴边的样子（照原型 flatPath）：外侧压成一条竖直的平边（盒内 10% 处、中间 50% 高度），不是被屏幕直接切掉
    await pg.wait_for_function("!morphing && !jellyState().wob", timeout=3000)
    await pg.wait_for_timeout(500)  # 裁切路径的 0.45s 过渡
    clip = " ".join((await pg.evaluate("getComputedStyle(document.querySelector('#orb .jelly')).clipPath")).replace(",", " ").split())
    check(clip.startswith('path("M 36 0') and "Q 64.8 13.41 64.8 18 L 64.8 54 Q 64.8 58.59" in clip,
          f"贴右边：玻璃按原型路径压平，平边在 x=64.8（72 的 90%）、y 18–54 {clip[:90]}")
    face = await pg.evaluate("getComputedStyle(document.querySelector('#orb .face')).translate")
    spill = await pg.evaluate("getComputedStyle(orb, '::before').opacity")
    check(face.startswith("-5.") and spill == "1", f"贴边时眼睛往里让、屏幕边上有溢光 translate={face} spill={spill}")
    await shot("drag_docked_flat")

    # 4c 拖到边上贴好后：悬停滑出 → 离开缩回（以前松手事件被吞、press 残留，离开时不缩回）
    check(await pg.evaluate("orbPress === null"), "程序拖动松手后按下状态清掉")
    docked_x = 1440 - 12 - 72 * 0.9
    m = await pg.evaluate("__mock")
    check(abs(m["pos"]["x"] - docked_x) < 0.01, f"拖到右边松手：贴边位置 x={m['pos']['x']}")
    await pg.mouse.move(5, 5)
    # 照原型：贴边时小球盒子 10% 在屏幕外，悬停滑出后盒子离屏幕边 14px（96px 小球的值，72px 按 0.75 缩放 = 10.5px）；
    # 窗口按原型的过渡 .6s cubic-bezier(.34,1.56,.64,1) 滑过去（略冲过头再回来），同时播一次剥离挤压
    peek_x = 1440 - 12 - 72 - 14 * 72 / 96
    await pg.evaluate("""() => { window.__gl = []; const t0 = performance.now(); (function f() {
        window.__gl.push([performance.now() - t0, __mock.pos.x, getComputedStyle(document.querySelector('#orb .breath')).animationName]);
        if (performance.now() - t0 < 800) requestAnimationFrame(f);
    })(); }""")
    await pg.dispatch_event("#orb", "pointerenter"); await pg.wait_for_timeout(60)
    check(await pg.evaluate("orb.classList.contains('peel') && orb.classList.contains('peeling')")
          and await pg.evaluate("getComputedStyle(document.querySelector('#orb .breath')).animationName") == "peel",
          "悬停：开始滑出，播剥离挤压（原型 x-peel）")
    await pg.wait_for_timeout(800)
    m = await pg.evaluate("__mock")
    gl = await pg.evaluate("window.__gl")
    xs = [g[1] for g in gl]
    check(abs(m["pos"]["x"] - peek_x) < 0.01, f"悬停：整球滑出，离屏幕边 10.5px x={m['pos']['x']:.2f}（应 {peek_x:.2f}），滑出 {docked_x - m['pos']['x']:.2f}px")
    mid = [g[1] for g in gl if 60 < g[0] < 250]
    check(mid and all(peek_x - 3 < x < docked_x for x in mid) and any(abs(x - peek_x) > 0.5 for x in mid),
          f"滑出是动画，不是一步跳过去（60–250ms 间 {len(mid)} 帧，x 在 {min(mid or [0]):.1f}–{max(mid or [0]):.1f}）")
    over = peek_x - min(xs)
    check(0.5 < over < 3.5, f"滑出略冲过头再回来（原型曲线约 10%）：冲过 {over:.2f}px")
    check(not await pg.evaluate("orb.classList.contains('peeling')"), "剥离挤压 0.6s 后结束")
    clip = " ".join((await pg.evaluate("getComputedStyle(document.querySelector('#orb .jelly')).clipPath")).replace(",", " ").split())
    check("A 112.5 112.5" in clip, f"滑出来后恢复圆形（同构的大路径，不裁） {clip[:60]}")
    rim = await pg.evaluate("(() => { const s = getComputedStyle(document.querySelector('#orb .jelly .rim')); return [parseFloat(s.left), +s.opacity]; })()")
    check(abs(rim[0] - 62.8) < 0.1 and rim[1] < 0.05, f"滑出来时平边亮线留在原处淡出，不跳到另一侧（left {rim[0]}px，透明度 {rim[1]}）")
    # 指针离开小球、但还在球和屏幕边之间让出来的那一条里：不缩回（不然指针贴着屏幕边时会来回抖）
    r = await pg.evaluate("(() => { const r = orb.getBoundingClientRect(); return [r.right, r.top + r.height / 2]; })()")
    await pg.dispatch_event("#orb", "pointerleave", {"clientX": r[0] + 4, "clientY": r[1]}); await pg.wait_for_timeout(200)
    check(await pg.evaluate("orb.classList.contains('peel')"), "指针在球和屏幕边之间：还算在，不缩回")
    await pg.mouse.move(5, 40); await pg.wait_for_timeout(750)
    m = await pg.evaluate("__mock")
    check(abs(m["pos"]["x"] - docked_x) < 0.01 and not await pg.evaluate("orb.classList.contains('peel')"), f"指针离开那一条：缩回贴边 x={m['pos']['x']}")
    await pg.dispatch_event("#orb", "pointerenter"); await pg.wait_for_timeout(750)
    await pg.dispatch_event("#orb", "pointerleave"); await pg.wait_for_timeout(750)
    m = await pg.evaluate("__mock")
    check(abs(m["pos"]["x"] - docked_x) < 0.01 and not await pg.evaluate("orb.classList.contains('peel')"), f"指针离开：缩回贴边 x={m['pos']['x']}")
    # 滑出还没完就离开：从当前位置折回去
    await pg.dispatch_event("#orb", "pointerenter"); await pg.wait_for_timeout(120)
    x1 = (await pg.evaluate("__mock"))["pos"]["x"]
    await pg.dispatch_event("#orb", "pointerleave"); await pg.wait_for_timeout(750)
    m = await pg.evaluate("__mock")
    check(x1 < docked_x - 1 and abs(m["pos"]["x"] - docked_x) < 0.01 and not await pg.evaluate("orb.classList.contains('peel')"),
          f"滑到一半就离开：从中途（x={x1:.1f}）折回贴边 x={m['pos']['x']}")
    # 程序先看到指针进出小球（orb-hover，Windows 上比网页的 pointerenter 早 1–2 帧）：收起时把小球的圆告诉程序；
    # 程序报进来就滑出，网页的 pointerenter 一直没来时程序报离开就缩回
    a = (await pg.evaluate("__mock")).get("hoverArea")
    check(a and abs(a["r"] - 36) < 1 and abs(a["cx"] - 48) < 1 and abs(a["cy"] - 48) < 1, f"收起时把小球的圆告诉程序 {a}")
    await pg.evaluate("__emit('orb-hover', { on: true, x: 48, y: 48 })"); await pg.wait_for_timeout(60)
    check(await pg.evaluate("orb.classList.contains('peel') && orb.classList.contains('peeling')"), "程序报指针进来：不等 pointerenter 就滑出")
    await pg.wait_for_timeout(700)
    check(abs((await pg.evaluate("__mock"))["pos"]["x"] - peek_x) < 0.01, "程序报进来：整球滑出")
    # 离开时光标停在小球和屏幕边之间让出来的那一条里：不缩回；离开那一条才缩回
    r = await pg.evaluate("(() => { const r = orb.getBoundingClientRect(); return [r.right, r.top + r.height / 2]; })()")
    await pg.evaluate(f"__emit('orb-hover', {{ on: false, x: {r[0] + 4}, y: {r[1]} }})"); await pg.wait_for_timeout(200)
    check(await pg.evaluate("orb.classList.contains('peel')"), "程序报离开、光标在球和屏幕边之间：不缩回")
    await pg.evaluate("__emit('orb-hover', { on: true, x: 48, y: 48 })"); await pg.wait_for_timeout(30)
    await pg.evaluate("__emit('orb-hover', { on: false, x: 2, y: 2 })"); await pg.wait_for_timeout(750)
    m = await pg.evaluate("__mock")
    check(abs(m["pos"]["x"] - docked_x) < 0.01 and not await pg.evaluate("orb.classList.contains('peel')"), f"程序报离开：不等 pointerleave 就缩回 x={m['pos']['x']}")

    # 4d 系统拖动（拿不到光标位置时的退路）且松手事件被吞：窗口停下吸边后按下状态清掉，悬停滑出 → 离开照样缩回
    await reset(pg, (1300, 300))
    await pg.evaluate("__mock.dragFails = true; __mock.dragGrab = null")
    await start_drag(pg)
    await pg.wait_for_timeout(50)
    check(not await pg.evaluate("jellyState().drag"), "系统拖动：弹簧不等速度（没有弹性）")
    await pg.evaluate("__mock.pos = {x: 1365, y: 300}; __mock.moved.forEach(f=>f())")  # 不发 pointerup
    await pg.wait_for_timeout(700)
    m = await pg.evaluate("__mock")
    check(abs(m["pos"]["x"] - docked_x) < 0.01 and await pg.evaluate("orb.classList.contains('docked') && orbPress === null"),
          f"系统拖动停下：吸边，残留的按下状态清掉 x={m['pos']['x']}")
    await pg.dispatch_event("#orb", "pointerenter"); await pg.wait_for_timeout(700)
    check(await pg.evaluate("orb.classList.contains('peel')") and abs((await pg.evaluate("__mock"))["pos"]["x"] - peek_x) < 0.01, "系统拖动后悬停：滑出来")
    await pg.dispatch_event("#orb", "pointerleave"); await pg.wait_for_timeout(750)
    m = await pg.evaluate("__mock")
    check(abs(m["pos"]["x"] - docked_x) < 0.01 and not await pg.evaluate("orb.classList.contains('peel')"), f"系统拖动后指针离开：缩回 x={m['pos']['x']}")
    await pg.mouse.up(); await pg.wait_for_timeout(100)
    check((await pg.evaluate("__mock"))["size"]["w"] == 96, "迟到的松手不会误触展开")
    await pg.evaluate("__mock.dragFails = false")
    await reset(pg, (700, 400))

    # 5 甩得很快：过冲也不被窗口边裁掉（旧配置最大 88）
    await pg.evaluate("Object.assign(__mock.cfg, { orb_size: 88 }); __emit('config')")
    await pg.wait_for_timeout(400)
    await reset(pg, (700, 400))
    await start_drag(pg)
    await pg.evaluate("""() => { window.__ext = 0; const t0 = performance.now(); (function f() {
        const r = document.querySelector('#orb .glass').getBoundingClientRect();
        window.__ext = Math.max(window.__ext, -r.left, -r.top, r.right - innerWidth, r.bottom - innerHeight);
        if (performance.now() - t0 < 700) requestAnimationFrame(f);
    })(); }""")
    await pg.evaluate(STEPS, [80, 0, 16, 10])
    await pg.mouse.up()
    await pg.wait_for_timeout(800)
    ext = await pg.evaluate("window.__ext")
    # 玻璃图四周有约 1.4% 的透明边（360px 里不透明部分 4–354），图框可以略超出窗口而可见部分不超
    check(ext < 88 * 0.014 + 0.5, f"最大小球、最快速度：玻璃可见部分不超出窗口（图框超出 {ext:.2f}px）")
    await pg.evaluate("Object.assign(__mock.cfg, { orb_size: 72 }); __emit('config')")
    await pg.wait_for_timeout(400)
    await reset(pg, (700, 400))

    # 6 减少动态效果（系统设置、或设置里的开关）：不拉伸、不晃动、高光不动
    for name, setup, undo in [
        ("系统减少动态", "", ""),
        ("设置里减少动态效果", "__mock.cfg.calm = true; __emit('config')", "__mock.cfg.calm = false; __emit('config')"),
    ]:
        if setup:
            await pg.evaluate(setup)
        else:
            await pg.emulate_media(reduced_motion="reduce")
        await pg.wait_for_timeout(200)
        await start_drag(pg)
        await pg.evaluate(STEPS, [24, 0, 16, 12])
        js = await pg.evaluate("jellyState()")
        hx = await pg.evaluate("orb.style.getPropertyValue('--hx')")
        await pg.mouse.up()
        await pg.wait_for_timeout(150)
        js2 = await pg.evaluate("jellyState()")
        check(abs(js["st"]) < 1e-3 and hx in ("", "0.00px") and not js2["wob"] and await pg.evaluate(MATRIX) is None,
              f"{name}：拖动不拉伸、高光不动、松手不晃 st={js['st']:.4f} hx={hx!r} wob={js2['wob']}")
        check((await pg.evaluate("__mock")).get("dragStarted"), f"{name}：照样能拖动")
        if undo:
            await pg.evaluate(undo)
        else:
            await pg.emulate_media(reduced_motion="no-preference")
        await reset(pg, (700, 400))

    # 7 程序拿不到光标位置（如 Linux Wayland）：退回系统拖动，只是没有弹性
    await pg.evaluate("__mock.dragFails = true; __mock.dragGrab = null")
    await start_drag(pg)
    await pg.wait_for_timeout(50)
    await pg.mouse.up()
    await pg.wait_for_timeout(200)
    m = await pg.evaluate("__mock")
    check(m.get("dragStarted") and m.get("dragGrab") is None and not m.get("dragEnded"), "拿不到光标位置时退回系统拖动（startDragging）")
    await pg.evaluate("__mock.dragFails = false")

    # 7b 越过 4px 由程序判定（按下就开始看光标），弹簧从程序报的越过时刻起步
    await reset(pg, (700, 400))
    await pg.evaluate("__mock.dragArmed = 0; __mock.dragManual = true")
    await pg.mouse.move(48, 48); await pg.mouse.down(); await pg.wait_for_timeout(30)
    m = await pg.evaluate("__mock")
    check(m.get("dragArmed") == 1 and m["dragGrab"] == {"x": 48, "y": 48} and not m.get("dragStarted"),
          f"按下就请程序看光标（带按下点），还没越过不算拖动 armed={m.get('dragArmed')}")
    # 网页看到越过了，程序还没报：先不开始，等程序
    await pg.mouse.move(56, 48, steps=2)
    await pg.wait_for_timeout(40)
    check(not await pg.evaluate("orbPress.dragged || orb.classList.contains('dragging')"), "网页先看到越过：等程序报，不自己开始")

    # 程序报越过：同样的步子，越过时刻报得早 50ms 的，弹簧要多走约 3 步（拉伸更大）
    async def st_after(back, held=None, dt_since_press=None):
        return await pg.evaluate("""async ([back, held, dt_since_press]) => {
            const p = orbPress;
            const at0 = dt_since_press != null ? p.t + dt_since_press - p.armAt : performance.now() - p.armAt - back;
            const s0 = jellyState().steps;
            const msg = held ? { dx: 20, dy: 0, at: at0, held } : { dx: 20, dy: 0, at: at0 };
            __emit('orb-drag-start', msg);
            for (let i = 1; i <= Math.floor(back / 13); i++) __emit('orb-drag', { dx: 20, dy: 0, dt: 13, at: at0 + 13 * i });
            const need = s0 + Math.floor(back / (1000 / 60)) + 1;
            const t = performance.now();
            await new Promise((r) => (function wait() {
                if (jellyState().steps >= need || performance.now() - t > 500) r();
                else requestAnimationFrame(wait);
            })());
            const js = jellyState();
            return [back ? js.st : js.firstSt, orb.classList.contains('dragging'), performance.now() - t];
        }""", [back, held, dt_since_press])
    st50, dragging, _ = await st_after(50)
    check(dragging and await pg.evaluate("orbPress.dragged"), "程序报越过：开始拖动")
    await pg.mouse.up(); await pg.wait_for_timeout(50)
    await pg.evaluate("__mock.dragStarted = false"); await pg.wait_for_function("!jellyState().wob && !jellyState().drag && jellyState().st === 0 && jellyState().sv === 0", timeout=3000)
    await pg.mouse.move(48, 48); await pg.mouse.down(); await pg.wait_for_timeout(30)
    st0, _, _ = await st_after(0, dt_since_press=30)
    check(st50 > st0 * 1.5 and st50 > 0.02, f"弹簧从程序报的越过时刻起步：早报 50ms 的拉伸 {st50:.4f} > 刚报的 {st0:.4f}")
    await pg.mouse.up(); await pg.wait_for_timeout(50)
    await pg.wait_for_function("!jellyState().wob && !jellyState().drag && jellyState().st === 0 && jellyState().sv === 0", timeout=3000)
    # 程序看到了按下时刻（held：按下到越过的毫秒）：第一步的间隔用它，不用偏晚的按下事件 timeStamp。
    # 同样 20px，按下到越过 300ms 的第一次速度只有 30ms 的十分之一，拉伸小得多
    await pg.mouse.move(48, 48); await pg.mouse.down(); await pg.wait_for_timeout(30)
    st_h, _, _ = await st_after(0, held=300)
    check(0 < st_h < st0 * 0.3, f"第一步的间隔用程序看到的按下到越过的时长：held=300ms 的拉伸 {st_h:.4f} ≪ 不带的 {st0:.4f}")
    await pg.mouse.up(); await pg.wait_for_timeout(50)
    await pg.wait_for_function("!jellyState().wob && !jellyState().drag && jellyState().st === 0 && jellyState().sv === 0", timeout=3000)

    # 程序一直不报越过（出了问题）：200ms 后停掉程序、退回系统拖动
    await reset(pg, (700, 400))
    await pg.mouse.move(48, 48); await pg.mouse.down(); await pg.wait_for_timeout(30)
    await pg.mouse.move(60, 48, steps=2)
    await pg.wait_for_timeout(120)
    check(not await pg.evaluate("orbPress.dragged"), "程序没报越过：先等着")
    await pg.wait_for_timeout(200)
    m = await pg.evaluate("__mock")
    check(m.get("dragStarted") and m.get("dragEnded") == 1 and not await pg.evaluate("jellyState().drag"),
          "程序 200ms 还没报越过：停掉它、退回系统拖动")
    await pg.mouse.up(); await pg.wait_for_timeout(100)
    await pg.evaluate("__mock.dragManual = false")

    # 8 短按仍是点击展开；长按仍是按住说话
    await reset(pg, (700, 400))
    await pg.mouse.move(48, 48); await pg.mouse.down(); await pg.mouse.up()
    await pg.wait_for_function("!morphing && !document.body.classList.contains('collapsed')", timeout=3000)
    m = await pg.evaluate("__mock")
    check(not m.get("dragStarted") and m.get("dragEnded") == 1, f"短按：展开，不算拖动；程序停止看光标 ended={m.get('dragEnded')}")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(700)
    await pg.wait_for_function("!morphing")
    await enable_model(pg)
    await pg.mouse.move(48, 48); await pg.mouse.down(); await pg.wait_for_timeout(1300)
    check(await pg.evaluate("document.body.classList.contains('vc-rec')") and (await pg.evaluate("__mock")).get("dragEnded") == 2,
          "长按：按住说话（录音开始，不算拖动），程序停止看光标")
    await pg.keyboard.press("Escape"); await pg.wait_for_timeout(200); await pg.mouse.up(); await pg.wait_for_timeout(700)
    check(not (await pg.evaluate("__mock")).get("dragStarted"), "长按说话不会变成拖动")
    check(not errs, f"无前端报错 {errs}")


async def test_orb_drag_60hz_peak(orb_page_72):
    """1b 校准隔离到确定性时钟：每 60Hz 帧明确喂一步，不受真实 timer/rAF 调度改变物理刺激。"""
    pg, _, errs = orb_page_72
    start = datetime(2026, 1, 1, tzinfo=timezone.utc)
    await pg.clock.install(time=start)
    await pg.reload()
    await pg.wait_for_function("S.cfg && !morphing")
    await pg.evaluate("__mock.cfg.hover.on = false; __emit('config')")
    await reset(pg, (700, 400))
    await pg.clock.pause_at(start + timedelta(seconds=30))

    # 先挂每帧喂一步的泵（排在 jelly 的 rAF 前面），再手动开始一次拖动，首步给 0 位移。
    await pg.evaluate("""() => {
        __mock.dragManual = true;
        window.__pump = { on: false, dx: 24, left: 0, pk: 0 };
        (function pump() {
            if (window.__pump.on && window.__pump.left > 0) {
                __emit('orb-drag', { dx: window.__pump.dx, dy: 0, dt: 16 });
                window.__pump.left--;
            }
            window.__pump.pk = Math.max(window.__pump.pk, jellyState().st);
            requestAnimationFrame(pump);
        })();
    }""")
    await pg.mouse.move(48, 48)
    await pg.mouse.down()
    await pg.evaluate("0")
    await pg.mouse.move(56, 48, steps=2)
    await pg.evaluate("__emit('orb-drag-start', {dx: 0, dy: 0, at: 0, held: 16})")
    check(await pg.evaluate("jellyState().drag"), "确定性时钟：开始拖动")
    await pg.evaluate("window.__pump.on = true; window.__pump.left = 45")
    await pg.clock.run_for(800)  # 45 个 60Hz 步的匀速输入 + 回稳

    def proto_peak(v_px_ms, frames=90):
        v = st = sv = peak = 0.0
        for _ in range(frames):
            v = v * 0.6 + v_px_ms * 0.4
            t = min(v * 0.12, 0.28)
            sv = (sv + (t - st) * 0.18) * 0.78
            st += sv
            peak = max(peak, st)
        return peak, st
    peak, steady = proto_peak(1.5)
    js = await pg.evaluate("jellyState()")
    mx = await pg.evaluate(MATRIX)
    pk = await pg.evaluate("window.__pump.pk")
    check(abs(js["st"] - steady) < 0.01, f"1.5 px/ms 匀速：稳态拉伸与原型公式一致 st={js['st']:.4f}（原型 {steady:.4f}）")
    check(abs(pk - peak) < 0.08 * peak, f"1.5 px/ms 匀速：过冲峰值与原型逐帧模拟一致 {pk:.4f}（原型 {peak:.4f}）")
    check(mx and abs(mx[0] - (1 + js["st"])) < 0.003 and abs(mx[3] - (1 - 0.6 * js["st"])) < 0.003,
          f"缩放 = (1 + st, 1 − 0.6·st)：{mx[0] if mx else None:.4f} × {mx[3] if mx else None:.4f}，st={js['st']:.4f}")

    await pg.evaluate("window.__pump.dx = 48; window.__pump.left = 30")
    await pg.clock.run_for(600)
    js = await pg.evaluate("jellyState()")
    check(abs(js["st"] - 0.28) < 0.01, f"3 px/ms：拉伸封顶在原型的 0.28 st={js['st']:.4f}")

    await pg.evaluate("window.__pump.on = false")
    await pg.mouse.up()
    await pg.clock.resume()
    await pg.wait_for_timeout(100)
    check(not errs, "确定性时钟场景无前端报错 " + "; ".join(errs))
