"""小球各表情和原型并排对比（本地 Chromium，不是 Windows 真机）。

用法：python3 tools/orb_states_compare.py <输出目录> [状态,逗号分隔]
- 原型用 http 打开（file:// 下 canvas 污染），视口 1024×768，状态用「状态预览」面板的按钮切换，指针放在 300px 外（眼睛不跟随）。
- 程序页用 tools/mock-tauri.js，把球设成 96 像素（和原型同大，眼睛按 72 画、整体 ×96/72），用 mood() 切换。
- 每个状态在切换后 120 / 300 / 700 / 1500 毫秒各截一张，球心周围 128×128，2 倍像素；左原型、右程序。
- 同时量原型 .x-halo 的大小和位置（按 72 像素球换算），写进 halo.json，给 style.css 的 .halo 用。
输出：<out>/<状态>.png、<out>/grid.png、<out>/halo.json
"""
import asyncio, json, os, sys
from PIL import Image, ImageDraw, ImageFont
from playwright.async_api import async_playwright

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "tools"))
from local_http import serve  # noqa: E402

STATES = ["idle", "blink", "curious", "listen", "vcrec", "think", "work", "done", "confirm", "wait", "sleep"]
TIMES = [120, 300, 700, 1500]
C = 64  # 半边（CSS 像素）

# 原型：每个状态怎么进
PROTO = {
    "idle": "setS('idle')",
    "blink": "setS('idle'); document.getElementById('look').classList.add('blink')",
    "curious": "setS('curious')",
    "listen": "setS('listen')",
    "vcrec": "setS('listen'); orb.classList.add('x-vc-rec'); orb.style.setProperty('--vc-l', '0.7')",
    "think": "setS('think')",
    "work": "setS('work')",
    "done": "setS('done')",
    "confirm": "setS('confirm')",
    "wait": "setS('wait')",
    "sleep": "setS('sleep')",
}
APP = {
    "idle": "mood('idle')",
    "blink": "mood('idle'); document.querySelector('#face').classList.add('blink')",
    "curious": "mood('curious')",
    "listen": "mood('listen')",
    "vcrec": "mood('listen'); document.body.classList.add('vc-rec'); document.body.style.setProperty('--vc-l', '0.7')",
    "think": "mood('think')",
    "work": "mood('work')",
    "done": "mood('done')",
    "confirm": "mood('confirm')",
    "wait": "mood('wait')",
    "sleep": "mood('sleep')",
}
PROTO_RESET = "document.getElementById('look').classList.remove('blink'); orb.classList.remove('x-vc-rec')"
APP_RESET = "document.querySelector('#face').classList.remove('blink'); document.body.classList.remove('vc-rec')"

HALO = """(() => { const h = document.getElementById('halo'), s = document.getElementById('stage').getBoundingClientRect(),
  o = document.getElementById('orb').getBoundingClientRect(), r = h.getBoundingClientRect();
  return { w: r.width, h: r.height, cx: r.left + r.width / 2 - o.left, cy: r.top + r.height / 2 - o.top, op: +getComputedStyle(h).opacity }; })()"""


async def proto_shots(b, url, states, out):
    ctx = await b.new_context(viewport={"width": 1024, "height": 768}, device_scale_factor=2)
    pg = await ctx.new_page()
    await pg.goto(url + "/index.html")
    await pg.wait_for_timeout(1800)
    await pg.evaluate("document.getElementById('pnlTog').click()")
    await pg.mouse.move(60, 700)
    await pg.wait_for_timeout(600)
    # setState 在闭包里：用面板按钮
    await pg.evaluate("""window.setS = (s) => document.querySelector('#btns button[data-s="' + s + '"]').click(); window.orb = document.getElementById('orb');""")
    halo, res = {}, {}
    for st in states:
        await pg.evaluate("setS('idle')")
        await pg.evaluate(PROTO_RESET)
        await pg.wait_for_timeout(900)
        r = await pg.evaluate("(() => { const r = document.getElementById('orb').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()")
        await pg.evaluate(PROTO[st])
        t0 = 0
        imgs = []
        for t in TIMES:
            await pg.wait_for_timeout(t - t0)
            t0 = t
            imgs.append(await pg.screenshot(clip={"x": r[0] - C, "y": r[1] - C, "width": 2 * C, "height": 2 * C}))
        halo[st] = await pg.evaluate(HALO)
        res[st] = imgs
    await ctx.close()
    return res, halo


async def app_shots(b, url, states):
    ctx = await b.new_context(viewport={"width": 120, "height": 120}, device_scale_factor=2)
    pg = await ctx.new_page()
    await pg.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
    await pg.goto(url + "/index.html")
    await pg.wait_for_timeout(500)
    await pg.evaluate("""() => { __mock.cfg.orb_size = 96; __mock.cfg.models = [{ id: 1, name: "", base_url: "https://api.openai.com/v1", model: "m", vision: true, no_key: false, has_key: true }];
      __mock.cfg.default_model = 1; __emit("config"); }""")
    await pg.wait_for_timeout(600)
    res = {}
    for st in states:
        await pg.evaluate("mood('idle')")
        await pg.evaluate(APP_RESET)
        await pg.wait_for_timeout(900)
        r = await pg.evaluate("(() => { const r = document.getElementById('orb').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()")
        await pg.evaluate(APP[st])
        t0 = 0
        imgs = []
        for t in TIMES:
            await pg.wait_for_timeout(t - t0)
            t0 = t
            # 程序窗口透明：垫一块原型的深蓝底，眼睛看得清
            await pg.evaluate("document.documentElement.style.background = '#1a1640'")
            x0, y0 = max(0, r[0] - C), max(0, r[1] - C)
            png = await pg.screenshot(clip={"x": x0, "y": y0, "width": min(r[0] + C, 120) - x0, "height": min(r[1] + C, 120) - y0})
            imgs.append((png, (x0 - (r[0] - C)) * 2, (y0 - (r[1] - C)) * 2))
        res[st] = imgs
    await ctx.close()
    return res


def grid(out, states, P, A):
    import io
    font = ImageFont.load_default()
    S = 2 * C * 2
    rows = []
    for st in states:
        row = Image.new("RGB", (len(TIMES) * (2 * S + 12) + 90, S + 18), (20, 20, 28))
        d = ImageDraw.Draw(row)
        d.text((4, S // 2), st, fill=(255, 255, 255), font=font)
        for i, t in enumerate(TIMES):
            x = 90 + i * (2 * S + 12)
            p = Image.open(io.BytesIO(P[st][i])).convert("RGB")
            png, ox, oy = A[st][i]
            a = Image.open(io.BytesIO(png)).convert("RGB")
            row.paste(p.resize((S, S)), (x, 16))
            ai = Image.new("RGB", (S, S), (26, 22, 64))
            ai.paste(a, (round(ox), round(oy)))
            row.paste(ai, (x + S, 16))
            d.text((x + 4, 2), f"{t}ms  proto | app", fill=(200, 200, 200), font=font)
        row.save(os.path.join(out, st + ".png"))
        rows.append(row)
    g = Image.new("RGB", (rows[0].width, sum(r.height for r in rows)), (0, 0, 0))
    y = 0
    for r in rows:
        g.paste(r, (0, y))
        y += r.height
    g.save(os.path.join(out, "grid.png"))


async def main():
    out = sys.argv[1]
    states = sys.argv[2].split(",") if len(sys.argv) > 2 and sys.argv[2] else STATES
    os.makedirs(out, exist_ok=True)
    async with async_playwright() as p:
        b = await p.chromium.launch()
        with serve(os.path.join(ROOT, "design-reference")) as u:
            P, halo = await proto_shots(b, u, states, out)
        with serve(os.path.join(ROOT, "src")) as u:
            A = await app_shots(b, u, states)
        await b.close()
    # 原型 96 像素球 → 72：×0.75；圆心相对球的左上角
    h72 = {k: {kk: round(vv * 0.75, 2) if kk != "op" else vv for kk, vv in v.items()} for k, v in halo.items()}
    json.dump({"proto96": halo, "at72": h72}, open(os.path.join(out, "halo.json"), "w"), ensure_ascii=False, indent=1)
    grid(out, states, P, A)


asyncio.run(main())
