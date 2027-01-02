"""s34b 回答收藏与只读卡：给 audit_compose.py 的独立挂接（别名 d1fav）。

只新增 s34b 的键、场景编号与录制校验；不改变旧场景的 KEYS、断言和占位文案。
"""
import json

S34B_ID = "s34b_回答收藏与只读卡"
S34B_TITLE = "回答收藏与只读卡"
S34B_KEYS = (
    [("star", 0), ("star", 120)]
    + [("starred", 0)]
    + [("history", 200)]
    + [("favorites", 0), ("favorites", 120)]
    + [("listed", 0)]
    + [("read_fav", 0), ("read_fav", 120)]
    + [("readonly", 0)]
)
S34B_REQUIRED = ["star", "starred", "history", "favorites", "listed", "read_fav", "readonly"]


def install_s34b(keys, d2, missing):
    keys.setdefault("s34b", S34B_KEYS)
    # Windows 已有真实 s34b 驱动；旧的「未验」说明不能再让对拍把它当成缺口。
    if isinstance(missing, dict):
        missing.get("win", {}).pop("s34b", None)
        missing.get("proto", {}).pop("s34b", None)


def normalize_only(only):
    if "d1fav" in only:
        if only != ["d1fav"]:
            raise ValueError("AUDIT_ONLY=d1fav 必须单独使用，不能与旧场景混拼")
        return ["s34b"]
    return only


def s34b_ids(ids, raw_only):
    if raw_only == ["d1fav"] and S34B_ID not in ids:
        return sorted(set(ids) | {S34B_ID})
    return ids


def check_s34b_side(side, platform):
    if side is None or not side["ts"]:
        return None, "这一边没有可用录帧"
    try:
        with open(side["dir"] + "/meta.json", encoding="utf-8-sig") as f:
            meta = json.load(f)
    except (OSError, ValueError):
        return None, "缺少有效的 meta.json"
    if (
        not isinstance(meta, dict)
        or meta.get("id") != S34B_ID
        or "error" not in meta
        or meta.get("frames") != len(side["ts"])
        or meta.get("region") != [0, 0, 1024, 768]
        or (platform == "proto" and not meta.get("screencast_frames"))
    ):
        return None, "场景、区域或帧数与录制元数据不符"
    if meta.get("error"):
        return None, "录制动作失败，详情见 meta.json / 日志"
    marks, ts = side["marks"], side["ts"]
    missing = [m for m in S34B_REQUIRED if m not in marks]
    if missing:
        return None, "缺少验证标记：" + ", ".join(missing)
    times = [marks[m] for m in S34B_REQUIRED]
    if not ts[0] <= times[0] or not times[-1] <= ts[-1] or times != sorted(set(times)):
        return None, "动作标记顺序或帧覆盖不完整"
    if ts != sorted(ts) or not all(ts[0] <= marks[m] + off <= ts[-1] for m, off in S34B_KEYS):
        return None, "关键帧时刻超出有效录制范围"
    return side, ""
