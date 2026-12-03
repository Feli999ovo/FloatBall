from ui_support import OUT, check

# 小球中心（窗口里的 CSS 像素）、眼睛偏移、呼吸层的缩放、文件卡
STATE = """(() => { const o = document.querySelector('#orb'), r = o.getBoundingClientRect(), b = getComputedStyle(o.querySelector('.breath')).transform,
    m = b.match(/matrix\\(([^,]+),[^,]+,[^,]+,([^,]+)/), c = document.querySelector('#feedCard');
    const bx = document.body.getBoundingClientRect(), cr = c.getBoundingClientRect();
    return { cls: o.className, cx: r.left + r.width / 2, cy: r.top + r.height / 2, w: bx.width, h: bx.height, hit: __mock.hit,
             ccx: cr.left + cr.width / 2, ccy: cr.top + cr.height / 2,
             lx: parseFloat(o.style.getPropertyValue('--lx')) || 0, ly: parseFloat(o.style.getPropertyValue('--ly')) || 0,
             sx: m ? parseFloat(m[1]) : 1, sy: m ? parseFloat(m[2]) : 1, card: c.classList.contains('on'), cardOp: getComputedStyle(c).opacity,
             pos: __mock.pos, open: S.open, chips: [...document.querySelectorAll('#attach .chip span')].map((s) => s.textContent),
             ph: document.querySelector('#ask').placeholder }; })()"""

# Windows 上程序自己发 filedrop；位置是窗口客户区里的物理像素（测试页 devicePixelRatio = 2）
EMIT = "([t, x, y, paths]) => __emit('filedrop', { type: t, paths, position: { x: x * 2, y: y * 2 } })"


# 真机上改窗口大小 / 位置、读窗口位置要等 IPC 和系统（几十毫秒）：mock 是瞬间的，测不出会不会有空帧。这里给每次调用加上 LAG 毫秒。
# 用的是舞台窗口（Windows / macOS 的做法，见 src/app/stage.js）：「窗口」变大只是网页里挪框，一帧都不藏、小球不动
LAG = 80
SLOW = """(lag) => { const w = __TAURI__.window.getCurrentWindow();
    for (const k of ['setSize', 'setPosition', 'outerPosition']) { const f = w[k]; w[k] = async (...v) => { await new Promise((r) => setTimeout(r, lag)); return f(...v); }; } }"""
# 每帧记下：内容藏着没有、小球中心在屏幕上的位置（窗口位置 + 窗口里的位置）。没藏着的帧里小球跳到别处 = 真机上的闪烁
REC = """(() => { const o = document.querySelector('#orb'), a = document.querySelector('#app'), c = document.querySelector('#feedCard');
    window.__rec = []; const f = (t) => { if (!window.__rec) return;
    const r = o.getBoundingClientRect(); __rec.push({ t, hid: document.body.classList.contains('resizing'),
      op: getComputedStyle(a).opacity, cv: getComputedStyle(c).visibility,
      x: __mock.pos.x + r.left + r.width / 2, y: __mock.pos.y + r.top + r.height / 2 });
    requestAnimationFrame(f); }; requestAnimationFrame(f); })()"""
STOP = "(() => { const r = window.__rec; window.__rec = null; return r; })()"


def spans(rec):
    """藏着的连续几段，各多少毫秒"""
    out, t0 = [], None
    for f in rec:
        if f["hid"] and t0 is None:
            t0 = f["t"]
        elif not f["hid"] and t0 is not None:
            out.append(round(f["t"] - t0))
            t0 = None
    if t0 is not None:
        out.append(round(rec[-1]["t"] - t0))
    return out


def jumps(rec, o):
    return [f for f in rec if not f["hid"] and (abs(f["x"] - o[0]) > 1 or abs(f["y"] - o[1]) > 1)]


async def emit(pg, t, x=0, y=0, paths=None):
    await pg.evaluate(EMIT, [t, x, y, paths or []])


async def test_drop_file_on_orb(stage_page):
    """拖文件到小球上：变大睁眼、眼睛盯着文件、放下吞一口后文件进附件；离开时恢复；展开时也能拖"""
    pg, shot, errs = stage_page
    await pg.wait_for_timeout(300)
    s0 = await pg.evaluate(STATE)
    check(s0["w"] == 96 and "s-feed" not in s0["cls"], f"收起时窗口是小球大小 {s0['w']}")
    p0 = dict(s0["pos"])
    o0 = (p0["x"] + s0["cx"], p0["y"] + s0["cy"])
    await pg.evaluate(SLOW, LAG)

    # 1 文件从左下进来：窗口扩成以小球为中心的方块（小球在屏幕上不动），球变大、眼睛看向左下
    await pg.evaluate(REC)
    await emit(pg, "enter", s0["cx"] - 30, s0["cy"] + 30, ["/Users/j/季度复盘.txt"])
    await pg.wait_for_timeout(900)
    rec = await pg.evaluate(STOP)
    s = await pg.evaluate(STATE)
    sp = spans(rec)
    check(not jumps(rec, o0), f"扩「窗口」时每一帧小球都在原地（不闪到别处） {jumps(rec, o0)[:2]}")
    check(not sp and all(f["op"] == "1" for f in rec), f"扩「窗口」一帧都不藏（窗口调用延迟 {LAG}ms 也一样） {sp}ms")
    check(s["pos"] == p0, f"真窗口没动 {p0}→{s['pos']}")
    check(s["hit"].endswith(",220,220"), f"收鼠标的区域扩到方块 {s['hit']}")
    check("s-feed" in s["cls"], f"文件进来小球进入喂食状态 {s['cls']}")
    check(s["w"] == 220 and s["h"] == 220, f"窗口扩成 220 方块放得下涟漪和文件卡 {s['w']}x{s['h']}")
    check(abs((s["pos"]["x"] + s["cx"]) - (p0["x"] + s0["cx"])) < 1 and abs((s["pos"]["y"] + s["cy"]) - (p0["y"] + s0["cy"])) < 1,
          f"扩窗口时小球在屏幕上不动 {p0}→{s['pos']}")
    check(abs(s["sx"] - 1.25) < 0.02 and abs(s["sy"] - 1.25) < 0.02, f"球变大到 1.25 倍（照原型） {s['sx']},{s['sy']}")
    check(s["card"] and s["cardOp"] == "1", "文件卡跟着指针出现")
    check(abs(s["ccx"] - (s0["cx"] - 30)) < 4 and abs(s["ccy"] - (s0["cy"] + 30)) < 4,
          f"文件卡在指针那里（虚拟窗口里定位换算对） {s['ccx']:.1f},{s['ccy']:.1f} vs {s0['cx'] - 30:.1f},{s0['cy'] + 30:.1f}")
    check(s["lx"] < -1 and s["ly"] > 1, f"眼睛朝左下看文件 {s['lx']},{s['ly']}")
    eye = await pg.evaluate("(() => { const e = getComputedStyle(document.querySelector('#orb .eye.l')); return [parseFloat(e.width), parseFloat(e.height)]; })()")
    check(all(abs(v - 14.4) < 0.1 for v in eye), f"睁圆眼（原型 16px × 0.9） {eye}")
    await shot("drop_feed_near")

    # 2 文件挪到右上：眼睛跟过去；靠近时摆幅更大
    await emit(pg, "over", s["cx"] + 25, s["cy"] - 25)
    await pg.wait_for_timeout(600)
    s2 = await pg.evaluate(STATE)
    check(s2["lx"] > 1 and s2["ly"] < -1, f"眼睛跟着文件转到右上 {s2['lx']},{s2['ly']}")
    check(abs(s2["lx"]) > 4, f"靠近时眼睛摆得更大（原型 9 → 8.1） {s2['lx']}")

    # 3 拖走：恢复原样，窗口缩回小球大小、回到原位
    await pg.evaluate(REC)
    await emit(pg, "leave")
    await pg.wait_for_timeout(900)
    rec = await pg.evaluate(STOP)
    s3 = await pg.evaluate(STATE)
    sp = spans(rec)
    check(not jumps(rec, o0) and not sp, f"缩回时也一帧不藏、小球不闪到别处 {sp}ms {jumps(rec, o0)[:2]}")
    check("s-feed" not in s3["cls"] and not s3["card"], f"离开后小球恢复 {s3['cls']}")
    check(s3["w"] == 96 and s3["pos"] == p0 and s3["hit"].endswith(",96,96"), f"离开后「窗口」缩回小球、只剩小球收鼠标 {s3['w']} {s3['pos']} {s3['hit']}")
    check(s3["lx"] == 0 and s3["ly"] == 0, "离开后眼睛回正")
    await pg.wait_for_timeout(500)
    check(abs((await pg.evaluate(STATE))["sx"] - 1) < 0.05, "离开后球回到原来大小")

    # 4 再拖进来放下：文件飞进球心 → 大口吞 → 消化打嗝 → 附件出现、展开对话
    await emit(pg, "enter", s0["cx"] - 30, s0["cy"] + 30, ["/Users/j/季度复盘.txt"])
    await pg.wait_for_timeout(600)
    c = await pg.evaluate(STATE)
    await pg.evaluate(REC)
    await emit(pg, "drop", c["cx"] - 20, c["cy"] + 20, ["/Users/j/季度复盘.txt"])
    t0 = await pg.evaluate("performance.now()")
    await emit(pg, "drop", c["cx"] - 20, c["cy"] + 20, ["/Users/j/季度复盘.txt"])  # 重复的事件不算第二次
    # 系统拖放结束后指针回到网页、落在球上（pointerenter）：吞的过程中不弹悬停小泡（真机录到过：小泡按方块的左上角排版面，球跳到左上 60 多像素）
    await pg.mouse.move(c["cx"], c["cy"])
    await pg.wait_for_timeout(150)
    fly = await pg.evaluate("document.querySelector('#feedCard').getAnimations().length")
    check(fly == 1, f"放下后文件卡沿弧线飞向球心 {fly}")
    await pg.wait_for_timeout(450)  # 450ms 飞完
    g = await pg.evaluate(STATE)
    check("gulp" in g["cls"] and "eat" in g["cls"] and not g["card"], f"文件飞进球心后吞一口 {g['cls']}")
    check(not await pg.evaluate("hv.shown || document.querySelector('#hvq').classList.contains('on')"), "指针停在球上也不弹悬停小泡（吞的过程中）")
    await pg.screenshot(path=f"{OUT}/drop_feed_gulp.png", omit_background=True)
    await pg.wait_for_timeout(max(0, 1350 - int(await pg.evaluate("performance.now()") - t0)))
    d = await pg.evaluate(STATE)
    check("digest" in d["cls"] and "happy" in d["cls"] and "gulp" not in d["cls"], f"吞下后消化、眯眼笑 {d['cls']}")
    check(d["chips"] == [], "动画放完之前附件还没出现")
    await pg.wait_for_timeout(1500)
    rec = await pg.evaluate(STOP)
    e = await pg.evaluate(STATE)
    check(not spans(rec) and not jumps([f for f in rec if f["t"] < rec[0]["t"] + 1300], o0), f"吞完直接从方块展开对话：一帧不藏，小球不闪 {spans(rec)}ms")
    check(not any(k in e["cls"].split() for k in ("gulp", "eat", "digest", "happy")), f"吞完表情恢复 {e['cls']}")
    check(e["chips"] == ["季度复盘.txt"], f"吞完文件进附件（只进一次） {e['chips']}")
    check(e["open"] and e["ph"] == "拿它做什么？", "吞完展开对话问拿它做什么")
    calls = await pg.evaluate("__mock.calls.filter((c) => c === 'read_text_file').length")
    check(calls == 1, f"重复的 drop 只读一次文件 {calls}")
    await shot("drop_feed_attached")

    # 5 展开状态（卡片开着）也能拖：不扩窗口，照样吞一口进附件
    await pg.wait_for_timeout(600)
    o = await pg.evaluate(STATE)
    await emit(pg, "enter", o["cx"] + 110, o["cy"] - 70, ["/Users/j/notes.md"])
    await pg.wait_for_timeout(400)
    o2 = await pg.evaluate(STATE)
    check("s-feed" in o2["cls"] and o2["w"] == o["w"] and o2["h"] == o["h"], f"展开时文件进来不改窗口大小 {o['w']}x{o['h']}→{o2['w']}x{o2['h']}")
    check(o2["card"] and o2["lx"] > 0 and o2["ly"] < 0, f"展开时眼睛也盯着文件（右上） {o2['lx']},{o2['ly']}")
    await shot("drop_feed_open")
    await emit(pg, "drop", o["cx"] + 100, o["cy"] - 60, ["/Users/j/notes.md"])
    await pg.wait_for_timeout(2200)
    o3 = await pg.evaluate(STATE)
    check(o3["chips"] == ["季度复盘.txt", "notes.md"], f"展开时放下的文件也进附件 {o3['chips']}")
    check(o3["open"], "展开状态保持")
    check(not errs, f"没有前端报错 {errs}")
