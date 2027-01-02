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

function C2ProcSnapshot([int]$root) {
  # TreePids 返回单个 List[int]；先接住再展开排序，避免 @(... | Sort-Object) 把整张 List 当成一个嵌套元素。
  $tree = TreePids $root
  $ids = @($tree | Sort-Object -Unique)
  if ($ids.Count -eq 0 -or -not ($ids -contains $root)) { throw "进程树缺少根进程 root=$root" }
  foreach ($id in $ids) {
    if ($id -isnot [int] -or $id -le 0) { throw "进程树ID格式异常：$id" }
  }
  $parts = @()
  foreach ($id in $ids) {
    $p = Get-Process -Id $id -ErrorAction Stop
    $key = "$id@$($p.StartTime.ToUniversalTime().Ticks)"
    if ($id -eq $script:appPid) {
      $kind = 'floatball'
    } else {
      $cmd = (Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue).CommandLine
      if (-not $cmd) { throw "无法核实分项类别 pid=$id" }
      $kind = if ($cmd -match '--type=([\w-]+)') { $Matches[1] } else { 'webview-main' }
    }
    $parts += "${key}:${kind}"
  }
  return [pscustomobject]@{ Root = $root; Ids = $ids; Pids = ($ids -join ','); Tree = ($parts -join ',') }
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
        $probe.start_pids = $before.Pids
        $probe.snapshot_count = $before.Ids.Count
        $probe.before = C2StillPosition $probe
        if ($probe.before -ne $probe.landed) { throw '预停期间有输入或光标移动' }
        $probe.start_utc = [DateTime]::UtcNow.ToString('o')
        CpuPhase $name 10000 { }
        $entry = $script:cpu[-1]
        if (-not $entry -or $entry.phase -ne $name) { throw 'CpuPhase 未返回对应记录' }
        $probe.end_utc = [DateTime]::UtcNow.ToString('o')
        $probe.wall_ms = $entry.wall_ms
        $probe.after = C2StillPosition $probe
        $after = C2ProcSnapshot $script:appPid
        $probe.tree = $before.Tree
        $probe.end_pids = $after.Pids
        if ($after.Pids -ne $before.Pids -or $after.Tree -ne $before.Tree) { throw '段内进程树或实例变化' }
        if ($after.Root -ne $before.Root) { throw '段内根进程变化' }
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
