"""离线测试 s34b 回答收藏与只读卡审计挂接：不需要 GUI、网络、浏览器或真实应用。"""
import ast
import json
import os
import tempfile

from audit_s34b_compare import (
    S34B_ID,
    S34B_KEYS,
    check_s34b_side,
    install_s34b,
    normalize_only,
    s34b_ids,
)
from audit_s34b_config import build_config
from audit_s34b_scene import S34B_PREP, S34B_SCENE


def make_side(root, platform, marks, ts=None, meta_extra=None):
    ts = ts if ts is not None else list(range(0, 3400, 50))
    d = os.path.join(root, platform, S34B_ID)
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "frames.tsv"), "w") as f:
        for i, t in enumerate(ts):
            f.write(f"{i}\t{t}\t0\t0\n")
    with open(os.path.join(d, "marks.tsv"), "w", encoding="utf-8") as f:
        for name, t in marks.items():
            f.write(f"{t}\t{name}\n")
    meta = {
        "id": S34B_ID,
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
    assert normalize_only(["s34"]) == ["s34"]
    assert normalize_only(["s3"]) == ["s3"]
    assert normalize_only(["s34b"]) == ["s34b"]
    assert normalize_only(["d1fav"]) == ["s34b"]
    try:
        normalize_only(["d1fav", "s03"])
        raise AssertionError("混用 d1fav 必须拒绝")
    except ValueError:
        pass
    assert s34b_ids(["s03_x"], []) == ["s03_x"]
    assert s34b_ids(["s03_x"], ["s34"]) == ["s03_x"]
    assert s34b_ids(["s03_x"], ["s3"]) == ["s03_x"]
    assert s34b_ids(["s03_x"], ["s34b"]) == ["s03_x"]
    assert S34B_ID in s34b_ids(["s03_x"], ["d1fav"])
    assert s34b_ids(["s03_x"], ["d1fav"]) == ["s03_x", S34B_ID]

    keys = {"s03": [("up", 0)]}
    d2 = {"s25"}
    missing = {"proto": {"s14": "old"}, "win": {"s34b": "未验旧文案", "s10": ""}}
    install_s34b(keys, d2, missing)
    assert keys["s34b"] == S34B_KEYS
    assert keys["s03"] == [("up", 0)] and d2 == {"s25"}
    assert "s34b" not in missing["win"] and missing["win"]["s10"] == ""
    assert missing["proto"]["s14"] == "old"
    install_s34b(keys, d2, missing)
    assert keys["s34b"] == S34B_KEYS

    assert S34B_PREP.get("s34b") is not None
    assert S34B_SCENE[0] == S34B_ID and S34B_SCENE[1] == "full" and S34B_SCENE[4] is False

    cfg = build_config(862, 310, 8766)
    lead = next(a for a in cfg["agents"] if a["id"] == "lead")
    assert lead["name"] == "主控" and lead["model"] == 0 and lead["skills"] == []
    assert cfg["models"][0]["base_url"] == "http://127.0.0.1:8766/v1" and cfg["models"][0]["no_key"] is True
    assert cfg["default_model"] == 1 and cfg["position"] == [862, 310]
    assert cfg["update_check"] is False and cfg["catalog_auto"] is False and cfg["permission_mode"] == "ask"
    assert cfg["sel"]["on"] is False and cfg["skills"] == []

    marks = {"star": 300, "starred": 950, "history": 1250, "favorites": 1800, "listed": 2300, "read_fav": 2700, "readonly": 3200}
    ts = list(range(0, 3400, 50))
    with tempfile.TemporaryDirectory() as tmp:
        proto = make_side(tmp, "proto", marks, ts)
        win = make_side(tmp, "win", marks, ts)
        assert check_s34b_side(proto, "proto")[1] == ""
        assert check_s34b_side(win, "win")[1] == ""
        assert check_s34b_side(None, "win")[1]

        bad = dict(win)
        bad["marks"] = {k: v for k, v in marks.items() if k != "read_fav"}
        assert "缺少验证标记" in check_s34b_side(bad, "win")[1]

        bad = dict(win)
        bad["marks"] = {**marks, "listed": marks["star"]}
        assert "顺序" in check_s34b_side(bad, "win")[1]

        bad = make_side(tmp, "win_bad_meta", marks, ts, {"region": [0, 0, 800, 600]})
        assert "元数据" in check_s34b_side(bad, "win")[1]

        bad = make_side(tmp, "win_bad_error", marks, ts, {"error": "boom"})
        assert "录制动作失败" in check_s34b_side(bad, "win")[1]

        bad = make_side(tmp, "win_bad_frames", marks, ts, {"frames": len(ts) + 1})
        assert "元数据" in check_s34b_side(bad, "win")[1]

        bad = make_side(tmp, "proto_bad_screencast", marks, ts, {"screencast_frames": 0})
        assert "元数据" in check_s34b_side(bad, "proto")[1]

        short_ts = list(range(0, 1200, 50))
        short_marks = {"star": 50, "starred": 200, "history": 300, "favorites": 450, "listed": 550, "read_fav": 1080, "readonly": 1140}
        bad = make_side(tmp, "win_short", short_marks, short_ts)
        assert "关键帧时刻" in check_s34b_side(bad, "win")[1]

    for name in (
        "audit_proto.py",
        "audit_compose.py",
        "audit_s34b_scene.py",
        "audit_s34b_compare.py",
        "audit_s34b_config.py",
        "audit_s34b_mock.py",
    ):
        ast.parse(open(os.path.join(tools, name), encoding="utf-8").read(), filename=name)

    proto_src = open(os.path.join(tools, "audit_proto.py"), encoding="utf-8").read()
    assert 'only_clean == ["d1fav"]' in proto_src and "S34B_SCENE" in proto_src
    assert "D2_PREP.get(key) or (S34B_PREP.get(key) if s34b_only else None)" in proto_src
    assert "if s34b_only:" in proto_src and "host-resolver-rules" in proto_src
    assert 'EV_MARK.update({"star": ("pointerup", 0), "history": ("pointerup", 0), "favorites": ("pointerup", 0), "read_fav": ("pointerup", 0)})' in proto_src
    assert "SCENES + [S34B_SCENE]" not in proto_src
    compose_src = open(os.path.join(tools, "audit_compose.py"), encoding="utf-8").read()
    assert "install_s34b(KEYS, D2, MISSING)" in compose_src and 'key == "s34b"' in compose_src
    assert "normalize_only(raw_only)" in compose_src and "s34b_ids(ids, raw_only)" in compose_src
    win_src = open(os.path.join(tools, "audit-windows.ps1"), encoding="utf-8-sig").read()
    assert "Initialize-S34bFavAlias $Only $Wallpaper $PSScriptRoot" in win_src
    assert "if ($script:S34bOnly -and $id.StartsWith('s34b'))" in win_src
    assert "if ($script:S34bOnly) { Invoke-S34bFavAudit }" in win_src
    assert "if ($script:S34bOnly) { $d2Only = $true }" in win_src
    fav_src = open(os.path.join(tools, "audit_s34b_fav.ps1"), encoding="utf-8-sig").read()
    for token in (
        "audit_s34b_config.py",
        "audit_s34b_mock.py",
        "127.0.0.1",
        "Get-NetTCPConnection",
        "GetForegroundWindow",
        "RootAt",
        "PidAt",
        "S34bClick $star 'star'",
        "S34bClick $hist 'history'",
        "S34bClick $tab 'favorites'",
        "S34bClick $source 'read_fav'",
        "M 'starred'",
        "M 'listed'",
        "M 'readonly'",
        "来自「d1 history」",
        "当前对话",
        "取消收藏",
        "Stop-D2App",
        "Key 0x0D",
    ):
        assert token in fav_src, token
    for banned in ("Get-Clipboard", "Set-Clipboard", "SendKeys", "Remove-Item", "Invoke-WebRequest", "https://"):
        assert banned not in fav_src, banned
    mock_src = open(os.path.join(tools, "audit_s34b_mock.py"), encoding="utf-8").read()
    assert '("127.0.0.1", port)' in mock_src and "S34b synthetic favorite answer" in mock_src
    assert "https://" not in mock_src and "clipboard" not in mock_src.lower()
    print("ok audit_s34b_offline")


if __name__ == "__main__":
    main()
