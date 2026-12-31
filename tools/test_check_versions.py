"""离线运行：python tools/test_check_versions.py"""
import unittest

from check_versions import check_versions


class VersionTests(unittest.TestCase):
    def test_matching_versions(self):
        for ref in ("", "refs/heads/v9", "refs/pull/1/merge", "refs/tags/updater", "refs/tags/v1.2.3"):
            with self.subTest(ref=ref):
                check_versions("1.2.3", "1.2.3", "1.2.3", ref)

    def test_each_manifest_must_match(self):
        for index in range(3):
            versions = ["1.2.3"] * 3
            versions[index] = "1.2.4"
            with self.subTest(index=index), self.assertRaises(ValueError):
                check_versions(versions[0], versions[1], versions[2], "refs/heads/main")

    def test_exact_tag_only(self):
        for tag in ("v", "v1.2.4", "v1.2.30", "v1.2.3-rc.1", "vv1.2.3"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                check_versions("1.2.3", "1.2.3", "1.2.3", "refs/tags/" + tag)

    def test_invalid_versions(self):
        for value in (None, 1, "", " ", "1.2.3 "):
            with self.subTest(value=value), self.assertRaises(ValueError):
                check_versions(value, value, value, "")


if __name__ == "__main__":
    unittest.main()
