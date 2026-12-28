"""量拖动录制：把 Windows 真机录的帧（构建产物「拖动动效-windows」）和原型录的帧（tools/record-drag-proto.py）
按同一录制时间轴对齐，输出同时刻的拉伸比和悬停滑出的起步时刻。

用法：python3 tools/measure-drag.py <Windows 产物目录> <原型输出目录> [<输出 csv>]

拉伸比 = 小球的宽 / 高（按二阶矩算的椭圆两轴之比，亚像素），再除以各自按下前静止时的值（阴影、溢光让它本来就不是 1，见 rest）。
量法：拼一张没有小球的背景（左半边取最后一帧、右半边取第一帧：小球从左边甩到右边），
和每一帧逐像素比，差得多的点就是小球。
Windows 截帧间隔不均（约 30–48ms），原型每 1/30 秒一帧：Windows 的值按录制毫秒线性插到原型的帧时刻上。
原型另有「计算」列：probe.csv 里玻璃 transform 的 scaleX / scaleY（每 1/60 秒一个，取同一时刻）。

起步、悬停滑出与缩回：光标越过 4px（293ms）/ 移到贴边的球上（贴边段 1700ms）/ 移开（2050ms）之后，
Windows 看 winmoves.csv（录制脚本另一线程每 1ms 记的窗口挪动）里窗口 x 第一次变的时刻，原型看 probe.csv 里小球位置第一次变的时刻。
依赖 numpy、Pillow。
"""
import csv, os, sys

import numpy as np
from PIL import Image

THRESH = 40  # 三通道差之和超过它算「不同」
MIN_RUN = 3  # 一行 / 一列里至少这么多点不同才算进外接框（去掉压缩噪点、溢光的零星点）


def rows(path):
    with open(path, newline="", encoding="utf-8-sig") as f:
        return list(csv.DictReader(f))


def load(path):
    return np.asarray(Image.open(path).convert("RGB"), dtype=np.int16)


def clean_bg(frames):
    """没有小球的背景：左半边取最后一帧（小球已甩到右边），右半边取第一帧（小球还在左边起点）"""
    a, b = load(frames[0][1]), load(frames[-1][1])
    w = a.shape[1]
    bg = a.copy()
    bg[:, : w // 2] = b[:, : w // 2]
    return bg


def ratio(img, bg):
    """img 与 bg 差得多的点（小球）的宽 / 高：按二阶矩算椭圆两轴之比（亚像素，比外接框稳）。
    只留最大的一块：行、列上不同的点少于 MIN_RUN 的先去掉"""
    d = np.abs(img - bg).sum(axis=2) > THRESH
    d &= (d.sum(axis=0) >= MIN_RUN)[None, :]
    d &= (d.sum(axis=1) >= MIN_RUN)[:, None]
    if d.sum() < 50:
        return None
    # 玻璃是半透明的，球里和背景差不多的点会漏掉：每行从最左到最右、每列从最上到最下填满，取两者都填到的点
    rf = np.zeros_like(d)
    for y in np.nonzero(d.any(axis=1))[0]:
        xs = np.nonzero(d[y])[0]
        rf[y, xs[0] : xs[-1] + 1] = True
    cf = np.zeros_like(d)
    for x in np.nonzero(d.any(axis=0))[0]:
        ys = np.nonzero(d[:, x])[0]
        cf[ys[0] : ys[-1] + 1, x] = True
    ys, xs = np.nonzero(rf & cf)
    return float(np.sqrt(xs.var() / ys.var()))


def measure(frames):
    """frames: [(ms, png 路径)]。返回 [(ms, 宽/高)]"""
    bg = clean_bg(frames)
    out = []
    for ms, path in frames:
        out.append((ms, ratio(load(path), bg)))
    return out


def interp(series, t):
    pts = [(a, b) for a, b in series if b is not None]
    for (a0, b0), (a1, b1) in zip(pts, pts[1:]):
        if a0 <= t <= a1:
            return b0 + (b1 - b0) * (t - a0) / (a1 - a0) if a1 > a0 else b0
    return None


def rest(series):
    """静止时的宽/高：按下前（30–200ms）各帧的平均（第 0 帧有时还在上一段动画里，不算）。
    注意：玻璃半透明，背景不同、漂浮到不同高度时量出来的静止值能差 ±0.01–0.02（Windows 甩到右边停住后从 1.012 漂到 0.987），
    所以表里的值只在 ±0.01 上下可比"""
    v = [b for a, b in series if b is not None and 30 <= a < 200]
    return sum(v) / len(v)


def main():
    win, proto = sys.argv[1], sys.argv[2]
    out = sys.argv[3] if len(sys.argv) > 3 else None

    # 一、甩
    wr = rows(os.path.join(win, "frames.csv"))
    wf = [(int(r["ms"]), os.path.join(win, f"f{int(r['frame']):03d}.png")) for r in wr]
    ws = measure(wf)

    pr = rows(os.path.join(proto, "frames.csv"))
    probe = rows(os.path.join(proto, "probe.csv"))
    pf = [(int(r["ms"]), os.path.join(proto, f"f{int(r['frame']):03d}.png")) for r in pr]
    ps = measure(pf)

    # 松手：Windows 的计划第 21 步（step = 21 已松开）时刻 = 200 + 80 + 20×13 = 540ms，两边计划相同
    REL = 540
    wrest, prest = rest(ws), rest(ps)
    lines = ["ms,release_ms,proto_calc,proto_frame,windows_frame,diff"]
    table = []
    for ms, v in ps:
        pb = min(probe, key=lambda q: abs(float(q["ms"]) - ms))
        calc = float(pb["scale_x"]) / float(pb["scale_y"])
        wv = interp(ws, ms)
        a = v / prest if v else None
        b = wv / wrest if wv else None
        lines.append(f"{ms},{ms - REL},{calc:.3f},{a or 0:.3f},{b or 0:.3f},{(b - a) if a and b else 0:+.3f}")
        table.append((ms, ms - REL, calc, a, b))
    print(f"静止时宽/高：原型 {prest:.3f}，Windows {wrest:.3f}")
    print("\n".join(lines))
    sel = [t for t in table if 280 <= t[0] <= 1000]
    if sel:
        pk = max(sel, key=lambda t: t[3] or 0)
        wk = max(sel, key=lambda t: t[4] or 0)
        after = [t for t in sel if t[1] > 0]
        pm = min(after, key=lambda t: t[3] or 9)
        wm = min(after, key=lambda t: t[4] or 9)
        print(f"峰值（帧）：原型 {pk[3]:.3f} @ {pk[0]}ms，Windows {wk[4]:.3f} @ {wk[0]}ms")
        print(f"回弹最低（帧）：原型 {pm[3]:.3f} @ {pm[0]}ms，Windows {wm[4]:.3f} @ {wm[0]}ms，差 {wm[4] - pm[3]:+.3f}")

    # 二、起步与悬停滑出的时刻：Windows 用 winmoves.csv（窗口每次挪动，1ms 精度；没有就用 frames.csv），原型用 probe.csv
    def first_move(win_dir, proto_dir, after, label):
        wm = os.path.join(win_dir, "winmoves.csv")
        src = rows(wm) if os.path.exists(wm) else rows(os.path.join(win_dir, "frames.csv"))
        key = "ms"
        before = [r for r in src if float(r[key]) <= after]
        later = [r for r in src if float(r[key]) > after]
        x0 = (before[-1] if before else later[0])["win_x"]
        w = next((float(r[key]) for r in later if r["win_x"] != x0), None)
        pb = rows(os.path.join(proto_dir, "probe.csv"))
        x0 = next(r["orb_left"] for r in reversed(pb) if float(r["ms"]) <= after)
        p = next((float(r["ms"]) for r in pb if float(r["ms"]) > after and r["orb_left"] != x0), None)
        if w is not None and p is not None:
            print(f"{label}：Windows 窗口 {w - after:.1f}ms 后开始动，原型小球 {p - after:.1f}ms 后（差 {w - p:+.1f}ms）")
        return w, p

    # 甩：第一步（200 + 80 + 13 = 293ms，20px）越过 4px
    first_move(win, proto, 293 - 1, "拖动起步（光标越过 4px 后）")
    d = os.path.join(win, "dock")
    if os.path.isdir(d):
        # 贴边段：1700ms 光标移到贴边的球上
        first_move(d, os.path.join(proto, "dock"), 1700 - 1, "悬停滑出（光标移到贴边的球上后）")
        # 2050ms 光标移开
        first_move(d, os.path.join(proto, "dock"), 2050 - 1, "移开缩回（光标离开滑出的球后）")
    if out:
        open(out, "w").write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
