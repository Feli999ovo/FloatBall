"""小球材质取色表：Windows 真机帧 vs http 原型帧，同一相对位置（按球半径 R 归一）取平均色。

用法：python3 tools/orb_color_table.py <Windows 场景帧目录> <原型场景帧目录> [--guess X,Y] [--scale 0.75]

每帧先拟合球的圆（从猜的球心往外找最外一圈低饱和亮边，最小二乘拟圆），
再在球心下 0.4R、左 0.6R、上 0.6R、下 0.75R、左上（-0.45R,-0.45R）、左边缘 0.9R 取 3×3 平均，
最后对所有帧取平均。两边球大小不同（程序默认 72px，原型 96px）也能比。需要 numpy、Pillow。
"""
import glob
import sys

import numpy as np
from PIL import Image

PTS = [
    ("球心下0.4R", 0, 0.4),
    ("左0.6R", -0.6, 0),
    ("上0.6R", 0, -0.6),
    ("下0.75R", 0, 0.75),
    ("左上", -0.45, -0.45),
    ("左边缘0.9R", -0.9, 0),
]


def fit(a, guess, rmin=20, rmax=58):
    mx, mn = a.max(2), a.min(2)
    cand = ((mx - mn) < 55) & (mx > 150)
    cx, cy = guess
    pts = []
    for t in np.linspace(0, 2 * np.pi, 90, endpoint=False):
        best = None
        for r in np.arange(rmin, rmax, 0.5):
            x, y = int(round(cx + r * np.cos(t))), int(round(cy + r * np.sin(t)))
            if 0 <= x < a.shape[1] and 0 <= y < a.shape[0] and cand[y, x]:
                best = (x, y)
        if best:
            pts.append(best)
    p = np.array(pts, float)
    A = np.c_[2 * p[:, 0], 2 * p[:, 1], np.ones(len(p))]
    b = (p**2).sum(1)
    for _ in range(3):
        s = np.linalg.lstsq(A, b, rcond=None)[0]
        x0, y0 = s[0], s[1]
        R = np.sqrt(s[2] + x0 * x0 + y0 * y0)
        k = np.abs(np.hypot(p[:, 0] - x0, p[:, 1] - y0) - R) < 2.5
        A, b, p = A[k], b[k], p[k]
    return x0, y0, R


def table(d, guess, scale=1.0):
    acc = np.zeros((len(PTS), 3))
    n = 0
    for f in sorted(glob.glob(d + "/f_*.jpg")):
        im = Image.open(f).convert("RGB")
        g = guess
        if scale != 1.0:
            im = im.resize((round(im.width * scale), round(im.height * scale)), Image.LANCZOS)
            g = (guess[0] * scale, guess[1] * scale)
        a = np.asarray(im).astype(float)
        x0, y0, R = fit(a, g, 20 * min(scale, 1), 58)
        for i, (_, dx, dy) in enumerate(PTS):
            x, y = int(round(x0 + dx * R)), int(round(y0 + dy * R))
            acc[i] += a[y - 1 : y + 2, x - 1 : x + 2].reshape(-1, 3).mean(0)
        n += 1
    return acc / max(n, 1), n


def main():
    w, p = sys.argv[1], sys.argv[2]
    guess = (218, 157)
    if "--guess" in sys.argv:
        guess = tuple(float(v) for v in sys.argv[sys.argv.index("--guess") + 1].split(","))
    tw, nw = table(w, guess)
    # --scale 0.75：把原型帧缩到程序的小球大小（96→72）再取，边缘那几个点不受 3×3 取样相对大小影响
    sc = float(sys.argv[sys.argv.index("--scale") + 1]) if "--scale" in sys.argv else 1.0
    tp, np_ = table(p, guess, sc)
    print(f"| 位置 | Windows（{nw} 帧平均） | 原型（{np_} 帧平均） | 差（最大通道） |")
    print("|---|---|---|---|")
    worst = 0
    for i, (name, _, _) in enumerate(PTS):
        a, b = tw[i].round().astype(int), tp[i].round().astype(int)
        d = int(np.abs(a - b).max())
        worst = max(worst, d)
        print(f"| {name} | ({a[0]},{a[1]},{a[2]}) | ({b[0]},{b[1]},{b[2]}) | {d} |")
    print(f"\n最大差 {worst}")


if __name__ == "__main__":
    main()
