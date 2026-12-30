"""生成自动更新用的 latest.json（tauri-plugin-updater v2 的格式）。

在 release job 里、安装包改成英文名之后运行：
    python3 tools/make_latest_json.py --dist dist --repo Feli999ovo/FloatBall --changelog CHANGELOG.md --out dist/latest.json

需要 dist 里有（文件名里的版本号要一致）：
    FloatBall_<版本>_aarch64.app.tar.gz 和 .sig   macOS Apple 芯片
    FloatBall_<版本>_x64-setup.exe 和 .sig         Windows NSIS 安装器
没有 .sig（仓库没配签名私钥）时什么也不写，正常退出。只缺一个平台的 .sig 时报错：那是签名出了问题。
"""
import argparse
import datetime
import glob
import json
import os
import re
import sys

CHANGELOG_LINK = "完整更新说明见 https://github.com/{repo}/blob/main/CHANGELOG.md"


def notes_for(changelog, version, repo):
    """CHANGELOG 里这个版本那一段（「## 0.3.0 …」到下一个「## 」）；找不到时给一句链接"""
    link = CHANGELOG_LINK.format(repo=repo)
    try:
        text = open(changelog, encoding="utf-8").read()
    except OSError:
        return link
    out, on = [], False
    for line in text.splitlines():
        if line.startswith("## "):
            if on:
                break
            on = re.match(r"## v?" + re.escape(version) + r"(?:[\s（(]|$)", line) is not None
            continue
        if on:
            out.append(line)
    body = "\n".join(out).strip()
    return f"{body}\n\n{link}" if body else link


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dist", required=True)
    ap.add_argument("--repo", required=True)
    ap.add_argument("--changelog", default="CHANGELOG.md")
    ap.add_argument("--out", required=True)
    ap.add_argument("--tag", default="", help="推标签时的标签名；给了就核对和安装包版本一致")
    a = ap.parse_args()

    sigs = sorted(glob.glob(os.path.join(a.dist, "FloatBall_*.sig")))
    if not sigs:
        print("没有 .sig 文件（仓库没配 TAURI_SIGNING_PRIVATE_KEY），不生成 latest.json")
        return 0

    found = {}
    pats = {
        "mac": r"FloatBall_(.+)_aarch64\.app\.tar\.gz",
        "win": r"FloatBall_(.+)_x64-setup\.exe",
    }
    for sig in sigs:
        name = os.path.basename(sig)[: -len(".sig")]
        for kind, pat in pats.items():
            m = re.fullmatch(pat, name)
            if m:
                if not os.path.exists(os.path.join(a.dist, name)):
                    sys.exit(f"有 {name}.sig 但没有 {name}")
                found[kind] = (m.group(1), name, open(sig, encoding="utf-8").read().strip())
    missing = [k for k in pats if k not in found]
    if missing:
        sys.exit(f"有签名文件但缺少这些平台的更新包或签名：{missing}；已有 {[os.path.basename(s) for s in sigs]}")
    versions = {v for v, _, _ in found.values()}
    if len(versions) != 1:
        sys.exit(f"两个平台的版本号不一样：{versions}")
    version = versions.pop()
    if a.tag.startswith("v") and a.tag != f"v{version}":
        sys.exit(f"标签 {a.tag} 和安装包版本 {version} 不一致")
    for _, name, sig in found.values():
        if not sig:
            sys.exit(f"{name}.sig 是空的")

    url = lambda name: f"https://github.com/{a.repo}/releases/download/v{version}/{name}"
    mac = {"signature": found["mac"][2], "url": url(found["mac"][1])}
    win = {"signature": found["win"][2], "url": url(found["win"][1])}
    doc = {
        "version": version,
        "notes": notes_for(a.changelog, version, a.repo),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z"),
        # 程序先找「系统-架构-安装方式」，找不到再找「系统-架构」
        "platforms": {
            "darwin-aarch64-app": mac,
            "darwin-aarch64": mac,
            "windows-x86_64-nsis": win,
            "windows-x86_64": win,
        },
    }
    with open(a.out, "w", encoding="utf-8") as f:
        json.dump(doc, f, ensure_ascii=False, indent=2)
        f.write("\n")
    print(f"已生成 {a.out}：版本 {version}，平台 {', '.join(doc['platforms'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
