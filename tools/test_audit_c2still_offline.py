"""离线纯检查：C2 近静/远静探针、s37 双侧录帧与 compose 触发（不运行桌面/UI/网络）。"""

import os
import shutil
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WINDOWS_SCRIPT = ROOT / "tools" / "audit-windows.ps1"
C2_SCRIPT = ROOT / "tools" / "audit-c2still.ps1"
PROTO = ROOT / "tools" / "audit_proto.py"
COMPOSE = ROOT / "tools" / "audit_compose.py"


class C2StillAuditOfflineTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.win_raw = WINDOWS_SCRIPT.read_bytes()
        cls.win = cls.win_raw.decode("utf-8-sig")
        cls.c2_raw = C2_SCRIPT.read_bytes()
        cls.c2 = cls.c2_raw.decode("utf-8-sig")
        cls.proto = PROTO.read_text(encoding="utf-8")
        cls.compose = COMPOSE.read_text(encoding="utf-8")

    def test_scripts_keep_utf8_bom(self):
        self.assertTrue(self.win_raw.startswith(b"\xef\xbb\xbf"), "audit-windows.ps1 必须保留 UTF-8 BOM")
        self.assertTrue(self.c2_raw.startswith(b"\xef\xbb\xbf"), "audit-c2still.ps1 必须保留 UTF-8 BOM")

    def test_probe_is_independent_from_160_symbols_and_loaded_at_stable_top(self):
        win, c2 = self.win, self.c2
        self.assertIn("# C2 实验探针与 s37 场景独立成工具脚本，不改动 #160 的 CPU 测量函数与 Audit.W 类成员。", win)
        self.assertIn(". (Join-Path $PSScriptRoot 'audit-c2still.ps1')", win)
        self.assertLess(win.index("function Want("), win.index(". (Join-Path $PSScriptRoot 'audit-c2still.ps1')"))
        self.assertLess(win.index(". (Join-Path $PSScriptRoot 'audit-c2still.ps1')"), win.index("# ── 鼠标、键盘"))
        # 探针只在独立脚本里定义 C2 前缀函数；主脚本只留独立插入点与调用
        self.assertEqual(win.count("C2StillAudit"), 1)
        self.assertNotIn("function C2Still", win)
        self.assertIn("function C2StillAudit", c2)
        for forbidden in ("function CpuPhase", "function CpuMs", "function ProcKind", "function CpuOne", "function CpuStill", "MemoryNote", "class W", "class Rec"):
            self.assertNotIn(forbidden, c2)
        # 主脚本原有 CPU 函数保留；合并 #160 后即使签名扩展也不由本探针改写
        self.assertIn("function CpuPhase(", win)
        self.assertIn("function CpuMs(", win)
        self.assertIn("function ProcKind(", win)
        self.assertIn("function CpuOne(", win)
        # C2 自己的类和函数全部用独立命名，避免与 #160 合并时覆盖
        self.assertIn("public static class C2 {", c2)
        self.assertIn('EntryPoint = "GetDpiForWindow"', c2)
        self.assertIn('EntryPoint = "GetPhysicalCursorPos"', c2)
        self.assertIn('EntryPoint = "GetLastInputInfo"', c2)
        self.assertIn("public static int C2DpiOf(", c2)
        self.assertIn("public static string C2Cursor()", c2)
        self.assertIn("public static string C2LastInputTime()", c2)
        self.assertIn("function C2StillBall", c2)
        self.assertIn("function C2StillPosition", c2)
        self.assertIn("function C2StillAudit", c2)
        self.assertNotIn("CpuStillAudit", c2)
        self.assertNotIn("CpuStillBall", c2)
        self.assertNotIn("CpuStillPosition", c2)
        self.assertNotIn("[Audit.C2]", win)
        self.assertIn("[Audit.C2]::C2DpiOf($hw)", c2)

    def test_c2still_gate_is_explicit_cpu_and_c2still_and_not_default(self):
        win, c2 = self.win, self.c2
        self.assertIn("$script:c2OnlyTokens = if ($Only) { @($Only.Split(',')) } else { @() }", c2)
        self.assertIn("$script:c2Still = ($script:c2OnlyTokens -ccontains 'cpu') -and ($script:c2OnlyTokens -ccontains 'c2still')", c2)
        self.assertIn("$script:c2StillFrame = $script:c2OnlyTokens -ccontains 'c2still'", c2)
        self.assertIn("$script:c2StillScene = $script:c2StillFrame -or (@($script:c2OnlyTokens | Where-Object { $_ -eq 's37' -or $_.StartsWith('s37_') }).Count -gt 0)", c2)
        self.assertIn("function C2ExtendOnly([string]$value) {", c2)
        self.assertIn("if ($Only) {\n  $extended = C2ExtendOnly $Only", c2)
        self.assertIn("if ($script:c2Still) { C2StillAudit }", win)
        self.assertIn("if ($script:c2StillScene) {", win)
        self.assertNotIn("Want 's37'", win)
        # 旧默认流程、旧 CPU 场景和旧断言保持原样
        for old in (
            "Scene 's01_待机呼吸' '待机：呼吸、漂浮、眨眼' 'orb' 30 3000 { MoveTo 120 700 }",
            "Scene 's02_悬停眼睛跟随' '指针绕球一圈再移到球上：眼睛跟随、高光视差、好奇' 'orb' 30 1200 {",
            "Scene 's17_悬停入口' '指针停在球上：弹出快捷小泡' 'wide' 25 2500",
            "CpuPhase '待机·光标在远处不动' 10000 { MoveTo 120 700 }",
            "CpuPhase '待机·光标在远处一直动' 10000 { Circle 260 600 100 10000 }",
            "CpuPhase '待机·光标在球附近一直动' 10000 { Circle $BX $BY 140 10000 }",
            "CpuPhase '待机·光标在远处不动（第二次）' 10000 { MoveTo 120 700 }",
            "CpuPhase '睡眠·光标静止' 10000 { }",
            "CpuPhase '睡眠·光标静止（第二次）' 10000 { }",
            "CpuPhase '待机·光标在远处不动（第二次）' 10000 { MoveTo 120 700 }\n    # 睡着：",
        ):
            self.assertIn(old, win)
        # 探针只在写 cpu.json 之前调用，不插入 #160 的同位置钩子
        self.assertLess(win.index("if ($script:c2Still) { C2StillAudit }"), win.index("$script:cpu | ConvertTo-Json"))

    def test_four_segments_match_a5c9992_shape_using_owned_c2_cpu_phase(self):
        c2 = self.c2
        block = c2[c2.index("function C2StillAudit") :]
        # 两轮交错：近(140) 远(240) 各测 10 秒，预停 2 秒；顺序和 #160 一致
        self.assertLess(block.index("foreach ($round in 1, 2)"), block.index("foreach ($dx in 140, 240)"))
        self.assertIn("$zone = if ($dx -eq 140) { '近' } else { '远' }", block)
        self.assertIn('$name = "待机·同水平$($zone)静 #$round"', block)
        self.assertIn("$probe = @{ dx = $dx; gap = $dx - 48; valid = $false }", block)
        self.assertIn("Start-Sleep -Milliseconds 50", block)
        self.assertIn("Start-Sleep -Seconds 2", block)
        cpu_calls = [line.strip() for line in block.splitlines() if "CpuPhase $name 10000" in line]
        self.assertEqual(cpu_calls, ["$entry = C2CpuPhase $name 10000 { } $before"])
        self.assertIn("$entry = $script:cpu[-1]", block)
        self.assertIn("[object]::ReferenceEquals($entry, $script:cpu[-1])", block)
        self.assertIn("$probe.wall_ms = $entry.wall_ms", block)
        self.assertIn("$entry | Add-Member -NotePropertyName still -NotePropertyValue $probe", block)
        self.assertIn("$probe.settle_ms = $settle.ElapsedMilliseconds", block)
        self.assertIn("$probe.valid = $true", block)
        self.assertIn("$row.comparable = -not $reason", block)
        self.assertIn("$row.comparison_error = $reason", block)
        self.assertIn("同水平近远静四段不可比", block)
        # 前后球位、指针、DPI、进程树核对与可比条件
        self.assertIn("C2DpiOf($hw)", c2)
        self.assertIn("$dpi -ne 96", c2)
        self.assertIn("$r.Left -ne $BX - 60 -or $r.Right -ne $BX + 60", c2)
        self.assertIn("$r.Top -ne $BY - 60 -or $r.Bottom -ne $BY + 60", c2)
        self.assertIn("[Audit.W]::RootAt($BX, $BY) -ne $hw", c2)
        self.assertIn("$box -ne $probe.ball", c2)
        self.assertIn("[int]$xy[0] -ne $BX - $probe.dx -or [int]$xy[1] -ne $BY", c2)
        self.assertIn("$probe.before -ne $probe.landed", c2)
        self.assertIn("$probe.after -ne $probe.before", c2)
        self.assertIn("$after.Pids -ne $before.Pids -or $after.Tree -ne $before.Tree", c2)
        self.assertIn("$probe.tree = $before.Tree", c2)
        self.assertIn("$probe.end_pids = $after.Pids", c2)
        self.assertIn("C2ProcSnapshot $script:appPid", c2)
        self.assertIn("段间进程实例或类别更替", block)
        self.assertIn("段间球窗更替", block)
        self.assertIn("存在无效段", block)

    def test_s37_recorded_on_both_sides_under_same_trigger(self):
        win, proto, compose = self.win, self.proto, self.compose
        block = win[win.index("if ($script:c2StillScene) {") : win.index("Scene 's03_点击展开'")]
        self.assertIn("Scene 's37_静止后回近'", block)
        self.assertIn("'orb' 30 1200", block)
        self.assertIn("MoveTo ($BX - 140) $BY; Start-Sleep -Seconds 3", block)
        self.assertIn("M 'onto'", block)
        self.assertIn("Glide ($BX - 140) $BY $BX $BY 400", block)
        self.assertNotIn("c2still_静止后回近", win)
        # 原型独立 s37 函数 + 注册点 + 显式 c2still 触发扩展 + 默认全录跳过
        self.assertIn("async def s37(r):", proto)
        self.assertIn("await r.move(BX - 140, BY); await r.sleep(3000)", proto)
        self.assertIn('r.mark("onto"); await r.glide(BX - 140, BY, BX, BY, 400)', proto)
        self.assertIn('SCENES.append(("s37_静止后回近", "orb", 1200, s37, False))', proto)
        self.assertIn('if "c2still" in only and "s37" not in only:\n        only.append("s37")', proto)
        # 默认无 only 时不注册 s37，旧全录不变
        self.assertNotIn('("s37_静止后回近", "orb", 1200, s37, False),', proto)
        # compose 明确 s37 关键帧与 c2still 触发（脚本入口扩展 AUDIT_ONLY，不改旧过滤分支）
        self.assertIn('KEYS["s37"] = [("onto", t) for t in (-200, 0, 100, 200, 400, 800, 1200)]', compose)
        self.assertIn('def c2_expand_only(value):', compose)
        self.assertIn('if "c2still" in tokens and "s37" not in tokens:\n        tokens.append("s37")', compose)
        self.assertIn('os.environ["AUDIT_ONLY"] = c2_expand_only(os.environ.get("AUDIT_ONLY", ""))', compose)
        # s02/s17 不等待 2 秒静止，不能替代 s37
        s02 = win[win.index("Scene 's02_悬停眼睛跟随'") : win.index("MoveTo 120 700; Start-Sleep -Milliseconds 800")]
        self.assertNotIn("Start-Sleep -Seconds 2", s02)
        s17 = win[win.index("Scene 's17_悬停入口'") : win.index("MoveTo 120 700; Start-Sleep -Milliseconds 1200")]
        self.assertNotIn("Start-Sleep -Seconds 2", s17)

    def test_scene_want_gate_offline(self):
        # 只 dot-source 独立脚本里的纯函数/门控（不运行 audit-windows.ps1，不碰桌面/UI/网络）。
        ps = shutil.which("pwsh") or shutil.which("powershell") or ""
        if not ps:
            self.skipTest("需要 PowerShell 做纯逻辑检查")
        harness = r'''
function Check([string]$onlyValue, [string]$expectOnly, [bool]$expectScene, [bool]$expectStill, [bool]$expectWant) {
  $Only = $onlyValue
  . $env:C2_SCRIPT
  . $env:C2_SCRIPT   # 防重：二次加载不得重复追加 s37
  if ($Only -ne $expectOnly) { throw "Only=$Only expected=$expectOnly" }
  if ($script:c2StillScene -ne $expectScene) { throw "scene=$($script:c2StillScene) expected=$expectScene" }
  if ($script:c2Still -ne $expectStill) { throw "still=$($script:c2Still) expected=$expectStill" }
  $want = if (-not $Only) { $true } else { ($Only.Split(',') | Where-Object { 's37_静止后回近'.StartsWith($_) }).Count -gt 0 }
  if ($want -ne $expectWant) { throw "Want=$want expected=$expectWant Only=$Only" }
}
Check '' '' $false $false $true
Check 's3' 's3' $false $false $true
Check 'cpu' 'cpu' $false $false $false
Check 'c2still' 'c2still,s37' $true $false $true
Check 'cpu,c2still' 'cpu,c2still,s37' $true $true $true
Check 's37' 's37' $true $false $true
Check 'cpu,c2still,s37' 'cpu,c2still,s37' $true $true $true
Write-Output 'gate-ok'
'''
        env = dict(os.environ, C2_SCRIPT=str(C2_SCRIPT))
        r = subprocess.run([ps, "-NoProfile", "-Command", harness], capture_output=True, text=True, timeout=30, env=env)
        self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
        self.assertIn("gate-ok", r.stdout)


if __name__ == "__main__":
    unittest.main()
