import io

from PIL import Image

from ui_support import check, enable_model

# 原型（design-reference/index.html shadeGlass，拿不到底图时身后 = #1a1640）在暖色壁纸上的球心取色约 (31,25,54)；
# 改之前程序透出身后壁纸，同一点是 (147,84,66)。这里把小球截图（透明背景）叠到亮色底上，取球心下方、眼睛以下 7×7 的平均色。
WARM = (246, 132, 105)  # 审计壁纸在球旁边的颜色
WHITE = (255, 255, 255)


def lum(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def sample(png, bg, cx, cy, k=2, half=3):
    im = Image.open(io.BytesIO(png)).convert("RGBA")
    desk = Image.new("RGBA", im.size, bg + (255,))
    desk.alpha_composite(im)
    px = [desk.getpixel((x, y)) for x in range((cx - half) * k, (cx + half + 1) * k) for y in range((cy - half) * k, (cy + half + 1) * k)]
    return tuple(round(sum(p[i] for p in px) / len(px)) for i in range(3))


async def test_orb_material(orb_page):
    pg, shot, errs = orb_page
    await pg.wait_for_function("document.body.classList.contains('collapsed')")
    await pg.wait_for_timeout(300)
    r = await pg.evaluate("(() => { const b = document.querySelector('#orb').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2, b.width]; })()")
    cx, cy = round(r[0]), round(r[1])
    png = await pg.screenshot(omit_background=True)
    for name, bg in (("暖色壁纸", WARM), ("白底", WHITE)):
        c = sample(png, bg, cx, cy + 14)  # 眼睛在 25–46px，球心下方 14px 正好在眼睛下面
        check(lum(c) < 60 and c[2] >= c[0], f"{name}上球心是深海军蓝内核（原型约 31,25,54）：{c} 亮度 {lum(c):.0f}")
    # 透镜画布本身：中心不透明、偏蓝；边缘有反射（比中心亮）
    o = await pg.evaluate("""(() => { const c = document.querySelector('#orb .lens'), g = c.getContext('2d');
        const m = g.getImageData(c.width >> 1, c.height >> 1, 1, 1).data, t = g.getImageData(c.width * 0.3 | 0, c.height * 0.06 | 0, 1, 1).data;
        return { w: c.width, mid: [...m], top: [...t] }; })()""")
    check(o["w"] > 0 and o["mid"][3] == 255 and o["mid"][2] > o["mid"][0], f"球的透镜画布中心不透明的深蓝 {o['mid']}")
    check(lum(o["top"]) > lum(o["mid"]) + 20, f"球的左上边缘有窗户反射高光 {o['top']} > {o['mid']}")

    # 胶囊（core = 0 的清透胶囊，身后同样是 #1a1640）：展开后量画布中心
    await enable_model(pg)
    await pg.evaluate("expand()")
    await pg.wait_for_timeout(900)
    c = await pg.evaluate("""(() => { const c = document.querySelector('.cap-lens'), g = c.getContext('2d');
        return { w: c.width, h: c.height, cw: c.offsetWidth, mid: [...g.getImageData(c.width >> 1, c.height >> 1, 1, 1).data] }; })()""")
    check(c["cw"] > 200 and c["mid"][3] == 255 and lum(c["mid"]) < 40 and c["mid"][2] > c["mid"][0], f"胶囊是深色玻璃，不透出身后 {c}")
    await shot("orb_material_capsule")
    check(not errs, f"没有报错 {errs}")
