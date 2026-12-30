"""只在 build.yml 的 macOS PR 步骤启动已验签的 .app；不发输入、不请求辅助功能或录屏。"""
import json
import os
from pathlib import Path
import plistlib
import re
import signal
import subprocess
import sys
import tempfile
import time


# sandbox-exec 直接 exec 应用，保留同一 PID。沙箱不可用时不降级到裸跑。
PROFILE = """(version 1)
(allow default)
(deny network*)
(deny mach-lookup (global-name "com.apple.securityd") (global-name "com.apple.secd"))
(deny file-write* (require-not (subpath (param "ROOT"))))
(deny file-read-data (require-all (subpath (param "HOST_HOME"))
                                 (require-not (subpath (param "ROOT")))
                                 (require-not (subpath (param "APP")))))
"""
CONFIG = {
    "version": 3, "update_check": False, "catalog_auto": False,
    "models": [], "mcp": [], "routines": [], "sel": {"on": False},
    "shortcut": "", "new_shortcut": "", "tasks_shortcut": "", "talk_shortcut": "",
    "capture_shortcut": "", "win_shortcut": "", "share_shortcut": "", "feed_shortcut": "",
}


def evidence(log, data, started):
    if any(s in log for s in ("技能库打开：", "[技能库] 打开：", "技能库页面尚未接单")):
        sys.exit("D2 FAIL: 观察到打开或兜底显示，不能作为纯预建证据")
    if any(s in log for s in ("skills window:", "崩溃（线程", "[技能库] 预排：", "[快捷键]")):
        sys.exit("D2 FAIL: 窗口、预排或启动异常")
    prefix = r"(?m)^([0-9]{13}) \[INFO\] \[[^\]\n]*\] "
    warm = re.search(prefix + r"技能库窗口预先建好：([0-9]+) ms$", log)
    if not warm:
        return None
    boot = re.findall(prefix + r"启动 \S+，log 记录器 装上了$", log)
    if (len(boot) != 1 or not str(started) <= boot[0] <= warm[1]
            or f"数据目录 {data}\n" not in log or f"配置目录 {data}，划词 false\n" not in log
            or not (data / "shortcut-defaults-notified").is_file()):
        sys.exit("D2 FAIL: 无法确认本次启动、隔离目录和配置加载")
    return warm.groups()


def observe(child, logfile, data, started):
    # 预建线程启动后等 1.5 秒；成功后再留 2 秒观察迟到的打开/兜底，始终早于 30 秒更新定时器。
    deadline = time.monotonic() + 12
    seen = None
    while time.monotonic() < deadline:
        if child.poll() is not None:
            sys.exit(f"D2 FAIL: 沙箱或应用提前退出 ({child.returncode})")
        if logfile.is_file():
            match = evidence(logfile.read_text(encoding="utf-8", errors="replace"), data, started)
            if match:
                if seen is None:
                    seen = time.monotonic()
                elif time.monotonic() - seen >= 2:
                    return match
        time.sleep(0.1)
    sys.exit("D2 FAIL: 12 秒内未完成预建及观察")


def main_binary(app):
    info = app / "Contents/Info.plist"
    try:
        if info.resolve(strict=True) != info or not info.is_file():
            sys.exit("D2 FAIL: 应用内 Info.plist 路径异常")
        bundle = plistlib.loads(info.read_bytes())
        name = bundle.get("CFBundleExecutable")
        if bundle.get("CFBundleIdentifier") != "com.floatball.desktop" or name not in ("floatball", "悬浮球"):
            sys.exit("D2 FAIL: 应用标识或主程序名不符")
        exe = app / "Contents/MacOS" / name
        if exe.resolve(strict=True) != exe or not exe.is_file() or not os.access(exe, os.X_OK):
            sys.exit("D2 FAIL: 应用内可执行文件路径异常")
    except (OSError, plistlib.InvalidFileException):
        sys.exit("D2 FAIL: 无法读取应用信息或主程序")
    return exe


def main():
    if not (sys.platform == "darwin" and os.getenv("GITHUB_ACTIONS") == "true"
            and os.getenv("D2_RUNNER") == "github-hosted" and os.getenv("GITHUB_EVENT_NAME") == "pull_request"
            and os.getenv("GITHUB_HEAD_REF") == "test/p1-mac-skills"):
        sys.exit("D2: 仅限指定的 GitHub 托管 macOS PR")
    app = Path.cwd() / "src-tauri/target/release/bundle/macos/悬浮球.app"
    exe = main_binary(app)
    # 每次新建私有目录，交给临时 runner 回收。不继承 CI 凭据，不输出原始日志。
    home = Path(tempfile.mkdtemp(prefix="fb-d2-", dir=os.environ["RUNNER_TEMP"])).resolve()
    data = home / "Library/Application Support/com.floatball.desktop"
    data.mkdir(parents=True)
    (data / "config.json").write_text(json.dumps(CONFIG), encoding="utf-8")
    logfile = home / "Library/Logs/com.floatball.desktop/floatball.log"
    env = {"HOME": str(home), "CFFIXED_USER_HOME": str(home), "TMPDIR": f"{home}/", "PATH": "/usr/bin:/bin"}
    cmd = ["/usr/bin/sandbox-exec", "-D", f"ROOT={home}", "-D", f"HOST_HOME={Path.home().resolve()}",
           "-D", f"APP={app}", "-p", PROFILE, str(exe)]
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    started = time.time_ns() // 1_000_000
    child = subprocess.Popen(cmd, cwd=home, env=env, stdin=subprocess.DEVNULL,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        result = observe(child, logfile, data, started)
    finally:
        if child.poll() is None:
            child.kill()
            child.wait(timeout=2)
    if child.returncode != -signal.SIGKILL:
        sys.exit("D2 FAIL: 回收前应用已退出")
    if evidence(logfile.read_text(encoding="utf-8"), data, started) != result:
        sys.exit("D2 FAIL: 最终日志不一致")
    print(f"D2 PASS: PID={child.pid} 启动时间戳={started} 日志时间戳={result[0]} 技能库窗口预先建好：{result[1]} ms")
    print("未发出打开操作，观察期内未见打开/兜底日志；不能证明原生可见性、页面就绪或交互。")


if __name__ == "__main__":
    main()
