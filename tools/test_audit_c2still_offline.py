"""离线纯检查：C2 近静/远静审计与静止后回近录帧的脚本约束（不运行桌面/UI/网络）。"""

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WINDOWS_SCRIPT = ROOT / "tools" / "audit-windows.ps1"


class C2StillAuditOfflineTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.raw = WINDOWS_SCRIPT.read_bytes()
        cls.text = cls.raw.decode("utf-8-sig")

    def test_script_keeps_utf8_bom(self):
        self.assertTrue(self.raw.startswith(b"\xef\xbb\xbf"), "audit-windows.ps1 必须保留 UTF-8 BOM")

    def test_c2still_gate_is_explicit_only_and_not_default(self):
        text = self.text
        self.assertIn("$onlyTokens = if ($Only) { @($Only.Split(',')) } else { @() }", text)
        self.assertIn("$script:c2Still = ($onlyTokens -ccontains 'cpu') -and ($onlyTokens -ccontains 'c2still')", text)
        self.assertIn("$script:c2StillFrame = $onlyTokens -ccontains 'c2still'", text)
        self.assertIn("if ($script:c2Still) { CpuStillAudit }", text)
        self.assertEqual(text.count("CpuStillAudit"), 2)  # 定义 + 唯一受显式门控的调用
        # 旧默认流程和旧 CPU 场景原样保留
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
        ):
            self.assertIn(old, text)

    def test_cpu_still_four_segments_match_a5c9992_shape(self):
        text = self.text
        block = text[text.index("function CpuStillAudit") : text.index("# 指针绕 (cx,cy)")]
        # 两轮交错：近(140) 远(240) 各测 10 秒，预停 2 秒；顺序和 #160 一致
        self.assertLess(block.index("foreach ($round in 1, 2)"), block.index("foreach ($dx in 140, 240)"))
        self.assertIn("$zone = if ($dx -eq 140) { '近' } else { '远' }", block)
        self.assertIn('$name = "待机·同水平$($zone)静 #$round"', block)
        self.assertIn("$probe = @{ dx = $dx; gap = $dx - 48; last = @{}; valid = $false }", block)
        self.assertIn("Start-Sleep -Milliseconds 50", block)
        self.assertIn("Start-Sleep -Seconds 2", block)
        self.assertIn("CpuPhase $name 10000 { } $probe", block)
        self.assertIn("$probe.settle_ms = $settle.ElapsedMilliseconds", block)
        self.assertIn("$probe.valid = $true", block)
        self.assertIn("Add-Member -NotePropertyName still -NotePropertyValue $probe", block)
        self.assertIn("$row.comparable = -not $reason", block)
        self.assertIn("$row.comparison_error = $reason", block)
        self.assertIn("同水平近远静四段不可比", block)
        # 前后球位、指针、DPI、进程树核对与可比条件
        self.assertIn("GetDpiForWindow", text)
        self.assertIn("GetPhysicalCursorPos", text)
        self.assertIn("GetLastInputInfo", text)
        self.assertIn("$dpi -ne 96", text)
        self.assertIn("$r.Left -ne $BX - 60 -or $r.Right -ne $BX + 60", text)
        self.assertIn("$r.Top -ne $BY - 60 -or $r.Bottom -ne $BY + 60", text)
        self.assertIn("[Audit.W]::RootAt($BX, $BY) -ne $hw", text)
        self.assertIn("$box -ne $probe.ball", text)
        self.assertIn("$pt.X -ne $BX - $probe.dx -or $pt.Y -ne $BY", text)
        self.assertIn("$probe.before -ne $probe.landed", text)
        self.assertIn("$probe.after -ne $probe.before", text)
        self.assertIn("$probe.end_pids -ne (($ids | Sort-Object) -join ',')", text)
        self.assertIn("$probe.tree = ($ids | Sort-Object", text)
        self.assertIn("$probe.last[$id].key -ne $key -or $value -lt $probe.last[$id].ms", text)
        self.assertIn("段间进程实例或类别更替", block)
        self.assertIn("段间球窗更替", block)
        self.assertIn("存在无效段", block)

    def test_cpupphase_keeps_old_callers_and_reuses_probe(self):
        text = self.text
        self.assertIn("function CpuPhase([string]$name, [int]$ms, [scriptblock]$act, $probe) {", text)
        self.assertIn("function CpuMs($ids, $probe) {", text)
        self.assertIn("function ProcKind([int]$id, $probe) {", text)
        self.assertIn("function CpuOne([int]$id, $probe) {", text)
        # 旧调用只传三个参数，不传 probe 时仍走原逻辑
        self.assertRegex(text, r"CpuPhase '待机·光标在远处不动' 10000 \{ MoveTo 120 700 \}\r?\n")
        self.assertIn("if ($probe) {", text)
        self.assertIn("foreach ($id in $ids) { $kinds[$id] = ProcKind $id $probe }", text)
        self.assertIn("if ($probe) { foreach ($id in $ids) { $t += CpuOne $id $probe }; return $t }", text)
        self.assertIn("by_process = $by", text)

    def test_explicit_c2still_frame_capture_is_optional_and_waits_past_idle(self):
        text = self.text
        self.assertIn("if ($script:c2StillFrame) {", text)
        block = text[text.index("if ($script:c2StillFrame) {") : text.index("Scene 's03_点击展开'")]
        self.assertIn("MoveTo ($BX - 140) $BY; Start-Sleep -Seconds 3", block)
        self.assertIn("Scene 'c2still_静止后回近'", block)
        self.assertIn("'orb' 30 1200", block)
        self.assertIn("M 'onto'", block)
        self.assertIn("Glide ($BX - 140) $BY $BX $BY 400", block)
        # 该录帧只由显式 c2still 开启；默认流程没有它的调用
        self.assertLess(text.index("if ($script:c2StillFrame) {"), text.index("Scene 's03_点击展开'"))
        # s02/s17 不等待 2 秒静止，不能替代这个录帧
        s02 = text[text.index("Scene 's02_悬停眼睛跟随'") : text.index("MoveTo 120 700; Start-Sleep -Milliseconds 800")]
        self.assertNotIn("Start-Sleep -Seconds 2", s02)
        s17 = text[text.index("Scene 's17_悬停入口'") : text.index("MoveTo 120 700; Start-Sleep -Milliseconds 1200")]
        self.assertNotIn("Start-Sleep -Seconds 2", s17)


if __name__ == "__main__":
    unittest.main()
