"""展开 / 收起形变（照原型时间轴）+ 舞台窗口（真窗口不动、透明处点击穿透）。

真机上的空帧来自「改窗口大小 / 位置」和 WebView 下一帧不同步：这里给 mock 的窗口调用都加上 80ms 延迟（WIN_DELAY），
逐帧（requestAnimationFrame）记下页面的样子，核对：每一帧小球或胶囊都看得见、卡片出现后不再消失、
小球那一端在屏幕上不动、真窗口一次都没被改、看得见的内容都在收鼠标的区域里。
"""
import json

from ui_support import OUT, check, enable_model

WIN_DELAY = 80

REC = """async () => {
    const M = (await import('./app/morph.js')).M;
    const q = (s) => document.querySelector(s), bar = q('#bar'), card = q('#card'), orb = q('#orb'), app = q('#app');
    const glass = orb.querySelector('.glass'), cap = q('#bar .cap'), eye = orb.querySelector('.eye'), arc = orb.querySelector('.arc');
    const R = (el) => { const r = el.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom]; };
    window.__rec = [];
    const f = (t) => {
        if (!window.__rec) return;
        const cs = getComputedStyle(card);
        __rec.push({ t, T: M.T, anim: !!M.anim, hid: document.body.classList.contains('resizing'),
            app: +getComputedStyle(app).opacity, glass: +getComputedStyle(glass).opacity, cap: +getComputedStyle(cap).opacity,
            card: +cs.opacity, cardVis: cs.visibility, bar: R(bar), cardR: R(card), barW: bar.getBoundingClientRect().width,
            eye: +getComputedStyle(eye).opacity, arc: +getComputedStyle(arc).opacity,
            pos: { ...__mock.pos }, size: { ...__mock.size }, hit: __mock.hit, open: S.open, core: orb.style.getPropertyValue('--core'), asp: (() => { const r = glass.getBoundingClientRect(); return r.width / r.height; })() });
        requestAnimationFrame(f);
    };
    requestAnimationFrame(f);
}"""
STOP = "(() => { const r = window.__rec; window.__rec = null; return r; })()"
FRAME_AT = "async ([T, S, dir]) => (await import('./app/morph.js')).frameAt(T, S, dir)"


def start_lag(rec, up):
    """松手到形变第一帧：(毫秒, 中间画了几帧还没动)。按帧数判：沙箱负载高时输入派发、rAF 会整体晚 20–30ms，
    毫秒数随之波动（实测 22–67ms），而「松手后第一两帧就动」和负载无关，是真正要守的"""
    t_start = next((f["t"] for f in rec if f["T"] > 0), None)
    if t_start is None:
        return None, None
    return round(t_start - up), sum(1 for f in rec if up <= f["t"] < t_start)


def hit_rect(s):
    x, y, w, h = (float(v) for v in s.split(";")[0].split(","))
    return x, y, x + w, y + h


def inside(r, h, tol=1.0):
    return r[0] >= h[0] - tol and r[1] >= h[1] - tol and r[2] <= h[2] + tol and r[3] <= h[3] + tol


def frame_problems(rec, anchor_x, mid_y):
    """逐帧核对，返回不合格的帧（最多几条）"""
    bad = []
    seen_card = False
    for f in rec:
        why = []
        if f["hid"] or f["app"] < 0.999:
            why.append("内容藏着")
        if max(f["glass"], f["cap"]) < 0.5:
            why.append(f"球和胶囊都看不清 {f['glass']:.2f}/{f['cap']:.2f}")
        if f["eye"] + f["arc"] < 0.6:
            why.append(f"眼睛没了 {f['eye']:.2f}+{f['arc']:.2f}")
        # 往左长：胶囊右端（小球原来的右边）在屏幕上不动；上下居中不动
        right = f["pos"]["x"] + f["bar"][2]
        mid = f["pos"]["y"] + (f["bar"][1] + f["bar"][3]) / 2
        if abs(right - anchor_x) > 0.6 or abs(mid - mid_y) > 0.6:
            why.append(f"小球跳了 右端 {right:.1f}≠{anchor_x:.1f} 中线 {mid:.1f}≠{mid_y:.1f}")
        h = hit_rect(f["hit"])
        if not inside(f["bar"], h):
            why.append(f"胶囊在收鼠标的区域外 {f['bar']} {f['hit']}")
        if f["card"] > 0.01 and f["cardVis"] == "visible" and not inside(f["cardR"], h):
            why.append(f"卡片在收鼠标的区域外 {f['cardR']} {f['hit']}")
        if why:
            bad.append((round(f["t"]), round(f["T"]), why))
    return bad


async def test_stage_expand_collapse(stage_page):
    pg, shot, errs = stage_page
    await enable_model(pg)  # 没配模型时卡片里是「先去设置」，展开就出卡片
    await pg.wait_for_timeout(300)
    m = await pg.evaluate("({ pos: { ...__mock.pos }, size: { ...__mock.size }, hit: __mock.hit, box: { ...stage.box }, on: stage.on, cls: document.body.className })")
    check(m["on"] and m["size"]["w"] > 700 and m["size"]["h"] > 700, f"舞台窗口：真窗口一直是最大尺寸 {m['size']}")
    check(m["box"]["w"] == 96 and abs(m["pos"]["x"] + m["box"]["x"] - 1300) < 0.6 and abs(m["pos"]["y"] + m["box"]["y"] - 380) < 0.6,
          f"小球那块（虚拟窗口）留在程序放的位置 {m['pos']} {m['box']}")
    check(m["hit"] == f"{m['box']['x']},{m['box']['y']},96,96", f"收起时只有小球那块收鼠标，别处点击穿透 {m['hit']}")
    check("boot" not in m["cls"], "舞台建好后显示内容")
    o = await pg.evaluate("(() => { const r = document.querySelector('#bar').getBoundingClientRect(); return [__mock.pos.x + r.right, __mock.pos.y + (r.top + r.bottom) / 2]; })()")
    await pg.evaluate(f"__mock.winDelay = {WIN_DELAY}; __mock.posLog = []")
    p0, s0 = m["pos"], m["size"]

    # 展开：逐帧
    await pg.evaluate(REC)
    await pg.click("#orb")
    await pg.wait_for_timeout(1400)
    rec = await pg.evaluate(STOP)
    mv = [f for f in rec if f["T"] > 0]
    check(len(mv) > 20, f"录到形变帧 {len(mv)}")
    bad = frame_problems(rec, o[0], o[1])
    check(not bad, f"展开全程每一帧小球 / 胶囊都看得见、小球不跳、内容都在收鼠标的区域里（窗口调用延迟 {WIN_DELAY}ms） {bad[:3]}")
    check(all(f["pos"] == p0 and f["size"] == s0 for f in rec) and not await pg.evaluate("__mock.posLog.length"),
          "展开时真窗口一次都没改（大小、位置）")
    t_start = next(f["t"] for f in rec if f["T"] > 0)
    t_end = next((f["t"] for f in rec if f["T"] >= 900 or (f["T"] == 900)), None)
    ends = [f for f in rec if f["t"] > t_start and not f["anim"]]
    dur = round(ends[0]["t"] - t_start) if ends else None
    check(dur is not None and 850 <= dur <= 1000, f"展开照原型 900ms 走完 {dur}ms")
    # 每帧的胶囊宽、球 / 胶囊的透明度和原型时间轴在同一个 T 上一致
    off = []
    for f in mv:
        if not f["anim"]:
            continue
        g = await pg.evaluate(FRAME_AT, [f["T"], 72, -1])
        if abs(f["barW"] - g["gw"]) > 0.6 or abs(f["glass"] - (1 - g["xf"])) > 0.02 or abs(f["cap"] - g["xf"]) > 0.02:
            off.append((round(f["T"]), round(f["barW"], 1), round(g["gw"], 1), f["glass"], f["cap"]))
    check(not off, f"每帧胶囊宽、球与胶囊的交叉淡入照原型时间轴 {off[:3]}")
    # 外形的宽高比照原型（压扁峰值 T≈70–100ms 约 1.45；250ms 回到约 1.0；450ms 约 1.9）。.breath 的 CSS 过渡曾把压扁拖成慢半拍、只剩一半
    asp = [(round(f["T"]), round(f["asp"], 2)) for f in mv if f["anim"]]
    pk = [a for t, a in asp if 60 <= t <= 120]
    mid1 = [a for t, a in asp if 240 <= t <= 265]
    check(pk and min(pk) >= 1.3 and max(pk) <= 1.6 and mid1 and max(mid1) <= 1.12, f"压扁那段宽高比照原型（T 60–120 ≥1.3，T≈250 回到 ~1） {asp[:10]}")
    mid = [f for f in mv if f["anim"] and 250 < f["T"] < 550]
    core = [(round(f["T"]), float(f["core"] or 1)) for f in mid]
    check(len(core) > 5 and all(1 >= c > 0.3 for _, c in core) and core[-1][1] < 0.8 and all(b[1] <= a[1] for a, b in zip(core, core[1:]))
          and all(abs(c - (1 - (lambda u: 2 * u * u if u < 0.5 else 1 - (-2 * u + 2) ** 2 / 2)((t - 250) / 650))) < 0.03 for t, c in core),
          f"球拉伸那段（T 250–550）玻璃由暗心渐清（原型 coreK） {core[:2]}…{core[-2:]}")
    check(all(f["card"] < 0.01 for f in rec), f"点小球只拉成胶囊：卡片一帧都不出来（照原型，没有内容不开卡片） {[(round(f['t']), round(f['T']), f['card']) for f in rec if f['card'] >= 0.01][:5]}")
    sq = [f for f in mv if f["T"] < 400]
    check(sq and all(f["arc"] > 0.5 for f in sq[len(sq) // 2:]), "形变前半段眼睛眯成 ^^（原型 squint）")
    end = await pg.evaluate("({ hit: __mock.hit, box: { ...stage.box }, cls: document.body.className, bar: (() => { const r = document.querySelector('#bar').getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom]; })(), barW: document.querySelector('#bar').getBoundingClientRect().width, fx: getComputedStyle(document.querySelector('#orb')).getPropertyValue('--fx').trim() })")
    h = hit_rect(end["hit"])
    check(end["box"]["w"] == 364 and ";" not in end["hit"] and inside(end["bar"], h) and h[3] - h[1] <= 72 + 12.5 and h[2] - h[0] <= 288 * 1.12 + 12.5,
          f"只有胶囊时只收胶囊那一条（卡片那块透明处点到后面的窗口） {end['hit']} bar={end['bar']}")
    check(end["barW"] == 288 and "morph" not in end["cls"] and "card" not in end["cls"].split(), f"走完交给 CSS 终态（胶囊 288） {end}")
    check(end["fx"] == "0.865", f"胶囊里眼睛缩到原型的比例（CSS 终态和时间轴终点一致） {end['fx']}")
    await shot("stage_open_capsule")
    # 有内容（这里：从菜单打开对话）时卡片从胶囊那一侧长出来，收鼠标的区域扩到整个展开的版面
    await pg.evaluate("expand('chat')"); await pg.wait_for_timeout(500)
    c = await pg.evaluate("({ hit: __mock.hit, box: { ...stage.box }, card: +getComputedStyle(document.querySelector('#card')).opacity, cls: document.body.className })")
    check(c["card"] > 0.99 and c["hit"] == f"{c['box']['x']},{c['box']['y']},364,364", f"打开卡片后收鼠标的区域 = 展开的版面 {c}")
    await shot("stage_open")

    # 收起：逐帧（1.5 倍速倒放）
    await pg.evaluate(REC)
    await pg.evaluate("collapse()")
    await pg.wait_for_timeout(1100)
    rec = await pg.evaluate(STOP)
    bad = frame_problems([f for f in rec], o[0], o[1])
    check(not bad, f"收起全程每一帧都看得见、小球不跳、内容在区域里 {bad[:3]}")
    mv = [f for f in rec if f["anim"]]
    dur = round(mv[-1]["t"] - mv[0]["t"]) if mv else None
    check(dur is not None and 550 <= dur <= 680, f"收起照原型 1.5 倍速倒放约 600ms {dur}ms")
    check(all(f["pos"] == p0 and f["size"] == s0 for f in rec) and not await pg.evaluate("__mock.posLog.length"), "收起时真窗口一次都没改")
    end = await pg.evaluate("({ hit: __mock.hit, box: { ...stage.box }, cls: document.body.className, morphing })")
    check(end["box"]["w"] == 96 and end["hit"] == f"{end['box']['x']},{end['box']['y']},96,96" and "collapsed" in end["cls"] and not end["morphing"],
          f"收完：只剩小球那块收鼠标 {end}")
    hits = await pg.evaluate("__mock.hits.map((h) => h[1])")
    check(len(set(hits[-3:])) >= 2 and hits[-1].endswith(",96,96"), f"收鼠标的区域随版面切换：小球 → 展开（并集）→ 小球 {hits[-4:]}")

    # 收起到一半又点开：从当前的样子正放回去，不换版面
    await pg.click("#orb"); await pg.wait_for_timeout(1200)
    await pg.evaluate(REC)
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(250)
    await pg.evaluate("expand('chat')"); await pg.wait_for_timeout(1100)
    rec = await pg.evaluate(STOP)
    bad = frame_problems(rec, o[0], o[1])
    s = await pg.evaluate("({ open: S.open, cls: document.body.className, morphing, barW: document.querySelector('#bar').getBoundingClientRect().width })")
    check(not bad and s["open"] and s["barW"] == 288 and not s["morphing"], f"收起途中又展开：接着正放，每帧都看得见 {bad[:2]} {s}")
    check(not errs, f"没有前端报错 {errs}")


async def test_stage_backdrop_late(stage_page):
    """截底图慢（真机整屏截图 + 模糊 100–250ms）：形变不等它，点下去下一帧就动；卡片先是不透明的底，底图到了再换毛玻璃；
    形变走完还没到、或者这期间收起了，就不用它"""
    pg, shot, errs = stage_page
    await enable_model(pg)  # 没配模型时卡片里是「先去设置」，展开就出卡片
    await pg.wait_for_timeout(300)
    await pg.evaluate("""() => { const c = document.createElement('canvas'); c.width = 52; c.height = 75;
        const g = c.getContext('2d'); g.fillStyle = '#3a6ea5'; g.fillRect(0, 0, 52, 75); window.__bdUrl = c.toDataURL('image/jpeg');
        window.__bdMs = 300; __mock.backdrop = () => new Promise((r) => setTimeout(() => r(__bdUrl), __bdMs)); }""")
    await pg.evaluate("window.__up = 0; addEventListener('pointerup', () => (window.__up = performance.now()), true)")
    await pg.evaluate(REC)
    await pg.click("#orb")
    await pg.wait_for_timeout(150)
    early = await pg.evaluate("({ glassy: document.querySelector('#card').classList.contains('glassy'), card: +getComputedStyle(document.querySelector('#card')).opacity })")
    await pg.wait_for_timeout(1250)
    rec = await pg.evaluate(STOP)
    up = await pg.evaluate("__up")
    lag, nf = start_lag(rec, up)
    check(nf is not None and nf <= 2, f"点下去不等底图，下一两帧就开始形变（底图要 300ms） 起步 {lag}ms，中间 {nf} 帧")
    check(early["card"] < 0.01, f"点小球只开胶囊，卡片不出来（照原型） {early}")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(900)
    # 从菜单打开对话（卡片和展开同时出来）：底图没到时先用不透明的底
    await pg.evaluate("expand('chat')"); await pg.wait_for_timeout(150)
    early = await pg.evaluate("({ glassy: document.querySelector('#card').classList.contains('glassy'), card: +getComputedStyle(document.querySelector('#card')).opacity })")
    check(not early["glassy"] and early["card"] > 0.5, f"底图没到时卡片照常长出来、用不透明的底 {early}")
    await pg.wait_for_timeout(1250)
    check(await pg.evaluate("document.querySelector('#card').classList.contains('glassy')"), "底图到了换成毛玻璃")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(900)
    # 形变走完还没到：不用（免得卡片已经展开好了底突然变）
    await pg.evaluate("__bdMs = 1300")
    await pg.evaluate("expand('chat')"); await pg.wait_for_timeout(1600)
    check(not await pg.evaluate("document.querySelector('#card').classList.contains('glassy')"), "形变走完（900ms）还没到的底图不用")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(900)
    # 收起后才到：不用
    await pg.evaluate("__bdMs = 400")
    await pg.evaluate("expand('chat')"); await pg.wait_for_timeout(100)
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(900)
    check(not await pg.evaluate("document.querySelector('#card').classList.contains('glassy')"), "收起后才到的底图不用")
    await pg.evaluate("__mock.backdrop = null")
    check(not errs, f"没有前端报错 {errs}")


async def test_stage_expand_early_and_twice(stage_page):
    """点开时压扁那一段在取窗口位置之前就开始（窗口调用慢也不等）；换好版面后接着走、不跳。
    取位置期间又叫了一次展开（双击、快捷键）：不会排两次版面，等第一次排好再切到要的页面"""
    pg, shot, errs = stage_page
    await enable_model(pg)  # 没配模型时卡片里是「先去设置」，展开就出卡片
    await pg.wait_for_timeout(300)
    o = await pg.evaluate("(() => { const r = document.querySelector('#bar').getBoundingClientRect(); return [__mock.pos.x + r.right, __mock.pos.y + (r.top + r.bottom) / 2]; })()")
    await pg.evaluate(f"__mock.winDelay = {WIN_DELAY}")
    await pg.evaluate("window.__up = 0; addEventListener('pointerup', () => (window.__up = performance.now()), true)")
    await pg.evaluate(REC)
    await pg.click("#orb")
    await pg.wait_for_timeout(1400)
    rec = await pg.evaluate(STOP)
    up = await pg.evaluate("__up")
    lag, nf = start_lag(rec, up)
    check(nf is not None and nf <= 2, f"窗口调用各慢 {WIN_DELAY}ms 时（取位置、显示器、换版面要几百毫秒），点下去一两帧内就开始压扁 起步 {lag}ms，中间 {nf} 帧")
    mv = [f for f in rec if f["T"] > 0]
    jumps = [(round(a["T"]), round(b["T"])) for a, b in zip(mv, mv[1:]) if b["T"] < a["T"] or b["T"] - a["T"] > 60]
    check(not jumps, f"换好版面后时间轴接着走，不倒退、不跳 {jumps[:3]}")
    bad = frame_problems(rec, o[0], o[1])
    check(not bad, f"每一帧小球都看得见、不跳 {bad[:3]}")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1000)
    await pg.evaluate("expand('chat'); expand('hist')")
    await pg.wait_for_timeout(1400)
    s = await pg.evaluate("({ open: S.open, hist: !document.querySelector('#vHist').hidden, morphing, box: { ...stage.box }, cls: document.body.className })")
    check(s["open"] and s["hist"] and not s["morphing"] and s["box"]["w"] == 364 and "morph" not in s["cls"], f"连着展开两次：排一次版面，停在后一次要的页面 {s}")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(1000)
    check(not errs, f"没有前端报错 {errs}")


async def test_stage_confirm_and_error(stage_page):
    """等确认时收起：小球和「!」一直看得见（以前球消失）；出错表情不被收起盖掉（以前只露 0.3 秒）"""
    pg, shot, errs = stage_page
    await enable_model(pg)
    await pg.evaluate("__mock.progressProbe = { limit: 10 }")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.fill("#ask", "写周报")
    await pg.press("#ask", "Enter")
    await pg.wait_for_timeout(300)
    await pg.evaluate("__mock.progressRuns[0].ask()"); await pg.wait_for_timeout(400)
    # 程序主线程被占住、窗口调用一直不返回：舞台窗口收起不碰真窗口，照样收得回来
    await pg.evaluate("__mock.winHang = true")
    await pg.evaluate("collapse()")
    await pg.wait_for_timeout(1200)
    await pg.evaluate("hidePeek()"); await pg.wait_for_timeout(400)
    v = await pg.evaluate("""(() => { const o = document.querySelector('#orb');
        return { cls: document.body.className, orb: o.className, app: getComputedStyle(document.querySelector('#app')).opacity,
                 glass: getComputedStyle(o.querySelector('.glass')).opacity, need: getComputedStyle(o.querySelector('.need')).opacity,
                 eye: getComputedStyle(o.querySelector('.eye')).opacity, morphing, box: { ...stage.box } }; })()""")
    check("collapsed" in v["cls"] and "resizing" not in v["cls"] and v["app"] == "1" and float(v["glass"]) > 0.99,
          f"等确认时收起后小球看得见 {v}")
    check("need" in v["orb"] and v["need"] == "1" and float(v["eye"]) > 0.9, f"球上「!」和眼睛都在 {v['orb']} {v['need']}")
    check(not v["morphing"] and v["box"]["w"] == 96, f"收起走完，没卡在动画里 {v}")
    await shot("stage_confirm_collapsed")
    await pg.evaluate("__mock.winHang = false")
    await pg.evaluate("__TAURI__.core.invoke('answer_ask', { ask: 95, answer: { allow: true, always: false, reason: '', edit: '' } })")
    await pg.wait_for_timeout(300)
    await pg.evaluate("__mock.progressRuns[0].done(); __mock.progressProbe = null"); await pg.wait_for_timeout(300)

    # 出错：收起后出错表情保持到它自己的 4 秒
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_timeout(1000)
    await pg.fill("#ask", "来个错误")
    await pg.press("#ask", "Enter")
    await pg.wait_for_timeout(400)
    e1 = await pg.get_attribute("#orb", "class")
    await pg.evaluate("collapse()")
    await pg.wait_for_timeout(1500)
    e2 = await pg.get_attribute("#orb", "class")
    check("s-error" in e1 and "s-error" in e2, f"出错表情收起后还在（不被待机盖掉） {e1} → {e2}")
    await pg.wait_for_timeout(2600)
    e3 = await pg.get_attribute("#orb", "class")
    check("s-idle" in e3, f"4 秒后自己回到待机 {e3}")
    check(not errs, f"没有前端报错 {errs}")


async def test_stage_hit_follows_bubbles(stage_page):
    """回复气泡、悬停小泡这些「窗口变大」的地方也只挪虚拟窗口：真窗口不动，收鼠标的区域跟着变、收回后只剩小球"""
    pg, shot, errs = stage_page
    await pg.wait_for_timeout(300)
    p0 = await pg.evaluate("({ ...__mock.pos })")
    await pg.evaluate("__mock.posLog = []")
    await pg.evaluate("showPeek('回复好了，点开看看')"); await pg.wait_for_timeout(500)
    a = await pg.evaluate("({ hit: __mock.hit, box: { ...stage.box }, on: document.querySelector('#peek').classList.contains('on') })")
    check(a["on"] and a["box"]["w"] == 96 + 260 and a["hit"].endswith(",356,156"), f"冒泡：虚拟窗口和收鼠标的区域扩到气泡 {a}")
    await pg.evaluate("hidePeek()"); await pg.wait_for_timeout(600)
    b = await pg.evaluate("({ hit: __mock.hit, box: { ...stage.box }, pos: { ...__mock.pos }, n: __mock.posLog.length })")
    check(b["hit"].endswith(",96,96") and b["pos"] == p0 and b["n"] == 0, f"气泡收回：只剩小球收鼠标，真窗口没动 {b}")
    check(not errs, f"没有前端报错 {errs}")


async def test_morph_frames_sheet(stage_page):
    """照原型时间轴停在几个时刻截图，拼成逐帧对照用的条带（给人看，不判断）"""
    pg, shot, errs = stage_page
    await pg.wait_for_timeout(300)
    await pg.click("#orb"); await pg.wait_for_timeout(1300)
    box = await pg.evaluate("({ ...stage.box })")
    frames = []
    for T in (0, 125, 250, 400, 490, 550, 650, 750, 900):
        await pg.evaluate(f"async () => (await import('./app/morph.js')).morphSeek({T}, -1)")
        await pg.wait_for_timeout(60)
        path = f"{OUT}/morph_T{T:03d}.png"
        r = await pg.evaluate("(() => { const r = document.querySelector('#bar').getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom]; })()")
        await pg.screenshot(path=path, omit_background=True, clip={"x": r[2] - 300, "y": r[1] - 12, "width": 312, "height": 96})
        frames.append(path)
    (OUT and open(f"{OUT}/morph_frames.json", "w").write(json.dumps(frames)))
    check(len(frames) == 9, "逐帧截图")


V = "({ x: __mock.pos.x + stage.box.x, y: __mock.pos.y + stage.box.y, w: stage.box.w, hit: __mock.hit })"


def put(x, y):
    """把小球那块（虚拟窗口）放到屏幕上的 (x, y)，再当作拖完了"""
    return f"__mock.pos = {{ x: {x} - stage.box.x, y: {y} - stage.box.y }}; __mock.moved.forEach((f) => f())"


async def test_stage_dock_peel_hover_screens(stage_page):
    """舞台窗口下：贴边吸附、悬停滑出 / 贴回、贴边时展开收起、悬停小泡、换屏，算的都是小球那块的位置"""
    pg, shot, errs = stage_page
    await pg.wait_for_timeout(300)
    await pg.evaluate(put(1355, 400)); await pg.wait_for_timeout(600)
    v = await pg.evaluate(V)
    check(abs(v["x"] - (1440 - 12 - 72 * 0.9)) < 0.01 and await pg.evaluate("orb.classList.contains('docked')"), f"靠近右边贴边压平 {v}")
    await pg.mouse.move(5, 5)
    await pg.dispatch_event("#orb", "pointerenter"); await pg.wait_for_timeout(700)
    v = await pg.evaluate(V)
    check(abs(v["x"] - (1440 - 12 - 72 - 14 * 72 / 96)) < 0.01, f"指针移上去滑出来 {v}")
    await pg.dispatch_event("#orb", "pointerleave"); await pg.wait_for_timeout(750)
    v = await pg.evaluate(V)
    check(abs(v["x"] - (1440 - 12 - 72 * 0.9)) < 0.01 and v["hit"].endswith(",96,96"), f"移开后贴回去 {v}")
    await pg.click("#orb"); await pg.wait_for_timeout(1300)
    v = await pg.evaluate(V)
    check(await pg.evaluate("S.open") and v["w"] == 364 and not await pg.evaluate("orb.classList.contains('docked')"), f"贴边时点开正常展开 {v}")
    await pg.evaluate("__emit('menu','toggle')"); await pg.wait_for_timeout(1300)
    v = await pg.evaluate(V)
    check(abs(v["x"] - (1440 - 12 - 72 * 0.9)) < 0.01 and await pg.evaluate("orb.classList.contains('docked')") and v["w"] == 96, f"收起后贴回边上 {v}")
    # 悬停小泡
    await pg.evaluate("__mock.cfg.auto_dock = false; __emit('config')"); await pg.wait_for_timeout(200)
    await pg.evaluate(put(600, 400)); await pg.wait_for_timeout(600)
    p0 = await pg.evaluate("({ ...__mock.pos })")
    await pg.mouse.move(5, 5); await pg.wait_for_timeout(100)
    await pg.hover("#orb"); await pg.wait_for_timeout(900)
    v = await pg.evaluate(V)
    n = await pg.eval_on_selector_all("#hvq .x-hvb", "x => x.length")
    c = await pg.evaluate("(() => { const r = document.querySelector('#orb').getBoundingClientRect(); return __mock.pos.x + r.left + r.width / 2; })()")
    check(n == 4 and v["w"] > 96 and abs(c - 648) < 1 and await pg.evaluate("({ ...__mock.pos })") == p0, f"悬停弹出小泡：球留在原地、真窗口不动 {v} cx={c}")
    await pg.evaluate("document.documentElement.dispatchEvent(new PointerEvent('pointerleave'))"); await pg.wait_for_timeout(1000)
    v = await pg.evaluate(V)
    check(v["w"] == 96 and v["x"] == 600 and v["hit"].endswith(",96,96"), f"移开后收起，只剩小球收鼠标 {v}")
    # 换屏：按小球那块的中心算相对位置
    await pg.evaluate("__mock.screens = [{x: 2880, y: 0, w: 2560, h: 1440, scale: 2, primary: false}]; __mock.cursor = [3500, 700]; __mock.posLog = []")
    await pg.wait_for_timeout(1600)
    v = await pg.evaluate(V)
    check(abs(v["x"] - 1968) < 1 and abs(v["y"] - 310.5) < 1, f"鼠标到副屏：小球滑到副屏同样的相对位置 {v}")
    await pg.evaluate("__mock.screens = null; __mock.cursor = null")
    check(not errs, f"没有前端报错 {errs}")


async def test_empty_enter_collapses(stage_page):
    """照原型（ask 的 keydown）：输入框什么都没写就回车 = 收起；写了字回车照常发送"""
    pg, shot, errs = stage_page
    await enable_model(pg)
    await pg.wait_for_timeout(300)
    await pg.click("#orb"); await pg.wait_for_timeout(1100)
    await pg.fill("#ask", "   ")
    await pg.press("#ask", "Enter"); await pg.wait_for_timeout(900)
    st = await pg.evaluate("[S.open, document.body.classList.contains('collapsed'), morphing, document.querySelectorAll('#msgs .m').length]")
    check(st == [False, True, False, 0], f"空输入回车：收起、不发送 {st}")
    check(not errs, f"没有前端报错 {errs}")
