"""交互审计：从录下的帧里量小球 / 胶囊外形的宽高比（展开时间轴对照用）。

用法：python3 tools/audit_aspect.py <场景帧目录> [标记=up] [毫秒列表=50,100,…,650] [球心 x,y（区域内）]
- 玻璃的外形由它亮白、几乎不带颜色的边圈出来（壁纸是暖色）：每个时刻取饱和度低、够亮的像素，
  只看球心那一行上下 70px、左右 260px 的带子（不把卡片、菜单算进去），外接框就是外形。指针在球心，落在框里不影响。
- 打印每个时刻的 宽 × 高 和 宽 / 高。两边（原型、Windows）各跑一次，拼成对照表。
"""
import os, sys
from PIL import Image, ImageChops

def load(d):
    rows = [l.split("\t") for l in open(os.path.join(d, "frames.tsv")).read().split("\n") if l.strip()]
    marks = {}
    for l in open(os.path.join(d, "marks.tsv"), encoding="utf-8-sig").read().split("\n"):
        if "\t" in l:
            t, s = l.split("\t", 1); marks.setdefault(s.strip(), int(t))
    return [int(r[1]) for r in rows], marks

def frame(d, ts, ms):
    i = max(0, max((k for k, t in enumerate(ts) if t <= ms), default=0))
    p = os.path.join(d, f"f_{i:04d}.jpg")
    return Image.open(p if os.path.exists(p) else p[:-3] + "png").convert("RGB")

def bbox_shape(im, cx, cy, smax=60, vmin=200):
    w, h = im.size
    box = (max(0, cx - 260), max(0, cy - 70), min(w, cx + 260), min(h, cy + 70))
    hsv = im.crop(box).convert("HSV")
    _, S, V = hsv.split()
    m = ImageChops.multiply(S.point(lambda v: 255 if v < smax else 0), V.point(lambda v: 255 if v > vmin else 0))
    b = m.getbbox()
    return (0, 0) if b is None else (b[2] - b[0], b[3] - b[1])

def main():
    d = sys.argv[1]; mk = sys.argv[2] if len(sys.argv) > 2 else "up"
    tl = [int(x) for x in (sys.argv[3] if len(sys.argv) > 3 else "50,100,150,200,250,300,350,400,450,500,550,650").split(",")]
    cx, cy = (int(v) for v in (sys.argv[4] if len(sys.argv) > 4 else "538,330").split(","))
    ts, marks = load(d)
    t0 = marks.get(mk, marks.get("click", 0))
    for t in tl:
        w, h = bbox_shape(frame(d, ts, t0 + t), cx, cy)
        print(f"{t}\t{w}\t{h}\t{w / max(h, 1):.2f}")

if __name__ == "__main__":
    main()
