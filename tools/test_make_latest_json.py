"""离线测试发布说明：python -m unittest tools.test_make_latest_json"""
import unittest
from unittest.mock import mock_open, patch

if __package__:
    from .make_latest_json import notes_for
else:
    from make_latest_json import notes_for


LINK = "完整更新说明见 https://github.com/example/FloatBall/blob/main/CHANGELOG.md"


class ReleaseNotesTests(unittest.TestCase):
    def notes(self, text, version="0.1.0"):
        with patch("builtins.open", mock_open(read_data=text)):
            return notes_for("CHANGELOG.md", version, "example/FloatBall")

    def test_full_width_date_and_section_boundaries(self):
        text = """# 更新记录
## 未发布
不应带入。
## 0.1.0（2026-11-11）

### 新增
首个版本。

## 0.0.9
旧版本。
"""
        self.assertEqual(self.notes(text), f"### 新增\n首个版本。\n\n{LINK}")

    def test_heading_variants(self):
        for heading in ("0.2.0 预览版（2026-11-24）", "v0.2.0 预览版", "0.2.0", "v0.2.0(日期)"):
            with self.subTest(heading=heading):
                self.assertEqual(self.notes(f"## {heading}\n正文", "0.2.0"), f"正文\n\n{LINK}")

    def test_version_must_match_exactly(self):
        for other in ("0.1.00", "0.1.0.1", "v0.1.0-rc.1", "0.1.0+build", "0x1x0"):
            with self.subTest(other=other):
                self.assertEqual(self.notes(f"## {other}（日期）\n其他版本"), LINK)

    def test_empty_section_falls_back_to_link(self):
        self.assertEqual(self.notes("## v0.1.0\n\n## 0.0.9\n旧版本"), LINK)


if __name__ == "__main__":
    unittest.main()
