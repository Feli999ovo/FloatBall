#!/usr/bin/env python3
"""#175 C2 受控 A/B 审计工具（只做编排、差异校验、原始结果配对汇总，不改产品源码）。

子命令：
  prepare-off       从冻结 head 复制 git 跟踪文件到临时构建树，只在 cursor.rs 把
                    NEAR_REST=25ms 替换成 NEAR_POLL(3ms)，验证恰一处差异并记录源/二进制 SHA。
  record-off-exe    核对 OFF 源文件 SHA，保存 OFF exe 并记录二进制 SHA。
  run               仅在 GitHub Windows 托管运行器显式执行 ON/OFF/OFF/ON 四次
                    tools/audit-windows.ps1 -Only cpu,c2still,s37，每轮独立便携目录。
  summarize         只读原始产物，重算 paired.json / paired.tsv（不重新运行桌面）。
  verify            校验 paired.json 的可比性，任何不可比条件都标无效并以非零退出。
"""

import argparse
import csv
import difflib
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

for _stream in (sys.stdout, sys.stderr):
    _reconf = getattr(_stream, "reconfigure", None)
    if callable(_reconf):
        _reconf(encoding="utf-8")

CURSOR_REL = "src-tauri/src/cursor.rs"
NEEDLE = "pub const NEAR_REST: Duration = Duration::from_millis(25);"
REPLACEMENT = "pub const NEAR_REST: Duration = NEAR_POLL;"
ORDER = ["ON", "OFF", "OFF", "ON"]
ONLY = "cpu,c2still,s37"
S37_DIR = "s37_静止后回近"
S37_REGION = [704, 210, 320, 320]
WALLPAPER_REL = "design-reference/wallpaper.jpg"
SCRIPT_RELS = ("tools/audit-windows.ps1", "tools/audit-c2still.ps1", "tools/audit_c2_ab.py")
BX, BY = 922, 370
BALL_LTRB = "862,310,982,430"
STILL_RE = re.compile(r"^待机·同水平(近|远)静 #([12])$")
TREE_ENTRY_RE = re.compile(r"^(\d+)@(\d+):([A-Za-z0-9_-]+)$")
BALL_RE = re.compile(r"^hwnd=(\d+) dpi=(\d+) LTRB=(-?\d+),(-?\d+),(-?\d+),(-?\d+)$")
POS_RE = re.compile(r"^cursor=(-?\d+),(-?\d+) last_input=(\d+)$")


class AuditError(RuntimeError):
    pass


def utc_now():
    return datetime.now(timezone.utc).isoformat(timespec="milliseconds")


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def read_json(path):
    with open(path, "r", encoding="utf-8-sig") as f:
        return json.load(f)


def write_json(path, obj):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        json.dump(obj, f, ensure_ascii=False, indent=2)
        f.write("\n")


def git_out(repo, *args):
    r = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, check=True)
    return r.stdout


def git_head(repo):
    return git_out(repo, "rev-parse", "HEAD").decode("ascii").strip()


def git_tracked(repo):
    raw = git_out(repo, "ls-files", "-z")
    return [p.decode("utf-8") for p in raw.split(b"\0") if p]


def apply_off_patch(text):
    """把唯一的 NEAR_REST 25ms 定义换成 NEAR_POLL，并验证 diff 恰为一行替换。"""
    lines = text.splitlines(keepends=True)
    hits = [i for i, line in enumerate(lines) if line.rstrip("\r\n") == NEEDLE]
    if len(hits) != 1:
        raise AuditError(f"NEAR_REST 定义应恰有一处，实际 {len(hits)} 处")
    i = hits[0]
    ending = lines[i][len(NEEDLE):]
    if ending not in ("\n", "\r\n", ""):
        raise AuditError(f"NEAR_REST 行尾异常：{ending!r}")
    lines[i] = REPLACEMENT + ending
    off_text = "".join(lines)
    diff = list(
        difflib.unified_diff(
            text.splitlines(),
            off_text.splitlines(),
            fromfile=f"on/{CURSOR_REL}",
            tofile=f"off/{CURSOR_REL}",
            lineterm="",
            n=0,
        )
    )
    removed = [l[1:] for l in diff if l.startswith("-") and not l.startswith("---")]
    added = [l[1:] for l in diff if l.startswith("+") and not l.startswith("+++")]
    hunks = [l for l in diff if l.startswith("@@")]
    if removed != [NEEDLE] or added != [REPLACEMENT] or len(hunks) != 1:
        raise AuditError(f"替换后差异不是恰一行：removed={removed!r} added={added!r} hunks={len(hunks)}")
    return off_text, diff


def prepare_off(args):
    repo = Path(args.on_root).resolve()
    off_root = Path(args.off_root).resolve()
    dist_dir = Path(args.dist_dir).resolve()
    status = git_out(repo, "status", "--porcelain").decode("utf-8").strip()
    if status:
        raise AuditError(f"ON 工作树不干净，拒绝构建冻结 head：{status}")
    head = git_head(repo)
    expected = args.expected_head.strip()
    if expected and head != expected:
        raise AuditError(f"HEAD {head} 与 expected_head {expected} 不一致")
    if off_root.exists() and any(off_root.iterdir()):
        raise AuditError(f"OFF 临时目录已存在且非空，拒绝覆盖：{off_root}")
    on_exe = repo / args.on_exe
    if not on_exe.is_file():
        raise AuditError(f"找不到 ON exe：{on_exe}")
    off_root.mkdir(parents=True, exist_ok=True)
    tracked = git_tracked(repo)
    if CURSOR_REL not in tracked:
        raise AuditError(f"git 跟踪列表缺少 {CURSOR_REL}")
    for rel in tracked:
        src = repo / rel
        dst = off_root / rel
        if not src.is_file():
            raise AuditError(f"跟踪文件不存在：{rel}")
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dst)
    on_cursor = repo / CURSOR_REL
    off_cursor = off_root / CURSOR_REL
    on_text = on_cursor.read_bytes().decode("utf-8")
    off_text, diff = apply_off_patch(on_text)
    off_cursor.write_bytes(off_text.encode("utf-8"))
    # 逐文件核对复制结果：只允许 cursor.rs 不同，且 OFF 树没有额外文件。
    changed = []
    for rel in tracked:
        if sha256_file(repo / rel) != sha256_file(off_root / rel):
            changed.append(rel)
    off_files = sorted(p.relative_to(off_root).as_posix() for p in off_root.rglob("*") if p.is_file())
    extra = sorted(set(off_files) - set(tracked))
    missing = sorted(set(tracked) - set(off_files))
    if changed != [CURSOR_REL] or extra or missing:
        raise AuditError(f"OFF 源树差异异常：changed={changed} extra={extra} missing={missing}")
    dist_dir.mkdir(parents=True, exist_ok=True)
    on_copy = dist_dir / "on" / "floatball.exe"
    on_copy.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(on_exe, on_copy)
    on_exe_sha = sha256_file(on_copy)
    wallpaper = repo / WALLPAPER_REL
    if not wallpaper.is_file():
        raise AuditError(f"找不到壁纸：{wallpaper}")
    prepare = {
        "schema": 1,
        "created_utc": utc_now(),
        "head": head,
        "cursor_path": CURSOR_REL,
        "patch_from": NEEDLE,
        "patch_to": REPLACEMENT,
        "changed_paths": changed,
        "diff_removed": [NEEDLE],
        "diff_added": [REPLACEMENT],
        "diff": "\n".join(diff) + "\n",
        "on_cursor_sha256": sha256_file(on_cursor),
        "off_cursor_sha256": sha256_file(off_cursor),
        "on_exe_rel": "on/floatball.exe",
        "on_exe_sha256": on_exe_sha,
        "off_exe_rel": None,
        "off_exe_sha256": None,
        "wallpaper_path": WALLPAPER_REL,
        "wallpaper_sha256": sha256_file(wallpaper),
        "scripts": {rel: sha256_file(repo / rel) for rel in SCRIPT_RELS},
        "order": ORDER,
        "only": ONLY,
    }
    write_json(dist_dir / "prepare.json", prepare)
    print(f"OFF 树已准备：{off_root}")
    print(f"源文件 SHA：on={prepare['on_cursor_sha256']} off={prepare['off_cursor_sha256']}")
    print(f"ON exe SHA：{on_exe_sha}")
    return prepare


def record_off_exe(args):
    dist_dir = Path(args.dist_dir).resolve()
    off_root = Path(args.off_root).resolve()
    prepare_path = dist_dir / "prepare.json"
    prepare = read_json(prepare_path)
    off_cursor = off_root / CURSOR_REL
    if not off_cursor.is_file():
        raise AuditError(f"OFF 源文件不存在：{off_cursor}")
    off_sha = sha256_file(off_cursor)
    if off_sha != prepare.get("off_cursor_sha256"):
        raise AuditError(f"OFF cursor.rs 构建后 SHA 变化：{off_sha} != {prepare.get('off_cursor_sha256')}")
    on_copy = dist_dir / "on" / "floatball.exe"
    if not on_copy.is_file() or sha256_file(on_copy) != prepare.get("on_exe_sha256"):
        raise AuditError("ON exe 与 prepare 记录不一致")
    off_exe = Path(args.off_exe).resolve()
    if not off_exe.is_file():
        raise AuditError(f"找不到 OFF exe：{off_exe}")
    off_copy = dist_dir / "off" / "floatball.exe"
    off_copy.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(off_exe, off_copy)
    off_exe_sha = sha256_file(off_copy)
    if off_exe_sha == prepare.get("on_exe_sha256"):
        raise AuditError("ON/OFF exe SHA 相同，替换未生效")
    prepare["off_exe_rel"] = "off/floatball.exe"
    prepare["off_exe_sha256"] = off_exe_sha
    prepare["off_exe_recorded_utc"] = utc_now()
    write_json(prepare_path, prepare)
    print(f"OFF exe SHA：{off_exe_sha}")
    return prepare


def require_windows_gh_env(env, confirm):
    if not confirm:
        raise AuditError("缺少 --confirm-isolated-windows-run，拒绝执行桌面审计")
    if (
        env.get("GITHUB_ACTIONS") != "true"
        or env.get("RUNNER_OS") != "Windows"
        or env.get("RUNNER_ENVIRONMENT") != "github-hosted"
    ):
        raise AuditError("s37 录帧与 CPU 静测只允许在 GitHub Windows 托管运行器（github-hosted）执行")


def _run_ps(command, env=None, timeout=60):
    return subprocess.run(
        ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", command],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=timeout,
        env=env,
    )


def no_floatball():
    r = _run_ps("if (Get-Process -Name floatball -ErrorAction SilentlyContinue) { exit 1 } else { exit 0 }")
    return r.returncode == 0


def kill_portable_tree(portable_exe):
    """只终止可执行文件路径等于本次便携 exe 的进程树，不按名字杀其它实例。"""
    env = dict(os.environ, C2_AB_EXE=str(portable_exe))
    script = r"""
$exe = $env:C2_AB_EXE
$all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, ExecutablePath)
$ids = New-Object 'System.Collections.Generic.List[int]'
foreach ($p in $all) {
  if ($p.ExecutablePath -and ($p.ExecutablePath -ieq $exe)) {
    $root = [int]$p.ProcessId
    if (-not $ids.Contains($root)) { $ids.Add($root) }
  }
}
for ($i = 0; $i -lt $ids.Count; $i++) {
  foreach ($p in $all) {
    $child = [int]$p.ProcessId
    if ([int]$p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains($child)) { $ids.Add($child) }
  }
}
foreach ($id in $ids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
"""
    try:
        _run_ps(script, env=env, timeout=60)
        return True
    except (OSError, subprocess.SubprocessError):
        return False


def run_pair(args):
    require_windows_gh_env(os.environ, args.confirm_isolated_windows_run)
    repo = Path(args.repo).resolve()
    out = Path(args.out).resolve()
    work_root = Path(args.work_root).resolve()
    prepare_path = Path(args.prepare).resolve()
    wallpaper = Path(args.wallpaper).resolve()
    if out.exists():
        raise AuditError(f"输出目录已存在，拒绝覆盖：{out}")
    if work_root.exists() and any(work_root.iterdir()):
        raise AuditError(f"隔离工作目录已存在且非空，拒绝复用：{work_root}")
    prepare = read_json(prepare_path)
    head = git_head(repo)
    expected = args.expected_head.strip()
    if expected and head != expected:
        raise AuditError(f"HEAD {head} 与 expected_head {expected} 不一致")
    if prepare.get("head") != head:
        raise AuditError(f"prepare head {prepare.get('head')} 与当前 HEAD {head} 不一致")
    if prepare.get("changed_paths") != [CURSOR_REL] or prepare.get("diff_removed") != [NEEDLE] or prepare.get("diff_added") != [REPLACEMENT]:
        raise AuditError("prepare 差异校验未通过，拒绝执行")
    if sha256_file(repo / CURSOR_REL) != prepare.get("on_cursor_sha256"):
        raise AuditError("当前 ON cursor.rs SHA 与 prepare 不一致")
    scripts = {rel: sha256_file(repo / rel) for rel in SCRIPT_RELS}
    if scripts != prepare.get("scripts"):
        raise AuditError("审计脚本 SHA 与 prepare 不一致")
    if not wallpaper.is_file():
        raise AuditError(f"找不到壁纸：{wallpaper}")
    wallpaper_sha = sha256_file(wallpaper)
    if prepare.get("wallpaper_sha256") and wallpaper_sha != prepare.get("wallpaper_sha256"):
        raise AuditError("壁纸 SHA 与 prepare 不一致")
    exes = {"ON": Path(args.on_exe).resolve(), "OFF": Path(args.off_exe).resolve()}
    for variant, path in exes.items():
        key = f"{variant.lower()}_exe_sha256"
        if not path.is_file():
            raise AuditError(f"找不到 {variant} exe：{path}")
        if sha256_file(path) != prepare.get(key):
            raise AuditError(f"{variant} exe SHA 与 prepare 不一致")
    out.mkdir(parents=True, exist_ok=False)
    work_root.mkdir(parents=True, exist_ok=True)
    (out / "meta").mkdir(parents=True, exist_ok=True)
    shutil.copy2(prepare_path, out / "meta" / "prepare.json")

    run_meta = {
        "schema": 1,
        "created_utc": utc_now(),
        "head": head,
        "expected_head": expected,
        "github": {k: os.environ.get(k) for k in ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "GITHUB_WORKFLOW", "GITHUB_JOB", "RUNNER_OS", "RUNNER_NAME", "RUNNER_ENVIRONMENT")},
        "only": ONLY,
        "order": ORDER,
        "sequential": True,
        "wallpaper": {"path": args.wallpaper, "sha256": wallpaper_sha},
        "scripts": scripts,
        "on_cursor_sha256": prepare["on_cursor_sha256"],
        "off_cursor_sha256": prepare["off_cursor_sha256"],
        "on_exe_sha256": prepare["on_exe_sha256"],
        "off_exe_sha256": prepare["off_exe_sha256"],
        "runs": [],
    }
    audit_script = repo / "tools" / "audit-windows.ps1"
    for idx, variant in enumerate(ORDER, 1):
        run_id = f"{idx:02d}-{variant.lower()}"
        portable_dir = work_root / run_id / "portable"
        data_dir = portable_dir / "data"
        data_dir.mkdir(parents=True, exist_ok=False)
        portable_exe = portable_dir / "floatball.exe"
        shutil.copy2(exes[variant], portable_exe)
        portable_sha = sha256_file(portable_exe)
        expected_sha = prepare[f"{variant.lower()}_exe_sha256"]
        if portable_sha != expected_sha:
            raise AuditError(f"{run_id} 便携 exe 复制后 SHA 不一致")
        config_path = data_dir / "config.json"
        with open(config_path, "w", encoding="utf-8", newline="\n") as f:
            json.dump({"version": 3, "update_check": False, "catalog_auto": False}, f, ensure_ascii=False, indent=2)
            f.write("\n")
        config_sha = sha256_file(config_path)
        run_out = out / "runs" / run_id
        run_out.mkdir(parents=True, exist_ok=False)
        entry = {
            "run_id": run_id,
            "index": idx,
            "variant": variant,
            "portable_dir": str(portable_dir),
            "portable_exe_sha256": portable_sha,
            "source_cursor_sha256": prepare["on_cursor_sha256" if variant == "ON" else "off_cursor_sha256"],
            "config_sha256": config_sha,
            "wallpaper_sha256": wallpaper_sha,
            "started_utc": utc_now(),
            "ended_utc": None,
            "elapsed_ms": None,
            "exit_code": None,
            "timed_out": False,
            "pre_no_floatball": False,
            "post_no_floatball": False,
            "error": None,
        }
        if not no_floatball():
            raise AuditError("检测到已存在的 floatball 进程，拒绝启动或终止非本次实例")
        entry["pre_no_floatball"] = True
        cmd = [
            "powershell", "-NoProfile", "-ExecutionPolicy", "Bypass",
            "-File", str(audit_script),
            "-Exe", str(portable_exe),
            "-Out", str(run_out),
            "-Wallpaper", str(wallpaper),
            "-Only", ONLY,
        ]
        entry["command"] = cmd
        started = datetime.now(timezone.utc)
        stdout_path = run_out / "runner-stdout.log"
        stderr_path = run_out / "runner-stderr.log"
        with open(stdout_path, "wb") as fout, open(stderr_path, "wb") as ferr:
            try:
                proc = subprocess.run(cmd, cwd=str(repo), stdout=fout, stderr=ferr, timeout=args.timeout)
                entry["exit_code"] = proc.returncode
                if proc.returncode != 0:
                    entry["error"] = f"audit-windows.ps1 退出码 {proc.returncode}"
            except subprocess.TimeoutExpired:
                entry["timed_out"] = True
                entry["error"] = f"audit-windows.ps1 超时 {args.timeout}s"
                kill_portable_tree(portable_exe)
            except (OSError, subprocess.SubprocessError) as exc:
                entry["error"] = f"启动审计失败：{exc}"
        ended = datetime.now(timezone.utc)
        entry["started_utc"] = started.isoformat(timespec="milliseconds")
        entry["ended_utc"] = ended.isoformat(timespec="milliseconds")
        entry["elapsed_ms"] = int((ended - started).total_seconds() * 1000)
        post_ok = no_floatball()
        if not post_ok:
            kill_portable_tree(portable_exe)
            time.sleep(1.0)
            post_ok = no_floatball()
        entry["post_no_floatball"] = post_ok
        if not post_ok:
            entry["error"] = (entry["error"] + "；" if entry["error"] else "") + "运行后仍有 floatball 进程"
        write_json(run_out / "runner-meta.json", entry)
        run_meta["runs"].append(entry)
        print(f"{run_id}: exit={entry['exit_code']} elapsed={entry['elapsed_ms']}ms error={entry['error']}")
    run_meta["finished_utc"] = utc_now()
    write_json(out / "meta" / "run_meta.json", run_meta)
    summary = summarize_out(out)
    print(f"配对结果：valid={summary['comparability']['valid']} reasons={summary['comparability']['reasons']}")
    return summary


def _num(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _mean(values):
    vals = [v for v in values if _num(v)]
    if not vals or len(vals) != len(values):
        return None
    return round(sum(vals) / len(vals), 4)


def _parse_pos(text):
    if not isinstance(text, str):
        return None
    m = POS_RE.match(text)
    if not m:
        return None
    return {"x": int(m.group(1)), "y": int(m.group(2)), "last_input": int(m.group(3))}


def _parse_ball(text):
    if not isinstance(text, str):
        return None
    m = BALL_RE.match(text)
    if not m:
        return None
    return {
        "hwnd": int(m.group(1)),
        "dpi": int(m.group(2)),
        "ltrb": [int(m.group(i)) for i in range(3, 7)],
        "geom": f"dpi={m.group(2)} LTRB={m.group(3)},{m.group(4)},{m.group(5)},{m.group(6)}",
    }


def _parse_tree(tree, end_pids):
    reasons = []
    if not isinstance(tree, str) or not tree:
        return None, ["进程树序列化缺失"]
    # 仅拦截明显的嵌套 List 序列化残片；正常格式不含这些字符。
    if "System.Collections" in tree or "List`" in tree or "[" in tree or "]" in tree:
        return None, [f"进程树嵌套序列化异常：{tree[:80]}"]
    tokens = tree.split(",")
    pids, kinds, ticks = [], [], []
    for tok in tokens:
        m = TREE_ENTRY_RE.match(tok)
        if not m:
            return None, [f"进程树条目格式异常：{tok[:80]}"]
        pid, tick, kind = int(m.group(1)), int(m.group(2)), m.group(3)
        pids.append(pid)
        ticks.append(tick)
        kinds.append(kind)
    if pids != sorted(pids) or len(set(pids)) != len(pids):
        reasons.append("进程树 PID 未排序或有重复")
    root_pid = pids[kinds.index("floatball")] if kinds.count("floatball") == 1 else None
    root_ticks = ticks[pids.index(root_pid)] if root_pid is not None else None
    if kinds.count("floatball") != 1:
        reasons.append("进程树中 floatball 根进程不唯一")
    if root_ticks is not None and any(t < root_ticks for t in ticks):
        reasons.append("进程树存在早于根进程启动的成员")
    if not isinstance(end_pids, str) or not re.match(r"^\d+(,\d+)*$", end_pids):
        reasons.append(f"end_pids 序列化异常：{end_pids!r}")
    else:
        ep = [int(x) for x in end_pids.split(",")]
        if ep != sorted(ep) or ep != pids:
            reasons.append(f"进程树成员与 end_pids 不一致：{ep} vs {pids}")
    return {"pids": pids, "kinds": kinds, "ticks": ticks, "tree": tree, "end_pids": end_pids, "root_pid": root_pid, "root_ticks": root_ticks}, reasons


def _check_cpu_math(entry):
    pct = entry.get("pct_of_one_core")
    cpu_ms = entry.get("cpu_ms")
    wall_ms = entry.get("wall_ms")
    if not (_num(pct) and _num(cpu_ms) and _num(wall_ms)) or wall_ms <= 0:
        return "pct/cpu_ms/wall_ms 缺失或非法"
    expected = 100.0 * float(cpu_ms) / float(wall_ms)
    if abs(float(pct) - expected) > 0.05:
        return f"pct {pct} 与 100*cpu_ms/wall_ms={expected:.4f} 不一致"
    return None


def _validate_still_entry(entry, still):
    reasons = []
    phase = entry.get("phase")
    m = STILL_RE.match(phase or "")
    if not m:
        return None, [f"phase 非近静/远静：{phase!r}"]
    zone, round_no = ("near" if m.group(1) == "近" else "far"), int(m.group(2))
    if not isinstance(still, dict):
        return None, [f"{phase} 缺少 still 对象"]
    if still.get("valid") is not True:
        reasons.append(f"{phase} valid={still.get('valid')!r} reason={still.get('reason')!r}")
    if still.get("comparable") is not True:
        reasons.append(f"{phase} comparable={still.get('comparable')!r} error={still.get('comparison_error')!r}")
    if still.get("comparison_error") not in (None, ""):
        reasons.append(f"{phase} comparison_error={still.get('comparison_error')!r}")
    dx = still.get("dx")
    gap = still.get("gap")
    if dx not in (140, 240) or gap != dx - 48:
        reasons.append(f"{phase} dx/gap 异常：{dx}/{gap}")
    expected_zone = "near" if dx == 140 else "far"
    if zone != expected_zone:
        reasons.append(f"{phase} zone/dx 不一致")
    pct = entry.get("pct_of_one_core")
    if not _num(pct) or pct < 0:
        reasons.append(f"{phase} pct_of_one_core 缺失或非法：{pct!r}")
    wall = entry.get("wall_ms")
    if not _num(wall) or not (9500 <= wall <= 15000):
        reasons.append(f"{phase} wall_ms 超出静测范围：{wall!r}")
    math_reason = _check_cpu_math(entry)
    if math_reason:
        reasons.append(f"{phase} {math_reason}")
    settle = still.get("settle_ms")
    if not isinstance(settle, (int, float)) or isinstance(settle, bool) or settle < 1900:
        reasons.append(f"{phase} 预停不足：{settle!r}")
    ball = _parse_ball(still.get("ball"))
    if not ball:
        reasons.append(f"{phase} 球窗记录缺失/格式异常")
    else:
        if ball["dpi"] != 96:
            reasons.append(f"{phase} DPI 非 96：{ball['dpi']}")
        if ball["ltrb"] != [862, 310, 982, 430]:
            reasons.append(f"{phase} 球窗 LTRB 异常：{ball['ltrb']}")
    before = _parse_pos(still.get("before"))
    after = _parse_pos(still.get("after"))
    landed = _parse_pos(still.get("landed"))
    if not before or not after or not landed:
        reasons.append(f"{phase} 光标/输入记录缺失或格式异常")
    else:
        if still.get("before") != still.get("after"):
            reasons.append(f"{phase} 段内 before/after 不一致")
        if still.get("before") != still.get("landed"):
            reasons.append(f"{phase} 预停期间 landed/before 不一致")
        exp_x = BX - dx if dx in (140, 240) else None
        if before["x"] != exp_x or before["y"] != BY:
            reasons.append(f"{phase} 光标未落在目标点：{before}")
    tree, tree_reasons = _parse_tree(still.get("tree"), still.get("end_pids"))
    reasons.extend(f"{phase} {r}" for r in tree_reasons)
    processes = entry.get("processes")
    if tree:
        if not isinstance(processes, int) or isinstance(processes, bool) or processes != len(tree["pids"]):
            reasons.append(f"{phase} processes={processes!r} 与进程树数量 {len(tree['pids'])} 不一致")
    root_pid = still.get("root_pid")
    if not isinstance(root_pid, int) or isinstance(root_pid, bool) or root_pid <= 0:
        reasons.append(f"{phase} root_pid 缺失/非法：{root_pid!r}")
    elif tree and tree.get("root_pid") != root_pid:
        reasons.append(f"{phase} root_pid={root_pid} 与进程树根 {tree.get('root_pid')} 不一致")
    root_ticks = still.get("root_ticks")
    if not isinstance(root_ticks, int) or isinstance(root_ticks, bool) or root_ticks <= 0:
        reasons.append(f"{phase} root_ticks 缺失/非法：{root_ticks!r}")
    elif tree and tree.get("root_ticks") != root_ticks:
        reasons.append(f"{phase} root_ticks={root_ticks} 与进程树根 {tree.get('root_ticks')} 不一致")
    start_pids = still.get("start_pids")
    if start_pids != still.get("end_pids"):
        reasons.append(f"{phase} start_pids/end_pids 不一致：{start_pids!r} vs {still.get('end_pids')!r}")
    snap_count = still.get("snapshot_count")
    if tree and (not isinstance(snap_count, int) or isinstance(snap_count, bool) or snap_count != len(tree["pids"])):
        reasons.append(f"{phase} snapshot_count={snap_count!r} 与进程树数量不一致")
    excluded = still.get("excluded")
    excluded_count = still.get("excluded_count")
    if not isinstance(excluded, list):
        reasons.append(f"{phase} excluded 缺失/非数组：{excluded!r}")
        excluded = []
    excluded_pids = []
    for item in excluded:
        if not isinstance(item, dict) or set(item.keys()) != {"pid", "start_ticks", "kind"}:
            reasons.append(f"{phase} excluded 记录只允许 pid/start_ticks/kind：{item!r}")
            continue
        ep, et, ek = item.get("pid"), item.get("start_ticks"), item.get("kind")
        if not isinstance(ep, int) or isinstance(ep, bool) or ep <= 0:
            reasons.append(f"{phase} excluded.pid 非法：{ep!r}")
        else:
            excluded_pids.append(ep)
            if tree and ep in tree["pids"]:
                reasons.append(f"{phase} excluded pid={ep} 同时出现在 owned tree")
        if not isinstance(et, int) or isinstance(et, bool) or et <= 0:
            reasons.append(f"{phase} excluded.start_ticks 非法：{et!r}")
        if not isinstance(ek, str) or not ek:
            reasons.append(f"{phase} excluded.kind 非法：{ek!r}")
    if len(set(excluded_pids)) != len(excluded_pids):
        reasons.append(f"{phase} excluded 存在重复 pid")
    if not isinstance(excluded_count, int) or isinstance(excluded_count, bool) or excluded_count != len(excluded):
        reasons.append(f"{phase} excluded_count={excluded_count!r} 与 excluded 数量 {len(excluded)} 不一致")
    normalized = {
        "phase": phase,
        "zone": zone,
        "round": round_no,
        "dx": dx,
        "gap": gap,
        "pct_of_one_core": pct,
        "cpu_ms": entry.get("cpu_ms"),
        "wall_ms": wall,
        "processes": entry.get("processes"),
        "valid": still.get("valid"),
        "comparable": still.get("comparable"),
        "comparison_error": still.get("comparison_error"),
        "settle_ms": settle,
        "ball": ball,
        "before": before,
        "after": after,
        "tree": tree,
        "root_pid": root_pid,
        "root_ticks": root_ticks,
        "start_pids": start_pids,
        "snapshot_count": snap_count,
        "excluded": excluded,
        "excluded_count": excluded_count,
        "reasons": reasons,
    }
    return normalized, reasons


def _parse_marks(path):
    marks = {}
    reasons = []
    try:
        text = Path(path).read_text(encoding="utf-8-sig")
    except OSError as exc:
        return marks, [f"marks.tsv 无法读取：{exc}"]
    for line in text.splitlines():
        if not line.strip():
            continue
        if "\t" not in line:
            reasons.append(f"marks.tsv 行格式异常：{line[:80]}")
            continue
        t, name = line.split("\t", 1)
        try:
            marks[name.strip()] = int(t)
        except ValueError:
            reasons.append(f"marks.tsv 时间非整数：{line[:80]}")
    return marks, reasons


def _verify_frame_images(paths, expected_size):
    try:
        from PIL import Image
    except ImportError:
        return ["缺少 Pillow，无法校验 s37 帧解码"]
    for path in paths:
        try:
            with Image.open(path) as im:
                im.load()
                if im.format != "JPEG":
                    return [f"帧格式非 JPEG：{Path(path).name}={im.format!r}"]
                if im.size != expected_size:
                    return [f"帧尺寸异常：{Path(path).name}={im.size} 期望 {expected_size}"]
        except (OSError, ValueError) as exc:
            return [f"帧 JPEG 解码失败：{Path(path).name}：{exc}"]
    return []


def _validate_s37(run_dir):
    d = Path(run_dir) / S37_DIR
    reasons = []
    result = {
        "dir": str(d), "valid": False, "reasons": reasons, "frames": 0, "ms": None,
        "fps_target": None, "avg_fps": None, "marks": {}, "meta_error": None,
        "last_frame_ms": None, "onto_ms": None, "end_ms": None,
    }
    if not d.is_dir():
        reasons.append("缺少 s37 录帧目录")
        return result
    meta = None
    meta_path = d / "meta.json"
    if not meta_path.is_file():
        reasons.append("缺少 s37 meta.json")
    else:
        try:
            meta = read_json(meta_path)
        except (OSError, ValueError) as exc:
            reasons.append(f"s37 meta.json 解析失败：{exc}")
    if not isinstance(meta, dict) or not meta:
        reasons.append("s37 meta 为空或非对象")
        meta = meta if isinstance(meta, dict) else {}
    for key in ("id", "region", "fps_target", "frames", "ms", "error"):
        if key not in meta:
            reasons.append(f"s37 meta 缺少字段：{key}")
    if "error" in meta:
        err = meta.get("error")
        result["meta_error"] = err
        if err not in (None, ""):
            reasons.append(f"s37 录制报错：{err!r}")
    if meta.get("id") != S37_DIR:
        reasons.append(f"s37 meta.id 异常：{meta.get('id')!r}")
    fps = meta.get("fps_target")
    if fps != 30:
        reasons.append(f"s37 fps_target 非 30：{fps!r}")
    region = meta.get("region")
    if region != S37_REGION:
        reasons.append(f"s37 region 异常：{region!r} 期望 {S37_REGION}")
    frames = meta.get("frames")
    if not isinstance(frames, int) or isinstance(frames, bool) or frames < 1:
        reasons.append(f"s37 frames 非法：{frames!r}")
        frames = 0
    result["frames"] = frames
    result["fps_target"] = fps if isinstance(fps, int) and not isinstance(fps, bool) else None
    ms = meta.get("ms")
    if not isinstance(ms, int) or isinstance(ms, bool) or ms < 0:
        reasons.append(f"s37 meta.ms 非法：{ms!r}")
        ms = None
    result["ms"] = ms
    marks, mark_reasons = _parse_marks(d / "marks.tsv")
    reasons.extend(mark_reasons)
    result["marks"] = marks
    result["onto_ms"] = marks.get("onto")
    result["end_ms"] = marks.get("end")
    for required in ("start", "onto", "end"):
        if required not in marks:
            reasons.append(f"s37 缺少标记：{required}")
    if all(k in marks for k in ("start", "onto", "end")) and not (0 <= marks["start"] <= marks["onto"] <= marks["end"]):
        reasons.append("s37 标记顺序异常")
    rows = []
    frames_tsv = d / "frames.tsv"
    if not frames_tsv.is_file():
        reasons.append("缺少 s37 frames.tsv")
    else:
        try:
            lines = [l for l in frames_tsv.read_text(encoding="utf-8-sig").splitlines() if l.strip()]
            prev_ms = None
            for expected_idx, line in enumerate(lines):
                cols = line.split("\t")
                if len(cols) != 4:
                    reasons.append(f"frames.tsv 行格式异常：{line[:80]}")
                    break
                idx, fms = int(cols[0]), int(cols[1])
                if idx != expected_idx:
                    reasons.append(f"frames.tsv 编号不连续：行 {expected_idx} 帧号 {idx}")
                    break
                if fms < 0:
                    reasons.append(f"frames.tsv 时间非法：{line[:80]}")
                    break
                if prev_ms is not None and fms <= prev_ms:
                    reasons.append(f"frames.tsv 时间未严格递增：{prev_ms} -> {fms}")
                    break
                rows.append((idx, fms))
                prev_ms = fms
        except (OSError, ValueError) as exc:
            reasons.append(f"frames.tsv 解析失败：{exc}")
    if frames and len(rows) != frames:
        reasons.append(f"frames.tsv 行数 {len(rows)} 与 meta.frames {frames} 不一致")
    expected_names = [f"f_{i:04d}.jpg" for i in range(frames)] if frames else []
    actual_names = sorted(p.name for p in d.glob("f_*.jpg"))
    if frames and actual_names != expected_names:
        reasons.append(f"s37 帧文件编号不连续：{actual_names[:2]}..{actual_names[-2:]}")
    if rows:
        result["last_frame_ms"] = rows[-1][1]
        if ms is not None and ms != rows[-1][1]:
            reasons.append(f"s37 meta.ms={ms} 与末帧时间 {rows[-1][1]} 不一致")
        if all(k in marks for k in ("start", "onto", "end")) and isinstance(fps, int) and not isinstance(fps, bool) and fps > 0:
            first_ms, last_ms = rows[0][1], rows[-1][1]
            if not (first_ms <= marks["onto"] <= last_ms):
                reasons.append(f"s37 帧未覆盖 onto：first={first_ms} last={last_ms} onto={marks['onto']}")
            allowed = 1000.0 / float(fps)
            if marks["end"] - last_ms > allowed + 1e-6:
                reasons.append(f"s37 帧未到达 end 末段：last={last_ms} end={marks['end']} 超出单帧 {allowed:.2f}ms")
    if expected_names:
        reasons.extend(_verify_frame_images([d / name for name in expected_names], (S37_REGION[2], S37_REGION[3])))
    if isinstance(ms, int) and ms > 0 and frames:
        result["avg_fps"] = round(frames * 1000.0 / float(ms), 2)
    result["valid"] = not reasons
    return result


def _load_cpu(path):
    data = read_json(path)
    if isinstance(data, dict):
        data = [data]
    if not isinstance(data, list):
        raise AuditError("cpu.json 不是数组")
    return [e for e in data if isinstance(e, dict)]


def summarize_out(out, write=True):
    out = Path(out).resolve()
    meta_path = out / "meta" / "run_meta.json"
    prepare_path = out / "meta" / "prepare.json"
    if not meta_path.is_file():
        raise AuditError(f"缺少 {meta_path}")
    run_meta = read_json(meta_path)
    prepare = read_json(prepare_path) if prepare_path.is_file() else {}
    global_reasons = []
    if not isinstance(run_meta, dict):
        raise AuditError("run_meta.json 不是对象")
    if prepare:
        if prepare.get("changed_paths") != [CURSOR_REL] or prepare.get("diff_removed") != [NEEDLE] or prepare.get("diff_added") != [REPLACEMENT]:
            global_reasons.append("prepare 差异不是 cursor.rs 恰一行 NEAR_REST 替换")
        if prepare.get("head") != run_meta.get("head"):
            global_reasons.append("prepare 与 run_meta 的 head 不一致")
        if prepare.get("scripts") != run_meta.get("scripts"):
            global_reasons.append("prepare 与 run_meta 的审计脚本 SHA 不一致")
        if prepare.get("on_cursor_sha256") == prepare.get("off_cursor_sha256"):
            global_reasons.append("ON/OFF cursor.rs 源文件 SHA 相同")
        if prepare.get("on_exe_sha256") == prepare.get("off_exe_sha256"):
            global_reasons.append("ON/OFF exe SHA 相同")
    else:
        global_reasons.append("缺少 prepare.json")
    gh = run_meta.get("github") or {}
    if gh.get("RUNNER_OS") != "Windows":
        global_reasons.append("非 GitHub Windows 托管运行器")
    if gh.get("RUNNER_ENVIRONMENT") != "github-hosted":
        global_reasons.append("非 GitHub 托管运行器（RUNNER_ENVIRONMENT 非 github-hosted）")
    if run_meta.get("only") != ONLY:
        global_reasons.append(f"only 非 {ONLY}：{run_meta.get('only')!r}")
    if run_meta.get("sequential") is not True:
        global_reasons.append("未声明串行执行")
    if run_meta.get("order") != ORDER:
        global_reasons.append("顺序不是 ON/OFF/OFF/ON")
    runs_meta = run_meta.get("runs") or []
    if len(runs_meta) != 4:
        global_reasons.append(f"轮次数不是 4：{len(runs_meta)}")
    variants = [r.get("variant") for r in runs_meta]
    if variants != ORDER:
        global_reasons.append(f"轮次顺序异常：{variants}")
    runs_out = []
    all_kind_sets = []
    all_ball_geoms = set()
    intervals = []
    portable_dirs = set()
    for entry in runs_meta:
        run_id = entry.get("run_id") or "?"
        variant = entry.get("variant")
        run_dir = out / "runs" / run_id
        reasons = []
        if entry.get("exit_code") != 0:
            reasons.append(f"退出码异常：{entry.get('exit_code')!r}")
        if entry.get("timed_out"):
            reasons.append("运行超时")
        if entry.get("error"):
            reasons.append(str(entry.get("error")))
        if entry.get("pre_no_floatball") is not True:
            reasons.append("启动前存在非本次实例")
        if entry.get("post_no_floatball") is not True:
            reasons.append("运行后仍有本次实例")
        if entry.get("wallpaper_sha256") != run_meta.get("wallpaper", {}).get("sha256"):
            reasons.append("壁纸 SHA 与全局不一致")
        if entry.get("portable_exe_sha256") != prepare.get(f"{str(variant).lower()}_exe_sha256"):
            reasons.append("便携 exe SHA 与 prepare 不一致")
        if entry.get("source_cursor_sha256") != prepare.get("on_cursor_sha256" if variant == "ON" else "off_cursor_sha256"):
            reasons.append("源文件 SHA 与 prepare 不一致")
        if entry.get("portable_dir") in portable_dirs:
            reasons.append("便携目录被复用")
        portable_dirs.add(entry.get("portable_dir"))
        try:
            started = datetime.fromisoformat(entry.get("started_utc"))
            ended = datetime.fromisoformat(entry.get("ended_utc"))
            if ended < started:
                reasons.append("结束时间早于开始时间")
            intervals.append((started, ended, run_id))
        except (TypeError, ValueError):
            reasons.append("缺少有效开始/结束时间")
        cpu_path = run_dir / "cpu.json"
        cpu_entries = []
        if not cpu_path.is_file():
            reasons.append("缺少 cpu.json")
        else:
            try:
                cpu_entries = _load_cpu(cpu_path)
            except (OSError, ValueError, AuditError) as exc:
                reasons.append(f"cpu.json 解析失败：{exc}")
        stills = []
        still_by_key = {}
        for e in cpu_entries:
            if _num(e.get("pct_of_one_core")):
                math_reason = _check_cpu_math(e)
                if math_reason:
                    reasons.append(f"{e.get('phase')}: {math_reason}")
            if "still" in e or STILL_RE.match(str(e.get("phase") or "")):
                seg, seg_reasons = _validate_still_entry(e, e.get("still"))
                if seg:
                    stills.append(seg)
                    key = (seg["zone"], seg["round"])
                    if key in still_by_key:
                        reasons.append(f"重复静测段：{key}")
                    still_by_key[key] = seg
                    reasons.extend(seg_reasons)
                    if seg.get("ball"):
                        all_ball_geoms.add(seg["ball"]["geom"])
                    if seg.get("tree") and seg["tree"].get("kinds"):
                        all_kind_sets.append((run_id, sorted(seg["tree"]["kinds"])))
                else:
                    reasons.extend(seg_reasons)
        expected_keys = {("near", 1), ("far", 1), ("near", 2), ("far", 2)}
        if set(still_by_key) != expected_keys:
            reasons.append(f"静测四段不完整：{sorted(still_by_key)}")
        if len(stills) != 4:
            reasons.append(f"静测段数不是 4：{len(stills)}")
        if len(stills) == 4:
            trees = {s["tree"]["tree"] for s in stills if s.get("tree")}
            pids = {s.get("start_pids") for s in stills}
            roots = {s.get("root_pid") for s in stills}
            root_ticks = {s.get("root_ticks") for s in stills}
            if len(trees) != 1 or len(pids) != 1 or len(roots) != 1 or len(root_ticks) != 1:
                reasons.append("同轮四个静测段进程树实例/根 PID 不同")
        wake_ms = None
        wake_found = False
        for e in cpu_entries:
            if str(e.get("phase") or "").startswith("唤醒延迟"):
                wake_found = True
                wake_ms = e.get("ms")
                break
        if not wake_found:
            reasons.append("缺少唤醒延迟记录")
        s37 = _validate_s37(run_dir)
        if not s37["valid"]:
            reasons.extend(f"s37: {r}" for r in s37["reasons"])
        near_vals = [still_by_key[k].get("pct_of_one_core") for k in (("near", 1), ("near", 2)) if k in still_by_key]
        far_vals = [still_by_key[k].get("pct_of_one_core") for k in (("far", 1), ("far", 2)) if k in still_by_key]
        near_avg = _mean(near_vals) if len(near_vals) == 2 else None
        far_avg = _mean(far_vals) if len(far_vals) == 2 else None
        near_minus_far = round(near_avg - far_avg, 4) if near_avg is not None and far_avg is not None else None
        reasons = list(dict.fromkeys(reasons))
        runs_out.append({
            "run_id": run_id,
            "index": entry.get("index"),
            "variant": variant,
            "started_utc": entry.get("started_utc"),
            "ended_utc": entry.get("ended_utc"),
            "elapsed_ms": entry.get("elapsed_ms"),
            "exe_sha256": entry.get("portable_exe_sha256"),
            "cursor_source_sha256": entry.get("source_cursor_sha256"),
            "still": stills,
            "near_avg": near_avg,
            "far_avg": far_avg,
            "near_minus_far": near_minus_far,
            "wake_ms": wake_ms,
            "wake_is_c2": False,
            "s37": s37,
            "valid": not reasons,
            "invalid_reasons": reasons,
        })
    if len(all_kind_sets) == 16:
        first_kinds = all_kind_sets[0][1]
        if any(kinds != first_kinds for _, kinds in all_kind_sets):
            global_reasons.append("进程树类别集合跨轮不同")
    elif len(all_kind_sets) > 0:
        global_reasons.append("进程树类别样本不完整，无法确认跨轮一致")
    if len(all_ball_geoms) > 1:
        global_reasons.append(f"球窗几何/DPI 跨轮不同：{sorted(all_ball_geoms)}")
    intervals.sort(key=lambda x: x[0])
    for prev, cur in zip(intervals, intervals[1:]):
        if cur[0] < prev[1]:
            global_reasons.append(f"轮次时间重叠：{prev[2]} 与 {cur[2]}")
    for r in runs_out:
        if not r["valid"]:
            global_reasons.append(f"{r['run_id']} 无效：" + "；".join(r["invalid_reasons"]))
    # 去重保持顺序
    global_reasons = list(dict.fromkeys(global_reasons))
    valid = not global_reasons

    if valid:
        def vals(variant, field):
            return [r[field] for r in runs_out if r["variant"] == variant and _num(r.get(field))]

        on_near = _mean(vals("ON", "near_avg"))
        off_near = _mean(vals("OFF", "near_avg"))
        on_far = _mean(vals("ON", "far_avg"))
        off_far = _mean(vals("OFF", "far_avg"))
        pairs = []
        if len(runs_out) == 4:
            for i, j in ((0, 1), (2, 3)):
                a, b = runs_out[i], runs_out[j]
                on_run, off_run = (a, b) if a["variant"] == "ON" else (b, a)
                pairs.append({
                    "label": f"{on_run['run_id']}_vs_{off_run['run_id']}",
                    "on_run": on_run["run_id"],
                    "off_run": off_run["run_id"],
                    "near_delta_on_minus_off": round(on_run["near_avg"] - off_run["near_avg"], 4) if _num(on_run.get("near_avg")) and _num(off_run.get("near_avg")) else None,
                    "far_delta_on_minus_off": round(on_run["far_avg"] - off_run["far_avg"], 4) if _num(on_run.get("far_avg")) and _num(off_run.get("far_avg")) else None,
                })
        pairs_out = {
            "valid": True,
            "adjacent_on_minus_off": pairs,
            "variant_means": {
                "ON": {"near_avg": on_near, "far_avg": on_far, "runs": [r["run_id"] for r in runs_out if r["variant"] == "ON"]},
                "OFF": {"near_avg": off_near, "far_avg": off_far, "runs": [r["run_id"] for r in runs_out if r["variant"] == "OFF"]},
                "near_on_minus_off": round(on_near - off_near, 4) if on_near is not None and off_near is not None else None,
                "far_on_minus_off": round(on_far - off_far, 4) if on_far is not None and off_far is not None else None,
            },
        }
    else:
        pairs_out = {
            "valid": False,
            "note": "存在不可比条件，不输出 ON/OFF 收益结论；请只看原始 runs/*/cpu.json 与 invalid_reasons。",
            "adjacent_on_minus_off": [],
            "variant_means": None,
        }
    summary = {
        "schema": 1,
        "source": "runs/*/cpu.json, runs/*/s37_静止后回近/{meta.json,marks.tsv,frames.tsv}",
        "head": run_meta.get("head"),
        "only": run_meta.get("only"),
        "order": run_meta.get("order"),
        "provenance": {
            "raw_meta": ["meta/prepare.json", "meta/run_meta.json"],
            "head": run_meta.get("head"),
            "expected_head": run_meta.get("expected_head"),
            "github": gh,
            "wallpaper_sha256": run_meta.get("wallpaper", {}).get("sha256"),
            "scripts": run_meta.get("scripts"),
            "source": {
                "cursor_path": CURSOR_REL,
                "changed_paths": prepare.get("changed_paths"),
                "diff_removed": prepare.get("diff_removed"),
                "diff_added": prepare.get("diff_added"),
                "on_cursor_sha256": prepare.get("on_cursor_sha256"),
                "off_cursor_sha256": prepare.get("off_cursor_sha256"),
            },
            "binaries": {
                "on_exe_sha256": prepare.get("on_exe_sha256"),
                "off_exe_sha256": prepare.get("off_exe_sha256"),
            },
        },
        "comparability": {
            "valid": valid,
            "reasons": global_reasons,
            "checks": {
                "same_runner_windows": gh.get("RUNNER_OS") == "Windows",
                "github_hosted": gh.get("RUNNER_ENVIRONMENT") == "github-hosted",
                "single_sequential_job": run_meta.get("sequential") is True,
                "order_on_off_off_on": variants == ORDER,
                "four_runs": len(runs_out) == 4,
                "all_runs_valid": all(r["valid"] for r in runs_out),
                "same_wallpaper_sha": len({r.get("wallpaper_sha256") for r in runs_meta}) == 1,
                "same_scripts": prepare.get("scripts") == run_meta.get("scripts"),
                "one_line_source_diff": prepare.get("changed_paths") == [CURSOR_REL] and prepare.get("diff_removed") == [NEEDLE] and prepare.get("diff_added") == [REPLACEMENT],
                "ball_geom_dpi_same": len(all_ball_geoms) == 1,
                "process_kinds_same": len(all_kind_sets) == 16 and len({tuple(k) for _, k in all_kind_sets}) == 1,
            },
        },
        "runs": runs_out,
        "pairs": pairs_out,
        "wake_sleep_path": {
            "not_c2_response": True,
            "path": "sleep_wake",
            "detection_limit_ms": round(1000.0 / 30.0, 3),
            "note": "唤醒延迟是睡眠路径（SLEEP_POLL 50ms + 网页表情切换）的指标，不是 C2 NEAR_REST 的响应指标；30fps 录帧间隔约 33.3ms，检测不了 25ms 量级差异。",
            "per_run": [{"run_id": r["run_id"], "variant": r["variant"], "wake_ms": r["wake_ms"]} for r in runs_out],
        },
    }
    if write:
        write_json(out / "paired.json", summary)
        tsv_path = out / "paired.tsv"
        with open(tsv_path, "w", encoding="utf-8", newline="") as f:
            w = csv.writer(f, delimiter="\t", lineterminator="\n")
            w.writerow([
                "overall_valid", "order_index", "run_id", "variant", "near_1", "near_2", "near_avg",
                "far_1", "far_2", "far_avg", "near_minus_far", "wake_ms",
                "still_valid", "s37_frames", "s37_ms", "s37_valid", "valid",
                "invalid_reasons", "exe_sha256", "cursor_source_sha256",
            ])
            for r in runs_out:
                segs = {(s["zone"], s["round"]): s for s in r["still"]}
                def seg_pct(zone, rnd):
                    s = segs.get((zone, rnd))
                    return s.get("pct_of_one_core") if s else None
                w.writerow([
                    "true" if valid else "false", r["index"], r["run_id"], r["variant"],
                    seg_pct("near", 1), seg_pct("near", 2), r["near_avg"],
                    seg_pct("far", 1), seg_pct("far", 2), r["far_avg"],
                    r["near_minus_far"], r["wake_ms"],
                    "true" if all(s.get("valid") is True and s.get("comparable") is True for s in r["still"]) and len(r["still"]) == 4 else "false",
                    r["s37"].get("frames"), r["s37"].get("ms"), "true" if r["s37"].get("valid") else "false",
                    "true" if r["valid"] else "false",
                    "；".join(r["invalid_reasons"]),
                    r["exe_sha256"], r["cursor_source_sha256"],
                ])
    return summary


def verify_out(out):
    out = Path(out).resolve()
    paired_path = out / "paired.json"
    if not paired_path.is_file():
        print(f"缺少 {paired_path}", file=sys.stderr)
        return 1
    try:
        stored = read_json(paired_path)
        recomputed = summarize_out(out, write=False)
    except (OSError, ValueError, AuditError) as exc:
        print(f"无法从 raw 重算：{exc}", file=sys.stderr)
        return 1
    if stored != recomputed:
        print("paired.json 与 raw 重算结果不一致，拒绝信任现有配对表。", file=sys.stderr)
        return 1
    comp = recomputed.get("comparability") or {}
    if comp.get("valid") is True:
        print("配对有效：ON/OFF/OFF/ON 四轮可比，s37 录帧与 CPU 静测均通过核对。")
        return 0
    print("配对无效：", file=sys.stderr)
    for reason in comp.get("reasons") or ["未知原因"]:
        print(f"- {reason}", file=sys.stderr)
    return 1


def main(argv=None):
    p = argparse.ArgumentParser(description="#175 C2 受控 A/B 审计工具")
    sub = p.add_subparsers(dest="cmd", required=True)
    po = sub.add_parser("prepare-off")
    po.add_argument("--on-root", required=True)
    po.add_argument("--off-root", required=True)
    po.add_argument("--dist-dir", required=True)
    po.add_argument("--on-exe", default="src-tauri/target/release/floatball.exe")
    po.add_argument("--expected-head", default="")
    ro = sub.add_parser("record-off-exe")
    ro.add_argument("--dist-dir", required=True)
    ro.add_argument("--off-root", required=True)
    ro.add_argument("--off-exe", required=True)
    ru = sub.add_parser("run")
    ru.add_argument("--repo", required=True)
    ru.add_argument("--out", required=True)
    ru.add_argument("--work-root", required=True)
    ru.add_argument("--on-exe", required=True)
    ru.add_argument("--off-exe", required=True)
    ru.add_argument("--prepare", required=True)
    ru.add_argument("--wallpaper", required=True)
    ru.add_argument("--expected-head", default="")
    ru.add_argument("--confirm-isolated-windows-run", action="store_true")
    ru.add_argument("--timeout", type=int, default=900)
    su = sub.add_parser("summarize")
    su.add_argument("--out", required=True)
    ve = sub.add_parser("verify")
    ve.add_argument("--out", required=True)
    args = p.parse_args(argv)
    try:
        if args.cmd == "prepare-off":
            prepare_off(args)
            return 0
        if args.cmd == "record-off-exe":
            record_off_exe(args)
            return 0
        if args.cmd == "run":
            run_pair(args)
            return 0
        if args.cmd == "summarize":
            s = summarize_out(args.out)
            print(f"已重算：{Path(args.out).resolve() / 'paired.json'} valid={s['comparability']['valid']}")
            return 0
        if args.cmd == "verify":
            return verify_out(args.out)
    except AuditError as exc:
        print(f"错误：{exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
