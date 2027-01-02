"""离线纯检查：C2 受控 A/B 工具、配对汇总、进程树序列化与 workflow 门禁（不运行桌面/UI/网络）。"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from PIL import Image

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
        "github": {"RUNNER_OS": "Windows", "RUNNER_ENVIRONMENT": "github-hosted", "GITHUB_RUN_ID": "123", "GITHUB_JOB": "c2-ab"},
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
                        "root_pid": root_pid,
                        "root_ticks": 111,
                        "start_pids": end_pids,
                        "snapshot_count": 2,
                        "excluded": [],
                        "excluded_count": 0,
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
            "fps_target": 30, "frames": 4, "ms": 99, "windows": [], "error": None,
        }, ensure_ascii=False), encoding="utf-8-sig")
        (s37 / "marks.tsv").write_text("0\tstart\n50\tonto\n110\tend\n", encoding="utf-8")
        (s37 / "frames.tsv").write_text(
            "0\t0\t782\t370\n1\t33\t782\t370\n2\t66\t782\t370\n3\t99\t782\t370\n", encoding="utf-8")
        for j in range(4):
            Image.new("RGB", (320, 320), (20 * j, 60, 90)).save(s37 / f"f_{j:04d}.jpg", "JPEG")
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
        windows_job = wf[wf.index("  windows:") : wf.index("  compare:")]
        win_first = windows_job.split("steps:\n", 1)[1].lstrip().splitlines()[0].strip()
        c2_first = c2_job.split("steps:\n", 1)[1].lstrip().splitlines()[0].strip()
        self.assertEqual(c2_first, win_first, "c2-ab 的第一个 uses 必须与 windows job 逐字一致")
        self.assertIn("runs-on: windows-latest", c2_job)
        self.assertIn("python -m pip install pillow", c2_job)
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
        self.assertIn('env.get("RUNNER_ENVIRONMENT") != "github-hosted"', t)
        self.assertIn('"RUNNER_ENVIRONMENT"', t)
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

    def test_c2still_owned_tree_excludes_old_reused_pid_and_measures_only_owned(self):
        c2 = self.c2
        self.assertTrue(self.c2_raw.startswith(b"\xef\xbb\xbf"), "audit-c2still.ps1 必须保留 UTF-8 BOM")
        self.assertIn("function C2ProcSnapshot([int]$root)", c2)
        self.assertIn("function C2CpuPhase([string]$name, [int]$ms, [scriptblock]$act, $owned)", c2)
        self.assertIn("$probe.root_pid = $before.Root", c2)
        self.assertIn("$probe.root_ticks = $before.RootTicks", c2)
        self.assertIn("$probe.start_pids = $before.Pids", c2)
        self.assertIn("$probe.snapshot_count = $before.Ids.Count", c2)
        self.assertIn("$probe.excluded = @($before.Excluded)", c2)
        self.assertIn("$probe.excluded_count = $before.ExcludedCount", c2)
        self.assertIn("$entry = C2CpuPhase $name 10000 { } $before", c2)
        self.assertIn("[object]::ReferenceEquals($entry, $script:cpu[-1])", c2)
        self.assertIn("if ($after.Root -ne $before.Root -or $after.RootTicks -ne $before.RootTicks)", c2)
        self.assertIn("if ($cticks -lt $rootTicks -or $cticks -lt [long]$parent.ticks)", c2)
        self.assertNotIn("function CpuPhase", c2)
        self.assertNotIn("Stop-Process", c2)
        ps = shutil.which("pwsh") or shutil.which("powershell") or ""
        if not ps:
            self.skipTest("需要 PowerShell 做纯逻辑检查")
        harness = r'''
$ErrorActionPreference = 'Stop'
$Only = ''
. $env:C2_SCRIPT
$script:appPid = 1244
$script:cpu = @()
$script:stopped = $false
function Log([string]$m) { }
function Stop-Process { param([Parameter(ValueFromRemainingArguments=$true)]$Rest); $script:stopped = $true; throw 'must not stop processes' }
$script:procRows = @(
  [pscustomobject]@{ProcessId=1244; ParentProcessId=1},
  [pscustomobject]@{ProcessId=3816; ParentProcessId=1244},
  [pscustomobject]@{ProcessId=4000; ParentProcessId=3816},
  [pscustomobject]@{ProcessId=2000; ParentProcessId=1244},
  [pscustomobject]@{ProcessId=3000; ParentProcessId=2000}
)
$script:starts = @{ 1244=2000; 3816=1000; 4000=1500; 2000=2100; 3000=2200 }
$script:cmd = @{ 3816='msedgewebview2.exe --old-secret'; 4000='msedgewebview2.exe --type=renderer --old-secret'; 2000='msedgewebview2.exe --type=renderer'; 3000='msedgewebview2.exe --type=gpu-process' }
$script:cpuMs = @{ 1244=10.0; 3816=9999.0; 4000=8888.0; 2000=20.0; 3000=30.0 }
function Get-CimInstance {
  param([string]$ClassName, [string]$Filter, [string]$ErrorAction)
  if ($Filter -and $Filter -match 'ProcessId=(\d+)') {
    $procId = [int]$Matches[1]
    if ($script:cmd.ContainsKey($procId)) { return [pscustomobject]@{ CommandLine = $script:cmd[$procId] } }
    return [pscustomobject]@{ CommandLine = '' }
  }
  return $script:procRows
}
function Get-Process {
  param([int]$Id, [string]$ErrorAction)
  if (-not $script:starts.ContainsKey($Id)) { throw "no process $Id" }
  $dt = [DateTime]::new([long]$script:starts[$Id], [System.DateTimeKind]::Utc)
  $ms = if ($script:cpuMs.ContainsKey($Id)) { [double]$script:cpuMs[$Id] } else { 0.0 }
  return [pscustomobject]@{ StartTime = $dt; TotalProcessorTime = [TimeSpan]::FromMilliseconds($ms) }
}
$snap = C2ProcSnapshot 1244
if ($snap.Root -ne 1244 -or $snap.RootTicks -ne 2000) { throw "root" }
if ($snap.Pids -ne '1244,2000,3000') { throw "owned pids=$($snap.Pids)" }
if ($snap.Tree -ne '1244@2000:floatball,2000@2100:renderer,3000@2200:gpu-process') { throw "tree=$($snap.Tree)" }
if ($snap.ExcludedCount -ne 1 -or $snap.Excluded[0].pid -ne 3816 -or $snap.Excluded[0].start_ticks -ne 1000 -or $snap.Excluded[0].kind -ne 'webview-main') { throw "excluded=$($snap.Excluded | ConvertTo-Json -Depth 4 -Compress)" }
$ej = ($snap.Excluded | ConvertTo-Json -Depth 4 -Compress)
if ($ej -match 'old-secret|CommandLine|msedgewebview2') { throw "excluded leaked cmdline: $ej" }
if ((($ej | ConvertFrom-Json).PSObject.Properties.Name) -join ',' -ne 'pid,start_ticks,kind') { throw "excluded keys=$ej" }
if ($script:stopped) { throw 'stopped process' }
$entry = C2CpuPhase 'owned' 1 { $script:cpuMs[1244] += 100; $script:cpuMs[2000] += 50; $script:cpuMs[3000] += 25; $script:cpuMs[3816] += 10000 } $snap
if (-not [object]::ReferenceEquals($entry, $script:cpu[-1])) { throw 'entry ref' }
if ($entry.processes -ne 3) { throw "processes=$($entry.processes)" }
if (-not $entry.by_process.Contains('floatball') -or -not $entry.by_process.Contains('renderer') -or -not $entry.by_process.Contains('gpu-process')) { throw "by_process=$($entry.by_process | ConvertTo-Json)" }
if ($entry.by_process.Contains('webview-main')) { throw 'old excluded kind counted' }
if ($script:stopped) { throw 'stopped process' }
$snap2 = C2ProcSnapshot 1244
$threw = $false
try { [void](C2CpuPhase 'member-change' 1 { $script:procRows = @($script:procRows) + [pscustomobject]@{ProcessId=5000; ParentProcessId=1244}; $script:starts[5000]=2300; $script:cmd[5000]='msedgewebview2.exe --type=utility'; $script:cpuMs[5000]=1.0 } $snap2) } catch { $threw = $true }
if (-not $threw) { throw 'member change not rejected' }
$script:procRows = @($script:procRows | Where-Object { $_.ProcessId -ne 5000 })
$script:starts.Remove(5000); $script:cmd.Remove(5000); $script:cpuMs.Remove(5000)
$snap3 = C2ProcSnapshot 1244
$threw = $false
try { [void](C2CpuPhase 'root-change' 1 { $script:starts[1244] = 2001 } $snap3) } catch { $threw = $true }
if (-not $threw) { throw 'root change not rejected' }
if ($script:stopped) { throw 'stopped process' }
Write-Output 'owned-ok'
'''
        env = dict(os.environ, C2_SCRIPT=str(C2_SCRIPT))
        r = subprocess.run([ps, "-NoProfile", "-Command", harness], capture_output=True, text=True, timeout=30, env=env)
        self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
        self.assertIn("owned-ok", r.stdout)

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
        good = {"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows", "RUNNER_ENVIRONMENT": "github-hosted"}
        ab.require_windows_gh_env(good, True)
        bad_envs = [
            (good, False),
            ({"GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux", "RUNNER_ENVIRONMENT": "github-hosted"}, True),
            ({"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows"}, True),
            ({"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows", "RUNNER_ENVIRONMENT": "self-hosted"}, True),
            ({}, True),
        ]
        for env, confirm in bad_envs:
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
            self.assertEqual(s["comparability"]["checks"]["github_hosted"], True)
            self.assertTrue(s["pairs"]["valid"])
            self.assertEqual(s["pairs"]["variant_means"]["ON"]["near_avg"], 0.65)
            self.assertEqual(s["pairs"]["variant_means"]["OFF"]["near_avg"], 1.35)
            self.assertEqual(s["pairs"]["variant_means"]["near_on_minus_off"], -0.7)
            self.assertEqual(len(s["pairs"]["adjacent_on_minus_off"]), 2)
            self.assertTrue(s["wake_sleep_path"]["not_c2_response"])
            self.assertEqual(s["wake_sleep_path"]["detection_limit_ms"], 33.333)
            self.assertTrue(all(not r["wake_is_c2"] for r in s["runs"]))
            tsv = (out / "paired.tsv").read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(tsv), 5)
            self.assertTrue(tsv[0].startswith("overall_valid\t"))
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
            self.assertFalse(s["pairs"]["valid"])
            self.assertIsNone(s["pairs"]["variant_means"])
            self.assertEqual(s["pairs"]["adjacent_on_minus_off"], [])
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
            self.assertFalse(s["pairs"]["valid"])
            self.assertIsNone(s["pairs"]["variant_means"])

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

    def _s37_result(self, mutate):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            run_dir = out / "runs" / "01-on"
            mutate(run_dir / ab.S37_DIR)
            return ab._validate_s37(run_dir)

    def test_s37_validation_accepts_only_real_covered_frames(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            ok = ab._validate_s37(out / "runs" / "01-on")
            self.assertTrue(ok["valid"], ok["reasons"])
            self.assertEqual(ok["frames"], 4)
            self.assertEqual(ok["last_frame_ms"], 99)

        def old_fake(d):
            meta = json.loads((d / "meta.json").read_text(encoding="utf-8-sig"))
            meta.update(frames=2, ms=100)
            (d / "meta.json").write_text(json.dumps(meta, ensure_ascii=False), encoding="utf-8-sig")
            (d / "marks.tsv").write_text("0\tstart\n3000\tonto\n4500\tend\n", encoding="utf-8")
            (d / "frames.tsv").write_text("0\t0\t782\t370\n1\t50\t782\t370\n", encoding="utf-8")
            for j in (2, 3):
                (d / f"f_{j:04d}.jpg").unlink()
            for j in (0, 1):
                (d / f"f_{j:04d}.jpg").write_bytes(b"\xff\xd8\xff\xd9")
        res = self._s37_result(old_fake)
        self.assertFalse(res["valid"])
        self.assertTrue(any("JPEG" in r for r in res["reasons"]), res["reasons"])
        self.assertTrue(any("未覆盖 onto" in r for r in res["reasons"]), res["reasons"])

        def empty_meta(d):
            (d / "meta.json").write_text("{}", encoding="utf-8")
        self.assertFalse(self._s37_result(empty_meta)["valid"])

        def missing_error(d):
            meta = json.loads((d / "meta.json").read_text(encoding="utf-8-sig"))
            meta.pop("error")
            (d / "meta.json").write_text(json.dumps(meta, ensure_ascii=False), encoding="utf-8-sig")
        res = self._s37_result(missing_error)
        self.assertFalse(res["valid"])
        self.assertTrue(any("缺少字段：error" in r for r in res["reasons"]), res["reasons"])

        def non_contiguous_rows(d):
            (d / "frames.tsv").write_text(
                "0\t0\t782\t370\n2\t33\t782\t370\n2\t66\t782\t370\n3\t99\t782\t370\n", encoding="utf-8")
        res = self._s37_result(non_contiguous_rows)
        self.assertFalse(res["valid"])
        self.assertTrue(any("编号不连续" in r for r in res["reasons"]), res["reasons"])

        def missing_frame_file(d):
            (d / "f_0001.jpg").unlink()
        res = self._s37_result(missing_frame_file)
        self.assertFalse(res["valid"])
        self.assertTrue(any("帧文件编号不连续" in r or "解码失败" in r for r in res["reasons"]), res["reasons"])

        def non_monotonic(d):
            (d / "frames.tsv").write_text(
                "0\t0\t782\t370\n1\t33\t782\t370\n2\t30\t782\t370\n3\t99\t782\t370\n", encoding="utf-8")
        res = self._s37_result(non_monotonic)
        self.assertFalse(res["valid"])
        self.assertTrue(any("严格递增" in r for r in res["reasons"]), res["reasons"])

        def wrong_region(d):
            meta = json.loads((d / "meta.json").read_text(encoding="utf-8-sig"))
            meta["region"] = [0, 0, 320, 320]
            (d / "meta.json").write_text(json.dumps(meta, ensure_ascii=False), encoding="utf-8-sig")
        res = self._s37_result(wrong_region)
        self.assertFalse(res["valid"])
        self.assertTrue(any("region" in r for r in res["reasons"]), res["reasons"])

        def wrong_size(d):
            Image.new("RGB", (64, 64), (1, 2, 3)).save(d / "f_0000.jpg", "JPEG")
        res = self._s37_result(wrong_size)
        self.assertFalse(res["valid"])
        self.assertTrue(any("尺寸" in r for r in res["reasons"]), res["reasons"])

        def corrupt_jpeg(d):
            (d / "f_0000.jpg").write_bytes(b"\xff\xd8\xff\xd9")
        res = self._s37_result(corrupt_jpeg)
        self.assertFalse(res["valid"])
        self.assertTrue(any("解码失败" in r for r in res["reasons"]), res["reasons"])

        def end_too_late(d):
            (d / "marks.tsv").write_text("0\tstart\n50\tonto\n200\tend\n", encoding="utf-8")
        res = self._s37_result(end_too_late)
        self.assertFalse(res["valid"])
        self.assertTrue(any("未到达 end" in r for r in res["reasons"]), res["reasons"])

        def onto_not_covered(d):
            (d / "marks.tsv").write_text("0\tstart\n150\tonto\n150\tend\n", encoding="utf-8")
        res = self._s37_result(onto_not_covered)
        self.assertFalse(res["valid"])
        self.assertTrue(any("未覆盖 onto" in r for r in res["reasons"]), res["reasons"])

    def _mutate_cpu(self, out, fn):
        path = out / "runs" / "01-on" / "cpu.json"
        data = json.loads(path.read_text(encoding="utf-8-sig"))
        fn(data)
        path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")

    def test_summarize_enforces_same_run_tree_root_counts_and_cpu_math(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            def change_tree(data):
                for e in data:
                    if "still" in e:
                        e["still"]["tree"] = e["still"]["tree"].replace("@222:", "@999:")
                        break
            self._mutate_cpu(out, change_tree)
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("进程树实例/根 PID 不同" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            def bad_root(data):
                for e in data:
                    if "still" in e:
                        e["still"]["root_pid"] = 999
                        break
            self._mutate_cpu(out, bad_root)
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("root_pid" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            def bad_count(data):
                for e in data:
                    if "still" in e:
                        e["processes"] = 3
                        break
            self._mutate_cpu(out, bad_count)
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("processes" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            def bad_math(data):
                for e in data:
                    if "still" in e:
                        e["cpu_ms"] = 999
                        break
            self._mutate_cpu(out, bad_math)
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("100*cpu_ms/wall_ms" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            def bad_start_pids(data):
                for e in data:
                    if "still" in e:
                        e["still"]["start_pids"] = "100,999"
                        break
            self._mutate_cpu(out, bad_start_pids)
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("start_pids/end_pids" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            _, run_meta = make_valid_fixture(out)
            run_meta["github"].pop("RUNNER_ENVIRONMENT")
            (out / "meta" / "run_meta.json").write_text(json.dumps(run_meta, ensure_ascii=False), encoding="utf-8")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("github-hosted" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])

    def test_summarize_requires_owned_evidence_and_keeps_old_extra_process_invalid(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            cpu_path = out / "runs" / "01-on" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    e["still"].pop("root_ticks")
                    e["still"].pop("excluded")
                    e["still"].pop("excluded_count")
                    break
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("root_ticks" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
            self.assertTrue(any("excluded" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            cpu_path = out / "runs" / "03-off" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    st = e["still"]
                    st["tree"] = st["tree"] + ",3816@50:webview-main"
                    st["end_pids"] = st["end_pids"] + ",3816"
                    st["start_pids"] = st["end_pids"]
                    st["snapshot_count"] = 3
                    e["processes"] = 3
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("进程树类别集合跨轮不同" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
            self.assertFalse(s["runs"][2]["valid"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            cpu_path = out / "runs" / "01-on" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    e["still"]["excluded"] = [{"pid": 3816, "start_ticks": 50, "kind": "webview-main"}]
                    e["still"]["excluded_count"] = 1
                    break
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            s = ab.summarize_out(out)
            self.assertTrue(s["comparability"]["valid"], s["comparability"]["reasons"])
            self.assertEqual(s["runs"][0]["still"][0]["excluded"][0]["pid"], 3816)
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            cpu_path = out / "runs" / "01-on" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    e["still"]["excluded"] = [{"pid": 3816, "start_ticks": 50, "kind": "webview-main", "cmdline": "secret"}]
                    e["still"]["excluded_count"] = 1
                    break
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("只允许 pid/start_ticks/kind" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            cpu_path = out / "runs" / "01-on" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    e["still"]["excluded"] = [{"pid": 101, "start_ticks": 50, "kind": "webview-main"}]
                    e["still"]["excluded_count"] = 1
                    break
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            s = ab.summarize_out(out)
            self.assertFalse(s["comparability"]["valid"])
            self.assertTrue(any("同时出现在 owned tree" in r for r in s["comparability"]["reasons"]), s["comparability"]["reasons"])

    def test_cpu_json_depth6_roundtrip_keeps_excluded_objects(self):
        win = WINDOWS_SCRIPT.read_text(encoding="utf-8-sig")
        self.assertIn("$script:cpu | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 (Join-Path $Out 'cpu.json')", win)
        self.assertNotIn("$script:cpu | ConvertTo-Json -Depth 3", win)
        ps = shutil.which("pwsh") or shutil.which("powershell") or ""
        if not ps:
            self.skipTest("需要 PowerShell 做纯逻辑检查")
        harness = r'''
$ErrorActionPreference = 'Stop'
$probe1 = @{
  dx = 140; root_pid = 1244; root_ticks = 2000
  tree = '1244@2000:floatball,2000@2100:renderer,3000@2200:gpu-process'
  excluded = @([pscustomobject]@{ pid = 3816; start_ticks = 1000; kind = 'webview-main' })
  excluded_count = 1; valid = $true; comparable = $true
}
$probe2 = @{
  dx = 240; root_pid = 1244; root_ticks = 2000
  tree = '1244@2000:floatball,2000@2100:renderer,3000@2200:gpu-process'
  excluded = @(); excluded_count = 0; valid = $true; comparable = $true
}
$script:cpu = @(
  [pscustomobject]@{ phase = 'p1'; pct_of_one_core = 0.5; cpu_ms = 50; wall_ms = 10000; processes = 3; by_process = [ordered]@{ floatball = 0.2; renderer = 0.3 }; still = $probe1 },
  [pscustomobject]@{ phase = 'p2'; pct_of_one_core = 0.6; cpu_ms = 60; wall_ms = 10000; processes = 3; by_process = [ordered]@{ floatball = 0.3; renderer = 0.3 }; still = $probe2 }
)
$json = $script:cpu | ConvertTo-Json -Depth 6
$parsed = $json | ConvertFrom-Json
if ($parsed.Count -ne 2) { throw "count=$($parsed.Count)" }
$ex0 = @($parsed[0].still.excluded)
if ($ex0.Count -ne 1) { throw "excluded0 count=$($ex0.Count) json=$json" }
if ($null -eq $ex0[0].pid -or $ex0[0].pid -ne 3816 -or $ex0[0].start_ticks -ne 1000 -or $ex0[0].kind -ne 'webview-main') { throw "excluded0=$($ex0[0] | ConvertTo-Json -Compress)" }
if (($ex0[0].PSObject.Properties.Name -join ',') -ne 'pid,start_ticks,kind') { throw "keys=$($ex0[0].PSObject.Properties.Name -join ',')" }
$ex1 = @($parsed[1].still.excluded)
if ($ex1.Count -ne 0) { throw "excluded1 count=$($ex1.Count)" }
if ($parsed[0].still.excluded_count -ne 1 -or $parsed[1].still.excluded_count -ne 0) { throw 'excluded_count mismatch' }
Write-Output 'depth6-ok'
'''
        r = subprocess.run([ps, "-NoProfile", "-Command", harness], capture_output=True, text=True, timeout=30)
        self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
        self.assertIn("depth6-ok", r.stdout)

    def test_verify_recomputes_raw_instead_of_trusting_paired_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            make_valid_fixture(out)
            ab.summarize_out(out)
            self.assertEqual(ab.verify_out(out), 0)
            paired_path = out / "paired.json"
            paired = json.loads(paired_path.read_text(encoding="utf-8"))
            paired["head"] = "b" * 40
            paired_path.write_text(json.dumps(paired, ensure_ascii=False), encoding="utf-8")
            self.assertEqual(ab.verify_out(out), 1)
            ab.summarize_out(out)
            cpu_path = out / "runs" / "01-on" / "cpu.json"
            data = json.loads(cpu_path.read_text(encoding="utf-8-sig"))
            for e in data:
                if "still" in e:
                    e["still"]["comparable"] = False
                    break
            cpu_path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8-sig")
            self.assertEqual(ab.verify_out(out), 1)


if __name__ == "__main__":
    unittest.main()
