# 在真实的 Windows 桌面上录一段拖动小球：按下 → 快速拖约 400 像素 → 松手，同时连续截下小球周围（约 30 帧/秒，共约 2 秒）。
# 看的是界面自动测试看不到的东西：真窗口跟着光标走时有没有速度拉伸、松手后的落定晃动、有没有被窗口边裁掉、有没有闪。
# 只录、不判断：帧和每帧的光标 / 窗口位置（frames.csv）在构建产物「拖动动效-windows」里，由人来看。
# 用法：pwsh -File tools\record-drag-windows.ps1 -Exe <floatball.exe> -Out <输出目录> [-Wallpaper <图片>]
param(
  [Parameter(Mandatory = $true)][string]$Exe,
  [Parameter(Mandatory = $true)][string]$Out,
  [string]$Wallpaper
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
# PowerShell 7：Bitmap / Graphics 在 System.Drawing.Common 里，不在默认引用里，按它实际加载的位置引用
Add-Type -ReferencedAssemblies ([System.Drawing.Bitmap].Assembly.Location) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;

public static class DragRec {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfoW(uint action, uint param, string value, uint flags);
  [DllImport("winmm.dll")] public static extern uint timeBeginPeriod(uint ms);
  [DllImport("winmm.dll")] public static extern uint timeEndPeriod(uint ms);

  // 这个进程里面积最大的可见窗口（收起时就是小球窗口）
  public static IntPtr MainWindowOf(uint pid) {
    IntPtr best = IntPtr.Zero; long bestArea = 0;
    EnumWindows(delegate (IntPtr h, IntPtr l) {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) {
        RECT r; GetWindowRect(h, out r);
        long a = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
        if (a > bestArea) { bestArea = a; best = h; }
      }
      return true;
    }, IntPtr.Zero);
    return best;
  }

  static void Down() { mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); }
  static void Up() { mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); }

  // 从 (x0,y0) 按下，n 步匀速挪 (dx,dy)，每步 stepMs 毫秒，最后一步后马上松开（甩出去）
  public static void Drag(int x0, int y0, int dx, int dy, int n, int stepMs, int holdMs) {
    timeBeginPeriod(1);
    try {
      SetCursorPos(x0, y0); Thread.Sleep(60);
      Down(); Thread.Sleep(80);
      var sw = Stopwatch.StartNew();
      for (int i = 1; i <= n; i++) {
        SetCursorPos(x0 + dx * i / n, y0 + dy * i / n);
        while (sw.ElapsedMilliseconds < (long)i * stepMs) Thread.Sleep(1);
      }
      if (holdMs > 0) Thread.Sleep(holdMs);
      Up();
    } finally { timeEndPeriod(1); }
  }

  // 一边拖一边录：区域 (x,y,w,h)（物理像素），约 fps 帧/秒，录 ms 毫秒；每帧记下光标和小球窗口的位置
  public static int Record(string dir, int x, int y, int w, int h, int fps, int ms, uint pid,
                           int x0, int y0, int dx, int dy, int n, int stepMs, int startDragAt) {
    timeBeginPeriod(1);
    var frames = new List<Bitmap>();
    var meta = new List<string>();
    var sw = Stopwatch.StartNew();
    var drag = new Thread(() => { Thread.Sleep(startDragAt); Drag(x0, y0, dx, dy, n, stepMs, 0); });
    drag.Start();
    IntPtr hwnd = MainWindowOf(pid);
    int k = 0;
    try {
      while (sw.ElapsedMilliseconds < ms) {
        long t = sw.ElapsedMilliseconds;
        var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bmp)) g.CopyFromScreen(x, y, 0, 0, new Size(w, h));
        POINT c; GetCursorPos(out c);
        RECT r; GetWindowRect(hwnd, out r);
        frames.Add(bmp);
        meta.Add(string.Format("{0},{1},{2},{3},{4},{5},{6},{7}", k, t, c.X, c.Y, r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top));
        k++;
        long next = (long)k * 1000 / fps;
        while (sw.ElapsedMilliseconds < next) Thread.Sleep(1);
      }
    } finally { timeEndPeriod(1); }
    drag.Join();
    for (int i = 0; i < frames.Count; i++) {
      frames[i].Save(Path.Combine(dir, string.Format("f{0:d3}.png", i)), ImageFormat.Png);
      frames[i].Dispose();
    }
    meta.Insert(0, "frame,ms,cursor_x,cursor_y,win_x,win_y,win_w,win_h");
    File.WriteAllLines(Path.Combine(dir, "frames.csv"), meta);
    return frames.Count;
  }
}
'@
[void][DragRec]::SetProcessDPIAware()
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
Write-Host "屏幕 $($screen.Width)x$($screen.Height)"

function WinRect {
  $h = [DragRec]::MainWindowOf([uint32]$script:appPid)
  if ($h -eq [IntPtr]::Zero) { return $null }
  $r = New-Object DragRec+RECT
  [void][DragRec]::GetWindowRect($h, [ref]$r)
  return $r
}
function Shot([string]$name) {
  $bmp = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($screen.Left, $screen.Top, 0, 0, $bmp.Size)
  $g.Dispose()
  $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

if ($Wallpaper) {
  $w = (Resolve-Path $Wallpaper).Path
  Write-Host "壁纸：$w 设置结果 $([DragRec]::SystemParametersInfoW(0x0014, 0, $w, 3))"
  Start-Sleep -Seconds 2
}
Get-Process -Name floatball -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 1

$p = Start-Process -FilePath $Exe -PassThru -RedirectStandardError (Join-Path $Out 'floatball-stderr.txt') -RedirectStandardOutput (Join-Path $Out 'floatball-stdout.txt')
$script:appPid = $p.Id
try {
  $r = $null
  for ($i = 0; $i -lt 40 -and -not $r; $i++) { Start-Sleep -Milliseconds 500; $r = WinRect }
  if (-not $r) { Shot '00_没有窗口'; throw '等了 20 秒，悬浮球的窗口没有出现' }
  Start-Sleep -Seconds 4
  $r = WinRect
  Write-Host "启动后窗口 x=$($r.Left) y=$($r.Top) 宽=$($r.Right - $r.Left) 高=$($r.Bottom - $r.Top)"

  # 先慢慢把小球拖到屏幕中间偏左（离开贴边位置），停稳后把光标挪开，免得弹出悬停菜单
  $cx = [int](($r.Left + $r.Right) / 2); $cy = [int](($r.Top + $r.Bottom) / 2)
  $tx = [int]($screen.Width * 0.3); $ty = [int]($screen.Height * 0.45)
  [DragRec]::Drag($cx, $cy, $tx - $cx, $ty - $cy, 60, 16, 200)
  [void][DragRec]::SetCursorPos(20, 20)
  Start-Sleep -Milliseconds 1800
  $r = WinRect
  $ww = $r.Right - $r.Left; $wh = $r.Bottom - $r.Top
  Write-Host "挪到中间后窗口 x=$($r.Left) y=$($r.Top) 宽=$ww 高=$wh"
  Shot '00_录制前'

  # 录：区域 = 起点左边 80 到终点右边 80、上下各多 70；第 200ms 按下，约 260ms 内向右甩 400 像素后马上松手
  $cx = [int](($r.Left + $r.Right) / 2); $cy = [int](($r.Top + $r.Bottom) / 2)
  $dist = 400
  $rx = $r.Left - 80; $ry = $r.Top - 70
  $rw = $ww + $dist + 160; $rh = $wh + 140
  $n = [DragRec]::Record($Out, $rx, $ry, $rw, $rh, 30, 2200, [uint32]$p.Id, $cx, $cy, $dist, 0, 20, 13, 200)
  Write-Host "录了 $n 帧（区域 x=$rx y=$ry 宽=$rw 高=$rh），每帧的光标和窗口位置在 frames.csv"
  Start-Sleep -Milliseconds 800
  $r = WinRect
  Write-Host "松手后窗口 x=$($r.Left) y=$($r.Top) 宽=$($r.Right - $r.Left) 高=$($r.Bottom - $r.Top)"
  Shot '99_录制后'

  # 有 ffmpeg 就顺手拼成 mp4 / gif（没有也不要紧，产物里的 png 帧就够看）
  $ff = Get-Command ffmpeg -ErrorAction SilentlyContinue
  if ($ff) {
    & ffmpeg -loglevel error -y -framerate 30 -i (Join-Path $Out 'f%03d.png') -pix_fmt yuv420p -vf 'pad=ceil(iw/2)*2:ceil(ih/2)*2' (Join-Path $Out 'drag.mp4')
    & ffmpeg -loglevel error -y -framerate 30 -i (Join-Path $Out 'f%03d.png') -vf 'split[a][b];[a]palettegen[p];[b][p]paletteuse' (Join-Path $Out 'drag.gif')
    Write-Host "已拼成 drag.mp4 / drag.gif"
  } else { Write-Host "没有 ffmpeg：只留 png 帧" }
} finally {
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  Get-Process -Name floatball -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}
$logs = Get-ChildItem (Split-Path (Resolve-Path $Exe)), $env:LOCALAPPDATA, $env:APPDATA -Recurse -Filter floatball.log -ErrorAction SilentlyContinue | Where-Object { $_.FullName -notmatch 'fblog-' }
foreach ($f in $logs) { Get-Content $f.FullName -Tail 40 | ForEach-Object { Write-Host "LOG $_" } }
