"""离线测试 s32 替换原文撤销条审计挂接：不需要 GUI、网络、浏览器或真实应用。"""
import json
import os
import tempfile

from audit_s32_compare import S32_ID, S32_KEYS, check_s32_side, install_s32, normalize_only, s32_ids
from audit_s32_scene import S32_PREP, S32_SCENE


def make_side(root, platform, marks, ts=None, meta_extra=None):
    ts = ts if ts is not None else list(range(0, 1400, 50))
    d = os.path.join(root, platform, S32_ID)
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "frames.tsv"), "w") as f:
        for i, t in enumerate(ts):
            f.write(f"{i}\t{t}\t0\t0\n")
    with open(os.path.join(d, "marks.tsv"), "w", encoding="utf-8") as f:
        for name, t in marks.items():
            f.write(f"{t}\t{name}\n")
    meta = {
        "id": S32_ID,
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
    assert normalize_only([]) == []
    assert normalize_only(["s03"]) == ["s03"]
    assert normalize_only(["s32"]) == ["s32"]
    assert normalize_only(["d1undo"]) == ["s32"]
    try:
        normalize_only(["d1undo", "s03"])
        raise AssertionError("混用 d1undo 必须拒绝")
    except ValueError:
        pass
    assert s32_ids(["s03_x"], []) == ["s03_x"]
    assert s32_ids(["s03_x"], ["s32"]) == ["s03_x"]
    assert S32_ID in s32_ids(["s03_x"], ["d1undo"])
    assert s32_ids(["s03_x"], ["d1undo"]) == ["s03_x", S32_ID]

    keys = {"s03": [("up", 0)]}
    d2 = {"s25"}
    missing = {"proto": {"s14": "old"}, "win": {"s32": "未验旧文案", "s10": ""}}
    install_s32(keys, d2, missing)
    assert keys["s32"] == S32_KEYS
    assert keys["s03"] == [("up", 0)] and d2 == {"s25"}
    assert "s32" not in missing["win"] and missing["win"]["s10"] == ""
    assert missing["proto"]["s14"] == "old"
    install_s32(keys, d2, missing)  # 幂等
    assert keys["s32"] == S32_KEYS

    assert S32_PREP.get("s32") is not None
    assert S32_SCENE[0] == S32_ID and S32_SCENE[1] == "full" and S32_SCENE[4] is False

    marks = {"replace": 300, "bar": 900, "undo": 950, "restored": 1450}
    ts = list(range(0, 1900, 50))
    with tempfile.TemporaryDirectory() as root:
        proto = make_side(root, "proto", marks, ts)
        win = make_side(root, "win", marks, ts)
        assert check_s32_side(proto, "proto")[1] == ""
        assert check_s32_side(win, "win")[1] == ""
        assert check_s32_side(None, "win")[1]

        bad = dict(win)
        bad["marks"] = {"replace": 300, "bar": 900, "restored": 1450}
        assert "缺少验证标记" in check_s32_side(bad, "win")[1]

        bad = dict(win)
        bad["marks"] = {"replace": 300, "bar": 300, "undo": 950, "restored": 1450}
        assert "顺序" in check_s32_side(bad, "win")[1]

        bad = make_side(root, "win_bad_meta", marks, ts, {"region": [0, 0, 800, 600]})
        assert "元数据" in check_s32_side(bad, "win")[1]

        bad = make_side(root, "win_bad_error", marks, ts, {"error": "boom"})
        assert "录制动作失败" in check_s32_side(bad, "win")[1]

        bad = make_side(root, "win_bad_frames", marks, ts, {"frames": len(ts) + 1})
        assert "元数据" in check_s32_side(bad, "win")[1]

        bad = make_side(root, "proto_bad_screencast", marks, ts, {"screencast_frames": 0})
        assert "元数据" in check_s32_side(bad, "proto")[1]

        # 关键帧偏移超出录制范围
        short_ts = list(range(0, 400, 50))
        short_marks = {"replace": 50, "bar": 200, "undo": 250, "restored": 350}
        bad = make_side(root, "win_short", short_marks, short_ts)
        assert "关键帧时刻" in check_s32_side(bad, "win")[1]

    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    proto_src = open(os.path.join(root, "tools", "audit_proto.py"), encoding="utf-8").read()
    assert 'only_clean == ["d1undo"]' in proto_src and "S32_SCENE" in proto_src
    assert "D2_PREP.get(key) or (S32_PREP.get(key) if s32_only else None)" in proto_src
    compose_src = open(os.path.join(root, "tools", "audit_compose.py"), encoding="utf-8").read()
    assert "install_s32(KEYS, D2, MISSING)" in compose_src and 'elif key == "s32":' in compose_src
    mock_src = open(os.path.join(root, "tools", "audit_mock_llm.py"), encoding="utf-8").read()
    assert "改写下面这段文字" in mock_src and "S32 SYNTHETIC REWRITE" in mock_src
    win_src = open(os.path.join(root, "tools", "audit-windows.ps1"), encoding="utf-8-sig").read()
    assert "Initialize-S32UndoAlias $Only $Wallpaper $PSScriptRoot" in win_src
    assert "if ($script:S32UndoOnly -and $id.StartsWith('s32'))" in win_src
    assert "if ($script:S32UndoOnly) { Invoke-S32UndoAudit }" in win_src
    assert "if ($script:S32UndoOnly) { $d2Only = $true }" in win_src
    audit_src = open(os.path.join(root, "tools", "audit_s32_undo.ps1"), encoding="utf-8-sig").read()
    # 触发门禁保持不变：仅显式 d1undo、仅 GitHub 托管 Windows、同原型壁纸。
    assert "$env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows'" in audit_src
    assert "if ($tokens.Count -ne 1) { throw 'd1undo 必须单独调度，不能与 s32/s3 或其他场景混录' }" in audit_src
    assert "design-reference\\wallpaper.jpg" in audit_src
    # 目标归属核验保持不变：独立测试 PID/HWND、宿主/经典 Edit 类名与初始文本、前台和焦点。
    assert "if ($targetPid -ne $proc.Id)" in audit_src
    assert "(Get-S32Pid $hostHwnd) -ne $targetPid -or (Get-S32Pid $editHwnd) -ne $targetPid" in audit_src
    assert "(Get-S32ClassName $hostHwnd) -ne 'S32UndoTargetHost'" in audit_src
    assert "(Get-S32ClassName $editHwnd) -ine 'Edit'" in audit_src
    assert "(Get-S32Text $editHwnd) -cne $text" in audit_src
    assert "[Audit.W]::GetForegroundWindow() -ne $target.Host" in audit_src
    assert "[S32Msg]::FocusControl() -ne $target.Edit" in audit_src
    # 合成目标改为 GUI 子系统，且拒绝覆盖已有文件。
    assert "/target:winexe" in audit_src and "-OutputType WindowsApplication" in audit_src
    assert "/target:exe" not in audit_src and "ConsoleApplication" not in audit_src
    assert "Remove-Item" not in audit_src
    assert "if (Test-Path -LiteralPath $exe) { throw 's32 目标程序已存在，拒绝覆盖' }" in audit_src
    assert "if (Test-Path -LiteralPath $cs) { throw 's32 目标源码已存在，拒绝覆盖' }" in audit_src
    print("ok audit_s32_offline")


if __name__ == "__main__":
    main()
