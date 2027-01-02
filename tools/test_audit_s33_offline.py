"""离线测试 s33 斜杠技能药丸审计挂接：不需要 GUI、网络、浏览器或真实应用。"""
import ast
import json
import os
import tempfile

from audit_s33_compare import S33_ID, S33_KEYS, check_s33_side, install_s33, normalize_only, s33_ids
from audit_s33_config import build_config
from audit_s33_scene import S33_PREP, S33_SCENE


def make_side(root, platform, marks, ts=None, meta_extra=None):
    ts = ts if ts is not None else list(range(0, 2200, 50))
    d = os.path.join(root, platform, S33_ID)
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "frames.tsv"), "w") as f:
        for i, t in enumerate(ts):
            f.write(f"{i}\t{t}\t0\t0\n")
    with open(os.path.join(d, "marks.tsv"), "w", encoding="utf-8") as f:
        for name, t in marks.items():
            f.write(f"{t}\t{name}\n")
    meta = {
        "id": S33_ID,
        "region": [0, 0, 1024, 768],
        "frames": len(ts),
        "ms": ts[-1],
        "error": None,
    }
    if platform == "proto":
        meta["screencast_frames"] = max(1, len(ts) // 2)
    if meta_extra:
        meta.update(meta_extra)
    with open(os.path.join(d, "meta.json"), "w", encoding="utf-8") as f:
        json.dump(meta, f, ensure_ascii=False)
    return {"dir": d, "ts": ts, "marks": marks}


def main():
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    tools = os.path.join(root, "tools")

    assert normalize_only([]) == []
    assert normalize_only(["s03"]) == ["s03"]
    assert normalize_only(["s33"]) == ["s33"]
    assert normalize_only(["d1slash"]) == ["s33"]
    try:
        normalize_only(["d1slash", "s03"])
        raise AssertionError("混用 d1slash 必须拒绝")
    except ValueError:
        pass
    assert s33_ids(["s03_x"], []) == ["s03_x"]
    assert s33_ids(["s03_x"], ["s33"]) == ["s03_x"]
    assert S33_ID in s33_ids(["s03_x"], ["d1slash"])
    assert s33_ids(["s03_x"], ["d1slash"]) == ["s03_x", S33_ID]

    keys = {"s03": [("up", 0)]}
    d2 = {"s25"}
    missing = {"proto": {"s14": "old"}, "win": {"s33": "未验旧文案", "s10": ""}}
    install_s33(keys, d2, missing)
    assert keys["s33"] == S33_KEYS
    assert keys["s03"] == [("up", 0)] and d2 == {"s25"}
    assert "s33" not in missing["win"] and missing["win"]["s10"] == ""
    assert missing["proto"]["s14"] == "old"
    install_s33(keys, d2, missing)
    assert keys["s33"] == S33_KEYS

    assert S33_PREP.get("s33") is not None
    assert S33_SCENE[0] == S33_ID and S33_SCENE[1] == "full" and S33_SCENE[4] is False

    cfg = build_config(862, 310)
    lead = next(a for a in cfg["agents"] if a["id"] == "lead")
    assert lead["skills"] == ["sk1", "sk2", "sk3", "sk4"]
    weekly = next(s for s in cfg["skills"] if s["id"] == "sk1")
    assert weekly["name"] == "周报写法" and weekly["on"] is True
    assert cfg["models"][0]["base_url"].startswith("http://127.0.0.1:8765/") and cfg["models"][0]["no_key"] is True
    assert cfg["position"] == [862, 310] and cfg["update_check"] is False and cfg["catalog_auto"] is False
    assert cfg["permission_mode"] == "ask"

    marks = {"slash": 300, "options": 850, "select_skill": 1000, "pill": 1600, "remove_skill": 1800, "removed": 2350}
    ts = list(range(0, 2800, 50))
    with tempfile.TemporaryDirectory() as tmp:
        proto = make_side(tmp, "proto", marks, ts)
        win = make_side(tmp, "win", marks, ts)
        assert check_s33_side(proto, "proto")[1] == ""
        assert check_s33_side(win, "win")[1] == ""
        assert check_s33_side(None, "win")[1]

        bad = dict(win)
        bad["marks"] = {k: v for k, v in marks.items() if k != "remove_skill"}
        assert "缺少验证标记" in check_s33_side(bad, "win")[1]

        bad = dict(win)
        bad["marks"] = {**marks, "pill": marks["select_skill"]}
        assert "顺序" in check_s33_side(bad, "win")[1]

        bad = make_side(tmp, "win_bad_meta", marks, ts, {"region": [0, 0, 800, 600]})
        assert "元数据" in check_s33_side(bad, "win")[1]

        bad = make_side(tmp, "win_bad_error", marks, ts, {"error": "boom"})
        assert "录制动作失败" in check_s33_side(bad, "win")[1]

        bad = make_side(tmp, "win_bad_frames", marks, ts, {"frames": len(ts) + 1})
        assert "元数据" in check_s33_side(bad, "win")[1]

        bad = make_side(tmp, "proto_bad_screencast", marks, ts, {"screencast_frames": 0})
        assert "元数据" in check_s33_side(bad, "proto")[1]

        short_ts = list(range(0, 1200, 50))
        short_marks = {"slash": 50, "options": 200, "select_skill": 250, "pill": 500, "remove_skill": 1100, "removed": 1120}
        bad = make_side(tmp, "win_short", short_marks, short_ts)
        assert "关键帧时刻" in check_s33_side(bad, "win")[1]

    for name in (
        "audit_proto.py",
        "audit_compose.py",
        "audit_s33_scene.py",
        "audit_s33_compare.py",
        "audit_s33_config.py",
    ):
        ast.parse(open(os.path.join(tools, name), encoding="utf-8").read(), filename=name)

    proto_src = open(os.path.join(tools, "audit_proto.py"), encoding="utf-8").read()
    assert 'only_clean == ["d1slash"]' in proto_src and "S33_SCENE" in proto_src
    assert "D2_PREP.get(key) or (S33_PREP.get(key) if s33_only else None)" in proto_src
    assert "if not s33_only:" in proto_src and "host-resolver-rules" in proto_src
    compose_src = open(os.path.join(tools, "audit_compose.py"), encoding="utf-8").read()
    assert "install_s33(KEYS, D2, MISSING)" in compose_src and 'elif key == "s33":' in compose_src
    assert "normalize_only(raw_only)" in compose_src and "s33_ids(ids, raw_only)" in compose_src
    win_src = open(os.path.join(tools, "audit-windows.ps1"), encoding="utf-8-sig").read()
    assert "Initialize-S33SlashAlias $Only $Wallpaper $PSScriptRoot" in win_src
    assert "if ($script:S33SlashOnly -and $id.StartsWith('s33'))" in win_src
    assert "if ($script:S33SlashOnly) { Invoke-S33SlashAudit }" in win_src
    assert "if ($script:S33SlashOnly) { $d2Only = $true }" in win_src
    s33_src = open(os.path.join(tools, "audit_s33_slash.ps1"), encoding="utf-8-sig").read()
    for token in (
        "Key 0xBF",
        "S33Click $opt 'select_skill'",
        "S33Click $pill 'remove_skill'",
        "S33MainWindow",
        "S33StartReady $appLog 12000",
        "S33Diag",
        "S33DiagText",
        "S33ControlDiag",
        "透镜底图探测：",
        "技能库窗口预先建好：",
        "点击前",
        "点击后失败",
        "点击后",
        "就绪等待",
        "准备总耗时",
        "AutomationId",
        "GetWindowRect",
        "GetForegroundWindow",
        "RootAt",
        "PidAt",
        "S33Find '悬浮球' -Prefix",
        "S33MainWindow 4000",
        "audit_s33_config.py",
        "M 'slash'",
        "M 'options'",
        "M 'pill'",
        "M 'removed'",
    ):
        assert token in s33_src, token
    assert "0x0D" not in s33_src and "SendKeys" not in s33_src
    assert "Start-Sleep -Milliseconds 500" not in s33_src
    assert "Start-Sleep -Seconds" not in s33_src
    print("ok audit_s33_offline")


if __name__ == "__main__":
    main()
