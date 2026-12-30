import io

from PIL import Image

from ui_support import check, enable_model

# 原型（design-reference/index.html renderOrb）用整张壁纸做逐像素折射：球里是身后的桌面（倒过来、边上压缩），
# 再叠中心压暗、深海军蓝偏色和房间反射。程序里底图由 lens_backdrop 截（假后端用 __mock.lens 给一张图）；
# 拿不到底图时退回原型画布被污染时的纯色 #1a1640，球心约 (31,25,54) 的深海军蓝。
WARM = (246, 132, 105)  # 审计壁纸在球旁边的颜色
COOL = (40, 110, 230)
WHITE = (255, 255, 255)


def lum(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def sample(png, bg, cx, cy, k=2, half=3):
    im = Image.open(io.BytesIO(png)).convert("RGBA")
    desk = Image.new("RGBA", im.size, bg + (255,))
    desk.alpha_composite(im)
    px = [desk.getpixel((x, y)) for x in range((cx - half) * k, (cx + half + 1) * k) for y in range((cy - half) * k, (cy + half + 1) * k)]
    return tuple(round(sum(p[i] for p in px) / len(px)) for i in range(3))


# 假后端的底图：left 是左半边的颜色，right 是右半边的（物理像素按请求的区域画）
SET_LENS = """([left, right, sig]) => {
    __mock.lens = (a) => {
        const c = document.createElement('canvas'); c.width = a.w; c.height = a.h;
        const g = c.getContext('2d');
        g.fillStyle = `rgb(${left})`; g.fillRect(0, 0, a.w / 2, a.h);
        g.fillStyle = `rgb(${right})`; g.fillRect(a.w / 2, 0, a.w - a.w / 2, a.h);
        return { url: c.toDataURL('image/png'), sig };
    };
}"""
MID = """(() => { const c = document.querySelector('#orb .lens'), g = c.getContext('2d');
    const m = g.getImageData(c.width >> 1, c.height >> 1, 1, 1).data, t = g.getImageData(c.width * 0.3 | 0, c.height * 0.06 | 0, 1, 1).data;
    return { w: c.width, mid: [...m], top: [...t], n: (__mock.lensArgs || []).length, last: (__mock.lensArgs || []).slice(-1)[0] || null }; })()"""


async def test_orb_material(orb_page_72):
    pg, shot, errs = orb_page_72
    await pg.wait_for_function("document.body.classList.contains('collapsed')")
    await pg.wait_for_timeout(300)
    r = await pg.evaluate("(() => { const b = document.querySelector('#orb').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2, b.width]; })()")
    cx, cy = round(r[0]), round(r[1])

    # 1) 没有底图（macOS 没授权、老系统、截图失败）：原型的纯色退化外观，深海军蓝内核
    png = await pg.screenshot(omit_background=True)
    for name, bg in (("暖色壁纸", WARM), ("白底", WHITE)):
        c = sample(png, bg, cx, cy + 14)  # 眼睛在 25–46px，球心下方 14px 正好在眼睛下面
        check(lum(c) < 60 and c[2] >= c[0], f"没有底图时{name}上球心退回深海军蓝内核（原型约 31,25,54）：{c} 亮度 {lum(c):.0f}")
    o = await pg.evaluate(MID)
    check(o["w"] > 0 and o["mid"][3] == 255 and o["mid"][2] > o["mid"][0], f"没有底图时透镜画布中心是不透明的深蓝 {o['mid']}")
    check(lum(o["top"]) > lum(o["mid"]) + 20, f"球的左上边缘有窗户反射高光 {o['top']} > {o['mid']}")
    fallback = o["mid"]

    # 2) 有底图（暖色桌面）：球心颜色跟着底图走（原型同公式：暖色 ×0.628 → 偏海军蓝 15% → 混 10% 房间反射，约 126,71,62）
    await pg.evaluate(SET_LENS, ["246,132,105", "246,132,105", 11])
    await pg.evaluate("refreshLens(true)")
    await pg.wait_for_timeout(200)
    o = await pg.evaluate(MID)
    a = o["last"]
    check(a and a["knownSig"] is None and a["w"] == a["h"] and a["w"] >= 2 * 2.3 * 34 * 2,
          f"截球心周围约 2.3R 见方的一块（物理像素），强制截不带指纹 {a}")
    check(a["wx"] == 2600 and a["wy"] == 760 and a["ww"] == 192 and a["wh"] == 192, f"把窗口矩形传给程序，算指纹时排除小球自己 {a}")
    m = o["mid"]
    check(m[0] > m[2] + 40 and 100 < m[0] < 160 and m != fallback, f"暖色桌面上球心透出暖色（折射桌面，不是固定深蓝）{m}")
    await shot("orb_material_warm")
    png = await pg.screenshot(omit_background=True)
    c = sample(png, WARM, cx, cy + 14)
    check(c[0] > c[2] + 30, f"暖色壁纸上叠出来的球心偏暖 {c}")

    # 3) 指纹没变：程序只回指纹，不换图
    n0 = o["n"]
    await pg.evaluate("refreshLens(false)")
    await pg.wait_for_timeout(100)
    o = await pg.evaluate(MID)
    check(o["n"] == n0 + 1 and o["last"]["knownSig"] == 11 and o["mid"] == m, f"每 3 秒的检查带上指纹，没变就不重画 {o['last']}")
    b = o["last"]
    check((b["x"], b["y"], b["w"]) == (a["x"], a["y"], a["w"]), f"小球在呼吸、漂浮，截的区域也不跟着抖（不然指纹永远对不上）{a} → {b}")

    # 4) 换成冷色桌面：球心跟着变蓝
    await pg.evaluate(SET_LENS, ["40,110,230", "40,110,230", 12])
    await pg.evaluate("refreshLens(true)")
    await pg.wait_for_timeout(200)
    o = await pg.evaluate(MID)
    check(o["mid"][2] > o["mid"][0] + 60, f"冷色桌面上球心透出蓝色 {o['mid']}")

    # 5) 拖动中：不重截，用最后一张底图加窗口偏移（左暖右冷，窗口往左挪 → 球心对着图右边的冷色更远，往右挪 → 对着暖色）
    await pg.evaluate(SET_LENS, ["246,132,105", "40,110,230", 13])
    await pg.evaluate("refreshLens(true)")
    await pg.wait_for_timeout(200)
    o = await pg.evaluate(MID)
    n0 = o["n"]
    # 折射把影像倒过来：球心正好在两半的分界上，往左挪 50 物理像素后球心取样落在左半（暖）
    await pg.evaluate("__mock.moved.forEach((f) => f({ payload: { x: 2600 - 50, y: 760 } }))")
    await pg.wait_for_timeout(120)
    left = (await pg.evaluate(MID))["mid"]
    await pg.evaluate("__mock.moved.forEach((f) => f({ payload: { x: 2600 + 50, y: 760 } }))")
    await pg.wait_for_timeout(120)
    o = await pg.evaluate(MID)
    right = o["mid"]
    check(left[0] > left[2] + 30 and right[2] > right[0] + 30 and o["n"] == n0,
          f"拖动时按窗口偏移重画、不重截：往左 {left} 偏暖，往右 {right} 偏冷，截图次数不变")
    # 停稳后（settle）强制重截一次
    await pg.wait_for_timeout(900)
    o = await pg.evaluate(MID)
    check(o["n"] > n0 and o["last"]["knownSig"] is None, f"停稳后强制重截 {o['last']}")

    # 6) 胶囊（core = 0 的清透胶囊）：照原型透出清晰的桌面 —— 展开前用 lens_backdrop 截胶囊那一行（不是卡片的毛玻璃底图）
    await enable_model(pg)
    await pg.evaluate(SET_LENS, ["246,132,105", "246,132,105", 21])
    await pg.evaluate("""(() => { const c = document.createElement('canvas'); c.width = 91; c.height = 91;
        const g = c.getContext('2d'); g.fillStyle = 'rgb(40,110,230)'; g.fillRect(0, 0, 91, 91);
        __mock.backdrop = c.toDataURL('image/jpeg'); })()""")
    n0 = len(await pg.evaluate("__mock.lensArgs || []"))
    await pg.evaluate("expand()")
    await pg.wait_for_timeout(900)
    cap = """(() => { const c = document.querySelector('.cap-lens'), g = c.getContext('2d');
        return { w: c.width, h: c.height, cw: c.offsetWidth, mid: [...g.getImageData(c.width >> 1, c.height >> 1, 1, 1).data],
                 end: [...g.getImageData(c.width - 6, c.height >> 1, 1, 1).data] }; })()"""
    c = await pg.evaluate(cap)
    la = await pg.evaluate("__mock.lensArgs")
    a = la[-1] if len(la) > n0 else None
    check(a and a["knownSig"] is None and a["w"] > 2 * a["h"] and a["h"] >= 2 * 72,
          f"展开时用 lens_backdrop 截胶囊那一行（强制截，横向一条，上下留出折射余量）{a}")
    check(c["cw"] > 200 and c["mid"][3] == 255 and c["mid"][0] > c["mid"][2] + 60 and c["end"][0] > c["end"][2] + 40,
          f"胶囊透出 lens_backdrop 截的暖色桌面，而不是卡片的冷色毛玻璃底图 {c}")
    await shot("orb_material_capsule")
    await pg.evaluate("collapse()")
    await pg.wait_for_timeout(900)
    # 截不到（老系统、macOS 没授权）：Windows 上退回卡片那张底图
    await pg.evaluate("__mock.lens = null")
    await pg.evaluate("expand()")
    await pg.wait_for_timeout(900)
    c = await pg.evaluate(cap)
    check(c["mid"][3] == 255 and c["mid"][2] > c["mid"][0] + 60, f"截不到胶囊那一行时退回卡片的底图 {c}")
    await pg.evaluate("collapse()")
    await pg.wait_for_timeout(900)
    await pg.evaluate("__mock.backdrop = null")
    await pg.evaluate("expand()")
    await pg.wait_for_timeout(900)
    c = await pg.evaluate(cap)
    check(c["mid"][3] == 255 and lum(c["mid"]) < 40 and c["mid"][2] > c["mid"][0], f"什么底图都没有时胶囊退回深色玻璃 {c}")
    check(not errs, f"没有报错 {errs}")
