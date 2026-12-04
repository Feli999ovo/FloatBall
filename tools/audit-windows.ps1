# 交互审计：在真实的 Windows 桌面上点、拖、悬停、右键、长按、拖文件进来，把每个场景按 25–30 帧/秒录下来，
# 好和原型（tools/audit_proto.py 用同样的动作录的帧）逐项并排比。只录、不判断；差距表由人看图写。
#
# 和 shoot-windows.ps1 的区别：那边只拍静止截图；这里录动效（形变、拉伸、落定晃动、贴边、眼睛跟随……）。
# 小球的「思考 / 工作 / 完成 / 出错 / 等确认 / 进度环」靠 tools/audit_mock_llm.py 这个本地假模型触发，
# 程序本身不加任何调试开关。
#
# 用法（Windows PowerShell 5.1，因为要直接编译用到 System.Drawing 的 C#）：
#   powershell -File tools\audit-windows.ps1 -Exe <floatball.exe> -Out <输出目录> [-Wallpaper <图片>] [-Only s03,s05]
# 输出：<Out>\<场景>\f_0000.jpg… + frames.tsv（帧号 毫秒 光标x 光标y）+ marks.tsv（毫秒 动作）+ meta.json；
#       有 ffmpeg 时每个场景再出一个 .mp4 和 .gif；另有 shots\ 静止截图、日志。
# 坐标按 1024×768、100% 缩放的云端桌面写：小球中心放在 (922,370)，和原型 1024×768 视口里小球的中心一致。
param(
  [Parameter(Mandatory = $true)][string]$Exe,
  [Parameter(Mandatory = $true)][string]$Out,
  [string]$Wallpaper,
  [string]$Only = ''   # 只录这些场景（前缀，逗号分隔），如 s03,s04；写上 cpu 时另外量待机 CPU / GPU / 内存
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -ReferencedAssemblies System.Drawing, System.Windows.Forms -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
namespace Audit {
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct CURSORINFO { public int cbSize; public int flags; public IntPtr hCursor; public POINT pt; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfoW(uint a, uint p, string v, uint f);
  [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] public static extern bool SpiGet(uint a, uint p, ref int v, uint f);
  [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] public static extern bool SpiSet(uint a, uint p, IntPtr v, uint f);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool GetCursorInfo(ref CURSORINFO ci);
  [DllImport("user32.dll")] public static extern bool DrawIcon(IntPtr hdc, int x, int y, IntPtr icon);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool repaint);
  [DllImport("user32.dll")] public static extern int GetWindowRgnBox(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint flags);
  // 这个进程的可见窗口（面积从大到小）：x,y,宽,高,句柄,真窗口宽,真窗口高。
  // 小球窗口是「舞台」（一直是最大尺寸，只有窗口区域那块收鼠标、看得见，见 src-tauri/src/stage.rs）：按窗口区域算，和以前的窗口一样
  public static List<int[]> WindowsOf(uint pid) {
    var list = new List<int[]>();
    EnumWindows(delegate (IntPtr h, IntPtr l) {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) {
        RECT r; GetWindowRect(h, out r); RECT b;
        if (GetWindowRgnBox(h, out b) > 1) list.Add(new int[] { r.Left + b.Left, r.Top + b.Top, b.Right - b.Left, b.Bottom - b.Top, (int)h, r.Right - r.Left, r.Bottom - r.Top });
        else list.Add(new int[] { r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top, (int)h, r.Right - r.Left, r.Bottom - r.Top });
      }
      return true;
    }, IntPtr.Zero);
    list.Sort((a, b) => (b[2] * b[3]).CompareTo(a[2] * a[3]));
    return list;
  }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  // 关掉桌面上所有可见的系统提示框（类名 #32770），返回它们的标题
  public static string CloseDialogs() {
    var names = new List<string>();
    EnumWindows(delegate (IntPtr h, IntPtr l) {
      if (!IsWindowVisible(h)) return true;
      var c = new StringBuilder(64); GetClassNameW(h, c, 64);
      if (c.ToString() == "#32770") { var t = new StringBuilder(256); GetWindowTextW(h, t, 256); names.Add(t.ToString()); PostMessageW(h, 0x0010, IntPtr.Zero, IntPtr.Zero); }
      return true;
    }, IntPtr.Zero);
    return string.Join(" | ", names);
  }
  // 屏幕上这一点由哪个顶层窗口接鼠标：进程号 + 类名 + 标题
  public static string Who(int x, int y) {
    var pt = new POINT(); pt.X = x; pt.Y = y;
    IntPtr h = WindowFromPoint(pt);
    if (h == IntPtr.Zero) return "0||";
    IntPtr top = GetAncestor(h, 2);
    if (top != IntPtr.Zero) h = top;
    uint pid; GetWindowThreadProcessId(h, out pid);
    var c = new StringBuilder(64); GetClassNameW(h, c, 64);
    var t = new StringBuilder(128); GetWindowTextW(h, t, 128);
    return pid + "|" + c + "|" + t;
  }
  public static IntPtr MainWindowOf(uint pid) {
    var l = WindowsOf(pid);
    return l.Count > 0 ? (IntPtr)l[0][4] : IntPtr.Zero;
  }
}
// 后台线程按固定帧率截一块屏幕（含鼠标指针），帧先放内存，停下后再存 PNG，免得存盘拖慢帧率
public class Rec {
  public int X, Y, Wd, Ht, Fps;
  volatile bool run;
  Thread th;
  public Stopwatch Sw = new Stopwatch();
  public List<Bitmap> F = new List<Bitmap>();
  public List<long> Ts = new List<long>();
  public List<int[]> Cur = new List<int[]>();
  public List<string> Marks = new List<string>();
  public void Start(int x, int y, int w, int h, int fps) {
    X = x; Y = y; Wd = w; Ht = h; Fps = fps;
    foreach (var b in F) b.Dispose();
    F.Clear(); Ts.Clear(); Cur.Clear(); Marks.Clear();
    Sw.Restart(); run = true;
    th = new Thread(Loop); th.IsBackground = true; th.Priority = ThreadPriority.AboveNormal; th.Start();
  }
  public void Mark(string s) { lock (Marks) Marks.Add(Sw.ElapsedMilliseconds + "\t" + s); }
  void Loop() {
    long iv = 1000 / Fps, next = 0;
    while (run) {
      var b = new Bitmap(Wd, Ht, PixelFormat.Format24bppRgb);
      var ci = new W.CURSORINFO(); ci.cbSize = Marshal.SizeOf(typeof(W.CURSORINFO));
      long t = Sw.ElapsedMilliseconds;
      using (var g = Graphics.FromImage(b)) {
        try { g.CopyFromScreen(X, Y, 0, 0, new Size(Wd, Ht)); } catch (Exception) { }
        if (W.GetCursorInfo(ref ci) && ci.flags == 1) { IntPtr hdc = g.GetHdc(); W.DrawIcon(hdc, ci.pt.X - X, ci.pt.Y - Y, ci.hCursor); g.ReleaseHdc(hdc); }
      }
      lock (F) { F.Add(b); Ts.Add(t); Cur.Add(new int[] { ci.pt.X, ci.pt.Y }); }
      next += iv;
      long d = next - Sw.ElapsedMilliseconds;
      if (d > 0) Thread.Sleep((int)d); else next = Sw.ElapsedMilliseconds;
    }
  }
  public void Stop() { run = false; if (th != null) th.Join(); }
  public int Save(string dir) {
    Directory.CreateDirectory(dir);
    var sb = new StringBuilder();
    // JPEG（质量 92）：PNG 一个场景要几百 MB，构建产物放不下
    ImageCodecInfo jpg = null;
    foreach (var c in ImageCodecInfo.GetImageEncoders()) if (c.MimeType == "image/jpeg") jpg = c;
    var ep = new EncoderParameters(1); ep.Param[0] = new EncoderParameter(System.Drawing.Imaging.Encoder.Quality, 92L);
    for (int i = 0; i < F.Count; i++) {
      F[i].Save(Path.Combine(dir, string.Format("f_{0:d4}.jpg", i)), jpg, ep);
      sb.AppendFormat("{0}\t{1}\t{2}\t{3}\n", i, Ts[i], Cur[i][0], Cur[i][1]);
    }
    File.WriteAllText(Path.Combine(dir, "frames.tsv"), sb.ToString());
    File.WriteAllText(Path.Combine(dir, "marks.tsv"), string.Join("\n", Marks.ToArray()) + "\n", new UTF8Encoding(false));
    int n = F.Count;
    foreach (var b in F) b.Dispose();
    F.Clear();
    return n;
  }
}
}
'@
[void][Audit.W]::SetProcessDPIAware()
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$shots = Join-Path $Out 'shots'; New-Item -ItemType Directory -Force $shots | Out-Null
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$SW = $screen.Width; $SH = $screen.Height
Write-Host "屏幕 ${SW}x${SH}"
$ExeFull = (Resolve-Path $Exe).Path
$ExeDir = Split-Path $ExeFull
$Root = Split-Path $PSScriptRoot
$rec = New-Object Audit.Rec
$script:appPid = 0
$script:cpu = @()     # CPU 占用（-Only 里写了 cpu 时才量），写进 cpu.json
$script:notes = @()   # 每个场景的备注（没做成、退回的办法……），写进 summary.json

# 小球中心（和原型 1024×768 视口里一致）；窗口左上角 = 中心 − 48（小球 72 + 两边各 12 留白）
$BX = 922; $BY = 370
# 录制区域：orb 小球周围；drag 包含拖动轨迹；wide 小球 + 展开后的胶囊卡片；full 整个屏幕
$REG = @{
  orb  = @(704, 210, 320, 320)
  drag = @(544, 210, 480, 320)
  wide = @(384, 40, 640, 640)
  full = @(0, 0, $SW, $SH)
}

function Log([string]$m) { Write-Host "$([DateTimeOffset]::Now.ToUnixTimeMilliseconds()) $m" }
function Note([string]$id, [string]$m) { Log "备注 $id：$m"; $script:notes += [pscustomobject]@{ id = $id; note = $m } }
function Want([string]$id) { if (-not $Only) { return $true }; return ($Only.Split(',') | Where-Object { $id.StartsWith($_) }).Count -gt 0 }

# ── 鼠标、键盘（真实输入：mouse_event / keybd_event 走系统输入队列，和真人操作一样） ──
function MoveTo([int]$x, [int]$y) {
  [void][Audit.W]::SetCursorPos($x, $y)
  $nx = [int]($x * 65535 / ($SW - 1)); $ny = [int]($y * 65535 / ($SH - 1))
  [Audit.W]::mouse_event(0x8001, $nx, $ny, 0, [UIntPtr]::Zero)   # MOVE | ABSOLUTE
}
function Glide([int]$x0, [int]$y0, [int]$x1, [int]$y1, [int]$ms) {
  $n = [Math]::Max(1, [int]($ms / 15))
  for ($i = 1; $i -le $n; $i++) {
    $k = $i / $n; $e = 1 - [Math]::Pow(1 - $k, 2)   # 先快后慢，像手
    MoveTo ([int]($x0 + ($x1 - $x0) * $e)) ([int]($y0 + ($y1 - $y0) * $e))
    Start-Sleep -Milliseconds 15
  }
}
function LDown { [Audit.W]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero) }
function LUp { [Audit.W]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero) }
function RClick([int]$x, [int]$y) {
  MoveTo $x $y; Start-Sleep -Milliseconds 150
  [Audit.W]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 90
  [Audit.W]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
}
function Click([int]$x, [int]$y) {
  MoveTo $x $y; Start-Sleep -Milliseconds 120
  # 按住 90 毫秒：程序每 25 毫秒看一次鼠标，太快的点击会漏
  LDown; Start-Sleep -Milliseconds 90; LUp
}
function Key([byte]$vk) { [Audit.W]::keybd_event($vk, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Audit.W]::keybd_event($vk, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
function Esc { Key 0x1B }
function TypeText([string]$s) { [System.Windows.Forms.SendKeys]::SendWait($s) }
function Shot([string]$name) {
  $bmp = New-Object System.Drawing.Bitmap $SW, $SH
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen(0, 0, 0, 0, $bmp.Size); $g.Dispose()
  $bmp.Save((Join-Path $shots "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}

# ── 程序 ──
function Wins { if ($script:appPid) { return , ([Audit.W]::WindowsOf([uint32]$script:appPid)) } else { return , (New-Object 'System.Collections.Generic.List[int[]]') } }
function MainRect { $w = Wins; if ($w.Count -gt 0) { return $w[0] } else { return $null } }
function Say([string]$label) {
  $l = @(); foreach ($w in (Wins)) { $l += "($($w[0]),$($w[1]) $($w[2])x$($w[3]) 真窗口 $($w[5])x$($w[6]))" }
  Log "$label：窗口 $($l -join ' ')"
}
function Ball {
  # 收起时小球窗口就是 96×96：取它的中心；展开了就返回 $null
  $r = MainRect
  if ($r -and $r[2] -le 140) { return @(($r[0] + [int]($r[2] / 2)), ($r[1] + [int]($r[3] / 2))) }
  return $null
}
function CfgFiles {
  # 便携模式：程序旁边的 data\（CI 里直接跑 target\release 下的程序就是这样，日志里「配置目录 …\data」）；
  # %APPDATA%\com.floatball.desktop 是安装版的位置，一并照顾
  $dirs = @((Join-Path $ExeDir 'data'), (Join-Path $env:APPDATA 'com.floatball.desktop'))
  return $dirs | ForEach-Object { Join-Path $_ 'config.json' }
}
function Start-App {
  $i = 0
  $script:proc = Start-Process -FilePath $ExeFull -PassThru -RedirectStandardError (Join-Path $Out "app-stderr-$($script:starts).txt") -RedirectStandardOutput (Join-Path $Out "app-stdout-$($script:starts).txt")
  $script:starts++
  $script:appPid = $script:proc.Id
  for ($i = 0; $i -lt 40 -and -not (MainRect); $i++) { Start-Sleep -Milliseconds 500 }
  if (-not (MainRect)) { Shot '00_没有窗口'; throw '等了 20 秒，悬浮球的窗口没有出现' }
  Start-Sleep -Seconds 3
  Say '启动后'
}
function Stop-App {
  if ($script:proc -and -not $script:proc.HasExited) { Stop-Process -Id $script:proc.Id -Force -ErrorAction SilentlyContinue }
  Get-Process -Name floatball -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
  Start-Sleep -Milliseconds 800
  $script:appPid = 0
}
function Patch-Config {
  # 第一次启动后程序已经写好 config.json：在它上面改（交给 Python，写回不带 BOM，程序才读得了）
  $done = $false
  $files = @(CfgFiles | Where-Object { Test-Path $_ })
  if ($files.Count -eq 0) { $files = @((CfgFiles)[0]) }   # 第一次启动程序不写 config.json：新建
  foreach ($f in $files) {
    $ErrorActionPreference = 'Continue'   # 原生程序往 stderr 写字时不要当成出错停下
    $o = & $py (Join-Path $PSScriptRoot 'audit_patch_config.py') $f ($BX - 48) ($BY - 48) 2>&1
    $ErrorActionPreference = 'Stop'
    Log "配置：$o"
    $done = $true
  }
  if (-not $done) { Note 'setup' '没找到程序写的 config.json，假模型没配上：思考/工作/等确认等场景会失败' }
}
# ── CPU / GPU / 内存：程序进程 + 它的 WebView2 子进程（整棵进程树）。CPU = 一段时间里用掉的 CPU 时间 ÷ 墙钟时间（占一个核的百分之几）；
#    GPU 同法，用性能计数器 GPU Engine 的 Running Time（各引擎累加，拿不到就不报）；内存 = 段末各进程工作集 / 专用内存之和 ──
function TreePids([int]$root) {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
  $ids = New-Object 'System.Collections.Generic.List[int]'; $ids.Add($root)
  for ($i = 0; $i -lt $ids.Count; $i++) {
    foreach ($p in $all) { if ([int]$p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
  }
  return , $ids
}
function CpuMs($ids) {
  $t = 0.0
  foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { try { $t += $p.TotalProcessorTime.TotalMilliseconds } catch { } } }
  return $t
}
function GpuMs($ids) {
  # GPU Engine 计数器的实例名是 pid_<进程号>_luid_..._engtype_...；Running Time 单位 100ns，累加
  try {
    $c = Get-Counter '\GPU Engine(*)\Running Time' -ErrorAction Stop
    $t = 0.0
    foreach ($smp in $c.CounterSamples) { if ($smp.InstanceName -match '^pid_(\d+)_' -and $ids.Contains([int]$Matches[1])) { $t += $smp.RawValue / 10000.0 } }
    return $t
  } catch { return $null }
}
function MemMb($ids) {
  $ws = 0.0; $pv = 0.0
  foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $ws += $p.WorkingSet64; $pv += $p.PrivateMemorySize64 } }
  return @([Math]::Round($ws / 1MB, 1), [Math]::Round($pv / 1MB, 1))
}
function CpuPhase([string]$name, [int]$ms, [scriptblock]$act) {
  $ids = TreePids $script:appPid   # 先取好进程树，量的时候不再查（查进程树本身也费 CPU，但算在 PowerShell 头上）
  # 计时器不能叫 $sw：PowerShell 变量名不分大小写，会盖住屏宽 $SW（MoveTo 里要用）
  $g0 = GpuMs $ids; $c0 = CpuMs $ids; $clock = [Diagnostics.Stopwatch]::StartNew()
  & $act
  while ($clock.ElapsedMilliseconds -lt $ms) { Start-Sleep -Milliseconds 50 }
  $c1 = CpuMs $ids; $wall = $clock.ElapsedMilliseconds; $g1 = GpuMs $ids
  $pct = 100.0 * ($c1 - $c0) / [Math]::Max(1, $wall)
  $gpu = if ($g0 -ne $null -and $g1 -ne $null) { [Math]::Round(100.0 * ($g1 - $g0) / [Math]::Max(1, $wall), 2) } else { $null }
  $mem = MemMb $ids
  Log ("CPU {0}：{1:n2}% 单核（{2:n0} ms CPU / {3} ms，进程树 {4} 个进程）GPU {5}% 工作集 {6} MB 专用 {7} MB" -f $name, $pct, ($c1 - $c0), $wall, $ids.Count, $gpu, $mem[0], $mem[1])
  $script:cpu += [pscustomobject]@{ phase = $name; pct_of_one_core = [Math]::Round($pct, 2); cpu_ms = [Math]::Round($c1 - $c0); wall_ms = $wall; processes = $ids.Count; gpu_pct = $gpu; working_set_mb = $mem[0]; private_mb = $mem[1] }
}

function Reset-App { Stop-App; Patch-Config; Start-App; MoveTo 120 700; Start-Sleep -Milliseconds 600 }
function Ensure-Collapsed {
  for ($k = 0; $k -lt 3 -and -not (Ball); $k++) { Esc; Start-Sleep -Milliseconds 700 }
}

# ── 一个场景：开始录 → 动作 → 收尾等待 → 停 → 存帧 ──
function Scene([string]$id, [string]$title, [string]$region, [int]$fps, [int]$tail, [scriptblock]$act) {
  # 注意：PowerShell 变量名不分大小写，参数不能叫 $reg（会盖住 $REG）
  if (-not (Want $id)) { return }
  Log "场景 $id $title 开始"
  $dlg = [Audit.W]::CloseDialogs(); if ($dlg) { Log "关掉了提示框：$dlg"; Start-Sleep -Milliseconds 300 }
  $r = $REG[$region]
  $rec.Start($r[0], $r[1], $r[2], $r[3], $fps)
  Start-Sleep -Milliseconds 300
  $rec.Mark('start')
  $err = $null
  try { & $act } catch { $err = $_.Exception.Message; Note $id "动作出错：$err" }
  Start-Sleep -Milliseconds $tail
  $rec.Mark('end')
  $rec.Stop()
  $dir = Join-Path $Out $id
  $n = $rec.Save($dir)
  $dur = 0; if ($rec.Ts.Count -gt 0) { $dur = $rec.Ts[$rec.Ts.Count - 1] }
  $meta = [pscustomobject]@{ id = $id; title = $title; region = $r; fps_target = $fps; frames = $n; ms = $dur; windows = @(foreach ($w in (Wins)) { , @($w[0], $w[1], $w[2], $w[3]) }); error = $err }
  $meta | ConvertTo-Json -Depth 5 | Set-Content -Encoding UTF8 (Join-Path $dir 'meta.json')
  Log ("场景 {0} 录了 {1} 帧 / {2} 毫秒（{3:n1} 帧/秒）" -f $id, $n, $dur, ($n * 1000.0 / [Math]::Max(1, $dur)))
}
function M([string]$s) { $rec.Mark($s) }

# ── 准备：壁纸（填充，和原型的 cover 一样）、最小化别的窗口、假模型、要删的测试文件 ──
if ($Wallpaper) {
  $w = (Resolve-Path $Wallpaper).Path
  Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name WallpaperStyle -Value '10'
  Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name TileWallpaper -Value '0'
  Log "壁纸：$w 设置结果 $([Audit.W]::SystemParametersInfoW(0x0014, 0, $w, 3))"
  Start-Sleep -Seconds 2
}
# 云端 Windows Server 默认「调整为最佳性能」：关了「窗口内动画」（Chromium/WebView2 据此报告 prefers-reduced-motion: reduce，
# 程序的呼吸、眨眼、过渡全被压成 0.01ms）和「拖动时显示窗口内容」（拖动只画一个框）。普通 Windows 桌面默认都是开的，这里先打开再录，
# 并把原值记进日志，好判断录到的是不是用户会看到的样子。
function Spi([string]$name, [uint32]$get) { $v = 0; [void][Audit.W]::SpiGet($get, 0, [ref]$v, 0); return "$name=$v" }
Log ("视觉效果（改之前）：" + (@((Spi '窗口内动画' 0x1042), (Spi 'UI效果' 0x103E), (Spi '拖动显示内容' 0x0026)) -join ' '))
[void][Audit.W]::SpiSet(0x1043, 0, [IntPtr]1, 3)   # SPI_SETCLIENTAREAANIMATION
[void][Audit.W]::SpiSet(0x103F, 0, [IntPtr]1, 3)   # SPI_SETUIEFFECTS
[void][Audit.W]::SpiSet(0x0025, 1, [IntPtr]::Zero, 3)   # SPI_SETDRAGFULLWINDOWS
Log ("视觉效果（改之后）：" + (@((Spi '窗口内动画' 0x1042), (Spi 'UI效果' 0x103E), (Spi '拖动显示内容' 0x0026)) -join ' '))
# 云端桌面开机会弹「系统属性：页面文件」之类的提示框，挡住左半边：关掉
$dlg = [Audit.W]::CloseDialogs(); if ($dlg) { Log "关掉了提示框：$dlg" }
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 1
$work = Join-Path $env:TEMP 'fb-audit'; New-Item -ItemType Directory -Force $work | Out-Null
$delFile = Join-Path $work 'dup-copy.txt'; Set-Content -Encoding UTF8 $delFile '审计：重复的文件，假模型会要求删除它'
$py = (Get-Command python -ErrorAction SilentlyContinue).Source
if (-not $py) { $py = (Get-Command py -ErrorAction SilentlyContinue).Source }
$mock = Start-Process -FilePath $py -ArgumentList @((Join-Path $PSScriptRoot 'audit_mock_llm.py'), '8765', "`"$delFile`"") -PassThru -WindowStyle Hidden
Start-Sleep -Seconds 2
try { $null = Invoke-WebRequest -UseBasicParsing http://127.0.0.1:8765/v1/models -TimeoutSec 5; Log '假模型已启动' } catch { Note 'setup' "假模型没起来：$($_.Exception.Message)" }

$script:starts = 0
try {
  Start-App; Shot '00_第一次启动'; Reset-App
  Shot '01_小球待机'

  Scene 's01_待机呼吸' '待机：呼吸、漂浮、眨眼' 'orb' 30 3000 { MoveTo 120 700 }

  Scene 's02_悬停眼睛跟随' '指针绕球一圈再移到球上：眼睛跟随、高光视差、好奇' 'orb' 30 1200 {
    MoveTo ($BX - 150) $BY; M 'circle'
    for ($i = 0; $i -le 60; $i++) { $a = [Math]::PI * 2 * $i / 60 + [Math]::PI; MoveTo ([int]($BX + 140 * [Math]::Cos($a))) ([int]($BY + 140 * [Math]::Sin($a))); Start-Sleep -Milliseconds 30 }
    M 'onto'; Glide ($BX - 140) $BY $BX $BY 400
  }
  MoveTo 120 700; Start-Sleep -Milliseconds 800

  if ($Only -and ($Only.Split(',') -contains 'cpu')) {
    # 小球收起、醒着、光标在远处不动：整棵进程树 30 秒（和 #81 同法，那边是 10 秒一段）。量两次
    Ensure-Collapsed; MoveTo 120 700; Start-Sleep -Seconds 3
    CpuPhase '待机·光标在远处不动' 30000 { MoveTo 120 700 }
    CpuPhase '待机·光标在远处不动（第二次）' 30000 { MoveTo 120 700 }
    $script:cpu | ConvertTo-Json -Depth 3 | Set-Content -Encoding UTF8 (Join-Path $Out 'cpu.json')
  }

  Scene 's03_点击展开' '点击：poke 压扁 + 球拉成胶囊 + 卡片' 'wide' 25 1800 { MoveTo $BX $BY; Start-Sleep -Milliseconds 100; M 'click'; LDown; Start-Sleep -Milliseconds 90; LUp; M 'up' }
  Scene 's04_收起倒放' 'Esc 收起：胶囊倒放回球' 'wide' 25 1400 { M 'esc'; Esc }
  Ensure-Collapsed; MoveTo 120 700; Start-Sleep -Milliseconds 600

  Scene 's05_拖动拉伸落定' '拖动：甩动拉伸、松手落定晃动' 'drag' 30 1500 {
    MoveTo $BX $BY; Start-Sleep -Milliseconds 150; M 'down'; LDown; Start-Sleep -Milliseconds 60
    Glide $BX $BY 700 400 300; M 'fling'
    Glide 700 400 780 330 150; Glide 780 330 720 380 150
    Start-Sleep -Milliseconds 120; M 'release'; LUp
  }
  Start-Sleep -Milliseconds 800
  $b = Ball; if (-not $b) { $b = @(720, 380) }; Log "拖动后小球 $($b[0]),$($b[1])"
  Scene 's06_贴边吸附' '拖到右边缘松手：吸附、压平、平边贴住屏幕' 'drag' 30 1500 {
    MoveTo $b[0] $b[1]; Start-Sleep -Milliseconds 150; M 'down'; LDown; Start-Sleep -Milliseconds 60
    Glide $b[0] $b[1] ($SW - 8) $b[1] 450; Start-Sleep -Milliseconds 100; M 'release'; LUp
  }
  Start-Sleep -Milliseconds 800
  $b = Ball; if (-not $b) { $b = @(($SW - 20), 380) }; Log "贴边后小球 $($b[0]),$($b[1])"
  Scene 's07_悬停剥离' '指针移到贴边的球上：剥离滑出；移开：贴回' 'orb' 30 1300 {
    MoveTo ($SW - 200) $b[1]; Start-Sleep -Milliseconds 300; M 'onto'; Glide ($SW - 200) $b[1] ($SW - 12) $b[1] 300
    Start-Sleep -Milliseconds 1500; M 'leave'; Glide ($SW - 12) $b[1] ($SW - 220) $b[1] 300
  }
  Reset-App

  Scene 's08_右键菜单' '右键：玻璃菜单弹出，眼睛瞥向菜单' 'wide' 25 1600 { M 'rclick'; RClick $BX $BY }
  Esc; Start-Sleep -Milliseconds 600; Ensure-Collapsed

  Scene 's09_长按说话' '长按 2.5 秒：按住说话（云端没有麦克风）' 'wide' 25 1500 {
    MoveTo $BX $BY; Start-Sleep -Milliseconds 150; M 'down'; LDown; Start-Sleep -Milliseconds 2500; M 'up'; LUp
  }
  Start-Sleep -Seconds 3; Ensure-Collapsed

  if (Want 's10') {
    # 拖文件：另开一个小窗口，从它上面用 OLE 拖出一个真文件，鼠标真的拖到小球上松开
    $drag = Join-Path $work 'drag-source.ps1'
    $file = Join-Path $work '季度复盘.txt'; Set-Content -Encoding UTF8 $file 'Q3 复盘要点'
    @"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
`$f = New-Object System.Windows.Forms.Form
`$f.Text = 'drag-source'; `$f.FormBorderStyle = 'FixedToolWindow'; `$f.TopMost = `$true; `$f.StartPosition = 'Manual'
`$f.Location = New-Object System.Drawing.Point(40, 560); `$f.Size = New-Object System.Drawing.Size(220, 120)
`$l = New-Object System.Windows.Forms.Label; `$l.Text = '季度复盘.txt'; `$l.Dock = 'Fill'; `$l.TextAlign = 'MiddleCenter'
`$l.Font = New-Object System.Drawing.Font('Microsoft YaHei', 12)
`$l.Add_MouseDown({ `$d = New-Object System.Windows.Forms.DataObject; `$c = New-Object System.Collections.Specialized.StringCollection; [void]`$c.Add('$file'); `$d.SetFileDropList(`$c); [void]`$l.DoDragDrop(`$d, 'Copy') })
`$f.Controls.Add(`$l); [void]`$f.ShowDialog()
"@ | Set-Content -Encoding UTF8 $drag
    $dp = Start-Process powershell -ArgumentList @('-STA', '-NoProfile', '-WindowStyle', 'Hidden', '-File', "`"$drag`"") -PassThru
    Start-Sleep -Seconds 3
    $dw = [Audit.W]::WindowsOf([uint32]$dp.Id)
    if ($dw.Count -gt 0) {
      $sx = $dw[0][0] + [int]($dw[0][2] / 2); $sy = $dw[0][1] + [int]($dw[0][3] / 2) + 10
      Log "拖文件的来源窗口 $($dw[0][0]),$($dw[0][1]) $($dw[0][2])x$($dw[0][3])"
      Scene 's10_拖文件吞一口' '从别的窗口拖一个文件到小球上：变大、看文件、吞一口' 'full' 20 3500 {
        MoveTo $sx $sy; Start-Sleep -Milliseconds 300; M 'down'; LDown; Start-Sleep -Milliseconds 100
        Glide $sx $sy ($sx + 20) ($sy - 20) 150   # 拖出阈值，OLE 开始拖
        Glide ($sx + 20) ($sy - 20) ($BX - 60) ($BY + 40) 900; M 'near'
        Glide ($BX - 60) ($BY + 40) $BX $BY 300; M 'over'; Start-Sleep -Milliseconds 700
        M 'drop'; LUp
      }
      # 对照：同一个辅助窗口把同一个文件拖进记事本。记事本打开了它 = 辅助窗口的拖放是好的，小球没接住就是程序的问题
      Ensure-Collapsed
      $np = Start-Process notepad -PassThru; Start-Sleep -Seconds 2
      $nw = [Audit.W]::WindowsOf([uint32]$np.Id)
      if ($nw.Count -gt 0) {
        [void][Audit.W]::MoveWindow([IntPtr]$nw[0][4], 360, 80, 480, 320, $true); Start-Sleep -Milliseconds 500
        MoveTo $sx $sy; Start-Sleep -Milliseconds 300; LDown; Start-Sleep -Milliseconds 100
        Glide $sx $sy ($sx + 20) ($sy - 20) 150; Glide ($sx + 20) ($sy - 20) 600 240 900; Start-Sleep -Milliseconds 700
        Shot 's10_对照_拖到记事本_松手前'; LUp; Start-Sleep -Seconds 2; Shot 's10_对照_拖到记事本_松手后'
        $np.Refresh(); Log "对照：记事本标题「$($np.MainWindowTitle)」（含 季度复盘 = 辅助窗口拖放正常）"
      }
      Stop-Process -Id $np.Id -Force -ErrorAction SilentlyContinue
    } else { Note 's10' '拖文件用的辅助窗口没出现，跳过' }
    Stop-Process -Id $dp.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2; Ensure-Collapsed
    Reset-App
  }

  if (Want 's30') {
    # 点击穿透：小球窗口是一直保持最大尺寸的「舞台」，小球四周大块透明（src-tauri/src/stage.rs）。
    # 在透明的地方后面放一个普通窗口，看系统把这一点交给谁（WindowFromPoint）、真点一下它收不收得到（写进 behind-clicks.txt）
    $hp = Join-Path $work 'behind.ps1'; $hl = Join-Path $work 'behind-clicks.txt'; Remove-Item $hl -ErrorAction SilentlyContinue
    @"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
`$f = New-Object System.Windows.Forms.Form
`$f.Text = 'behind'; `$f.FormBorderStyle = 'FixedToolWindow'; `$f.StartPosition = 'Manual'; `$f.BackColor = [System.Drawing.Color]::FromArgb(60, 140, 90)
`$f.Location = New-Object System.Drawing.Point(500, 290); `$f.Size = New-Object System.Drawing.Size(200, 160)
`$f.Add_MouseDown({ param(`$s, `$e) Add-Content -Encoding UTF8 '$hl' ('click ' + `$e.X + ',' + `$e.Y) })
[void]`$f.ShowDialog()
"@ | Set-Content -Encoding UTF8 $hp
    $bp = Start-Process powershell -ArgumentList @('-STA', '-NoProfile', '-WindowStyle', 'Hidden', '-File', "`"$hp`"") -PassThru
    Start-Sleep -Seconds 3
    $bw = [Audit.W]::WindowsOf([uint32]$bp.Id)
    if ($bw.Count -gt 0) {
      $mr = MainRect
      Log "点击穿透：辅助窗口 $($bw[0][0]),$($bw[0][1]) $($bw[0][2])x$($bw[0][3])；小球窗口区域 $($mr[0]),$($mr[1]) $($mr[2])x$($mr[3])，真窗口 $($mr[5])x$($mr[6])"
      function Probe([string]$when, [int]$x, [int]$y, [string]$want) {
        $w = [Audit.W]::Who($x, $y); $pid0 = [int]($w.Split('|')[0])
        $who = if ($pid0 -eq $script:appPid) { '小球窗口' } elseif ($pid0 -eq $bp.Id) { '辅助窗口' } else { "别的（$w）" }
        Log ("点击穿透 {0} ({1},{2})：系统交给 {3}，应为 {4} → {5}" -f $when, $x, $y, $who, $want, $(if ($who -eq $want) { '对' } else { '不对' }))
      }
      function Clicks { if (Test-Path $hl) { return @(Get-Content $hl).Count } else { return 0 } }
      Scene 's30_点击穿透' '小球四周透明的地方：点到后面的窗口' 'wide' 10 800 {
        MoveTo 120 700; Start-Sleep -Milliseconds 300
        Probe '收起' 600 370 '辅助窗口'; Probe '收起·小球上' $BX $BY '小球窗口'
        M 'click-behind'; $c0 = Clicks; Click 600 370; Start-Sleep -Milliseconds 600
        Log "点击穿透 收起：点 (600,370) 后辅助窗口收到 $((Clicks) - $c0) 次点击（应为 1）"
        M 'expand'; Click $BX $BY; Start-Sleep -Milliseconds 1500
        $mr = MainRect; Log "点击穿透 展开后小球窗口区域 $($mr[0]),$($mr[1]) $($mr[2])x$($mr[3])"
        Probe '展开·卡片外' 560 370 '辅助窗口'; Probe '展开·卡片里' 700 200 '小球窗口'
        M 'click-behind-open'; $c0 = Clicks; Click 560 370; Start-Sleep -Milliseconds 1500
        Log "点击穿透 展开：点卡片外 (560,370) 后辅助窗口收到 $((Clicks) - $c0) 次点击（应为 1）"
        Ensure-Collapsed; Start-Sleep -Milliseconds 800
        $mr = MainRect; Log "点击穿透 收起后小球窗口区域 $($mr[0]),$($mr[1]) $($mr[2])x$($mr[3])"
        Probe '再收起' 600 370 '辅助窗口'
        $c0 = Clicks; Click 600 370; Start-Sleep -Milliseconds 600
        Log "点击穿透 再收起：点 (600,370) 后辅助窗口收到 $((Clicks) - $c0) 次点击（应为 1）"
      }
    } else { Note 's30' '点击穿透的辅助窗口没出现，跳过' }
    Stop-Process -Id $bp.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 800; Ensure-Collapsed
  }

  Scene 's11_睡眠与唤醒' '右键 → 睡眠；再把指针移到球上唤醒' 'orb' 30 1500 {
    RClick $BX $BY; Start-Sleep -Milliseconds 900
    for ($k = 0; $k -lt 10; $k++) { Key 0x28 }   # ↓ 10 次 = 第 10 项「睡眠」
    M 'sleep'; Key 0x0D; MoveTo 120 700; Start-Sleep -Milliseconds 3000
    M 'wake'; Glide 120 700 $BX $BY 600
  }
  MoveTo 120 700; Start-Sleep -Milliseconds 800; Ensure-Collapsed

  # ── 需要后端的状态：假模型按关键词回 ──
  function AskQ([string]$q) { Click $BX $BY; Start-Sleep -Milliseconds 1400; TypeText $q; Start-Sleep -Milliseconds 300; Key 0x0D }
  Scene 's12_对话卡片回答' '展开后提问：卡片里流式回答' 'wide' 25 3500 { AskQ 'hello'; M 'sent' }
  Ensure-Collapsed; Start-Sleep -Milliseconds 800

  # 收起用 Alt+Space（唤起/收起快捷键）：程序里 Esc 在生成中是「停止」，不是收起（window-glass.js keydown）
  function Fold { TypeText '% '; Start-Sleep -Milliseconds 150; MoveTo 120 700; if (-not (Ball)) { Start-Sleep -Milliseconds 600 } }
  Scene 's13_思考到完成' '提问后收起：思考（等首字）→ 吐字 → 完成 hop' 'orb' 30 6500 { AskQ 'slow please'; M 'sent'; Start-Sleep -Milliseconds 300; M 'collapsed'; Fold }
  Ensure-Collapsed; Start-Sleep -Milliseconds 1000

  Scene 's14_出错' '模型返回 500：出错表情' 'orb' 30 4500 { AskQ 'fail please'; M 'sent'; Start-Sleep -Milliseconds 400; M 'collapsed'; Fold }
  Ensure-Collapsed; Start-Sleep -Milliseconds 2000

  Scene 's15_等确认_卡片' '要删文件：确认卡' 'wide' 25 3000 { AskQ 'delete the dup file'; M 'sent' }
  Shot 's15_确认卡'
  Scene 's15b_等确认_小球' '确认卡没处理就收起：小球「等你」+「!」' 'orb' 30 3000 { M 'esc'; Fold }
  Reset-App

  Scene 's16_多Agent卡' '多 Agent：主控分给研究员和写手' 'wide' 25 4500 { AskQ 'team report please'; M 'sent' }
  Shot 's16_多Agent卡'
  Scene 's16b_工作与进度环' '多 Agent 跑着时收起：工作中、进度环、完成' 'orb' 30 9000 { M 'esc'; Fold }
  Reset-App

  Scene 's17_悬停入口' '指针停在球上：弹出快捷小泡' 'wide' 25 2500 { MoveTo ($BX - 200) $BY; Start-Sleep -Milliseconds 200; M 'onto'; Glide ($BX - 200) $BY $BX $BY 300 }
  MoveTo 120 700; Start-Sleep -Milliseconds 1200; Ensure-Collapsed

  Scene 's18_截屏提问' 'Alt+S：截屏选区' 'full' 12 2500 { MoveTo 300 300; M 'key'; TypeText '%s' }
  Shot 's18_截屏提问'
  Reset-App   # 截图留在输入框里，Esc 收不干净：重启，让共享弧在收起的小球上看

  if (Want 's19') {
    TypeText '%+s'; Start-Sleep -Seconds 2; Shot 's19_共享来源选择'
    $sr = MainRect
    if ($sr -and $sr[2] -ge 300) {
      $scale = $sr[2] / 364.0
      Scene 's19_共享屏幕弧' '选「整个屏幕」开始共享：收起后球外的共享弧' 'orb' 30 3500 { M 'pick'; Click ($sr[0] + [int](102 * $scale)) ($sr[1] + [int](199 * $scale)); Start-Sleep -Milliseconds 600; M 'fold'; Fold }
      Shot 's19_共享中'
    } else { Note 's19' '共享来源选择器没有展开，跳过' }
    TypeText '%+s'; Start-Sleep -Milliseconds 400; Reset-App
  }

  Scene 's20_定时任务' '右键 → 定时任务' 'wide' 25 2500 { RClick $BX $BY; Start-Sleep -Milliseconds 900; for ($k = 0; $k -lt 8; $k++) { Key 0x28 }; M 'enter'; Key 0x0D }
  Shot 's20_定时任务'
  Esc; Start-Sleep -Milliseconds 700; Ensure-Collapsed

  Scene 's21_交给终端' '右键 → 交给终端' 'wide' 25 3000 { RClick $BX $BY; Start-Sleep -Milliseconds 900; for ($k = 0; $k -lt 7; $k++) { Key 0x28 }; M 'enter'; Key 0x0D }
  Shot 's21_交给终端'
  Esc; Start-Sleep -Milliseconds 700; Esc; Start-Sleep -Milliseconds 500; Ensure-Collapsed

  if (Want 's22') {
    $txt = Join-Path $work '划词测试.txt'
    Set-Content -Encoding UTF8 $txt "FloatBall selection test`r`n悬浮球划词测试：双击选中一个词"
    $np = Start-Process notepad.exe -ArgumentList "`"$txt`"" -PassThru
    Start-Sleep -Seconds 3
    $nh = [Audit.W]::MainWindowOf([uint32]$np.Id)
    if ($nh -eq [IntPtr]::Zero) { $nh = (Get-Process -Id $np.Id).MainWindowHandle }
    if ($nh -ne [IntPtr]::Zero) {
      [void][Audit.W]::MoveWindow($nh, 120, 120, 560, 300, $true)
      [void][Audit.W]::SetForegroundWindow($nh); Start-Sleep -Milliseconds 600
      $REG['sel'] = @(100, 100, 640, 360)
      Scene 's22_划词工具栏' '记事本里双击选中一个词：划词工具栏' 'sel' 25 1800 {
        MoveTo 160 182; Start-Sleep -Milliseconds 200; M 'dbl'
        for ($k = 0; $k -lt 2; $k++) { LDown; Start-Sleep -Milliseconds 90; LUp; Start-Sleep -Milliseconds 110 }
      }
      Shot 's22_划词工具栏'
    } else { Note 's22' '记事本窗口没找到' }
    Stop-Process -Id $np.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 1; Ensure-Collapsed
  }

  if (Want 's23') {
    Scene 's23_设置窗口打开' '打开设置窗口' 'full' 15 2500 { M 'open'; Start-Process -FilePath $ExeFull -ArgumentList '--settings' }
    Start-Sleep -Seconds 3
    $sr = MainRect
    if ($sr -and $sr[2] -gt 300) {
      Shot 's23_设置_0'
      $tabs = '模型', 'Agents', '权限', '外观', '快捷键', '划词', '语音', '通用'
      for ($i = 0; $i -lt $tabs.Count; $i++) {
        Click ($sr[0] + 48) ($sr[1] + 73 + 36 * $i); Start-Sleep -Milliseconds 900
        Shot ('s23_设置_{0}_{1}' -f ($i + 1), $tabs[$i])
      }
      Click ($sr[0] + $sr[2] - 41) ($sr[1] + 31); Start-Sleep -Milliseconds 800
    } else { Note 's23' '设置窗口没出现' }
  }
} catch {
  Write-Host "::error::审计脚本出错：$($_.Exception.Message)"
  Write-Host $_.InvocationInfo.PositionMessage
  Write-Host $_.ScriptStackTrace
  Shot 'zz_出错时'
} finally {
  if ($rec) { try { $rec.Stop() } catch { } }
  Stop-App
  if ($mock -and -not $mock.HasExited) { Stop-Process -Id $mock.Id -Force -ErrorAction SilentlyContinue }
}

# 日志：程序的 floatball.log、假模型收到的请求
$logs = Get-ChildItem $ExeDir, $env:LOCALAPPDATA, $env:APPDATA -Recurse -Filter floatball.log -ErrorAction SilentlyContinue | Where-Object { $_.FullName -notmatch 'fblog-' }
$n = 0
foreach ($f in $logs) { $n++; Copy-Item $f.FullName (Join-Path $Out "floatball-$n.log"); Log "日志 $($f.FullName)"; Get-Content $f.FullName -Encoding UTF8 | ForEach-Object { Write-Host "LOG $_" } }
$ml = Join-Path $Root 'audit_mock_llm.log'
if (Test-Path $ml) { Copy-Item $ml (Join-Path $Out 'audit_mock_llm.log') }
foreach ($f in (CfgFiles)) { if (Test-Path $f) { Copy-Item $f (Join-Path $Out ("config-" + (Split-Path (Split-Path $f) -Leaf) + ".json")) } }

$ErrorActionPreference = 'Continue'
# 有 ffmpeg 就把每个场景的帧做成 mp4 和 gif（按实际平均帧率）
$ff = (Get-Command ffmpeg -ErrorAction SilentlyContinue).Source
foreach ($d in (Get-ChildItem $Out -Directory | Where-Object { $_.Name -match '^s\d' })) {
  $m = Get-Content (Join-Path $d.FullName 'meta.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  if (-not $ff -or $m.frames -lt 2) { continue }
  $fps = [Math]::Round($m.frames * 1000.0 / [Math]::Max(1, $m.ms), 2)
  & $ff -hide_banner -loglevel error -y -framerate $fps -i (Join-Path $d.FullName 'f_%04d.jpg') -pix_fmt yuv420p -vf 'pad=ceil(iw/2)*2:ceil(ih/2)*2' (Join-Path $Out "$($d.Name).mp4")
  & $ff -hide_banner -loglevel error -y -framerate $fps -i (Join-Path $d.FullName 'f_%04d.jpg') -vf 'fps=15,scale=iw/2:-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse' (Join-Path $Out "$($d.Name).gif")
}
$script:notes | ConvertTo-Json -Depth 4 | Set-Content -Encoding UTF8 (Join-Path $Out 'notes.json')
Write-Host "审计录制完成：$Out"
