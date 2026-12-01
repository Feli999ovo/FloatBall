# 在真实的 Windows 桌面上录两段拖动小球，同时连续截下小球周围（约 30 帧/秒）：
# 一、按下 → 快速拖约 400 像素 → 松手（约 2 秒）；二、拖到屏幕左边贴边 → 光标移上去 → 移开（约 3 秒，帧在 dock/ 里）。
# 看的是界面自动测试看不到的东西：真窗口跟着光标走时有没有速度拉伸、松手后的落定晃动、贴边的平边、悬停滑出和移开后缩回、有没有闪。
# 只录、不判断：帧和每帧的光标 / 窗口位置（frames.csv）在构建产物「拖动动效-windows」里，由人来看。
# 用法：pwsh -File tools\record-drag-windows.ps1 -Exe <floatball.exe> -Out <输出目录> [-Wallpaper <图片>]
param(
  [Parameter(Mandatory = $true)][string]$Exe,
  [Parameter(Mandatory = $true)][string]$Out,
  [string]$Wallpaper
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
# C# 里只用 Win32 调用（GDI 截屏、光标），不引用 System.Drawing：PowerShell 7 各版本里它的引用集不一样，编译容易失败。
# 帧先以 BGRA 字节存在内存里，录完再由 PowerShell 存成 png。拖动和截屏在同一个循环里按时间交替做，不开线程。
Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;

public static class DragRec {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct BITMAPINFOHEADER {
    public uint biSize; public int biWidth, biHeight; public ushort biPlanes, biBitCount;
    public uint biCompression, biSizeImage; public int biXPelsPerMeter, biYPelsPerMeter; public uint biClrUsed, biClrImportant;
  }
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
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr hwnd);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr hwnd, IntPtr hdc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr hdc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleBitmap(IntPtr hdc, int w, int h);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr hdc, IntPtr obj);
  [DllImport("gdi32.dll")] static extern bool BitBlt(IntPtr dst, int x, int y, int w, int h, IntPtr src, int sx, int sy, uint rop);
  [DllImport("gdi32.dll")] static extern int GetDIBits(IntPtr hdc, IntPtr bmp, uint start, uint lines, byte[] bits, ref BITMAPINFOHEADER bi, uint usage);
  [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr obj);
  [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr hdc);
  [DllImport("kernel32.dll")] static extern void Sleep(uint ms);
  [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] static extern bool SpiGet(uint action, uint param, ref int value, uint flags);
  [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW")] static extern bool SpiSet(uint action, uint param, IntPtr value, uint flags);
  // 「在 Windows 中显示动画」（SPI_GETCLIENTAREAANIMATION）：关着时 WebView2 报 prefers-reduced-motion: reduce，小球不拉伸不晃
  public static int ClientAnim() { int v = -1; SpiGet(0x1042, 0, ref v, 0); return v; }
  public static bool SetClientAnim(bool on) { return SpiSet(0x1043, 0, (IntPtr)(on ? 1 : 0), 3); }
  [DllImport("winmm.dll")] static extern uint timeBeginPeriod(uint ms);
  [DllImport("winmm.dll")] static extern uint timeEndPeriod(uint ms);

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

  // 从 (x0,y0) 按下，n 步匀速挪 (dx,dy)，每步 stepMs 毫秒，停 holdMs 后松开
  public static void Drag(int x0, int y0, int dx, int dy, int n, int stepMs, int holdMs) {
    timeBeginPeriod(1);
    try {
      SetCursorPos(x0, y0); Sleep(60);
      Down(); Sleep(80);
      var sw = Stopwatch.StartNew();
      for (int i = 1; i <= n; i++) {
        SetCursorPos(x0 + dx * i / n, y0 + dy * i / n);
        while (sw.ElapsedMilliseconds < (long)i * stepMs) Sleep(1);
      }
      if (holdMs > 0) Sleep((uint)holdMs);
      Up();
    } finally { timeEndPeriod(1); }
  }

  public static int W, H;
  public static byte[][] Frames;
  public static string[] Meta;

  // 一边拖一边录：区域 (x,y,w,h)（物理像素），约 fps 帧/秒，录 ms 毫秒。
  // 第 downAt 毫秒在 (x0,y0) 按下，之后每 stepMs 毫秒挪一步、共 n 步走完 (dx,dy)，最后一步后马上松开（甩出去）。
  // 每帧记下时间、光标和小球窗口的位置。
  public static int Record(int x, int y, int w, int h, int fps, int ms, uint pid,
                           int x0, int y0, int dx, int dy, int n, int stepMs, int downAt) {
    W = w; H = h;
    int max = ms * fps / 1000 + 4;
    Frames = new byte[max][];
    Meta = new string[max];
    IntPtr hwnd = MainWindowOf(pid);
    IntPtr scr = GetDC(IntPtr.Zero), mem = CreateCompatibleDC(scr), bmp = CreateCompatibleBitmap(scr, w, h);
    IntPtr old = SelectObject(mem, bmp);
    var bi = new BITMAPINFOHEADER();
    bi.biSize = (uint)Marshal.SizeOf(typeof(BITMAPINFOHEADER)); bi.biWidth = w; bi.biHeight = -h; bi.biPlanes = 1; bi.biBitCount = 32;
    timeBeginPeriod(1);
    int k = 0, step = -1;   // step -1 = 还没按下；0..n = 已挪到第几步；n+1 = 已松开
    var sw = Stopwatch.StartNew();
    try {
      SetCursorPos(x0, y0);
      while (sw.ElapsedMilliseconds < ms && k < max) {
        long t = sw.ElapsedMilliseconds;
        // 鼠标：按时间推进
        if (step == -1 && t >= downAt) { Down(); step = 0; }
        while (step >= 0 && step < n && t >= downAt + 80 + (long)(step + 1) * stepMs) {
          step++;
          SetCursorPos(x0 + dx * step / n, y0 + dy * step / n);
          if (step == n) { Up(); step = n + 1; }
        }
        // 截一帧
        if (t >= (long)k * 1000 / fps) {
          BitBlt(mem, 0, 0, w, h, scr, x, y, 0x00CC0020);
          var buf = new byte[w * h * 4];
          GetDIBits(mem, bmp, 0, (uint)h, buf, ref bi, 0);
          POINT c; GetCursorPos(out c);
          RECT r; GetWindowRect(hwnd, out r);
          Frames[k] = buf;
          Meta[k] = string.Format("{0},{1},{2},{3},{4},{5},{6},{7},{8}", k, t, c.X, c.Y, r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top, step);
          k++;
        }
        Sleep(1);
      }
      if (step >= 0 && step <= n) Up();
    } finally {
      timeEndPeriod(1);
      SelectObject(mem, old); DeleteObject(bmp); DeleteDC(mem); ReleaseDC(IntPtr.Zero, scr);
    }
    return k;
  }

  // 按计划动鼠标、同时录：plan 每 4 个数一组 (毫秒, 动作, x, y)，动作 0 = 挪光标、1 = 按下、2 = 松开；
  // 每帧记下时间、光标、小球窗口的位置，以及做到了计划里的第几个动作（-1 = 还没开始）
  public static int RecordPlan(int x, int y, int w, int h, int fps, int ms, uint pid, int[] plan) {
    W = w; H = h;
    int max = ms * fps / 1000 + 4;
    Frames = new byte[max][];
    Meta = new string[max];
    IntPtr hwnd = MainWindowOf(pid);
    IntPtr scr = GetDC(IntPtr.Zero), mem = CreateCompatibleDC(scr), bmp = CreateCompatibleBitmap(scr, w, h);
    IntPtr old = SelectObject(mem, bmp);
    var bi = new BITMAPINFOHEADER();
    bi.biSize = (uint)Marshal.SizeOf(typeof(BITMAPINFOHEADER)); bi.biWidth = w; bi.biHeight = -h; bi.biPlanes = 1; bi.biBitCount = 32;
    timeBeginPeriod(1);
    int k = 0, ev = -1, n = plan.Length / 4;
    bool down = false;
    var sw = Stopwatch.StartNew();
    try {
      while (sw.ElapsedMilliseconds < ms && k < max) {
        long t = sw.ElapsedMilliseconds;
        while (ev + 1 < n && t >= plan[(ev + 1) * 4]) {
          ev++;
          int a = plan[ev * 4 + 1], px = plan[ev * 4 + 2], py = plan[ev * 4 + 3];
          if (a == 0) SetCursorPos(px, py);
          else if (a == 1) { SetCursorPos(px, py); Down(); down = true; }
          else { SetCursorPos(px, py); Up(); down = false; }
        }
        if (t >= (long)k * 1000 / fps) {
          BitBlt(mem, 0, 0, w, h, scr, x, y, 0x00CC0020);
          var buf = new byte[w * h * 4];
          GetDIBits(mem, bmp, 0, (uint)h, buf, ref bi, 0);
          POINT c; GetCursorPos(out c);
          RECT r; GetWindowRect(hwnd, out r);
          Frames[k] = buf;
          Meta[k] = string.Format("{0},{1},{2},{3},{4},{5},{6},{7},{8}", k, t, c.X, c.Y, r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top, ev);
          k++;
        }
        Sleep(1);
      }
      if (down) Up();
    } finally {
      timeEndPeriod(1);
      SelectObject(mem, old); DeleteObject(bmp); DeleteDC(mem); ReleaseDC(IntPtr.Zero, scr);
    }
    return k;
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
# 云端构建机（Windows Server）默认关着「显示动画」，网页会当成「减少动态效果」，小球按设计不拉伸不晃。
# 录之前打开它（只改这台构建机），录的才是普通用户看到的样子
$anim0 = [DragRec]::ClientAnim()
$set = [DragRec]::SetClientAnim($true)
Write-Host "系统「显示动画」：原来 $anim0，打开 $set，现在 $([DragRec]::ClientAnim())"
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 1

$p = Start-Process -FilePath $Exe -PassThru -RedirectStandardError (Join-Path $Out 'floatball-stderr.txt') -RedirectStandardOutput (Join-Path $Out 'floatball-stdout.txt')
$script:appPid = $p.Id
try {
  $r = $null
  for ($i = 0; $i -lt 40 -and -not $r; $i++) { Start-Sleep -Milliseconds 500; $r = WinRect }
  if (-not $r) { Shot '00_没有窗口'; throw '等了 20 秒，悬浮球的窗口没有出现' }
  Start-Sleep -Seconds 4
  # 启动时可能弹着提示小泡（窗口比小球大）：等它收回成只有小球那么大的方窗口，最多 15 秒
  for ($i = 0; $i -lt 30; $i++) {
    $r = WinRect
    if ($r -and ($r.Right - $r.Left) -eq ($r.Bottom - $r.Top) -and ($r.Right - $r.Left) -lt 200) { break }
    Start-Sleep -Milliseconds 500
  }
  $r = WinRect
  Write-Host "启动后窗口 x=$($r.Left) y=$($r.Top) 宽=$($r.Right - $r.Left) 高=$($r.Bottom - $r.Top)"

  # 先慢慢把小球拖到屏幕中间偏左（离开贴边位置），停稳后把光标挪开，免得弹出悬停菜单
  $cx = [int](($r.Left + $r.Right) / 2); $cy = [int](($r.Top + $r.Bottom) / 2)
  $tx = [int]($screen.Width * 0.3); $ty = [int]($screen.Height * 0.45)
  [DragRec]::Drag($cx, $cy, $tx - $cx, $ty - $cy, 60, 16, 200)
  # 松手后停一下再挪开光标：程序的拖动线程每 8ms 看一次主键，松手后马上把光标瞬移走，窗口会跟着光标的新位置挪最后一步
  Start-Sleep -Milliseconds 300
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
  $n = [DragRec]::Record($rx, $ry, $rw, $rh, 30, 2200, [uint32]$p.Id, $cx, $cy, $dist, 0, 20, 13, 200)
  Write-Host "录了 $n 帧（区域 x=$rx y=$ry 宽=$rw 高=$rh）"
  for ($i = 0; $i -lt $n; $i++) {
    $bmp = New-Object System.Drawing.Bitmap $rw, $rh, ([System.Drawing.Imaging.PixelFormat]::Format32bppRgb)
    $lk = $bmp.LockBits((New-Object System.Drawing.Rectangle 0, 0, $rw, $rh), [System.Drawing.Imaging.ImageLockMode]::WriteOnly, $bmp.PixelFormat)
    [System.Runtime.InteropServices.Marshal]::Copy([DragRec]::Frames[$i], 0, $lk.Scan0, $rw * $rh * 4)
    $bmp.UnlockBits($lk)
    $bmp.Save((Join-Path $Out ('f{0:d3}.png' -f $i)), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
  }
  # 每帧：时间（毫秒）、光标、小球窗口的位置和大小、拖动进行到第几步（-1 没按下，20 = 最后一步，21 = 已松开）
  @('frame,ms,cursor_x,cursor_y,win_x,win_y,win_w,win_h,step') + [DragRec]::Meta[0..($n - 1)] | Set-Content -Encoding utf8 (Join-Path $Out 'frames.csv')
  # 拖动采样：光标每一格真的挪了（step 变了）时窗口跟上没有，截帧和光标的时间差
  $rows = [DragRec]::Meta[0..($n - 1)] | ForEach-Object { , ($_ -split ',') }
  $mv = @($rows | Where-Object { [int]$_[8] -ge 1 -and [int]$_[8] -le 20 })
  $lag = @($mv | ForEach-Object { [int]$_[2] - [int]$_[4] })
  Write-Host "拖动中录到 $($mv.Count) 帧；光标 − 窗口左边：$($lag -join ' ')"
  Start-Sleep -Milliseconds 800
  $r = WinRect
  Write-Host "松手后窗口 x=$($r.Left) y=$($r.Top) 宽=$($r.Right - $r.Left) 高=$($r.Bottom - $r.Top)"
  Shot '99_录制后'

  # 第二段：拖到屏幕左边贴边 → 停稳（外侧压平）→ 光标移上去（滑出、恢复圆形）→ 不到悬停菜单的时间就移开（缩回贴边）
  # 按下点取小球中心（小球在窗口左上，四周留 12 像素透明边）
  $gx = $r.Left + 48; $gy = $r.Top + 48
  $ex = 58                        # 松手时光标的 x：窗口左边约在屏幕边 10 像素以内，会贴边
  $plan = New-Object System.Collections.Generic.List[int]
  $plan.AddRange([int[]](0, 0, $gx, $gy, 150, 1, $gx, $gy))
  for ($i = 1; $i -le 20; $i++) { $plan.AddRange([int[]]((230 + 15 * $i), 0, [int]($gx + ($ex - $gx) * $i / 20), $gy)) }
  $plan.AddRange([int[]](560, 2, $ex, $gy))
  $plan.AddRange([int[]](900, 0, 360, ($gy - 160)))   # 先移开（松手时光标还在球上，不移开就不算「移上去」）
  $plan.AddRange([int[]](1700, 0, 30, $gy))          # 移到贴边的球上
  $plan.AddRange([int[]](2050, 0, 360, ($gy - 160)))  # 350ms 后移开（悬停菜单要 470ms 才弹）
  $dy0 = [Math]::Max(0, $gy - 110)
  $dw = 320; $dh = 220
  $n2 = [DragRec]::RecordPlan(0, $dy0, $dw, $dh, 30, 3200, [uint32]$p.Id, $plan.ToArray())
  $dock = Join-Path $Out 'dock'
  New-Item -ItemType Directory -Force $dock | Out-Null
  Write-Host "贴边段录了 $n2 帧（区域 x=0 y=$dy0 宽=$dw 高=$dh）"
  for ($i = 0; $i -lt $n2; $i++) {
    $bmp = New-Object System.Drawing.Bitmap $dw, $dh, ([System.Drawing.Imaging.PixelFormat]::Format32bppRgb)
    $lk = $bmp.LockBits((New-Object System.Drawing.Rectangle 0, 0, $dw, $dh), [System.Drawing.Imaging.ImageLockMode]::WriteOnly, $bmp.PixelFormat)
    [System.Runtime.InteropServices.Marshal]::Copy([DragRec]::Frames[$i], 0, $lk.Scan0, $dw * $dh * 4)
    $bmp.UnlockBits($lk)
    $bmp.Save((Join-Path $dock ('d{0:d3}.png' -f $i)), [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
  }
  # ev：做到计划里第几个动作（0 挪到球上、1 按下、2–21 拖、22 松手、23 移开、24 移到贴边的球上、25 再移开）
  @('frame,ms,cursor_x,cursor_y,win_x,win_y,win_w,win_h,ev') + [DragRec]::Meta[0..($n2 - 1)] | Set-Content -Encoding utf8 (Join-Path $dock 'frames.csv')
  $r = WinRect
  Write-Host "贴边段结束窗口 x=$($r.Left) y=$($r.Top) 宽=$($r.Right - $r.Left) 高=$($r.Bottom - $r.Top)"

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
foreach ($f in $logs) { Get-Content $f.FullName -Tail 120 | ForEach-Object { Write-Host "LOG $_" } }
