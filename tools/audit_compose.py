"""交互审计：把原型和 Windows 真机录的同名场景对齐，拼成「原型 | Windows 真机」并排的关键帧图和并排小视频。

用法：python3 tools/audit_compose.py <原型帧目录> <Windows 帧目录> <输出目录> [字体]
     环境变量 AUDIT_ONLY=s03,s05 只拼这几个场景；AUDIT_NOVIDEO=1 只出关键帧图（快）
- 两边各自按场景里的动作标记（click、release……，见 marks.tsv）对齐：关键帧取「某个动作之后多少毫秒」那一刻。
- cmp_<场景>.png：上一行原型、下一行 Windows，每列一个时刻；cmp_<场景>.mp4/.gif：左右并排的动画（20 帧/秒）。
- 某一边没有这个场景（原型没有出错表情、网页里拖不了系统文件……）就画一块灰底并写明。
"""
import bisect, glob, json, os, shutil, subprocess, sys, tempfile
from PIL import Image, ImageDraw, ImageFont

# 场景 → [(动作标记, 相对毫秒), …]
KEYS = {
    "s01": [("start", t) for t in (0, 500, 1000, 1500, 2000, 2600)],
    "s02": [("circle", 0), ("circle", 450), ("circle", 900), ("circle", 1350), ("onto", 150), ("onto", 900)],
    # 展开从松手那一刻起（两边都是）：按 up 对齐，T = up 之后的毫秒
    "s03": [("up", t) for t in (0, 50, 150, 250, 350, 450, 550, 650, 900, 1500)],
    "s04": [("esc", t) for t in (0, 100, 200, 300, 450, 650, 1000)],
    "s05": [("down", 120), ("down", 250), ("fling", 0), ("fling", 150), ("release", 0), ("release", 120), ("release", 250), ("release", 450), ("release", 900)],
    "s06": [("release", t) for t in (-250, 0, 100, 200, 350, 600, 1200)],
    "s07": [("onto", 0), ("onto", 200), ("onto", 400), ("onto", 1000), ("leave", 200), ("leave", 500), ("leave", 1200)],
    "s08": [("rclick", t) for t in (0, 150, 300, 600, 1400)],
    "s09": [("down", 300), ("down", 800), ("down", 1600), ("down", 2400), ("up", 300), ("up", 1300)],
    "s10": [("down", t) for t in (300, 1300, 2100, 2500, 2800, 3300, 3800, 4400, 5200)],
    "s11": [("sleep", 300), ("sleep", 1500), ("sleep", 2800), ("wake", 300), ("wake", 700), ("wake", 1400)],
    "s12": [("sent", t) for t in (0, 500, 1200, 2000, 3200)],
    "s13": [("collapsed", t) for t in (0, 700, 1500, 2500, 3500, 4500, 5300, 6000)],
    "s14": [("collapsed", t) for t in (0, 400, 1200, 2500, 4000)],
    "s15": [("sent", t) for t in (300, 1000, 2000, 2900)],
    "s15b": [("esc", t) for t in (0, 300, 800, 1600, 2800)],
    "s16": [("sent", t) for t in (500, 1500, 2500, 3500, 4400)],
    "s16b": [("esc", t) for t in (0, 800, 2000, 3500, 5000, 6500, 8500)],
    "s17": [("onto", t) for t in (0, 300, 500, 800, 1200, 2400)],
    "s18": [("key", 0), ("key", 400), ("key", 1000), ("down", 250), ("up", 0), ("up", 600)],
    # 飞行：缩略图弧线飞 620ms → 小卡片吞进球心 450ms → 大口吞 800 → 消化打嗝 600 → 打开对话（点下后约 3 秒）
    "s18b": [("ask", t) for t in (0, 150, 300, 450, 620, 800, 1000, 1300, 1700, 2100, 2600, 3300)],
    "s19": [("pick", 0), ("pick", 400), ("fold", 300), ("fold", 1200), ("fold", 2400), ("fold", 3300)],
    "s20": [("enter", t) for t in (0, 200, 500, 1000, 2300)],
    "s21": [("enter", t) for t in (0, 200, 500, 1200, 2800)],
    "s22": [("dbl", t) for t in (0, 300, 700, 1200, 1700)],
    "s23": [("open", t) for t in (0, 300, 800, 1500, 2400)],
    "s24": [("enter", t) for t in (0, 300, 800, 1500, 2300)],
    # 两次按住时各看一帧指针，松手起对齐 120ms 过渡，再看停稳的玻璃和收起结果。
    "s29": [("moreDown", 50)] + [("moreOpen", t) for t in (0, 45, 85, 120, 350)]
           + [("againDown", 50)] + [("moreClose", t) for t in (0, 45, 85, 120, 350)],
    "s25": [("open_skill", t) for t in (0, 80, 180, 400)] + [("steady", 0)]
           + [("esc", t) for t in (0, 50, 100, 180)] + [("hidden", 0)],
    **{key: [("open_skill", t) for t in (0, 80, 180, 400)] + [("steady", 0)] for key in ("s26", "s27", "s28")},
    "s30": [("tray_icon", -80), ("tray_settings", -80), ("settings_visible", 0),
            ("open_skill", 0), ("open_skill", 180), ("steady", 0)],
    # 预算前奏不同（演示按钮 / 实际发送），对齐首次核实的加额按钮，不把它当成精确首绘时刻。
    "s31": [("paused", t) for t in (-250, -100, 0, 180, 450)] + [("extend", t) for t in (0, 80, 200)] + [("continued", 500)],
    "s32": [("replace", t) for t in (0, 80, 200)] + [("bar", 0)] + [("undo", t) for t in (0, 80, 200)] + [("restored", 0)],
    "s33": [("slash", 0), ("slash", 120), ("options", 0), ("select_skill", 0), ("select_skill", 120), ("pill", 0),
            ("remove_skill", 0), ("remove_skill", 120), ("removed", 0)],
    "s34": [("history", t) for t in (0, 80, 180, 350)] + [("listed", 0)] + [("reopen", t) for t in (0, 80, 180, 350)] + [("restored", 0)],
    "s34b": [("star", 0), ("star", 120), ("starred", 0), ("history", 200), ("favorites", 0), ("favorites", 120),
             ("listed", 0), ("read_fav", 0), ("read_fav", 120), ("readonly", 0)],
}
D1 = {"s31": "超出预算卡", "s32": "替换原文撤销条", "s33": "斜杠技能药丸", "s34": "历史记录", "s34b": "回答收藏与只读卡"}
D2 = {"s25", "s26", "s27", "s28", "s30"}
MISSING = {
    "proto": {"s14": "原型没有「出错」表情", "s10": "（网页演示：文件卡从左下飞来）",
              "s30": "原型没有 Windows 托盘；设置后半段对照见 s26"},
    "win": {"s10": "", "s32": "未验：Windows 划词改写没有替换原文和撤销条（非记忆撤销、文件撤回）",
            "s33": "未验：Windows 无 / 选择器及技能药丸（技能试用只预填文字）",
            "s34b": "未验：Windows 无回答收藏、星标筛选及收藏只读卡；历史记录见 s34"},
}


def load(d):
    if not d or not os.path.isfile(os.path.join(d, "frames.tsv")):
        return None
    rows = [l.split("\t") for l in open(os.path.join(d, "frames.tsv")).read().split("\n") if l.strip()]
    marks = {}
    for l in open(os.path.join(d, "marks.tsv"), encoding="utf-8-sig").read().split("\n"):
        if "\t" in l:
            t, s = l.split("\t", 1)
            marks.setdefault(s.strip(), int(t))
    return {"dir": d, "ts": [int(r[1]) for r in rows], "marks": marks}


def load_d1(path):
    # CI 上传中断时保留其余场景；缺索引、缺帧均不能用相邻帧冒充。
    try:
        side = load(path)
        if side and all(os.path.isfile(fpath(path, i)) for i in range(len(side["ts"]))):
            return side
    except (OSError, ValueError, IndexError):
        pass
    return None


def check_d2(side, key, platform):
    """补录必须真的到达入口和相应稳态；不以 start 帧代替缺失的动作。"""
    if key in D1 and key in MISSING[platform]:
        return None, MISSING[platform][key]
    if key == "s30" and platform == "proto":
        return None, MISSING[platform][key]
    if side is None or not side["ts"]:
        return None, "这一边没有可用录帧"
    try:
        with open(os.path.join(side["dir"], "meta.json"), encoding="utf-8-sig") as f:
            meta = json.load(f)
    except (OSError, ValueError):
        return None, "缺少有效的 meta.json"
    if key in D1 and (not isinstance(meta, dict) or meta.get("id") != f"{key}_{D1[key]}" or "error" not in meta
                      or meta.get("frames") != len(side["ts"]) or meta.get("region") != [0, 0, 1024, 768]
                      or (platform == "proto" and not meta.get("screencast_frames"))):
        return None, "场景、区域或帧数与录制元数据不符"
    if meta.get("error"):
        return None, "录制动作失败，详情见 meta.json / 日志"
    required = (["prewarmed"] if platform == "win" else []) + ["open_skill", "steady"]
    if key in D1:
        required = list(dict.fromkeys(m for m, _ in KEYS[key]))
        if key == "s31":
            required = ["demo"] + required if platform == "proto" else ["submit"] + required + ["resumed"]
    elif key == "s25":
        required += ["esc", "hidden"]
    elif key == "s30":
        required[1:1] = (["tray_overflow"] if "tray_overflow" in side["marks"] else []) + ["tray_icon", "tray_settings", "settings_visible"]
    marks, ts = side["marks"], side["ts"]
    if not all(m in marks for m in required):
        return None, "缺少验证标记：" + ", ".join(m for m in required if m not in marks)
    times = [marks[m] for m in required]
    if not ts[0] <= times[0] or not times[-1] <= ts[-1] or times != sorted(set(times)):
        return None, "动作标记顺序或帧覆盖不完整"
    if key in D1 and (ts != sorted(ts) or not all(ts[0] <= marks[m] + off <= ts[-1] for m, off in KEYS[key])):
        return None, "关键帧时刻超出有效录制范围"
    return side, ""


def frame_at(side, ms):
    """时刻 ms（相对录制开始）那一刻的帧：时间戳 ≤ ms 的最后一帧"""
    ts = side["ts"]; i = max(0, bisect.bisect_right(ts, ms) - 1)
    return Image.open(fpath(side["dir"], i)).convert("RGB"), ts[i]


def fpath(d, i):
    p = os.path.join(d, f"f_{i:04d}.jpg")
    return p if os.path.exists(p) else os.path.join(d, f"f_{i:04d}.png")


def at(side, mark, off):
    base = side["marks"].get(mark, side["marks"].get("start", 0))
    return base + off


def font(path, size):
    for p in [path, os.path.expanduser("~/.fonts/NotoSansSC.otf"), "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc"]:
        if p and os.path.exists(p):
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()


def placeholder(w, h, text, f):
    im = Image.new("RGB", (w, h), (60, 58, 70)); d = ImageDraw.Draw(im)
    d.text((12, h // 2 - 12), text, font=f, fill=(230, 225, 215)); return im


def main():
    pdir, wdir, out = sys.argv[1], sys.argv[2], sys.argv[3]
    fp = sys.argv[4] if len(sys.argv) > 4 else None
    os.makedirs(out, exist_ok=True)
    F, Fs = font(fp, 20), font(fp, 15)
    ids = sorted({os.path.basename(p) for p in glob.glob(os.path.join(pdir, "s*")) + glob.glob(os.path.join(wdir, "s*")) if os.path.isfile(os.path.join(p, "frames.tsv"))})
    only = [o for o in os.environ.get("AUDIT_ONLY", "").split(",") if o]
    if "s34" in only:
        only.append("s34b")
    # 显式补录即使两侧都无产物也列缺口；空 only 不把旧目录里的 D1 帧带进来。
    ids = sorted({sid for sid in ids if sid.split("_")[0] not in D1} | {f"{k}_{D1[k]}" for k in only if k in D1})
    for sid in ids:
        key = sid.split("_")[0]
        if only and key not in only:
            continue
        loader = load_d1 if key in D1 else load
        P, Wn = loader(os.path.join(pdir, sid)), loader(os.path.join(wdir, sid))
        if key in D2 or key in D1:
            # 失败侧保留原始帧和 meta，但不纳入对拍。若两侧都未成功，仍产出标明缺口的关键帧表。
            ref = next((side for side in (P, Wn) if side and side["ts"]), None)
            P, pe = check_d2(P, key, "proto")
            Wn, we = check_d2(Wn, key, "win")
            if key in D1:
                ref = P or Wn
            missing = {"proto": pe, "win": we}
            for sk, msg in missing.items():
                if msg:
                    if key in D1 and not msg.startswith("未验"):
                        missing[sk] = "未验：" + msg
                    print("未验", sid, sk, msg)
        else:
            ref, missing = P or Wn, {sk: MISSING[sk].get(key, "这一边没录到") for sk in MISSING}
            if ref is None:
                raise RuntimeError(f"{sid} 两侧都缺少录制帧索引")
        if ref:
            with Image.open(fpath(ref["dir"], 0)) as im:
                w, h = im.size
        else:
            w, h = 1024, 768   # D2 两侧没有可读取的帧时的占位尺寸
        k = 1 if w <= 480 else 0.5 if w >= 900 else 0.75   # 大区域缩小一点
        cw, ch = int(w * k), int(h * k)
        keys = KEYS.get(key, [("start", t) for t in (0, 500, 1000, 1500, 2000)])
        cols = len(keys); lab = 40; pad = 6
        sheet = Image.new("RGB", (78 + cols * (cw + pad), 34 + 2 * (ch + lab)), (24, 22, 34))
        d = ImageDraw.Draw(sheet)
        title = sid.replace("_", " · ", 1)
        if key == "s29":
            title += "   原型三项（钉住、临时对话、交给终端）｜Windows 四项（另有存为技能） · 标题原位二次点击"
        d.text((10, 6), title, font=F, fill=(255, 241, 220))
        for row, (name, side, sk) in enumerate([("原型", P, "proto"), ("Windows", Wn, "win")]):
            y = 34 + row * (ch + lab)
            d.text((8, y + ch // 2), name, font=Fs, fill=(255, 241, 220))
            for c, (mk, off) in enumerate(keys):
                x = 70 + c * (cw + pad)
                if side is None:
                    msg = missing[sk]
                    if c == 0: sheet.paste(placeholder(cw * min(cols, 3) + pad * 2, ch, msg or "没录到", Fs), (x, y))
                    continue
                if key == "s29" and mk not in side["marks"]:
                    sheet.paste(placeholder(cw, ch, f"缺少动作：{mk}", Fs), (x, y))
                    continue
                im, _ = frame_at(side, at(side, mk, off))
                sheet.paste(im.resize((cw, ch), Image.Resampling.LANCZOS), (x, y))
                miss = "" if mk in side["marks"] else "?"
                d.text((x + 2, y + ch + 2), f"{mk}{'+' if off >= 0 else ''}{off}ms{miss}", font=Fs, fill=(200, 196, 210))
                if key == "s29" and mk in ("moreDown", "againDown"):
                    prefix = f"hit:{mk} "
                    hit = next((m[len(prefix):] for m in side["marks"] if m.startswith(prefix)), "未记录落点")
                    d.text((x + 2, y + ch + 20), hit[:32], font=Fs, fill=(255, 241, 220))
        sheet.save(os.path.join(out, f"cmp_{sid}.png"))
        if (key in D2 or key in D1) and not (P or Wn):
            continue
        if os.environ.get("AUDIT_NOVIDEO"):
            print("ok", sid); continue
        # 并排动画：以第一个关键帧的动作为零点，前 300ms 到两边都结束
        mk0 = keys[0][0]
        t0p = at(P, mk0, -300) if P else 0; t0w = at(Wn, mk0, -300) if Wn else 0
        dur = max((P["ts"][-1] - t0p) if P else 0, (Wn["ts"][-1] - t0w) if Wn else 0)
        tmp = tempfile.mkdtemp()
        n = 0
        for i in range(0, max(1, dur), 50):
            fr = Image.new("RGB", (w * 2 + 10, h + 30), (24, 22, 34)); dd = ImageDraw.Draw(fr)
            for j, (name, side, t0) in enumerate([("原型", P, t0p), ("Windows 真机", Wn, t0w)]):
                if side is None:
                    msg = missing[("proto", "win")[j]] if key == "s30" or key in D1 else "没有"
                    fr.paste(placeholder(w, h, msg, Fs), (j * (w + 10), 30))
                else:
                    fr.paste(frame_at(side, t0 + i)[0], (j * (w + 10), 30))
                dd.text((j * (w + 10) + 6, 4), f"{name}  {i - 300}ms", font=Fs, fill=(255, 241, 220))
            fr.save(os.path.join(tmp, f"{n:04d}.png")); n += 1
        if shutil.which("ffmpeg") and n > 1:
            subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-framerate", "20", "-i", os.path.join(tmp, "%04d.png"),
                            "-vf", "pad=ceil(iw/2)*2:ceil(ih/2)*2", "-pix_fmt", "yuv420p", os.path.join(out, f"cmp_{sid}.mp4")], check=False)
            subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-framerate", "20", "-i", os.path.join(tmp, "%04d.png"),
                            "-vf", f"fps=15,scale={min(w * 2 + 10, 900)}:-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse", os.path.join(out, f"cmp_{sid}.gif")], check=False)
        shutil.rmtree(tmp, ignore_errors=True)
        print("ok", sid, "原型" if P else "-", "Windows" if Wn else "-")


if __name__ == "__main__":
    main()
