# C2 实验探针：独立于 #160 的 CPU 测量函数与 Audit.W 类成员，避免合并时相互覆盖。
# 仅显式 -Only 同时包含 cpu 与 c2still 时调用 C2StillAudit；s37 场景由显式 c2still 或 s37 触发。
function C2ExtendOnly([string]$value) {
  if (-not $value) { return $value }
  $tokens = @($value.Split(',') | Where-Object { $_ })
  if ($tokens -notcontains 'c2still') { return $value }
  $hasScene = @($tokens | Where-Object { $_ -eq 's37' -or $_.StartsWith('s37_') }).Count -gt 0
  if ($hasScene) { return $value }
  return (($tokens + 's37') -join ',')
}
function C2EnsureType {
  if ('Audit.C2' -as [type]) { return }
  Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace Audit {
public static class C2 {
  [StructLayout(LayoutKind.Sequential)] struct C2Point { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct C2LastInput { public uint cbSize, dwTime; }
  [DllImport("user32.dll", EntryPoint = "GetDpiForWindow")] static extern uint C2GetDpi(IntPtr h);
  [DllImport("user32.dll", EntryPoint = "GetPhysicalCursorPos")] static extern bool C2GetPhysicalCursorPos(out C2Point p);
  [DllImport("user32.dll", EntryPoint = "GetLastInputInfo")] static extern bool C2GetLastInputInfo(ref C2LastInput info);
  public static int C2DpiOf(IntPtr h) { return (int)C2GetDpi(h); }
  public static string C2Cursor() {
    C2Point p;
    if (!C2GetPhysicalCursorPos(out p)) return null;
    return p.X + "," + p.Y;
  }
  public static string C2LastInputTime() {
    var info = new C2LastInput();
    info.cbSize = 8;
    if (!C2GetLastInputInfo(ref info)) return null;
    return info.dwTime.ToString();
  }
}
}
'@
}
$script:c2OnlyTokens = if ($Only) { @($Only.Split(',')) } else { @() }
$script:c2Still = ($script:c2OnlyTokens -ccontains 'cpu') -and ($script:c2OnlyTokens -ccontains 'c2still')
$script:c2StillFrame = $script:c2OnlyTokens -ccontains 'c2still'
$script:c2StillScene = $script:c2StillFrame -or (@($script:c2OnlyTokens | Where-Object { $_ -eq 's37' -or $_.StartsWith('s37_') }).Count -gt 0)
if ($Only) {
  $extended = C2ExtendOnly $Only
  if ($extended -ne $Only) {
    $Only = $extended
    $script:c2OnlyTokens = @($Only.Split(','))
  }
}

function C2StillBall {
  C2EnsureType
  $hw = [Audit.W]::NamedWindow([uint32]$script:appPid, '悬浮球')
  $r = New-Object Audit.W+RECT
  if ($script:proc.HasExited -or $hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw) -or
      -not [Audit.W]::GetWindowRect($hw, [ref]$r)) { throw '未找到本次可见球窗' }
  $dpi = [Audit.C2]::C2DpiOf($hw)
  $box = "hwnd=$hw dpi=$dpi LTRB=$($r.Left),$($r.Top),$($r.Right),$($r.Bottom)"
  if ($dpi -ne 96 -or $r.Left -ne $BX - 60 -or $r.Right -ne $BX + 60 -or
      $r.Top -ne $BY - 60 -or $r.Bottom -ne $BY + 60 -or [Audit.W]::RootAt($BX, $BY) -ne $hw) {
    throw "球位、尺寸、DPI 或球心命中异常：$box"
  }
  return $box
}

function C2StillPosition($probe) {
  $box = C2StillBall
  if ($box -ne $probe.ball) { throw "球窗变化：$box" }
  $cursor = [Audit.C2]::C2Cursor()
  $last = [Audit.C2]::C2LastInputTime()
  if ($null -eq $cursor -or $null -eq $last) { throw '未读到实际光标或最后输入时间' }
  $xy = $cursor.Split(',')
  $pos = "cursor=$($xy[0]),$($xy[1]) last_input=$last"
  if ([int]$xy[0] -ne $BX - $probe.dx -or [int]$xy[1] -ne $BY) { throw "光标不在目标点：$pos" }
  return $pos
}

function C2StartTicks([int]$id) {
  $p = Get-Process -Id $id -ErrorAction Stop
  return [long]$p.StartTime.ToUniversalTime().Ticks
}

function C2ProcKind([int]$id, [bool]$required) {
  if ($id -eq $script:appPid) { return 'floatball' }
  $proc = Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue
  $cmd = if ($proc) { $proc.CommandLine } else { $null }
  if (-not $cmd) {
    if ($required) { throw "无法核实分项类别 pid=$id" }
    return 'unknown'
  }
  if ($cmd -match '--type=([\w-]+)') { return $Matches[1] }
  return 'webview-main'
}

function C2ProcSnapshot([int]$root) {
  # 本轮 owned tree：以 (pid, startticks) 为身份，逐代只收 parent 已核验且 child 不早于 parent/root 的进程。
  # 复用 root PID 的旧进程（及其后代）只记 id/ticks/kind 到 Excluded，不计入、不终止。
  if ($root -le 0) { throw "进程树根非法 root=$root" }
  $rootTicks = C2StartTicks $root
  $table = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
  $children = @{}
  foreach ($row in $table) {
    $cpid = [int]$row.ProcessId
    $ppid = if ($null -ne $row.ParentProcessId) { [int]$row.ParentProcessId } else { 0 }
    if (-not $children.ContainsKey($ppid)) { $children[$ppid] = New-Object 'System.Collections.Generic.List[int]' }
    $children[$ppid].Add($cpid)
  }
  $owned = @{}
  $seen = @{}
  $excluded = New-Object 'System.Collections.Generic.List[object]'
  $owned[$root] = [pscustomobject]@{ pid = $root; start_ticks = $rootTicks; kind = 'floatball' }
  $frontier = New-Object 'System.Collections.Generic.List[object]'
  $frontier.Add(@{ pid = $root; ticks = $rootTicks })
  while ($frontier.Count -gt 0) {
    $next = New-Object 'System.Collections.Generic.List[object]'
    foreach ($parent in $frontier) {
      $ppid = [int]$parent.pid
      if (-not $children.ContainsKey($ppid)) { continue }
      foreach ($cpid in $children[$ppid]) {
        if ($owned.ContainsKey($cpid) -or $seen.ContainsKey($cpid)) { continue }
        $seen[$cpid] = $true
        $cticks = C2StartTicks $cpid
        if ($cticks -lt $rootTicks -or $cticks -lt [long]$parent.ticks) {
          $ekind = C2ProcKind $cpid $false
          $excluded.Add([pscustomobject]@{ pid = $cpid; start_ticks = $cticks; kind = $ekind })
          continue
        }
        $kind = C2ProcKind $cpid $true
        $owned[$cpid] = [pscustomobject]@{ pid = $cpid; start_ticks = $cticks; kind = $kind }
        $next.Add(@{ pid = $cpid; ticks = $cticks })
      }
    }
    $frontier = $next
  }
  $members = @($owned.Values | Sort-Object { [int]$_.pid })
  $excludedSorted = @($excluded | Sort-Object { [int]$_.pid })
  $pids = @($members | ForEach-Object { [int]$_.pid })
  $parts = @($members | ForEach-Object { "$($_.pid)@$($_.start_ticks):$($_.kind)" })
  return [pscustomobject]@{
    Root = $root
    RootTicks = $rootTicks
    Members = $members
    Ids = $pids
    Pids = ($pids -join ',')
    Tree = ($parts -join ',')
    Excluded = $excludedSorted
    ExcludedCount = $excludedSorted.Count
  }
}

function C2ReadCpuMs([int]$id, [long]$ticks) {
  $p = Get-Process -Id $id -ErrorAction Stop
  if ([long]$p.StartTime.ToUniversalTime().Ticks -ne $ticks) { throw "进程身份变化 pid=$id" }
  return [double]$p.TotalProcessorTime.TotalMilliseconds
}

function C2CpuPhase([string]$name, [int]$ms, [scriptblock]$act, $owned) {
  # 复用同 10 秒算法，但只量本次 owned tree 的成员；身份/成员变化直接失败。
  $members = @($owned.Members)
  if ($members.Count -eq 0) { throw 'owned 进程树为空' }
  $kinds = @{}
  $per0 = @{}
  foreach ($m in $members) {
    $id = [int]$m.pid
    $kinds[$id] = [string]$m.kind
    $per0[$id] = C2ReadCpuMs $id ([long]$m.start_ticks)
  }
  $c0 = 0.0
  foreach ($id in $per0.Keys) { $c0 += [double]$per0[$id] }
  $clock = [Diagnostics.Stopwatch]::StartNew()
  & $act
  while ($clock.ElapsedMilliseconds -lt $ms) { Start-Sleep -Milliseconds 50 }
  $per1 = @{}
  foreach ($m in $members) {
    $id = [int]$m.pid
    $per1[$id] = C2ReadCpuMs $id ([long]$m.start_ticks)
  }
  $wall = $clock.ElapsedMilliseconds
  $after = C2ProcSnapshot $script:appPid
  if ($after.Root -ne $owned.Root -or $after.RootTicks -ne $owned.RootTicks -or $after.Pids -ne $owned.Pids -or $after.Tree -ne $owned.Tree) {
    throw '测量期间 owned 进程树或根身份变化'
  }
  $c1 = 0.0
  foreach ($id in $per1.Keys) { $c1 += [double]$per1[$id] }
  $by = [ordered]@{}
  foreach ($m in $members) {
    $id = [int]$m.pid
    $v = [Math]::Round(100.0 * ($per1[$id] - $per0[$id]) / [Math]::Max(1, $wall), 2)
    $k = $kinds[$id]
    if ($by.Contains($k)) { $by[$k] += $v } else { $by[$k] = $v }
  }
  $pct = 100.0 * ($c1 - $c0) / [Math]::Max(1, $wall)
  $parts = ($by.Keys | ForEach-Object { '{0} {1:n2}%' -f $_, $by[$_] }) -join '，'
  Log ("CPU {0}：{1:n2}% 单核（{2:n0} ms CPU / {3} ms，owned 进程树 {4} 个进程：{5}）" -f $name, $pct, ($c1 - $c0), $wall, $members.Count, $parts)
  $entry = [pscustomobject]@{ phase = $name; pct_of_one_core = [Math]::Round($pct, 2); cpu_ms = [Math]::Round($c1 - $c0); wall_ms = $wall; processes = $members.Count; by_process = $by }
  $script:cpu += $entry
  return $entry
}

function C2StillAudit {
  # cursor.rs：gap < 120 才走 3ms 分支。两点都在球外、同一水平线、同属眼睛 NEAR (<=360)。
  # 两轮交错，预停、几何核对和树枚举均在计时区外；CpuPhase 原样调用，返回后只给 $script:cpu[-1] 追加 still。
  $rows = @()
  foreach ($round in 1, 2) {
    foreach ($dx in 140, 240) {
      $zone = if ($dx -eq 140) { '近' } else { '远' }
      $name = "待机·同水平$($zone)静 #$round"
      $probe = @{ dx = $dx; gap = $dx - 48; valid = $false }
      $index = $script:cpu.Count
      $entry = $null
      try {
        $probe.ball = C2StillBall
        MoveTo ($BX - $dx) $BY
        Start-Sleep -Milliseconds 50   # 等 MoveTo 的绝对移动事件送达，再核对落点并起算预停
        $probe.landed = C2StillPosition $probe
        $settle = [Diagnostics.Stopwatch]::StartNew(); Start-Sleep -Seconds 2
        $probe.settle_ms = $settle.ElapsedMilliseconds
        $before = C2ProcSnapshot $script:appPid
        $probe.root_pid = $before.Root
        $probe.root_ticks = $before.RootTicks
        $probe.start_pids = $before.Pids
        $probe.snapshot_count = $before.Ids.Count
        $probe.excluded = @($before.Excluded)
        $probe.excluded_count = $before.ExcludedCount
        $probe.before = C2StillPosition $probe
        if ($probe.before -ne $probe.landed) { throw '预停期间有输入或光标移动' }
        $probe.start_utc = [DateTime]::UtcNow.ToString('o')
        $entry = C2CpuPhase $name 10000 { } $before
        if (-not $entry -or $entry.phase -ne $name) { throw 'C2CpuPhase 未返回对应记录' }
        if ($script:cpu.Count -eq 0 -or -not [object]::ReferenceEquals($entry, $script:cpu[-1])) { throw 'C2CpuPhase 返回对象与 cpu 末项不一致' }
        $probe.end_utc = [DateTime]::UtcNow.ToString('o')
        $probe.wall_ms = $entry.wall_ms
        $probe.after = C2StillPosition $probe
        $after = C2ProcSnapshot $script:appPid
        $probe.tree = $before.Tree
        $probe.end_pids = $after.Pids
        if ($after.Pids -ne $before.Pids -or $after.Tree -ne $before.Tree) { throw '段内进程树或实例变化' }
        if ($after.Root -ne $before.Root -or $after.RootTicks -ne $before.RootTicks) { throw '段内根进程变化' }
        if ($probe.after -ne $probe.before) { throw '段内有输入或光标移动' }
        $probe.valid = $true
      } catch {
        $probe.failed_utc = [DateTime]::UtcNow.ToString('o')
        $probe.reason = $_.Exception.Message
        Note 'cpu_still' "$name 无效：$($probe.reason)"
        if (-not $entry) {
          if ($script:cpu.Count -eq $index) { $script:cpu += [pscustomobject]@{ phase = $name } }
          $entry = $script:cpu[-1]
        }
      }
      $entry | Add-Member -NotePropertyName still -NotePropertyValue $probe
      $rows += $probe
    }
  }
  $reason = if ($rows.valid -contains $false) { '存在无效段' }
    elseif (($rows.tree | Sort-Object -Unique).Count -ne 1) { '段间进程实例或类别更替' }
    elseif (($rows.ball | Sort-Object -Unique).Count -ne 1) { '段间球窗更替' }
  foreach ($row in $rows) { $row.comparable = -not $reason; $row.comparison_error = $reason }
  if ($reason) { Note 'cpu_still' "同水平近远静四段不可比：$reason" }
  MoveTo 120 700; Start-Sleep -Seconds 1
}
