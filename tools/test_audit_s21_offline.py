"""离线纯检查：s21 录制脚本的控件定位与 compose 的未验保护（不运行桌面/UI/网络）。"""

import contextlib
import importlib.util
import io
import json
import os
import re
import sys
import tempfile
import unittest
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
WINDOWS_SCRIPT = ROOT / "tools" / "audit-windows.ps1"
COMPOSE = ROOT / "tools" / "audit_compose.py"
PROTO = ROOT / "tools" / "audit_proto.py"
INDEX = ROOT / "src" / "index.html"


def load_compose():
    spec = importlib.util.spec_from_file_location("audit_compose_offline", COMPOSE)
    assert spec is not None
    loader = spec.loader
    assert loader is not None
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


def write_side(root, name, marks, ts, color=(0, 0, 255), meta=None):
    d = Path(root) / name / "s21_交给终端"
    d.mkdir(parents=True)
    (d / "frames.tsv").write_text("".join(f"{i}\t{t}\t0\t0\n" for i, t in enumerate(ts)), encoding="utf-8")
    (d / "marks.tsv").write_text("".join(f"{t}\t{m}\n" for m, t in marks), encoding="utf-8")
    for i in range(len(ts)):
        Image.new("RGB", (320, 240), color).save(d / f"f_{i:04d}.jpg", quality=95)
    meta = meta if meta is not None else {"id": "s21_交给终端", "frames": len(ts), "error": None}
    (d / "meta.json").write_text(json.dumps(meta, ensure_ascii=False), encoding="utf-8")
    return d


def count_blue_red(img):
    colors = img.getcolors(img.width * img.height)
    if colors is None:
        return 0, 0
    blue = red = 0
    for count, color in colors:
        if len(color) < 3:
            continue
        r, g, b = color[0], color[1], color[2]
        if b > 180 and r < 80 and g < 80:
            blue += count
        if r > 180 and g < 80 and b < 80:
            red += count
    return blue, red


def run_compose(proto, win, out):
    old = {k: os.environ.get(k) for k in ("AUDIT_ONLY", "AUDIT_NOVIDEO")}
    os.environ["AUDIT_ONLY"] = "s21"
    os.environ["AUDIT_NOVIDEO"] = "1"
    buf = io.StringIO()
    try:
        with contextlib.redirect_stdout(buf):
            sys.argv = ["audit_compose.py", str(proto), str(win), str(out)]
            load_compose().main()
    finally:
        for k, v in old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    return buf.getvalue()


class S21ComposeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.mod = load_compose()

    def side(self, marks, ts=(0, 1000, 4000), meta=None):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        d = write_side(tmp.name, "side", marks, list(ts), meta=meta)
        return self.mod.load(str(d))

    def test_s21_keys_unchanged(self):
        self.assertEqual(self.mod.KEYS["s21"], [("enter", t) for t in (0, 200, 500, 1200, 2800)])

    def test_proto_requires_enter_and_accepts_enter_only(self):
        side = self.side([("start", 0), ("enter", 1000), ("end", 4000)])
        got, msg = self.mod.check_s21(side, "proto")
        self.assertIs(got, side)
        self.assertEqual(msg, "")

    def test_win_requires_enter_and_panel(self):
        side = self.side([("start", 0), ("enter", 1000), ("panel", 1200), ("end", 4000)])
        got, msg = self.mod.check_s21(side, "win")
        self.assertIs(got, side)
        self.assertEqual(msg, "")

        no_panel = self.side([("start", 0), ("enter", 1000), ("end", 4000)])
        got, msg = self.mod.check_s21(no_panel, "win")
        self.assertIsNone(got)
        self.assertIn("未验", msg)
        self.assertIn("panel", msg)

    def test_missing_enter_is_unverified_not_start_fallback(self):
        side = self.side([("start", 0), ("end", 4000)])
        got, msg = self.mod.check_s21(side, "win")
        self.assertIsNone(got)
        self.assertIn("未验", msg)
        self.assertIn("enter", msg)

    def test_error_and_coverage_rejected(self):
        side = self.side([("start", 0), ("enter", 1000), ("panel", 1200), ("end", 4000)],
                         meta={"id": "s21_交给终端", "frames": 3, "error": "动作出错"})
        got, msg = self.mod.check_s21(side, "win")
        self.assertIsNone(got)
        self.assertIn("未验", msg)

        side = self.side([("start", 0), ("enter", 1000), ("panel", 1200), ("end", 1800)], ts=(0, 1000, 1800))
        got, msg = self.mod.check_s21(side, "win")
        self.assertIsNone(got)
        self.assertIn("未验", msg)

    def test_compose_main_marks_missing_enter_unverified(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_side(tmp, "proto", [("start", 0), ("enter", 1000), ("end", 4000)], [0, 1000, 4000], (0, 0, 255))
            write_side(tmp, "win", [("start", 0), ("end", 4000)], [0, 1000, 4000], (255, 0, 0))
            out = Path(tmp) / "out"
            printed = run_compose(Path(tmp) / "proto", Path(tmp) / "win", out)
            self.assertIn("未验", printed)
            self.assertIn("enter", printed)
            sheet = Image.open(out / "cmp_s21_交给终端.png").convert("RGB")
            blue, red = count_blue_red(sheet)
            self.assertGreater(blue, 1000)
            self.assertEqual(red, 0)  # Windows 缺 enter 时不能拿 start 帧（红色）冒充对拍

    def test_compose_main_accepts_verified_win_panel(self):
        with tempfile.TemporaryDirectory() as tmp:
            write_side(tmp, "proto", [("start", 0), ("enter", 1000), ("end", 4000)], [0, 1000, 4000], (0, 0, 255))
            write_side(tmp, "win", [("start", 0), ("enter", 1000), ("panel", 1200), ("end", 4000)],
                       [0, 1000, 4000], (255, 0, 0))
            out = Path(tmp) / "out"
            printed = run_compose(Path(tmp) / "proto", Path(tmp) / "win", out)
            self.assertNotIn("未验", printed)
            sheet = Image.open(out / "cmp_s21_交给终端.png").convert("RGB")
            blue, red = count_blue_red(sheet)
            self.assertGreater(blue, 1000)
            self.assertGreater(red, 1000)


class S21RecorderOfflineTests(unittest.TestCase):
    def test_windows_script_keeps_bom_and_scene(self):
        raw = WINDOWS_SCRIPT.read_bytes()
        self.assertTrue(raw.startswith(b"\xef\xbb\xbf"), "audit-windows.ps1 必须保留 UTF-8 BOM")
        text = raw.decode("utf-8-sig")
        self.assertIn("Scene 's21_交给终端' '对话卡片「⋯」→ 交给终端' 'wide' 25 3000", text)
        self.assertIn("Scene 's29_短卡片更多菜单'", text)
        self.assertIn("MoreClick 'moreDown' 'moreOpen'", text)
        self.assertIn("D2Click $item", text)
        self.assertIn("M 'enter'", text)
        self.assertIn("M 'panel'", text)
        self.assertNotIn("UiaClick '更多：钉住、临时对话、交给终端'", text)
        self.assertIn("AutomationIdProperty, 'moreBtn'", text)
        self.assertIn("Name=更多：钉住、临时对话、交给终端、存为技能", text)
        self.assertIn("ControlType]::MenuItem", text)
        self.assertIn("'交给终端', '交给终端：把要写代码的活交给终端里的编程工具'", text)
        self.assertIn("foreach ($id in 'vHo', 'hoCancel')", text)
        self.assertIn("未验 s21", text)
        self.assertNotIn("hoGo", text)

    def test_real_ui_matches_s21_locators(self):
        html = INDEX.read_text(encoding="utf-8")
        more = re.search(r'<button[^>]*id="moreBtn"[^>]*>', html)
        self.assertIsNotNone(more)
        assert more is not None
        self.assertIn('aria-label="更多：钉住、临时对话、交给终端、存为技能"', more.group(0))
        ho_item = re.search(r'<button[^>]*data-cm="ho"[^>]*>.*?</button>', html, re.S)
        self.assertIsNotNone(ho_item)
        assert ho_item is not None
        self.assertIn("交给终端", ho_item.group(0))
        self.assertIn('id="vHo"', html)
        self.assertIn('id="hoCancel"', html)
        self.assertIn('id="hoGo"', html)

    def test_prototype_s21_marks_enter_before_menu_click(self):
        proto = PROTO.read_text(encoding="utf-8")
        m = re.search(r"async def s21\(r\):\n(.*?)\nasync def s22", proto, re.S)
        self.assertIsNotNone(m)
        assert m is not None
        block = m.group(1)
        self.assertIn('r.mark("enter")', block)
        self.assertLess(block.index('r.mark("enter")'), block.index('data-cm=ho'))
        self.assertNotIn("hoGo", block)

    def test_compose_source_has_s21_unverified_guard(self):
        text = COMPOSE.read_text(encoding="utf-8")
        self.assertIn("def check_s21", text)
        self.assertIn('elif key == "s21":', text)
        self.assertIn('P, pe = check_s21(P, "proto")', text)
        self.assertIn('Wn, we = check_s21(Wn, "win")', text)


if __name__ == "__main__":
    unittest.main()
