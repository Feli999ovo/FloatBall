"""审计：s23 设置每页「原型 | Windows CI」同屏对拍（纯 Python + Pillow，离线合成）。

用法：python3 tools/audit_settings_pairs.py <原型目录> <Windows 目录> <输出目录> [字体]
- 在 <目录>/shots（或直接在该目录）下找 s23_设置_* 截图，按页输出 cmp_s23_设置_<页名>.png：
  左边「原型」、右边「Windows CI」，两侧用中文标明。
- 不盲信文件名和编号：先看截图里设置窗口侧栏的高亮页签，确认实际可见页（原型 7 页，Windows 8 页），
  再按同一页配对。文件名标签只在重复页（如 0 与 1_模型 都显示模型页）里用来优先选带页名的截图；
  无法确认可见页的截图不参与配对。
- 原型没有「通用」页；缺页或无法确认时在对应一侧写「未验」，不拿别的页冒充，不修改输入截图。
- AUDIT_ONLY 没有选择 s23 时直接退出 0，不创建也不改动输出目录。
"""
from __future__ import annotations

import os
import sys
from typing import Optional

from PIL import Image, ImageDraw, ImageFont

# (页标识, 界面标签) —— 顺序和设置窗口侧栏一致；Windows 比原型多最后的「通用」页。
PAGES = [
    ("model", "模型"),
    ("agents", "Agents"),
    ("perm", "权限"),
    ("look", "外观"),
    ("keys", "快捷键"),
    ("sel", "划词"),
    ("voice", "语音"),
    ("general", "通用"),
]
PAGE_LABELS = dict(PAGES)
PROTO_TAB_PAGES = ["model", "agents", "perm", "look", "keys", "sel", "voice"]
WIN_TAB_PAGES = PROTO_TAB_PAGES + ["general"]
SIDE_LABELS = {"proto": "原型", "win": "Windows CI"}
PREFIX = "s23_设置_"
SCENE_ID = "s23_设置窗口打开"

# 原型侧栏高亮页签的底色（index.html：.x-tabs button.on{background:#3a3570}），Windows 设置窗口同色。
ACTIVE_RGB = (58, 53, 112)

LABEL_ALIASES = {
    "模型": "model",
    "model": "model",
    "agents": "agents",
    "agent": "agents",
    "权限": "perm",
    "perm": "perm",
    "permission": "perm",
    "permissions": "perm",
    "外观": "look",
    "look": "look",
    "appearance": "look",
    "快捷键": "keys",
    "keys": "keys",
    "shortcut": "keys",
    "shortcuts": "keys",
    "划词": "sel",
    "sel": "sel",
    "selection": "sel",
    "语音": "voice",
    "voice": "voice",
    "通用": "general",
    "general": "general",
    "common": "general",
}


class Shot:
    def __init__(self, path: str, name: str, page: Optional[str] = None, hint: Optional[str] = None):
        self.path, self.name, self.page, self.hint = path, name, page, hint


def s23_selected() -> bool:
    """AUDIT_ONLY 为空表示全部场景；否则按 audit_proto.py 的前缀语义判断是否选了 s23。"""
    only = [o.strip() for o in os.environ.get("AUDIT_ONLY", "").split(",") if o.strip()]
    return not only or any(SCENE_ID.startswith(o) for o in only)


def resolve_shots_dir(root: str) -> str:
    """工作流传入 audit-proto / audit-win，静态截图在 shots/ 下；也允许直接传 shots 目录。"""
    shots = os.path.join(root, "shots")
    return shots if os.path.isdir(shots) else root


def filename_hint(name: str) -> Optional[str]:
    """从 s23_设置_<序号>[_<页名>].png 里取页名提示；只作辅助，不当作可见页的结论。"""
    stem = os.path.splitext(os.path.basename(name))[0]
    if not stem.startswith(PREFIX):
        return None
    parts = stem[len(PREFIX):].split("_", 1)
    if len(parts) < 2 or not parts[0].isdigit():
        return None
    label = parts[1].strip()
    return LABEL_ALIASES.get(label) or LABEL_ALIASES.get(label.lower())


def _active_pixel(r: int, g: int, b: int) -> bool:
    return abs(r - ACTIVE_RGB[0]) <= 8 and abs(g - ACTIVE_RGB[1]) <= 8 and abs(b - ACTIVE_RGB[2]) <= 8


def _find_pill(im: Image.Image):
    """找侧栏里高亮页签的圆角矩形（#3a3570），返回 (x0, y0, x1, y1) 或 None。"""
    data = im.tobytes()
    w, h = im.size

    def scan(xmax):
        mask = set()
        for y in range(h):
            row = y * w * 3
            for x in range(xmax):
                i = row + x * 3
                if _active_pixel(data[i], data[i + 1], data[i + 2]):
                    mask.add((x, y))
        seen = set()
        candidates = []
        for p in mask:
            if p in seen:
                continue
            stack = [p]
            seen.add(p)
            minx = maxx = p[0]
            miny = maxy = p[1]
            n = 0
            while stack:
                x, y = stack.pop()
                n += 1
                if x < minx:
                    minx = x
                if x > maxx:
                    maxx = x
                if y < miny:
                    miny = y
                if y > maxy:
                    maxy = y
                for q in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
                    if q in mask and q not in seen:
                        seen.add(q)
                        stack.append(q)
            if n < 200:
                continue
            gw, gh = maxx - minx + 1, maxy - miny + 1
            if gw >= 40 and gh >= 15 and 1.5 <= gw / gh <= 4.5:
                candidates.append((minx, miny, maxx, maxy))
        return candidates

    # 设置窗口在屏幕中间，侧栏在左半边；先扫左半边，找不到再退回全图。
    candidates = scan(max(1, int(w * 0.55)))
    if not candidates:
        candidates = scan(w)
    if not candidates:
        return None
    candidates.sort(key=lambda b: (b[0], -(b[2] - b[0]) * (b[3] - b[1])))
    return candidates[0]


def _text_bands(im: Image.Image, x0: int, x1: int):
    """在侧栏文字列范围内按行找亮色文字带，返回 [(y0, y1), …]。"""
    data = im.tobytes()
    w, h = im.size
    xa, xb = max(0, x0 + 2), min(w, x1 - 2)
    bands = []
    start = None
    for y in range(h):
        bright = 0
        row = y * w * 3
        for x in range(xa, xb):
            i = row + x * 3
            r, g, b = data[i], data[i + 1], data[i + 2]
            if max(r, g, b) > 140 and abs(r - g) < 40:
                bright += 1
        if bright >= 2:
            if start is None:
                start = y
        else:
            if start is not None:
                if y - start >= 3:
                    bands.append((start, y - 1))
                start = None
    if start is not None and h - start >= 3:
        bands.append((start, h - 1))
    merged = []
    for a, b in bands:
        if merged and a - merged[-1][1] <= 3:
            merged[-1] = (merged[-1][0], b)
        else:
            merged.append((a, b))
    return merged


def _pick_tabs(bands, active_idx: int, n: int):
    """从文字带里选出连续的 n 个页签带（排除窗口标题等），返回 (start, tabs) 或 None。"""
    if len(bands) < n or active_idx >= len(bands):
        return None
    if len(bands) == n:
        return 0, bands
    best = None
    for start in range(0, len(bands) - n + 1):
        if not (start <= active_idx < start + n):
            continue
        seg = bands[start:start + n]
        centers = [(a + b) / 2 for a, b in seg]
        gaps = [centers[i + 1] - centers[i] for i in range(n - 1)]
        if any(g <= 5 or g > 80 for g in gaps):
            continue
        mean = sum(gaps) / len(gaps) if gaps else 0
        var = sum((g - mean) ** 2 for g in gaps)
        score = (var, -start)  # 间距最均匀；并列时选靠后的（标题在最上面）
        if best is None or score < best[0]:
            best = (score, start, seg)
    return (best[1], best[2]) if best else None


def _open_rgb(path: str) -> Optional[Image.Image]:
    try:
        with Image.open(path) as src:
            return src.convert("RGB")
    except (OSError, ValueError):
        return None


def detect_page(path: str, side: str) -> Optional[str]:
    """按截图里侧栏高亮页签确认实际可见页；看不清/结构不符返回 None（不猜）。"""
    tab_pages = PROTO_TAB_PAGES if side == "proto" else WIN_TAB_PAGES
    im = _open_rgb(path)
    if im is None:
        return None
    pill = _find_pill(im)
    if pill is None:
        return None
    x0, y0, x1, y1 = pill
    bands = _text_bands(im, x0, x1)
    if not bands:
        return None
    center = (y0 + y1) / 2
    active_idx = None
    for i, (a, b) in enumerate(bands):
        if a - 2 <= center <= b + 2:
            active_idx = i
            break
    if active_idx is None:
        return None
    picked = _pick_tabs(bands, active_idx, len(tab_pages))
    if picked is None:
        return None
    start, tabs = picked
    tab_idx = active_idx - start
    if not (0 <= tab_idx < len(tab_pages)):
        return None
    return tab_pages[tab_idx]


def _rank_shot(shot: Shot):
    # 带页名且与可见页一致的优先；只有无页名的初始截图（如 0）时也能用。
    rank = 2 if shot.hint == shot.page else 1
    return (-rank, shot.name)


def scan_side(shots_dir: str, side: str):
    """返回 {页标识: Shot}、无法确认页的截图列表、文件名与实际页不符的列表。"""
    found = {}
    ignored = []
    mismatched = []
    if not os.path.isdir(shots_dir):
        return found, ignored, mismatched
    try:
        names = sorted(os.listdir(shots_dir))
    except OSError:
        return found, ignored, mismatched
    for name in names:
        if not name.startswith(PREFIX) or not name.lower().endswith((".png", ".jpg", ".jpeg", ".webp")):
            continue
        path = os.path.join(shots_dir, name)
        if not os.path.isfile(path):
            continue
        page = detect_page(path, side)
        hint = filename_hint(name)
        shot = Shot(path=path, name=name, page=page, hint=hint)
        if page is None:
            ignored.append(shot)
            continue
        if hint is not None and hint != page:
            mismatched.append(shot)
            continue  # 文件名标签与可见页不符：不拿它冒充任何一页，明确未验
        found.setdefault(page, []).append(shot)
    best = {page: min(shots, key=_rank_shot) for page, shots in found.items()}
    return best, ignored, mismatched


def font(path: Optional[str], size: int):
    """沿用 audit_compose.py 的字体候选，再补 Windows 自带中文字体（本地看图用）。"""
    candidates = [
        path,
        os.path.expanduser("~/.fonts/NotoSansSC.otf"),
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/simsun.ttc",
        "C:/Windows/Fonts/Deng.ttf",
    ]
    for p in candidates:
        if p and os.path.exists(p):
            try:
                return ImageFont.truetype(p, size)
            except OSError:
                continue
    return ImageFont.load_default()


def _placeholder(w: int, h: int, text: str, f) -> Image.Image:
    im = Image.new("RGB", (w, h), (60, 58, 70))
    d = ImageDraw.Draw(im)
    d.text((16, max(12, h // 2 - 12)), text, font=f, fill=(230, 225, 215))
    return im


def _fit(im: Image.Image, w: int, h: int) -> Image.Image:
    if im.size == (w, h):
        return im
    out = Image.new("RGB", (w, h), (36, 34, 48))
    im2 = im.copy()
    im2.thumbnail((w, h), Image.Resampling.LANCZOS)
    out.paste(im2, ((w - im2.width) // 2, (h - im2.height) // 2))
    return out


def compose_page(page_label: str, proto_path: Optional[str], win_path: Optional[str],
                 out_path: str, proto_note: str = "", win_note: str = "",
                 font_path: Optional[str] = None):
    """把同一页的原型与 Windows 截图并排拼成一张图；缺的一侧写「未验」占位。"""
    F, Fs, Ft = font(font_path, 22), font(font_path, 16), font(font_path, 13)
    images = {}
    notes = {"proto": proto_note, "win": win_note}
    for key, path in (("proto", proto_path), ("win", win_path)):
        images[key] = _open_rgb(path) if path else None
        if path and images[key] is None and not notes[key]:
            notes[key] = "未验：无法读取该页截图"
    widths = [im.width for im in images.values() if im is not None]
    heights = [im.height for im in images.values() if im is not None]
    pw = max(widths) if widths else 1024
    ph = max(heights) if heights else 768

    margin, gap = 16, 16
    title_h, label_h, footer_h = 44, 28, 28
    canvas_w = margin * 2 + pw * 2 + gap
    canvas_h = title_h + label_h + ph + footer_h
    sheet = Image.new("RGB", (canvas_w, canvas_h), (24, 22, 34))
    d = ImageDraw.Draw(sheet)
    d.text((margin, 9), f"s23 设置 · {page_label}", font=F, fill=(255, 241, 220))

    for idx, key in enumerate(("proto", "win")):
        x = margin + idx * (pw + gap)
        d.text((x + 4, title_h), SIDE_LABELS[key], font=Fs, fill=(255, 241, 220))
        y_img = title_h + label_h
        im = images[key]
        if im is not None:
            sheet.paste(_fit(im, pw, ph), (x, y_img))
        else:
            msg = notes[key] or "未验：缺少该页截图"
            if not msg.startswith("未验"):
                msg = "未验：" + msg
            sheet.paste(_placeholder(pw, ph, msg, Fs), (x, y_img))

    def source_text(key: str) -> str:
        if images[key] is not None:
            src = proto_path if key == "proto" else win_path
            return os.path.basename(src) if src else ""
        return notes[key] or "缺少截图"

    footer = f"原型：{source_text('proto')}    ｜    Windows CI：{source_text('win')}    ｜    按实际可见页匹配"
    d.text((margin, title_h + label_h + ph + 6), footer, font=Ft, fill=(200, 196, 210))
    out_dir = os.path.dirname(os.path.abspath(out_path))
    try:
        os.makedirs(out_dir, exist_ok=True)
    except OSError as e:
        raise RuntimeError(f"无法创建对比图输出目录 {out_dir}：{e}") from e
    try:
        sheet.save(out_path)
    except (OSError, ValueError) as e:
        raise RuntimeError(f"无法保存对比图 {out_path}：{e}") from e


def build(proto_root: str, win_root: str, out: str, font_path: Optional[str] = None):
    """扫描两侧 shots，按页合成对比图；返回每页的结果列表。"""
    proto_dir, win_dir = resolve_shots_dir(proto_root), resolve_shots_dir(win_root)
    proto_best, proto_ignored, proto_mismatch = scan_side(proto_dir, "proto")
    win_best, win_ignored, win_mismatch = scan_side(win_dir, "win")
    try:
        os.makedirs(out, exist_ok=True)
    except OSError as e:
        raise RuntimeError(f"无法创建对比图输出目录 {out}：{e}") from e
    results = []
    for key, label in PAGES:
        proto_shot = proto_best.get(key)
        win_shot = win_best.get(key)
        if key == "general":
            # 原型没有通用页；即使目录里出现同名文件也不拿别的页冒充。
            proto_shot = None
            proto_note = "未验：原型没有「通用」页"
        elif proto_shot is not None:
            proto_note = ""
        else:
            proto_note = "未验：缺少原型该页截图（或无法确认可见页）"
        if win_shot is not None:
            win_note = ""
        else:
            win_note = "未验：缺少 Windows 该页截图（或无法确认可见页）"
        out_path = os.path.join(out, f"cmp_s23_设置_{label}.png")
        compose_page(label, proto_shot.path if proto_shot else None, win_shot.path if win_shot else None,
                     out_path, proto_note, win_note, font_path)
        status = {
            "key": key, "label": label, "out": out_path,
            "proto": proto_shot.name if proto_shot else None,
            "win": win_shot.name if win_shot else None,
            "proto_note": proto_note, "win_note": win_note,
        }
        results.append(status)
        parts = [f"原型={status['proto'] or proto_note}", f"Windows={status['win'] or win_note}"]
        if status["proto"] and status["win"]:
            print("ok", label, *parts)
        else:
            print("未验", label, *parts)
    for side, shots in (("原型", proto_ignored), ("Windows", win_ignored)):
        for s in shots:
            print("忽略", side, s.name, "无法确认可见页")
    for side, shots in (("原型", proto_mismatch), ("Windows", win_mismatch)):
        for s in shots:
            actual = PAGE_LABELS.get(s.page or "", s.page or "未知")
            print("未验", side, s.name, f"文件名标签与实际可见页（{actual}）不符，不参与配对")
    return results


def main() -> int:
    if not s23_selected():
        return 0
    if len(sys.argv) < 4:
        print("用法：python3 tools/audit_settings_pairs.py <原型目录> <Windows 目录> <输出目录> [字体]", file=sys.stderr)
        return 2
    proto_root, win_root, out = sys.argv[1], sys.argv[2], sys.argv[3]
    font_path = sys.argv[4] if len(sys.argv) > 4 else None
    try:
        build(proto_root, win_root, out, font_path)
    except RuntimeError as e:
        print(f"失败：{e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
