"""把原型录制（tools/record-drag-proto.py）和 Windows 真机录制（构建产物「拖动动效-windows」）按同一录制时刻拼成对照图。

用法：python3 tools/compose-drag.py <Windows 产物目录> <原型输出目录> <输出目录>

输出：
- orb-drag-keyframes.jpg：几个关键时刻，每行「原型 | Windows」，各自取离该时刻最近的一帧（标出实际毫秒），
  图上写拉伸比（宽/高，除以各自静止值，量法同 tools/measure-drag.py）；
- orb-drag-compare.gif：整段动画，上原型下 Windows（甩），再左原型右 Windows（贴边 → 悬停 → 移开），30 帧/秒。
依赖 numpy、Pillow；字体用系统里的 Noto Sans SC / CJK（没有就用默认字体）。
"""
import csv, glob, importlib.util, os, sys

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("measure_drag", os.path.join(HERE, "measure-drag.py"))
md = importlib.util.module_from_spec(spec)
spec.loader.exec_module(md)


def font(size):
    for pat in ["~/.fonts/NotoSansSC*.otf", "/usr/share/fonts/**/NotoSansCJK*.tt*", "/usr/share/fonts/**/NotoSansSC*"]:
        hits = glob.glob(os.path.expanduser(pat), recursive=True)
        if hits:
            return ImageFont.truetype(hits[0], size)
    return ImageFont.load_default()


def frames(d, prefix):
    rows = md.rows(os.path.join(d, "frames.csv"))
    return [(int(r["ms"]), os.path.join(d, f"{prefix}{int(r['frame']):03d}.png")) for r in rows]


def nearest(fs, ms):
    return min(fs, key=lambda f: abs(f[0] - ms))


def main():
    win, proto, out = sys.argv[1], sys.argv[2], sys.argv[3]
    os.makedirs(out, exist_ok=True)
    F, Fs = font(18), font(15)

    wf, pf = frames(win, "f"), frames(proto, "f")
    wd, pd = frames(os.path.join(win, "dock"), "d"), frames(os.path.join(proto, "dock"), "d")
    wbg, pbg = md.clean_bg(wf), md.clean_bg(pf)
    wrest = sum(v for v in (md.ratio(md.load(p), wbg) for t, p in wf if t < 200) if v) / len([1 for t, _ in wf if t < 200])
    prest = sum(v for v in (md.ratio(md.load(p), pbg) for t, p in pf if t < 200) if v) / len([1 for t, _ in pf if t < 200])

    # 关键时刻（录制毫秒）：甩的拉伸峰值、松手（540）后 100 / 130 / 300 / 650ms；贴边停稳、悬停滑出、移开缩回
    keys = [
        ("拖动中（峰值附近）", "drag", 450),
        ("松手后 100ms", "drag", 640),
        ("松手后 130ms（回弹最深）", "drag", 667),
        ("松手后 300ms", "drag", 840),
        ("松手后 650ms", "drag", 1190),
        ("贴边停稳", "dock", 1650),
        ("悬停滑出 100ms", "dock", 1800),
        ("悬停滑出后", "dock", 2030),
        ("移开 100ms", "dock", 2150),
        ("移开缩回后", "dock", 2900),
    ]
    CW, CH = 330, 220
    rows = []
    for label, seg, ms in keys:
        cells = []
        for name, fs, bg, rest in (("原型", pf if seg == "drag" else pd, pbg, prest), ("Windows", wf if seg == "drag" else wd, wbg, wrest)):
            t, path = nearest(fs, ms)
            im = Image.open(path).convert("RGB")
            if seg == "drag":
                # 以小球为中心裁一块（小球位置：和背景差得多的点的中心）
                import numpy as np

                d = (np.abs(md.load(path) - bg).sum(axis=2) > md.THRESH)
                ys, xs = np.nonzero(d)
                cx, cy = (int(xs.mean()), int(ys.mean())) if len(xs) else (im.width // 2, im.height // 2)
                x0 = max(0, min(im.width - CW, cx - CW // 2))
                y0 = max(0, min(im.height - CH, cy - CH // 2))
                im = im.crop((x0, y0, x0 + CW, y0 + CH))
                r = md.ratio(md.load(path), bg)
                note = f"{name} {t}ms  宽/高 {r / rest:.3f}" if r else f"{name} {t}ms"
            else:
                im = im.resize((CW, int(im.height * CW / im.width)))
                if im.height > CH:
                    im = im.crop((0, (im.height - CH) // 2, CW, (im.height - CH) // 2 + CH))
                note = f"{name} {t}ms"
            c = Image.new("RGB", (CW, CH + 24), (24, 22, 34))
            c.paste(im, (0, 24))
            ImageDraw.Draw(c).text((6, 3), note, fill=(240, 236, 228), font=Fs)
            cells.append(c)
        row = Image.new("RGB", (230 + CW * 2 + 8, CH + 24), (24, 22, 34))
        ImageDraw.Draw(row).text((8, (CH + 24) // 2 - 10), label, fill=(240, 236, 228), font=F)
        row.paste(cells[0], (230, 0))
        row.paste(cells[1], (230 + CW + 8, 0))
        rows.append(row)
    sheet = Image.new("RGB", (rows[0].width, sum(r.height + 4 for r in rows)), (12, 11, 18))
    y = 0
    for r in rows:
        sheet.paste(r, (0, y))
        y += r.height + 4
    kp = os.path.join(out, "orb-drag-keyframes.jpg")
    q = 85
    while True:
        sheet.save(kp, quality=q)
        if os.path.getsize(kp) < 1_000_000 or q <= 40:
            break
        q -= 10

    # 动画：30 帧/秒，按录制毫秒取最近的帧
    S = 0.6
    gif = []
    for ms in range(200, 1700, 33):
        a = Image.open(nearest(pf, ms)[1]).convert("RGB")
        b = Image.open(nearest(wf, ms)[1]).convert("RGB")
        a, b = a.resize((int(a.width * S), int(a.height * S))), b.resize((int(b.width * S), int(b.height * S)))
        g = Image.new("RGB", (a.width + 70, a.height * 2 + 4), (12, 11, 18))
        g.paste(a, (70, 0))
        g.paste(b, (70, a.height + 4))
        dr = ImageDraw.Draw(g)
        dr.text((4, a.height // 2 - 9), "原型", fill=(240, 236, 228), font=Fs)
        dr.text((4, a.height * 3 // 2 - 9), "Windows", fill=(240, 236, 228), font=Fs)
        dr.text((4, 4), f"{ms}ms", fill=(240, 236, 228), font=Fs)
        gif.append(g)
    W0, H0 = gif[0].size
    for ms in range(1500, 3000, 33):
        a = Image.open(nearest(pd, ms)[1]).convert("RGB")
        b = Image.open(nearest(wd, ms)[1]).convert("RGB")
        g = Image.new("RGB", (W0, H0), (12, 11, 18))
        sc = min((W0 - 12) / 2 / a.width, (H0 - 24) / a.height)
        a, b = a.resize((int(a.width * sc), int(a.height * sc))), b.resize((int(b.width * sc), int(b.height * sc)))
        g.paste(a, (4, 22))
        g.paste(b, (8 + a.width, 22))
        dr = ImageDraw.Draw(g)
        dr.text((8, 2), f"原型  贴边段 {ms}ms", fill=(240, 236, 228), font=Fs)
        dr.text((12 + a.width, 2), "Windows", fill=(240, 236, 228), font=Fs)
        gif.append(g)
    gp = os.path.join(out, "orb-drag-compare.gif")
    gif[0].save(gp, save_all=True, append_images=gif[1:], duration=33, loop=0, optimize=True)
    print(kp, os.path.getsize(kp))
    print(gp, os.path.getsize(gp))


if __name__ == "__main__":
    main()
