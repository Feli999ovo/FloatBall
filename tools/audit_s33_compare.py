"""s33 斜杠技能药丸：给 audit_compose.py 的独立挂接（别名 d1slash）。

只新增 s33 的键、场景编号与录制校验；不改变旧场景的 KEYS、断言和占位文案。
"""
import json

S33_ID = "s33_斜杠技能药丸"
S33_TITLE = "斜杠技能药丸"
S33_KEYS = (
    [("slash", 0), ("slash", 120)]
    + [("options", 0)]
    + [("select_skill", 0), ("select_skill", 120)]
    + [("pill", 0)]
    + [("remove_skill", 0), ("remove_skill", 120)]
    + [("removed", 0)]
)
S33_REQUIRED = ["slash", "options", "select_skill", "pill", "remove_skill", "removed"]


def install_s33(keys, d2, missing):
    keys.setdefault("s33", S33_KEYS)
    # Windows 现在有真实 s33 驱动；旧的「未验」说明不能再让对拍把它当成缺口。
    if isinstance(missing, dict):
        missing.get("win", {}).pop("s33", None)
        missing.get("proto", {}).pop("s33", None)


def normalize_only(only):
    if "d1slash" in only:
        if only != ["d1slash"]:
            raise ValueError("AUDIT_ONLY=d1slash 必须单独使用，不能与旧场景混拼")
        return ["s33"]
    return only


def s33_ids(ids, raw_only):
    if raw_only == ["d1slash"] and S33_ID not in ids:
        return sorted(set(ids) | {S33_ID})
    return ids


def check_s33_side(side, platform):
    if side is None or not side["ts"]:
        return None, "这一边没有可用录帧"
    try:
        with open(side["dir"] + "/meta.json", encoding="utf-8-sig") as f:
            meta = json.load(f)
    except (OSError, ValueError):
        return None, "缺少有效的 meta.json"
    if (
        not isinstance(meta, dict)
        or meta.get("id") != S33_ID
        or "error" not in meta
        or meta.get("frames") != len(side["ts"])
        or meta.get("region") != [0, 0, 1024, 768]
        or (platform == "proto" and not meta.get("screencast_frames"))
    ):
        return None, "场景、区域或帧数与录制元数据不符"
    if meta.get("error"):
        return None, "录制动作失败，详情见 meta.json / 日志"
    marks, ts = side["marks"], side["ts"]
    missing = [m for m in S33_REQUIRED if m not in marks]
    if missing:
        return None, "缺少验证标记：" + ", ".join(missing)
    times = [marks[m] for m in S33_REQUIRED]
    if not ts[0] <= times[0] or not times[-1] <= ts[-1] or times != sorted(set(times)):
        return None, "动作标记顺序或帧覆盖不完整"
    if ts != sorted(ts) or not all(ts[0] <= marks[m] + off <= ts[-1] for m, off in S33_KEYS):
        return None, "关键帧时刻超出有效录制范围"
    return side, ""
