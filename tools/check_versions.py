"""在仓库根目录运行：核对三份产品清单，发版时还要核对 v* 标签。"""
import json
import os
import tomllib
from pathlib import Path


def check_versions(npm, cargo, tauri, ref):
    if not isinstance(npm, str) or not npm.strip() or npm != npm.strip():
        raise ValueError("package.json 的 version 必须是非空且首尾无空白的字符串")
    if npm != cargo or npm != tauri:
        raise ValueError(
            f"产品版本不一致：package.json={npm!r}，src-tauri/Cargo.toml [package]={cargo!r}，"
            f"src-tauri/tauri.conf.json={tauri!r}"
        )
    expected = f"v{npm}"
    if ref.startswith("refs/tags/v") and ref != f"refs/tags/{expected}":
        raise ValueError(f"发版标签与产品版本不一致，应为 {expected!r}")


if __name__ == "__main__":
    try:
        npm = json.loads(Path("package.json").read_text(encoding="utf-8"))["version"]
        cargo = tomllib.loads(Path("src-tauri/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
        tauri = json.loads(Path("src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"]
        check_versions(npm, cargo, tauri, os.getenv("GITHUB_REF", ""))
    except (OSError, KeyError, TypeError, ValueError) as error:
        raise SystemExit(f"产品版本检查失败：{error}")
