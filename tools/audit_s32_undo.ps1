# s32「替换原文 · 撤销」专用审计驱动。
# 仅由显式 Only 别名 d1undo 触发，内部场景编号 s32；只允许 GitHub 托管 Windows runner。
# 目标文本由本脚本临时编译的独立测试进程（s32-target.exe）在内存里创建一次，窗口类为经典 Edit；
# 只操作该测试 PID + HWND，替换/撤销均由产品自身完成，再用 WM_GETTEXT 读回核对，不碰剪贴板或真实文件。
$script:S32UndoOnly = $false
$script:S32Target = $null
$script:S32TargetProc = $null
$script:S32HelperDir = $null
$script:S32MsgReady = $false

function Get-S32OnlyTokens([string]$only) {
  if (-not $only) { return @() }
  return @($only.Split(',') | ForEach-Object { $_.Trim() } | Where-Object { $_ })
}

function Test-S32AliasRequested([string]$only) {
  return @((Get-S32OnlyTokens $only) | Where-Object { $_ -ieq 'd1undo' }).Count -gt 0
}

function Initialize-S32UndoAlias([string]$only, [string]$wallpaper, [string]$toolsRoot) {
  $script:S32UndoOnly = $false
  $tokens = @(Get-S32OnlyTokens $only)
  if (-not ($tokens | Where-Object { $_ -ieq 'd1undo' })) { return }
  if ($tokens.Count -ne 1) { throw 'd1undo 必须单独调度，不能与 s32/s3 或其他场景混录' }
  if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'd1undo 仅限 GitHub 托管 Windows runner'
  }
  if (-not $wallpaper) { throw 'd1undo 必须指定同原型壁纸' }
  $actual = (Resolve-Path -LiteralPath $wallpaper -ErrorAction Stop).Path
  $expected = (Resolve-Path -LiteralPath (Join-Path (Split-Path $toolsRoot) 'design-reference\wallpaper.jpg') -ErrorAction Stop).Path
  if ($actual -ne $expected) { throw 'd1undo 必须指定同原型壁纸' }
  $script:S32UndoOnly = $true
}

function Initialize-S32Msg {
  if ($script:S32MsgReady) { return }
  if (-not ('S32Msg' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class S32Msg {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct GUITHREADINFO { public int cbSize; public int flags; public IntPtr hwndActive, hwndFocus, hwndCapture, hwndMenuOwner, hwndMoveSize, hwndCaret; public RECT rcCaret; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint timeout, out IntPtr result);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true, EntryPoint = "SendMessageTimeoutW")] static extern IntPtr SendTextTimeoutW(IntPtr h, uint msg, IntPtr w, StringBuilder l, uint flags, uint timeout, out IntPtr result);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint tid, ref GUITHREADINFO gi);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  const uint SMTO_ABORTIFHUNG = 0x0002;
  public static string Text(IntPtr h) {
    IntPtr r;
    if (SendMessageTimeoutW(h, 0x000E, IntPtr.Zero, IntPtr.Zero, SMTO_ABORTIFHUNG, 300, out r) == IntPtr.Zero) return null;
    int len = r.ToInt32();
    if (len < 0 || len > 2000000) return null;
    var sb = new StringBuilder(len + 2);
    if (SendTextTimeoutW(h, 0x000D, (IntPtr)(len + 1), sb, SMTO_ABORTIFHUNG, 300, out r) == IntPtr.Zero) return null;
    return sb.ToString();
  }
  public static int[] Selection(IntPtr h) {
    IntPtr r;
    if (SendMessageTimeoutW(h, 0x00B0, IntPtr.Zero, IntPtr.Zero, SMTO_ABORTIFHUNG, 300, out r) == IntPtr.Zero) return null;
    long v = r.ToInt64();
    return new int[] { (int)(v & 0xFFFF), (int)((v >> 16) & 0xFFFF) };
  }
  public static string ClassName(IntPtr h) {
    var sb = new StringBuilder(128);
    int n = GetClassNameW(h, sb, sb.Capacity);
    return n > 0 ? sb.ToString(0, n) : null;
  }
  public static uint Pid(IntPtr h) {
    uint pid;
    GetWindowThreadProcessId(h, out pid);
    return pid;
  }
  public static long[] Rect(IntPtr h) {
    RECT r;
    if (!GetWindowRect(h, out r)) return null;
    return new long[] { r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top };
  }
  public static IntPtr Foreground() { return GetForegroundWindow(); }
  public static IntPtr FocusControl() {
    IntPtr fg = GetForegroundWindow();
    if (fg == IntPtr.Zero) return IntPtr.Zero;
    uint pid;
    uint tid = GetWindowThreadProcessId(fg, out pid);
    var gi = new GUITHREADINFO();
    gi.cbSize = Marshal.SizeOf(typeof(GUITHREADINFO));
    if (tid == 0 || !GetGUIThreadInfo(tid, ref gi)) return IntPtr.Zero;
    return gi.hwndFocus;
  }
  public static bool Visible(IntPtr h) { return IsWindowVisible(h); }
  public static bool Close(IntPtr h) { return PostMessageW(h, 0x0010, IntPtr.Zero, IntPtr.Zero); }
}
'@
  }
  $script:S32MsgReady = $true
}

function Get-S32Text([IntPtr]$h) { Initialize-S32Msg; return [S32Msg]::Text($h) }
function Get-S32Selection([IntPtr]$h) {
  Initialize-S32Msg
  $s = [S32Msg]::Selection($h)
  if (-not $s) { throw '读取目标控件选区失败' }
  $t = [S32Msg]::Text($h)
  if ($null -eq $t) { throw '读取目标控件正文失败' }
  if ($s[1] -lt $s[0] -or $s[1] -gt $t.Length) { throw "目标控件选区越界：$($s[0])..$($s[1]) / $($t.Length)" }
  return $t.Substring($s[0], $s[1] - $s[0])
}
function Get-S32ClassName([IntPtr]$h) { Initialize-S32Msg; return [S32Msg]::ClassName($h) }
function Get-S32Pid([IntPtr]$h) { Initialize-S32Msg; return [S32Msg]::Pid($h) }
function Get-S32Rect([IntPtr]$h) { Initialize-S32Msg; return [S32Msg]::Rect($h) }

function New-S32TargetExe([string]$dir) {
  New-Item -ItemType Directory -Force $dir | Out-Null
  $exe = Join-Path $dir 's32-target.exe'
  if (Test-Path -LiteralPath $exe) { throw 's32 目标程序已存在，拒绝覆盖' }
  $src = @'
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
static class Program {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct WNDCLASSEX {
    public uint cbSize, style; public IntPtr lpfnWndProc; public int cbClsExtra, cbWndExtra;
    public IntPtr hInstance, hIcon, hCursor, hbrBackground; public string lpszMenuName, lpszClassName; public IntPtr hIconSm;
  }
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr hwnd; public uint message; public UIntPtr wParam; public IntPtr lParam; public uint time; public int x, y; public uint lPrivate; }
  delegate IntPtr WndProc(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern ushort RegisterClassExW(ref WNDCLASSEX wc);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateWindowExW(uint exStyle, string cls, string title, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr inst, IntPtr param);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr DefWindowProcW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandleW(string name);
  [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] static extern bool UpdateWindow(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr SetFocus(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool repaint);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")] static extern IntPtr SendTextW(IntPtr h, uint m, IntPtr w, string l);
  [DllImport("user32.dll")] static extern int GetMessageW(out MSG msg, IntPtr h, uint min, uint max);
  [DllImport("user32.dll")] static extern bool TranslateMessage(ref MSG msg);
  [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref MSG msg);
  [DllImport("user32.dll")] static extern void PostQuitMessage(int code);
  [DllImport("gdi32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateFontW(int h, int w, int esc, int orient, int weight, uint italic, uint underline, uint strike, uint charset, uint outprec, uint clipprec, uint quality, uint pitch, string face);
  static IntPtr Host, Edit, Font;
  static WndProc ProcKeep;
  static IntPtr Proc(IntPtr h, uint m, IntPtr w, IntPtr l) {
    if (m == 0x0005 && Edit != IntPtr.Zero) {
      RECT rc; GetClientRect(h, out rc);
      MoveWindow(Edit, 4, 4, Math.Max(10, rc.Right - 8), Math.Max(10, rc.Bottom - 8), true);
      return IntPtr.Zero;
    }
    if (m == 0x0010) { DestroyWindow(h); return IntPtr.Zero; }
    if (m == 0x0002) { PostQuitMessage(0); return IntPtr.Zero; }
    return DefWindowProcW(h, m, w, l);
  }
  [STAThread]
  static int Main(string[] args) {
    string ready = null;
    try {
      if (args.Length < 7) throw new Exception("bad args");
      string title = args[0], text = Encoding.UTF8.GetString(Convert.FromBase64String(args[1]));
      int x = int.Parse(args[2]), y = int.Parse(args[3]), w = int.Parse(args[4]), h = int.Parse(args[5]);
      ready = args[6];
      IntPtr inst = GetModuleHandleW(null);
      ProcKeep = new WndProc(Proc);
      var wc = new WNDCLASSEX();
      wc.cbSize = (uint)Marshal.SizeOf(typeof(WNDCLASSEX));
      wc.lpfnWndProc = Marshal.GetFunctionPointerForDelegate(ProcKeep);
      wc.hInstance = inst; wc.hbrBackground = (IntPtr)6; wc.lpszClassName = "S32UndoTargetHost";
      if (RegisterClassExW(ref wc) == 0) throw new Exception("RegisterClassEx failed");
      Host = CreateWindowExW(0, "S32UndoTargetHost", title, 0x10C80000, x, y, w, h, IntPtr.Zero, IntPtr.Zero, inst, IntPtr.Zero);
      if (Host == IntPtr.Zero) throw new Exception("CreateWindowEx host failed");
      Font = CreateFontW(-22, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, "Segoe UI");
      Edit = CreateWindowExW(0, "EDIT", "", 0x50800080, 4, 4, w - 16, h - 48, Host, (IntPtr)1, inst, IntPtr.Zero);
      if (Edit == IntPtr.Zero) throw new Exception("CreateWindowEx edit failed");
      SendMessageW(Edit, 0x0030, Font, (IntPtr)1);
      SendMessageW(Edit, 0x00C5, (IntPtr)4096, IntPtr.Zero);
      SendTextW(Edit, 0x000C, IntPtr.Zero, text);
      RECT rc; GetClientRect(Host, out rc);
      MoveWindow(Edit, 4, 4, Math.Max(10, rc.Right - 8), Math.Max(10, rc.Bottom - 8), true);
      ShowWindow(Host, 5); UpdateWindow(Host);
      SetForegroundWindow(Host); SetFocus(Edit);
      File.WriteAllText(ready, System.Diagnostics.Process.GetCurrentProcess().Id + "|" + Host.ToInt64() + "|" + Edit.ToInt64(), new UTF8Encoding(false));
      MSG msg; int r;
      while ((r = GetMessageW(out msg, IntPtr.Zero, 0, 0)) != 0) {
        if (r == -1) break;
        TranslateMessage(ref msg); DispatchMessageW(ref msg);
      }
      return 0;
    } catch (Exception ex) {
      try { if (ready != null) File.WriteAllText(ready, "error|" + ex.Message, new UTF8Encoding(false)); } catch {}
      return 2;
    }
  }
}
'@
  $cs = Join-Path $dir 's32-target.cs'
  if (Test-Path -LiteralPath $cs) { throw 's32 目标源码已存在，拒绝覆盖' }
  [IO.File]::WriteAllText($cs, $src, (New-Object Text.UTF8Encoding($false)))
  $csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
  if (-not (Test-Path -LiteralPath $csc)) { $csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework\v4.0.30319\csc.exe' }
  if (Test-Path -LiteralPath $csc) {
    $out = & $csc /nologo /target:winexe "/out:$exe" /r:System.dll $cs 2>&1
    if ($LASTEXITCODE -ne 0) { throw ("s32 合成窗口测试进程编译失败：" + ($out -join ' ')) }
  } else {
    Add-Type -TypeDefinition $src -OutputAssembly $exe -OutputType WindowsApplication -ErrorAction Stop
  }
  if (-not (Test-Path -LiteralPath $exe)) { throw '未能编译 s32 合成窗口测试进程' }
  return $exe
}

function Start-S32Target([string]$workDir) {
  Initialize-S32Msg
  $helperDir = Join-Path $workDir ('s32-target-' + [Guid]::NewGuid().ToString('N'))
  $script:S32HelperDir = $helperDir
  $exe = New-S32TargetExe $helperDir
  $text = 'S32 synthetic source line'
  $b64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($text))
  $ready = Join-Path $helperDir 'ready.txt'
  $targs = @('S32UndoTarget', $b64, '80', '120', '600', '120', "`"$ready`"")
  $proc = Start-Process -FilePath $exe -ArgumentList $targs -PassThru
  $script:S32TargetProc = $proc
  $clock = [Diagnostics.Stopwatch]::StartNew()
  while (-not (Test-Path -LiteralPath $ready) -and $clock.ElapsedMilliseconds -lt 8000) {
    if ($proc.HasExited) { throw "s32 合成窗口测试进程提前退出：exit=$($proc.ExitCode)" }
    Start-Sleep -Milliseconds 80
  }
  if (-not (Test-Path -LiteralPath $ready)) { throw 's32 合成窗口测试进程未就绪' }
  $parts = (Get-Content -LiteralPath $ready -Raw -Encoding UTF8).Trim().Split('|')
  if ($parts[0] -eq 'error') { throw "s32 合成窗口创建失败：$($parts[1])" }
  if ($parts.Count -ne 3) { throw 's32 合成窗口就绪信息无效' }
  $targetPid = [int]$parts[0]; $hostHwnd = [IntPtr]([long]$parts[1]); $editHwnd = [IntPtr]([long]$parts[2])
  if ($targetPid -ne $proc.Id) { throw 's32 合成窗口 PID 与本次启动进程不一致' }
  if ((Get-S32Pid $hostHwnd) -ne $targetPid -or (Get-S32Pid $editHwnd) -ne $targetPid) { throw 's32 合成窗口 HWND 不属于本次测试 PID' }
  if ((Get-S32ClassName $hostHwnd) -ne 'S32UndoTargetHost') { throw 's32 合成宿主窗口类名不符' }
  if ((Get-S32ClassName $editHwnd) -ine 'Edit') { throw 's32 合成控件类名不是经典 Edit' }
  if (-not [S32Msg]::Visible($hostHwnd)) { throw 's32 合成窗口不可见' }
  if ((Get-S32Text $editHwnd) -cne $text) { throw 's32 合成窗口初始文本不符' }
  $script:S32Target = [pscustomobject]@{ Pid = $targetPid; Host = $hostHwnd; Edit = $editHwnd; Text = $text; Proc = $proc }
  return $script:S32Target
}

function Stop-S32Target {
  $t = $script:S32Target
  $p = $script:S32TargetProc
  if ($t -and $t.Host -and $t.Host -ne [IntPtr]::Zero) {
    try { [void][S32Msg]::Close($t.Host) } catch {}
  }
  if ($p -and -not $p.HasExited) {
    if (-not $p.WaitForExit(1500)) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  }
  if ($t -and $t.Pid) {
    $left = Get-Process -Id $t.Pid -ErrorAction SilentlyContinue
    if ($left) { Stop-Process -Id $t.Pid -Force -ErrorAction SilentlyContinue }
  }
  $script:S32Target = $null
  $script:S32TargetProc = $null
}

function S32FindButton([string]$name, [int]$timeoutMs = 12000) {
  Add-Type -AssemblyName WindowsBase, UIAutomationClient, UIAutomationTypes -ErrorAction Stop
  $clock = [Diagnostics.Stopwatch]::StartNew()
  while ($clock.ElapsedMilliseconds -lt $timeoutMs) {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $pc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$script:appPid)
    $wins = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $pc)
    $hits = @()
    foreach ($w in $wins) {
      if ($w.Current.IsOffscreen) { continue }
      $bc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
      $nc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
      $cond = New-Object System.Windows.Automation.AndCondition($bc, $nc)
      $els = $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)
      foreach ($el in $els) {
        $r = $el.Current.BoundingRectangle
        if ($r.IsEmpty -or $r.Width -lt 2 -or $r.Height -lt 2) { continue }
        $x = [int]($r.X + $r.Width / 2); $y = [int]($r.Y + $r.Height / 2)
        if ($x -lt 0 -or $y -lt 0 -or $x -ge $SW -or $y -ge $SH) { continue }
        $hits += [pscustomobject]@{ X = $x; Y = $y; W = [int]$r.Width; H = [int]$r.Height }
      }
    }
    if ($hits.Count -eq 1) { return $hits[0] }
    if ($hits.Count -gt 1) { throw "找到多个按钮「$name」，拒绝盲点" }
    Start-Sleep -Milliseconds 150
  }
  throw "等待按钮「$name」超时"
}

function S32ClickButton([string]$name, [int]$timeoutMs = 12000) {
  $b = S32FindButton $name $timeoutMs
  if ([Audit.W]::PidAt($b.X, $b.Y) -ne $script:appPid) {
    throw "按钮「$name」落点 ($($b.X),$($b.Y)) 不是本次程序窗口，拒绝盲点"
  }
  Click $b.X $b.Y
}

function Wait-S32Text([IntPtr]$edit, [string]$expected, [int]$timeoutMs = 3000) {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  while ($clock.ElapsedMilliseconds -lt $timeoutMs) {
    $t = Get-S32Text $edit
    if ($t -ceq $expected) { return $true }
    Start-Sleep -Milliseconds 60
  }
  return $false
}

function Invoke-S32UndoAudit {
  if (-not $script:S32UndoOnly) { return }
  Initialize-S32Msg
  Add-Type -AssemblyName WindowsBase, UIAutomationClient, UIAutomationTypes -ErrorAction Stop
  if ($SW -ne 1024 -or $SH -ne 768) { throw 'd1undo 需要与原型一致的 1024×768 桌面' }
  if ($mockErr -or $mock.HasExited) { throw '未核实本次本机假模型监听，拒绝发送' }
  $sceneId = 's32_替换原文撤销条'
  $title = '替换原文 → 撤销条 → 撤销（合成 Edit 控件）'
  $source = 'S32 synthetic source line'
  $replacement = 'S32 SYNTHETIC REWRITE'
  $ExeDir = Join-Path $work ('s32-' + [Guid]::NewGuid().ToString('N'))
  $ExeFull = Join-Path $ExeDir 'floatball.exe'
  $data = Join-Path $ExeDir 'data'; $cfg = Join-Path $data 'config.json'
  $appLog = Join-Path $data 'logs\floatball.log'
  $prepErr = $null
  try {
    New-Item -ItemType Directory -Force $data | Out-Null
    Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $ExeFull
    & $py (Join-Path $PSScriptRoot 'audit_patch_config.py') $cfg ($BX - 48) ($BY - 48) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw '初始化 s32 隔离配置失败' }
    Start-App; MoveTo 120 700; Start-Sleep -Milliseconds 600
    $target = Start-S32Target $work
    $rect = Get-S32Rect $target.Edit
    if (-not $rect -or $rect[2] -lt 120 -or $rect[3] -lt 20) { throw 's32 合成控件尺寸无效' }
    $sx = [int]($rect[0] + 2); $sy = [int]($rect[1] + [Math]::Floor($rect[3] / 2)); $ex = [int]($rect[0] + $rect[2] - 4)
    [void][Audit.W]::SetForegroundWindow($target.Host)
    Click $sx $sy
    Start-Sleep -Milliseconds 250
    if ([Audit.W]::GetForegroundWindow() -ne $target.Host) { throw 's32 合成窗口未能成为前台窗口，拒绝继续' }
    if ([S32Msg]::FocusControl() -ne $target.Edit) { throw 's32 合成 Edit 控件未拿到焦点，拒绝继续' }
    MoveTo $sx $sy; Start-Sleep -Milliseconds 180
    LDown; Start-Sleep -Milliseconds 70
    Glide $sx $sy $ex $sy 350; Start-Sleep -Milliseconds 80; LUp
    [void](S32FindButton '改写' 12000)
    if ((Get-S32Text $target.Edit) -cne $source) { throw 's32 合成控件原文在划词前已变化' }
    if ((Get-S32Selection $target.Edit) -cne $source) { throw 's32 真实拖选没有完整选中合成原文' }
    S32ClickButton '改写' 12000
    [void](S32FindButton '替换原文' 12000)
    if ((Get-S32Text $target.Edit) -cne $source) { throw 's32 合成控件原文在改写返回前已变化' }
    Start-Sleep -Milliseconds 350
  } catch { $prepErr = $_.Exception.Message }
  try {
    Scene $sceneId $title 'full' 25 300 {
      if ($prepErr) { throw $prepErr }
      $t = $script:S32Target
      if (-not $t -or -not (Get-Process -Id $t.Pid -ErrorAction SilentlyContinue)) { throw 's32 合成窗口测试进程已退出' }
      if ((Get-S32Text $t.Edit) -cne $source) { throw 's32 录制开始时原文已变化' }
      M 'replace'
      S32ClickButton '替换原文' 4000
      if (-not (Wait-S32Text $t.Edit $replacement 3000)) { throw "s32 替换后读回不符：$(Get-S32Text $t.Edit)" }
      [void](S32FindButton '撤销' 3000)
      Start-Sleep -Milliseconds 550
      M 'bar'
      Start-Sleep -Milliseconds 40
      M 'undo'
      S32ClickButton '撤销' 3000
      if (-not (Wait-S32Text $t.Edit $source 3000)) { throw "s32 撤销后读回不符：$(Get-S32Text $t.Edit)" }
      Start-Sleep -Milliseconds 450
      M 'restored'
      Note $sceneId '核对：仅操作本脚本临时测试进程的经典 Edit（同一 PID/HWND）；内存合成文本仅设置一次，真实拖选后由产品替换并读回、再撤销并读回原文。'
    }
  } finally {
    Stop-S32Target
    Stop-D2App
    if (Test-Path -LiteralPath $appLog) { Copy-Item -LiteralPath $appLog -Destination (Join-Path $Out ($sceneId + '.log')) }
  }
}
