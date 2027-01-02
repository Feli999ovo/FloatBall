"""离线纯检查：C2 受控 A/B 工具、配对汇总、进程树序列化与 workflow 门禁（不运行桌面/UI/网络）。"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))
import audit_c2_ab as ab  # noqa: E402

WORKFLOW = ROOT / ".github" / "workflows" / "audit-windows.yml"
NEW_WORKFLOW = ROOT / ".github" / "workflows" / "audit-c2-ab.yml"
WINDOWS_SCRIPT = TOOLS / "audit-windows.ps1"
C2_SCRIPT = TOOLS / "audit-c2still.ps1"
CURSOR = ROOT / "src-tauri" / "src" / "cursor.rs"


def make_valid_fixture(root):
    head = "a" * 40
    scripts = {rel: ("s" * 63) + str(i) for i, rel in enumerate(ab.SCRIPT_RELS)}
    wallpaper_sha = "w" * 64
    on_src, off_src = "1" * 64, "2" * 64
    on_exe, off_exe = "3" * 64, "4" * 64
    prepare = {
        "schema": 1,
        "created_utc": "2026-01-01T00:00:00.000+00:00",
        "head": head,
        "cursor_path": ab.CURSOR_REL,
        "patch_from": ab.NEEDLE,
        "patch_to": ab.REPLACEMENT,
        "changed_paths": [ab.CURSOR_REL],
        "diff_removed": [ab.NEEDLE],
        "diff_added": [ab.REPLACEMENT],
        "diff": "--- a\n+++ b\n@@ -1 +1 @@\n-...\n+...\n",
        "on_cursor_sha256": on_src,
        "off_cursor_sha256": off_src,
        "on_exe_sha256": on_exe,
        "off_exe_sha256": off_exe,
        "wallpaper_sha256": wallpaper_sha,
        "scripts": scripts,
        "order": ab.ORDER,
        "only": ab.ONLY,
    }
    run_meta = {
        "schema": 1,
        "created_utc": "2026-01-01T00:00:00.000+00:00",
        "head": head,
        "expected_head": head,
        "github": {"RUNNER_OS": "Windows", "GITHUB_RUN_ID": "123", "GITHUB_JOB": "c2-ab"},
        "only": ab.ONLY,
        "order": ab.ORDER,
        "sequential": True,
        "wallpaper": {"path": "design-reference/wallpaper.jpg", "sha256": wallpaper_sha},
        "scripts": scripts,
        "on_cursor_sha256": on_src,
        "off_cursor_sha256": off_src,
        "on_exe_sha256": on_exe,
        "off_exe_sha256": off_exe,
        "runs": [],
    }
    pcts = [
        {"near": (0.50, 0.60), "far": (0.55, 0.65)},
        {"near": (1.20, 1.30), "far": (1.25, 1.35)},
        {"near": (1.40, 1.50), "far": (1.45, 1.55)},
        {"near": (0.70, 0.80), "far": (0.75, 0.85)},
    ]
    for i, variant in enumerate(ab.ORDER, 1):
        run_id = f"{i:02d}-{variant.lower()}"
        run_dir = root / "runs" / run_id
        (run_dir / ab.S37_DIR).mkdir(parents=True)
        entry = {
            "run_id": run_id,
            "index": i,
            "variant": variant,
            "portable_dir": str(root / "portable" / run_id),
            "portable_exe_sha256": on_exe if variant == "ON" else off_exe,
            "source_cursor_sha256": on_src if variant == "ON" else off_src,
            "wallpaper_sha256": wallpaper_sha,
            "started_utc": f"2026-01-01T00:{i * 5:02d}:00.000+00:00",
            "ended_utc": f"2026-01-01T00:{i * 5 + 4:02d}:00.000+00:00",
            "elapsed_ms": 240000,
            "exit_code": 0,
            "timed_out": False,
            "pre_no_floatball": True,
            "post_no_floatball": True,
            "error": None,
        }
        run_meta["runs"].append(entry)
        cpu = []
        root_pid, child_pid = 100 + i, 200 + i
        tree = f"{root_pid}@111:floatball,{child_pid}@222:renderer"
        end_pids = f"{root_pid},{child_pid}"
        for rnd in (1, 2):
            for zone in ("near", "far"):
                dx = 140 if zone == "near" else 240
                pos = f"cursor={ab.BX - dx},{ab.BY} last_input=1000"
                pct = pcts[i - 1][zone][rnd - 1]
                cpu.append({
                    "phase": f"待机·同水平{'近' if zone == 'near' else '远'}静 #{rnd}",
                    "pct_of_one_core": pct,
                    "cpu_ms": round(pct * 100),
                    "wall_ms": 10000,
                    "processes": 2,
                    "by_process": {"floatball": pct / 2, "renderer": pct / 2},
                    "still": {
                        "dx": dx,
                        "gap": dx - 48,
                        "valid": True,
                        "ball": f"hwnd={500 + i} dpi=96 LTRB={ab.BALL_LTRB}",
                        "landed": pos,
                        "settle_ms": 2000,
                        "before": pos,
                        "start_utc": "2026-01-01T00:00:00.000+00:00",
                        "end_utc": "2026-01-01T00:00:10.000+00:00",
                        "wall_ms": 10000,
                        "after": pos,
                        "tree": tree,
                        "end_pids": end_pids,
                        "comparable": True,
                        "comparison_error": None,
                    },
                })
        cpu.append({"phase": "待机·光标在远处不动", "pct_of_one_core": 0.1, "cpu_ms": 10, "wall_ms": 10000})
        cpu.append({"phase": "唤醒延迟（光标一动到眼睛亮起）", "ms": 200 + i * 10})
        (run_dir / "cpu.json").write_text(json.dumps(cpu, ensure_ascii=False), encoding="utf-8-sig")
        s37 = run_dir / ab.S37_DIR
        (s37 / "meta.json").write_text(json.dumps({
            "id": ab.S37_DIR, "title": "t", "region": [704, 210, 320, 320],
            "fps_target": 30, "frames": 2, "ms": 100, "windows": [], "error": None,
        }, ensure_ascii=False), encoding="utf-8-sig")
        (s37 / "marks.tsv").write_text("0\tstart\n3000\tonto\n4500\tend\n", encoding="utf-8")
        (s37 / "frames.tsv").write_text("0\t0\t782\t370\n1\t50\t782\t370\n", encoding="utf-8")
        for j in range(2):
            (s37 / f"f_{j:04d}.jpg").write_bytes(b"\xff\xd8\xff\xd9")
    (root / "meta").mkdir(parents=True, exist_ok=True)
    (root / "meta" / "prepare.json").write_text(json.dumps(prepare, ensure_ascii=False, indent=2), encoding="utf-8")
    (root / "meta" / "run_meta.json").write_text(json.dumps(run_meta, ensure_ascii=False, indent=2), encoding="utf-8")
    return prepare, run_meta


class AuditC2AbOfflineTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.win_raw = WINDOWS_SCRIPT.read_bytes()
        cls.c2_raw = C2_SCRIPT.read_bytes()
        cls.c2 = cls.c2_raw.decode("utf-8-sig")
        cls.workflow = WORKFLOW.read_text(encoding="utf-8")
        cls.tool = (TOOLS / "audit_c2_ab.py").read_text(encoding="utf-8")
        cls.cursor_text = CURSOR.read_text(encoding="utf-8")

    def test_workflow_only_exact_c2ab_and_existing_behavior_preserved(self):
        wf = self.workflow
        self.assertFalse(NEW_WORKFLOW.exists(), "不新建独立 workflow 文件，避免默认分支未注册 dispatch")
        self.assertIn("workflow_dispatch:", wf)
        self.assertIn("if: ${{ !inputs.record_drag && inputs.only != 'c2ab' }}", wf)
        self.assertIn("if: ${{ always() && !inputs.record_drag && inputs.only != 'c2ab' }}", wf)
        self.assertIn("if: ${{ github.event_name == 'workflow_dispatch' && inputs.only == 'c2ab' && !inputs.record_drag }}", wf)
        self.assertIn("if: ${{ github.event_name == 'workflow_dispatch' && inputs.record_drag }}", wf)
        c2_job = wf[wf.index("  c2-ab:") : wf.index("  record-drag:")]
        self.assertIn("runs-on: windows-latest", c2_job)
        self.assertNotIn("compare", c2_job)
        for needle in (
            "python tools/audit_c2_ab.py prepare-off",
            "--on-exe src-tauri/target/release/floatball.exe",
            "python tools/audit_c2_ab.py record-off-exe",
            "python tools/audit_c2_ab.py run --repo . --out audit-c2-ab",
            "--wallpaper design-reference/wallpaper.jpg",
            "--confirm-isolated-windows-run",
            "name: 审计-C2-AB",
            "path: audit-c2-ab",
            "python tools/audit_c2_ab.py verify --out audit-c2-ab",
        ):
            self.assertIn(needle, c2_job)
        self.assertNotIn("secrets.", wf)
        self.assertNotIn("TAURI_SIGNING_PRIVATE_KEY", c2_job)
        # 原有 windows/compare/record-drag 的场景与断言不因 c2ab 改动
        self.assertIn("npx tauri build --no-bundle", c2_job)
        self.assertIn("if: ${{ !inputs.record_drag && inputs.only != 'c2ab' }}", wf)
        self.assertIn("Scene", WINDOWS_SCRIPT.read_text(encoding="utf-8-sig"))

    def test_tool_has_required_guard_and_metrics(self):
        t = self.tool
        self.assertIn('ORDER = ["ON", "OFF", "OFF", "ON"]', t)
        self.assertIn('ONLY = "cpu,c2still,s37"', t)
        self.assertIn(ab.NEEDLE, t)
        self.assertIn(ab.REPLACEMENT, t)
        self.assertIn('env.get("GITHUB_ACTIONS") != "true"', t)
        self.assertIn('env.get("RUNNER_OS") != "Windows"', t)
        self.assertIn("--confirm-isolated-windows-run", t)
        self.assertIn('"not_c2_response": True', t)
        self.assertIn("30fps", t)
        self.assertIn("25ms", t)
        self.assertIn("paired.json", t)
        self.assertIn("paired.tsv", t)
        self.assertNotIn("import requests", t)
        self.assertNotIn("urllib", t)
        self.assertNotIn("http.client", t)
        # 产品源码保持 ON 版本，off 仅在 runner 临时树生成
        self.assertIn(ab.NEEDLE, self.cursor_text)
        self.assertNotIn(ab.REPLACEMENT, self.cursor_text)
        self.assertIn("def summarize_out(", t)
        self.assertIn("def verify_out(", t)

    def test_c2still_process_snapshot_flat_serialization_fix(self):
        c2 = self.c2
        self.assertTrue(self.c2_raw.startswith(b"\xef\xbb\xbf"), "audit-c2still.ps1 必须保留 UTF-8 BOM")
        self.assertIn("$tree = TreePids $root", c2)
        self.assertIn("$ids = @($tree | Sort-Object -Unique)", c2)
        self.assertNotIn("$ids = @(TreePids $root | Sort-Object)", c2)
        self.assertIn('throw "进程树缺少根进程 root=$root"', c2)
        self.assertIn("Root = $root", c2)
        ps = shutil.which("pwsh") or shutil.which("powershell") or ""
        if not ps:
            self.skipTest("需要 PowerShell 做纯逻辑检查")
        harness = r'''
$ErrorActionPreference = 'Stop'
$Only = ''
. $env:C2_SCRIPT
$script:appPid = 100
function TreePids([int]$root) {
  $ids = New-Object 'System.Collections.Generic.List[int]'
  $ids.Add($root + 2)
  $ids.Add($root)
  return , $ids
}
function Get-Process {
  param([int]$Id, [string]$ErrorAction)
  return [pscustomobject]@{ StartTime = [DateTime]::Parse('2026-01-01T00:00:00Z').ToUniversalTime() }
}
function Get-CimInstance {
  param([string]$ClassName, [string]$Filter, [string]$ErrorAction)
  if ($Filter -match 'ProcessId=(\d+)') {
    $procId = [int]$Matches[1]
    if ($procId -eq 100) { return [pscustomobject]@{ CommandLine = '' } }
    return [pscustomobject]@{ CommandLine = 'msedgewebview2.exe --type=renderer --foo' }
  }
  return $null
}
$snap = C2ProcSnapshot 100
$json = $snap | ConvertTo-Json -Depth 5
$parsed = $json | ConvertFrom-Json
if ($parsed.Root -ne 100) { throw "Root=$($parsed.Root)" }
if ($parsed.Ids.Count -ne 2) { throw "Ids.Count=$($parsed.Ids.Count) json=$json" }
if ($parsed.Pids -ne '100,102') { throw "Pids=$($parsed.Pids) json=$json" }
if ($parsed.Tree -notmatch '^100@\d+:floatball,102@\d+:renderer$') { throw "Tree=$($parsed.Tree)" }
if ($json -match 'System\.Collections|List`1|\[\s*\[') { throw "nested=$json" }
function TreePids([int]$root) {
  $ids = New-Object 'System.Collections.Generic.List[int]'
  $ids.Add($root + 2)
  return , $ids
}
$threw = $false
try { [void](C2ProcSnapshot 100) } catch { $threw = $true }
if (-not $threw) { throw 'missing root not rejected' }
Write-Output 'snapshot-ok'
'''
        env = dict(os.environ, C2_SCRIPT=str(C2_SCRIPT))
        r = subprocess.run([ps, "-NoProfile", "-Command", harness], capture_output=True, text=True, timeout=30, env=env)
        self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
        self.assertIn("snapshot-ok", r.stdout)

    def test_apply_off_patch_is_exactly_one_line(self):
        on_text = self.cursor_text
        off_text, diff = ab.apply_off_patch(on_text)
        self.assertEqual(len(off_text.splitlines()), len(on_text.splitlines()))
        removed = [l[1:] for l in diff if l.startswith("-") and not l.startswith("---")]
        added = [l[1:] for l in diff if l.startswith("+") and not l.startswith("+++")]
        self.assertEqual(removed, [ab.NEEDLE])
        self.assertEqual(added, [ab.REPLACEMENT])
        self.assertEqual(off_text.count(ab.REPLACEMENT), 1)
        self.assertEqual(off_text.count(ab.NEEDLE), 0)
        with self.assertRaises(ab.AuditError):
            ab.apply_off_patch(on_text.replace(ab.NEEDLE, "// removed"))
        with self.assertRaises(ab.AuditError):
            ab.apply_off_patch(on_text + "\n" + ab.NEEDLE + "\n")

    def test_require_windows_gh_env_guard(self):
        good = {"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows"}
        ab.require_windows_gh_env(good, True)
        for env, confirm in ((good, False), ({"GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux"}, True), ({}, True)):
            with self.assertRaises(ab.AuditError):
                ab.require_windows_gh_env(env, confirm)

    def test_summarize_valid_fixture_and_recompute_is_deterministic(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            s = ab.summarize_out(out)
            self.assertTrue(s["comparability"]["valid"], s["comparability"]["reasons"])
            self.assertEqual(s["order"], ["ON", "OFF", "OFF", "ON"])
            self.assertEqual(s["comparability"]["checks"]["process_kinds_same"], True)
            self.assertEqual(s["pairs"]["variant_means"]["ON"]["near_avg"], 0.65)
            self.assertEqual(s["pairs"]["variant_means"]["OFF"]["near_avg"], 1.35)
            self.assertEqual(s["pairs"]["variant_means"]["near_on_minus_off"], -0.7)
            self.assertEqual(len(s["pairs"]["adjacent_on_minus_off"]), 2)
            self.assertTrue(s["wake_sleep_path"]["not_c2_response"])
            self.assertEqual(s["wake_sleep_path"]["detection_limit_ms"], 33.333)
            self.assertTrue(all(not r["wake_is_c2"] for r in s["runs"]))
            tsv = (out / "paired.tsv").read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(tsv), 5)
            self.assertIn("near_minus_far", tsv[0])
            first = (out / "paired.json").read_bytes()
            ab.summarize_out(out)
            self.assertEqual(first, (out / "paired.json").read_bytes(), "重算应得到相同配对表")

    def test_summarize_marks_incomparable_invalid(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            cpu_path = out / "runs" / "01-on" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    e["still"]["tree"] = "System.Collections.Generic.List`1[System.Int32]"
                    break
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("进程树" in r for r in s["comparability"]["reasons"]))
            self.assertFalse(s["runs"][0]["valid"])
            # 重新生成有效 fixture，再破坏 comparable
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            cpu_path = out / "runs" / "02-off" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    e["still"]["comparable"] = False
                    e["still"]["comparison_error"] = "存在无效段"
                    break
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertFalse(s["runs"][1]["valid"])

    def test_summarize_detects_script_mismatch_and_overlap(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            prepare, run_meta = make_valid_fixture(out)
            prepare["scripts"]["tools/audit-c2still.ps1"] = "x" * 64
            (out / "meta" / "prepare.json").write_text(json.dumps(prepare, ensure_ascii=False), encoding="utf-8")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("脚本 SHA" in r for r in s["comparability"]["reasons"]))
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            prepare, run_meta = make_valid_fixture(out)
            run_meta["runs"][1]["started_utc"] = "2026-01-01T00:03:00.000+00:00"
            (out / "meta" / "run_meta.json").write_text(json.dumps(run_meta, ensure_ascii=False), encoding="utf-8")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("重叠" in r for r in s["comparability"]["reasons"]))


if __name__ == "__main__":
    unittest.main()
