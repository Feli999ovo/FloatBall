"""离线纯检查：s23 设置每页同屏对拍的可见页识别、缺页未验与 AUDIT_ONLY 隔离（不运行桌面/UI/网络）。"""

import contextlib
import importlib.util
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
PAIRS = ROOT / "tools" / "audit_settings_pairs.py"
WORKFLOW = ROOT / ".github" / "workflows" / "audit-windows.yml"

ACTIVE = (58, 53, 112)
PROTO_PAGES = ["model", "agents", "perm", "look", "keys", "sel", "voice"]
WIN_PAGES = PROTO_PAGES + ["general"]
LABELS = {"model": "模型", "agents": "Agents", "perm": "权限", "look": "外观",
          "keys": "快捷键", "sel": "划词", "voice": "语音", "general": "通用"}


def load_pairs():
    spec = importlib.util.spec_from_file_location("audit_settings_pairs_offline", PAIRS)
    if spec is None or spec.loader is None:
        raise RuntimeError("无法加载 audit_settings_pairs.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def count_near(im, target):
    raw = im.tobytes()
    n = 0
    for i in range(0, len(raw), 3):
        if all(abs(raw[i + k] - target[k]) <= 12 for k in range(3)):
            n += 1
    return n


def make_shot(path, side, page, color, *, pill=True, label_side=True):
    """画一张带侧栏高亮页签的合成截图；不依赖任何真实素材。"""
    pages = PROTO_PAGES if side == "proto" else WIN_PAGES
    im = Image.new("RGB", (640, 480), (30, 26, 40))
    d = ImageDraw.Draw(im)
    # 内容区用页别色块，方便断言配对的是哪一页。
    d.rectangle((250, 80, 600, 420), fill=color)
    # 窗口标题和侧栏标签的亮色文字带。
    d.rectangle((130, 25, 176, 33), fill=(235, 235, 235))
    for i, key in enumerate(pages):
        cy = 70 + i * 36
        if pill and key == page:
            d.rounded_rectangle((120, cy - 15, 195, cy + 15), radius=8, fill=ACTIVE)
        d.rectangle((132, cy - 4, 170, cy + 4), fill=(245, 245, 245) if pill and key == page else (190, 190, 190))
    im.save(path)
    return path


def run_main(mod, proto, win, out, only="s23"):
    old = os.environ.get("AUDIT_ONLY")
    os.environ["AUDIT_ONLY"] = only
    buf = io.StringIO()
    try:
        with contextlib.redirect_stdout(buf):
            sys.argv = ["audit_settings_pairs.py", str(proto), str(win), str(out)]
            rc = mod.main()
    finally:
        if old is None:
            os.environ.pop("AUDIT_ONLY", None)
        else:
            os.environ["AUDIT_ONLY"] = old
    return rc, buf.getvalue()


class SettingsPairsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.mod = load_pairs()

    def test_detect_page_by_visible_tab_not_filename(self):
        with tempfile.TemporaryDirectory() as tmp:
            for side, pages in (("proto", PROTO_PAGES), ("win", WIN_PAGES)):
                for page in pages:
                    p = make_shot(Path(tmp) / f"{side}_{page}.png", side, page, (10, 20, 30))
                    self.assertEqual(self.mod.detect_page(str(p), side), page, f"{side} {page}")

    def test_filename_hint_maps_verified_labels(self):
        for name, want in [
            ("s23_设置_0.png", None), ("s23_设置_1_模型.png", "model"), ("s23_设置_2_Agents.png", "agents"),
            ("s23_设置_3_权限.png", "perm"), ("s23_设置_4_外观.png", "look"), ("s23_设置_5_快捷键.png", "keys"),
            ("s23_设置_6_划词.png", "sel"), ("s23_设置_7_语音.png", "voice"), ("s23_设置_8_通用.png", "general"),
            ("s23_设置_1_model.png", "model"), ("s23_设置_2_agents.png", "agents"), ("s23_设置_3_perm.png", "perm"),
            ("s23_设置_4_look.png", "look"), ("s23_设置_5_keys.png", "keys"), ("s23_设置_6_sel.png", "sel"),
            ("s23_设置_7_voice.png", "voice"), ("s23_设置_9_未知.png", None),
        ]:
            self.assertEqual(self.mod.filename_hint(name), want, name)

    def test_pairs_by_visible_page_and_marks_missing_general_unverified(self):
        with tempfile.TemporaryDirectory() as tmp:
            proto = Path(tmp) / "audit-proto"
            win = Path(tmp) / "audit-win"
            (proto / "shots").mkdir(parents=True)
            (win / "shots").mkdir(parents=True)
            # 只放模型、Agents、权限；Windows 另有通用。模型同时有 0 和 1_模型，应优先选带页名的。
            make_shot(proto / "shots" / "s23_设置_0.png", "proto", "model", (200, 20, 20))
            make_shot(proto / "shots" / "s23_设置_1_model.png", "proto", "model", (210, 30, 30))
            make_shot(proto / "shots" / "s23_设置_2_agents.png", "proto", "agents", (20, 200, 20))
            make_shot(proto / "shots" / "s23_设置_3_perm.png", "proto", "perm", (20, 20, 200))
            make_shot(win / "shots" / "s23_设置_0.png", "win", "model", (220, 40, 40))
            make_shot(win / "shots" / "s23_设置_1_模型.png", "win", "model", (230, 50, 50))
            make_shot(win / "shots" / "s23_设置_2_Agents.png", "win", "agents", (40, 220, 40))
            make_shot(win / "shots" / "s23_设置_3_权限.png", "win", "perm", (40, 40, 220))
            make_shot(win / "shots" / "s23_设置_8_通用.png", "win", "general", (220, 220, 40))
            out = Path(tmp) / "audit-cmp"
            rc, printed = run_main(self.mod, proto, win, out, "s23")
            self.assertEqual(rc, 0)
            for label in LABELS.values():
                self.assertTrue((out / f"cmp_s23_设置_{label}.png").is_file(), label)
            # 缺页必须明确未验，不能拿别的页冒充。
            self.assertIn("未验 外观", printed)
            self.assertIn("未验 通用", printed)
            self.assertIn("原型没有「通用」页", printed)
            results = {r["key"]: r for r in self.mod.build(str(proto), str(win), str(Path(tmp) / "again"))}
            self.assertEqual(results["model"]["proto"], "s23_设置_1_model.png")
            self.assertEqual(results["model"]["win"], "s23_设置_1_模型.png")
            self.assertEqual(results["agents"]["proto"], "s23_设置_2_agents.png")
            self.assertIsNone(results["general"]["proto"])
            self.assertEqual(results["general"]["win"], "s23_设置_8_通用.png")
            self.assertIsNone(results["look"]["proto"])
            self.assertIsNone(results["look"]["win"])

            # 通用图：原型侧是占位灰，不应出现别的页色块；Windows 侧有通用色块。
            sheet = Image.open(out / "cmp_s23_设置_通用.png").convert("RGB")
            self.assertGreater(count_near(sheet, (220, 220, 40)), 500)
            self.assertLess(count_near(sheet, (200, 20, 20)), 10)
            self.assertLess(count_near(sheet, (20, 200, 20)), 10)

    def test_mislabeled_file_is_unverified_not_used_for_any_page(self):
        with tempfile.TemporaryDirectory() as tmp:
            proto = Path(tmp) / "p"
            win = Path(tmp) / "w"
            proto.mkdir()
            win.mkdir()
            # 名字写 Agents，画面其实是权限页：两侧都不拿它冒充。
            make_shot(proto / "s23_设置_2_Agents.png", "proto", "perm", (20, 200, 20))
            make_shot(win / "s23_设置_2_Agents.png", "win", "agents", (200, 20, 20))
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                res = {r["key"]: r for r in self.mod.build(str(proto), str(win), str(Path(tmp) / "out"))}
            self.assertIsNone(res["agents"]["proto"], "错页不能冒充 Agents")
            self.assertEqual(res["agents"]["win"], "s23_设置_2_Agents.png")
            self.assertIsNone(res["perm"]["proto"], "标签不符也不拿来冒充权限")
            self.assertIn("未验 原型 s23_设置_2_Agents.png", buf.getvalue())

    def test_corrupt_image_is_ignored_without_crashing(self):
        with tempfile.TemporaryDirectory() as tmp:
            proto = Path(tmp) / "p"
            win = Path(tmp) / "w"
            proto.mkdir()
            win.mkdir()
            (proto / "s23_设置_2_agents.png").write_bytes(b"not an image")
            make_shot(win / "s23_设置_2_Agents.png", "win", "agents", (20, 20, 200))
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                res = {r["key"]: r for r in self.mod.build(str(proto), str(win), str(Path(tmp) / "out"))}
            self.assertIsNone(res["agents"]["proto"])
            self.assertIn("忽略 原型 s23_设置_2_agents.png", buf.getvalue())

    def test_unrecognizable_image_is_not_trusted_by_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            proto = Path(tmp) / "p"
            win = Path(tmp) / "w"
            proto.mkdir()
            win.mkdir()
            Image.new("RGB", (640, 480), (200, 20, 20)).save(proto / "s23_设置_2_agents.png")
            make_shot(win / "s23_设置_2_Agents.png", "win", "agents", (20, 20, 200))
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                res = {r["key"]: r for r in self.mod.build(str(proto), str(win), str(Path(tmp) / "out"))}
            self.assertIsNone(res["agents"]["proto"])
            self.assertIn("未验 Agents", buf.getvalue())
            self.assertIn("忽略 原型 s23_设置_2_agents.png", buf.getvalue())

    def test_not_selected_s23_does_nothing(self):
        old = os.environ.get("AUDIT_ONLY")
        try:
            for only, want in [("", True), ("s23", True), ("s03,s23", True), ("s23_设置窗口打开", True),
                               ("s2", True), ("s03,s05", False), ("s24", False), ("s22", False)]:
                os.environ["AUDIT_ONLY"] = only
                self.assertEqual(self.mod.s23_selected(), want, only)
        finally:
            if old is None:
                os.environ.pop("AUDIT_ONLY", None)
            else:
                os.environ["AUDIT_ONLY"] = old
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            rc, printed = run_main(self.mod, Path(tmp) / "p", Path(tmp) / "w", out, "s03,s05")
            self.assertEqual(rc, 0)
            self.assertEqual(printed, "")
            self.assertFalse(out.exists())

    def test_main_does_not_modify_input_shots_and_handles_missing_side(self):
        with tempfile.TemporaryDirectory() as tmp:
            proto = Path(tmp) / "audit-proto"
            win = Path(tmp) / "audit-win"
            (proto / "shots").mkdir(parents=True)
            make_shot(proto / "shots" / "s23_设置_6_sel.png", "proto", "sel", (20, 180, 180))
            src = proto / "shots" / "s23_设置_6_sel.png"
            before = src.read_bytes()
            out = Path(tmp) / "audit-cmp"
            rc, printed = run_main(self.mod, proto, win, out, "s23")
            self.assertEqual(rc, 0)
            self.assertEqual(src.read_bytes(), before, "不得改动输入截图")
            self.assertTrue((out / "cmp_s23_设置_划词.png").is_file())
            self.assertIn("Windows=未验", printed)
            sheet = Image.open(out / "cmp_s23_设置_划词.png").convert("RGB")
            self.assertGreater(count_near(sheet, (20, 180, 180)), 500)

    def test_side_labels_use_windows_ci_wording(self):
        self.assertEqual(self.mod.SIDE_LABELS, {"proto": "原型", "win": "Windows CI"})
        source = PAIRS.read_text(encoding="utf-8")
        self.assertIn("Windows CI", source)
        self.assertNotIn("Windows 真机", source)

    def test_output_dir_failure_is_nonzero_and_clear(self):
        with tempfile.TemporaryDirectory() as tmp:
            proto = Path(tmp) / "p"
            win = Path(tmp) / "w"
            proto.mkdir()
            win.mkdir()
            out = Path(tmp) / "not-a-dir"
            out.write_text("x", encoding="utf-8")
            old = os.environ.get("AUDIT_ONLY")
            os.environ["AUDIT_ONLY"] = "s23"
            err = io.StringIO()
            try:
                with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
                    sys.argv = ["audit_settings_pairs.py", str(proto), str(win), str(out)]
                    rc = self.mod.main()
            finally:
                if old is None:
                    os.environ.pop("AUDIT_ONLY", None)
                else:
                    os.environ["AUDIT_ONLY"] = old
            self.assertNotEqual(rc, 0)
            self.assertIn("无法创建对比图输出目录", err.getvalue())

    def test_save_failure_raises_clear_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "existing-dir.png"
            out.mkdir()
            with self.assertRaises(RuntimeError) as cm:
                self.mod.compose_page("模型", None, None, str(out))
            self.assertIn("无法保存对比图", str(cm.exception))

    def test_workflow_adds_settings_pairs_call_without_changing_existing(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("python tools/audit_settings_pairs.py audit-proto audit-win audit-cmp", text)
        self.assertIn("python tools/audit_compose.py audit-proto audit-win audit-cmp", text)
        self.assertIn("AUDIT_ONLY: ${{ inputs.only }}", text)
        # 原有触发与产物目录保持不变。
        self.assertIn("name: 审计-对比", text)
        self.assertIn("audit-cmp", text)


if __name__ == "__main__":
    unittest.main()
