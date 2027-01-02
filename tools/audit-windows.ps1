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
  [string]$Only = ''   # 只录这些场景（前缀，逗号分隔），如 s01,s02,s11,s12,cpu；cpu = 量眼睛跟随全局光标的 CPU 占用
)
$ErrorActionPreference = 'Stop'
# s32 专用驱动：只认显式 Only 别名 d1undo（内部按 s32 场景）；默认和其他过滤不会触发。
. (Join-Path $PSScriptRoot 'audit_s32_undo.ps1')
Initialize-S32UndoAlias $Only $Wallpaper $PSScriptRoot
# s34b 专用驱动：只认显式 Only 别名 d1fav（内部按 s34b 场景）；默认和其他过滤不会触发。
. (Join-Path $PSScriptRoot 'audit_s34b_fav.ps1')
Initialize-S34bFavAlias $Only $Wallpaper $PSScriptRoot
# s33 专用驱动：只认显式 Only 别名 d1slash（内部按 s33 场景）；默认和其他过滤不会触发。
. (Join-Path $PSScriptRoot 'audit_s33_slash.ps1')
Initialize-S33SlashAlias $Only $Wallpaper $PSScriptRoot
# D1 旧前缀：只处理 s31 预算和 s34 历史，不捆绑 s34b，也不混录旧场景。
$d1Keys = @('s31', 's34')
$d1Only = $Only -match '(^|,)\s*(s31|s34)(,|$)'
if ($d1Only) {
  if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'D1 仅限 GitHub 托管 Windows CI' }
  if (@($Only.Split(',') | Where-Object { $_ -cnotin $d1Keys }).Count) { throw 'D1 请单独调度 -Only s31,s34，不混录旧场景' }
  if (-not $Wallpaper -or (Resolve-Path -LiteralPath $Wallpaper).Path -ne (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\design-reference\wallpaper.jpg')).Path) { throw 'D1 必须指定同原型壁纸' }
}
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
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
  static extern uint GetLongPathNameW(string path, StringBuilder buffer, uint size);
  // D1：TEMP 可能含 8.3 短目录名。只展开自己新建的目录，不对日志里的路径做文件操作。
  public static string LongDirectory(string path) {
    var buffer = new StringBuilder(32768);
    uint n = GetLongPathNameW(path, buffer, (uint)buffer.Capacity);
    if (n == 0 || n >= buffer.Capacity) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    return buffer.ToString();
  }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetPhysicalCursorPos(out POINT p);
  [StructLayout(LayoutKind.Sequential)] public struct LASTINPUTINFO { public uint cbSize, dwTime; }
  [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LASTINPUTINFO info);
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
  // 这个进程的可见窗口（面积从大到小）：x,y,宽,高
  public static List<int[]> WindowsOf(uint pid) {
    var list = new List<int[]>();
    EnumWindows(delegate (IntPtr h, IntPtr l) {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) { RECT r; GetWindowRect(h, out r); list.Add(new int[] { r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top, (int)h }); }
      return true;
    }, IntPtr.Zero);
    list.Sort((a, b) => (b[2] * b[3]).CompareTo(a[2] * a[3]));
    return list;
  }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  // 按本次启动的 PID 查找同名窗口，包括预建后尚未显示的窗口。
  public static IntPtr NamedWindow(uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows(delegate (IntPtr h, IntPtr l) {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid) return true;
      var t = new StringBuilder(256); GetWindowTextW(h, t, 256);
      if (t.ToString() != title) return true;
      found = h; return false;
    }, IntPtr.Zero);
    return found;
  }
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
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  // 屏幕上这一点的鼠标落到哪个进程的窗口（看 SetWindowRgn 让出来的透明区是不是真的穿透到后面）
  public static IntPtr RootAt(int x, int y) {
    return GetAncestor(WindowFromPoint(new POINT { X = x, Y = y }), 2);
  }
  [DllImport("user32.dll", ExactSpelling = true)] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint msg, IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);
  [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] static extern int GetMenuStringW(IntPtr menu, uint item, StringBuilder text, int size, uint flags);
  [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint item, uint flags);
  [DllImport("user32.dll")] static extern IntPtr GetSubMenu(IntPtr menu, int item);
  [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr window, IntPtr menu, uint item, out RECT r);
  // 只读当前 FloatBall 的系统弹出菜单；按文本匹配并取真实菜单项矩形，操作仍由 D2Click 完成。
  public static int[] NativePopupItem(IntPtr popup, uint expectedPid, string name) {
    uint pid;
    if (expectedPid == 0 || popup == IntPtr.Zero || !IsWindowVisible(popup)) return null;
    GetWindowThreadProcessId(popup, out pid);
    var cls = new StringBuilder(32);
    if (pid != expectedPid || GetClassNameW(popup, cls, cls.Capacity) == 0 || cls.ToString() != "#32768") return null;
    const uint getMenuHandle = 0x01E1, byPosition = 0x0400;
    IntPtr menu;
    // MN_GETHMENU 只查询 HMENU；限制等待，不投递或执行菜单命令。
    if (SendMessageTimeoutW(popup, getMenuHandle, IntPtr.Zero, IntPtr.Zero, 3, 200, out menu) == IntPtr.Zero || menu == IntPtr.Zero) return null;
    int count = GetMenuItemCount(menu), match = -1;
    var text = new StringBuilder(128);
    for (int i = 0; i < count; i++) {
      text.Clear();
      if (GetMenuStringW(menu, (uint)i, text, text.Capacity, byPosition) == 0 || text.ToString() != name) continue;
      if (match != -1) return null;
      match = i;
    }
    if (match == -1 || GetSubMenu(menu, match) != IntPtr.Zero) return null;
    uint state = GetMenuState(menu, (uint)match, byPosition);
    const uint unavailable = 0x0800 | 0x0010 | 0x0003; // 分隔条、弹出子菜单、禁用或灰显
    RECT r;
    if (state == uint.MaxValue || (state & unavailable) != 0 || !GetMenuItemRect(IntPtr.Zero, menu, (uint)match, out r) ||
        r.Right <= r.Left || r.Bottom <= r.Top) return null;
    int x = r.Left + (r.Right - r.Left) / 2, y = r.Top + (r.Bottom - r.Top) / 2;
    return RootAt(x, y) == popup ? new int[] { x, y } : null;
  }
  // 只给 s30：上一轮 Server 2025 的 1024x768 / 48px 浅色底栏。先核对屏幕、任务栏归属和小块像素里的上尖角，不能盲点坐标。
  public static int[] VerifiedTrayChevron(IntPtr bar, int sw, int sh) {
    RECT r;
    if (sw != 1024 || sh != 768 || bar == IntPtr.Zero || !GetWindowRect(bar, out r) ||
        r.Left != 0 || r.Top != 720 || r.Right != sw || r.Bottom != sh) return null;
    int x = r.Right - 218, y = r.Top + 24;
    if (RootAt(x, y) != bar) return null;
    using (var b = new Bitmap(20, 16)) {
      using (var g = Graphics.FromImage(b)) g.CopyFromScreen(x - 10, y - 8, 0, 0, b.Size);
      return LooksLikeTrayChevron(b) ? new int[] { x, y } : null;
    }
  }
  // 逐行确认两边向外发散、正下方为空、背景浅色。不留额外截图。
  static bool LooksLikeTrayChevron(Bitmap b) {
    for (int i = 0; i < 5; i++) {
      if (b.GetPixel(2, 5 + i).GetBrightness() < .70 || b.GetPixel(17, 5 + i).GetBrightness() < .70) return false;
    }
    for (int i = 0; i < 4; i++) {
      int d = 1 + i, row = 6 + i;
      if (b.GetPixel(10 - d, row).GetBrightness() > .43 || b.GetPixel(9 + d, row).GetBrightness() > .43) return false;
    }
    return b.GetPixel(9, 8).GetBrightness() >= .70 && b.GetPixel(10, 9).GetBrightness() >= .70 &&
           b.GetPixel(10, 11).GetBrightness() >= .70;
  }
  // Server 2025 s30 录帧中的折叠窗位于箭头正上方。仅在独立的同 PID Shell 弹窗内匹配项目自有图标，排列顺序可变。
  public static int[] VerifiedTrayOverflowIcon(IntPtr bar, int sw, int sh, int arrowX, string iconPath, out IntPtr owner) {
    owner = IntPtr.Zero;
    RECT task, pop;
    if (sw != 1024 || sh != 768 || !GetWindowRect(bar, out task) || task.Left != 0 || task.Top != 720 ||
        task.Right != sw || task.Bottom != sh || Math.Abs(arrowX - (task.Right - 218)) > 8) return null;
    int cx = task.Right - 218, cy = task.Top - 37;
    var h = RootAt(cx, cy);
    uint popupPid, shellPid;
    if (h == IntPtr.Zero || h == bar || !IsWindowVisible(h) || !GetWindowRect(h, out pop)) return null;
    GetWindowThreadProcessId(h, out popupPid); GetWindowThreadProcessId(bar, out shellPid);
    if (shellPid == 0 || shellPid != popupPid || pop.Right - pop.Left > 200 || pop.Bottom - pop.Top > 100) return null;
    int left = cx - 56, top = cy - 13, width = 112, height = 26;
    if (left < pop.Left || top < pop.Top || left + width > pop.Right || top + height > pop.Bottom ||
        RootAt(left, top) != h || RootAt(left + width - 1, top + height - 1) != h) return null;
    using (var screenshot = new Bitmap(width, height))
    using (var icon = new Bitmap(iconPath)) {
      using (var g = Graphics.FromImage(screenshot)) g.CopyFromScreen(left, top, 0, 0, screenshot.Size);
      var hit = MatchTrayIcon(screenshot, icon);
      if (hit == null || RootAt(left + hit[0], top + hit[1]) != h) return null;
      owner = h;
      return new int[] { left + hit[0], top + hit[1] };
    }
  }
  static int[] MatchTrayIcon(Bitmap screenshot, Bitmap icon) {
    const int size = 16;
    var pixels = new List<int[]>();
    using (var scaled = new Bitmap(size, size)) {
      using (var g = Graphics.FromImage(scaled)) {
        g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
        g.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.Half;
        g.DrawImage(icon, new Rectangle(0, 0, size, size));
      }
      for (int y = 0; y < size; y++) for (int x = 0; x < size; x++) {
        var c = scaled.GetPixel(x, y);
        if (c.A >= 224) pixels.Add(new int[] { x, y, c.R, c.G, c.B });
      }
    }
    if (pixels.Count < 150) return null;
    int[] hit = null;
    int maxError = pixels.Count * 3 * 24; // 平均每色道误差；留缩放/压缩余量，不接受第二处候选
    for (int y = 0; y <= screenshot.Height - size; y++) for (int x = 0; x <= screenshot.Width - size; x++) {
      int sum = 0;
      foreach (var p in pixels) {
        var c = screenshot.GetPixel(x + p[0], y + p[1]);
        sum += Math.Abs(c.R - p[2]) + Math.Abs(c.G - p[3]) + Math.Abs(c.B - p[4]);
        if (sum > maxError) break;
      }
      if (sum > maxError) continue;
      if (hit != null) return null;
      hit = new int[] { x + size / 2, y + size / 2 };
    }
    return hit;
  }
  public static uint PidAt(int x, int y) {
    var h = RootAt(x, y);
    uint pid = 0; if (h != IntPtr.Zero) GetWindowThreadProcessId(h, out pid); return pid;
  }
  // s29，云桌面 100%：标题按钮 34px、间距 4px，18px SVG 三点中心距 4.875px。
  // 同一行左移两格须是新对话的「+」，防把正文省略号或壁纸当按钮。多个候选不猜。
  static bool White(Bitmap b, int x, int y) {
    Color c = b.GetPixel(x, y);
    return c.R > 145 && c.G > 145 && c.B > 145;
  }
  public static Point MoreCenter(Bitmap b) {
    Point found = Point.Empty;
    for (int y = 4; y < b.Height - 4; y++) for (int x = 80; x < b.Width - 7; x++) {
      if (!White(b,x,y) || !White(b,x-5,y) || !White(b,x+5,y) || White(b,x-2,y) || White(b,x+2,y)
          || White(b,x,y-3) || White(b,x,y+3)) continue;
      int plus = x - 76;
      if (!White(b,plus-3,y) || !White(b,plus+3,y) || !White(b,plus,y-3) || !White(b,plus,y+3)) continue;
      if (!found.IsEmpty && (Math.Abs(found.X-x) > 2 || Math.Abs(found.Y-y) > 2)) return Point.Empty;
      found = new Point(x,y);
    }
    return found;
  }
  public static IntPtr MainWindowOf(uint pid) {
    var l = WindowsOf(pid);
    return l.Count > 0 ? (IntPtr)l[0][4] : IntPtr.Zero;
  }
  [StructLayout(LayoutKind.Sequential)] struct WINDOWINFO {
    public uint size; public RECT window, client;
    public uint style, exStyle, status, borderX, borderY;
    public ushort type, version;
  }
  [DllImport("user32.dll")] static extern bool GetWindowInfo(IntPtr h, ref WINDOWINFO info);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, uint attr, out RECT r, int size);
  [DllImport("user32.dll")] static extern int GetWindowRgn(IntPtr h, IntPtr region);
  [DllImport("gdi32.dll")] static extern IntPtr CreateRectRgn(int l, int t, int r, int b);
  [DllImport("gdi32.dll")] static extern int GetRgnBox(IntPtr region, out RECT box);
  [DllImport("gdi32.dll")] static extern bool PtInRegion(IntPtr region, int x, int y);
  [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowDisplayAffinity(IntPtr h, out uint affinity);
  static readonly string[] roles = { "main", "skills", "settings" };
  static readonly string[] titles = { "悬浮球", "技能库", "悬浮球设置" };
  const string Unknown = "unknown";
  const int WhiteX = 800, WhiteY = 23;
  static string Hex(long n) { return "0x" + n.ToString("X"); }
  static string Bit(bool yes) { return yes ? "1" : "0"; }
  static string Box(RECT r) { return string.Format("{0},{1},{2},{3}", r.Left, r.Top, r.Right, r.Bottom); }
  static bool Contains(RECT r) { return WhiteX >= r.Left && WhiteX < r.Right && WhiteY >= r.Top && WhiteY < r.Bottom; }
  static readonly int RectSize = Marshal.SizeOf(typeof(RECT));
  static readonly uint InfoSize = (uint)Marshal.SizeOf(typeof(WINDOWINFO));
  public const string WindowHeader = "frame\tms\tprobe_ms\trole\thwnd\tpid\tvisible\tforeground\tstyle\tex_style\twindow_ltrb_screen\tclient_ltrb_screen\tdwm_ltrb_screen\tregion_kind\tregion_ltrb_local\twindow_contains_800_23\tclient_contains_800_23\tdwm_contains_800_23\tregion_contains_800_23\tdisplay_affinity";
  static string[] WindowFields(IntPtr h, uint expectedPid, IntPtr foreground) {
    var f = new string[16];
    for (int i = 0; i < f.Length; i++) f[i] = Unknown;
    uint pid;
    if (h == IntPtr.Zero || expectedPid == 0 || GetWindowThreadProcessId(h, out pid) == 0 || pid != expectedPid) return f;
    f[0] = Hex(h.ToInt64()); f[1] = pid.ToString();
    f[2] = Bit(IsWindowVisible(h)); if (foreground != IntPtr.Zero) f[3] = Bit(h == foreground);
    var info = new WINDOWINFO { size = InfoSize };
    bool haveInfo = GetWindowInfo(h, ref info);
    if (haveInfo) {
      f[4] = Hex(info.style); f[5] = Hex(info.exStyle);
      f[6] = Box(info.window); f[7] = Box(info.client);
      f[11] = Bit(Contains(info.window)); f[12] = Bit(Contains(info.client));
    }
    RECT rect;
    if (DwmGetWindowAttribute(h, 9, out rect, RectSize) == 0) { // DWMWA_EXTENDED_FRAME_BOUNDS
      f[8] = Box(rect); f[13] = Bit(Contains(rect));
    }
    IntPtr region = CreateRectRgn(0, 0, 0, 0);
    if (region != IntPtr.Zero) {
      try {
        int kind = GetWindowRgn(h, region); // ERROR 无法区分无自定义区域和查询失败，记 unknown
        if (kind > 0) {
          f[9] = kind.ToString(); // NULLREGION=1, SIMPLEREGION=2, COMPLEXREGION=3
          if (GetRgnBox(region, out rect) != 0) f[10] = Box(rect);
          if (haveInfo) f[14] = Bit(PtInRegion(region, WhiteX - info.window.Left, WhiteY - info.window.Top));
        }
      } finally { DeleteObject(region); }
    }
    uint affinity;
    if (GetWindowDisplayAffinity(h, out affinity)) f[15] = Hex(affinity);
    return f;
  }
  // 先按启动 PID 过滤，才读目标标题及窗口数据；前台只比较句柄，不采集其它窗口的信息。
  public static string WindowFrame(uint pid, int frame, long ms, long probeMs) {
    var matches = new List<IntPtr>[] { new List<IntPtr>(), new List<IntPtr>(), new List<IntPtr>() };
    IntPtr foreground = IntPtr.Zero;
    if (pid != 0) {
      foreground = GetForegroundWindow();
      EnumWindows(delegate (IntPtr h, IntPtr l) {
        uint owner;
        if (GetWindowThreadProcessId(h, out owner) == 0 || owner != pid) return true;
        var title = new StringBuilder(128);
        if (GetWindowTextW(h, title, title.Capacity) > 0) {
          int index = Array.IndexOf(titles, title.ToString());
          if (index >= 0) matches[index].Add(h);
        }
        return true;
      }, IntPtr.Zero);
    }
    var rows = new StringBuilder();
    for (int i = 0; i < roles.Length; i++) {
      if (matches[i].Count == 0) matches[i].Add(IntPtr.Zero);
      foreach (IntPtr h in matches[i]) rows.AppendFormat("{0}\t{1}\t{2}\t{3}\t{4}\n", frame, ms, probeMs, roles[i], string.Join("\t", WindowFields(h, pid, foreground)));
    }
    return rows.ToString();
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
  bool watchWindows;
  uint watchPid;
  readonly StringBuilder windowRows = new StringBuilder();
  public void Start(int x, int y, int w, int h, int fps, bool sampleWindows, uint pid) {
    X = x; Y = y; Wd = w; Ht = h; Fps = fps;
    watchWindows = sampleWindows; watchPid = pid; windowRows.Clear();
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
      if (watchWindows) windowRows.Append(W.WindowFrame(watchPid, F.Count, t, Sw.ElapsedMilliseconds));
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
    if (watchWindows) File.WriteAllText(Path.Combine(dir, "windows.tsv"), W.WindowHeader + "\n" + windowRows.ToString());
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
$script:notes = @()   # 每个场景的备注（没做成、退回的办法……），写进 summary.json
$script:cpu = @()     # CPU 占用（-Only 里有 cpu 时量），写进 cpu.json
$script:cpuEvidence = $Only.Split(',') -ccontains 'cpu'   # 额外证据只给显式 cpu，不含默认全录或前缀匹配

# 小球中心（和原型 1024×768 视口里一致）；窗口左上角 = 中心 − 60（小球 96 + 两边各 12 留白）
$BX = 922; $BY = 370
# 录制区域：orb 小球周围；drag 包含拖动轨迹；wide 小球 + 展开后的胶囊卡片；full 整个屏幕
$REG = @{
  orb  = @(704, 210, 320, 320)
  drag = @(544, 210, 480, 320)
  wide = @(384, 0, 640, 680)
  full = @(0, 0, $SW, $SH)
}

function Log([string]$m) { Write-Host "$([DateTimeOffset]::Now.ToUnixTimeMilliseconds()) $m" }
function Note([string]$id, [string]$m) { Log "备注 $id：$m"; $script:notes += [pscustomobject]@{ id = $id; note = $m } }
function Want([string]$id) {
  if ($script:S32UndoOnly -and $id.StartsWith('s32')) { return $true }
  if ($script:S34bOnly -and $id.StartsWith('s34b')) { return $true }
  if ($script:S33SlashOnly -and $id.StartsWith('s33')) { return $true }
  if (-not $Only) { return $true }
  return ($Only.Split(',') | Where-Object { $id.StartsWith($_) }).Count -gt 0
}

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
function Shot([string]$name, [int[]]$area = @(0, 0, $SW, $SH)) {
  $bmp = [System.Drawing.Bitmap]::new($area[2], $area[3])
  try {
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    try { $g.CopyFromScreen($area[0], $area[1], 0, 0, $bmp.Size) } finally { $g.Dispose() }
    $bmp.Save((Join-Path $shots "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  } finally { $bmp.Dispose() }
}

# 按无障碍名字找程序里的一个按钮（WebView2 会把页面的 aria-label 交给 UI Automation），点它的中心。找不到返回 $false
function UiaClick([string]$name) {
  try {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes -ErrorAction Stop
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $pc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, [int]$script:appPid)
    foreach ($w in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $pc)) {
      $nc = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
      $el = $w.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $nc)
      if ($el) {
        $r = $el.Current.BoundingRectangle
        Click ([int]($r.X + $r.Width / 2)) ([int]($r.Y + $r.Height / 2)); return $true
      }
    }
  } catch { Log "UiaClick $name：$($_.Exception.Message)" }
  return $false
}

# s21：对话卡片「⋯」和菜单项「交给终端」只认真实 UI 控件（稳定 AutomationId 或精确无障碍名称），
# 找不到唯一可点的命中就报未验，不盲点坐标、不回落其它入口。
function S21More {
  $hw = D2Window '悬浮球'
  if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { return $null }
  try {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes -ErrorAction Stop
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
    foreach ($probe in @(
        @{ how = 'AutomationId=moreBtn'; cond = (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'moreBtn')) },
        @{ how = 'Name=更多：钉住、临时对话、交给终端、存为技能'; cond = (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, '更多：钉住、临时对话、交给终端、存为技能')) })) {
      $hit = $null
      foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $probe.cond)) {
        if ($el.Current.IsOffscreen -or -not $el.Current.IsEnabled) { continue }
        $pt = New-Object System.Windows.Point
        if (-not $el.TryGetClickablePoint([ref]$pt)) { continue }
        $x = [int]$pt.X; $y = [int]$pt.Y
        if ([Audit.W]::RootAt($x, $y) -ne $hw) { continue }
        if ($hit) { return $null }
        $hit = @{ x = $x; y = $y; hwnd = $hw; how = $probe.how; name = $el.Current.Name }
      }
      if ($hit) { return $hit }
    }
  } catch [System.Windows.Automation.ElementNotAvailableException] { }
  return $null
}
function S21MenuItem {
  $hw = D2Window '悬浮球'
  if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { return $null }
  try {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes -ErrorAction Stop
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
    $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::MenuItem)
    $names = @('交给终端', '交给终端：把要写代码的活交给终端里的编程工具')
    $conditions = @(foreach ($name in $names) { New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name) })
    $nameCond = if ($conditions.Count -eq 1) { $conditions[0] } else { [System.Windows.Automation.OrCondition]::new([System.Windows.Automation.Condition[]]$conditions) }
    $cond = [System.Windows.Automation.AndCondition]::new($type, $nameCond)
    $found = $null
    foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)) {
      if ($el.Current.IsOffscreen -or -not $el.Current.IsEnabled) { continue }
      $pt = New-Object System.Windows.Point
      if (-not $el.TryGetClickablePoint([ref]$pt)) { continue }
      $x = [int]$pt.X; $y = [int]$pt.Y
      if ([Audit.W]::RootAt($x, $y) -ne $hw) { continue }
      if ($found) { return $null }
      $found = @{ x = $x; y = $y; hwnd = $hw; name = $el.Current.Name }
    }
    return $found
  } catch [System.Windows.Automation.ElementNotAvailableException] { return $null }
}
function S21Panel {
  $hw = D2Window '悬浮球'
  if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { return $null }
  try {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes -ErrorAction Stop
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
    foreach ($id in 'vHo', 'hoCancel') {
      $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty, $id)
      $el = $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
      if ($el -and -not $el.Current.IsOffscreen) {
        $r = $el.Current.BoundingRectangle
        if (-not $r.IsEmpty -and $r.Width -ge 1 -and $r.Height -ge 1) { return @{ hwnd = $hw; how = "AutomationId=$id"; name = $el.Current.Name } }
      }
    }
  } catch [System.Windows.Automation.ElementNotAvailableException] { }
  return $null
}

# s29：PidAt 只能确认进程，不能从窗口顶推标题位置（生成中还多放开了 80px）。
# 按 (922,370) 上方的短卡片找真实图标；两次按下前都重新核对，但绝不追着移动后的按钮点。
function MorePoint {
  $sx = $BX - 100; $sy = $BY - 310
  $bmp = New-Object System.Drawing.Bitmap 200, 220
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  try {
    $g.CopyFromScreen($sx, $sy, 0, 0, $bmp.Size)
    $pos = [Audit.W]::MoreCenter($bmp)
    if ($pos.IsEmpty) { throw '没有唯一可见的标题「+ ⋯」图标组，拒绝盲点' }
    return @(($sx + $pos.X), ($sy + $pos.Y))
  } finally { $g.Dispose(); $bmp.Dispose() }
}

function MoreClick([string]$down, [string]$up, [int]$x, [int]$y) {
  $center = MorePoint
  $pt = [System.Windows.Forms.Cursor]::Position
  if ($pt.X -ne $x -or $pt.Y -ne $y -or [Audit.W]::PidAt($x, $y) -ne $script:appPid -or
      [Math]::Abs($center[0] - $x) -gt 2 -or [Math]::Abs($center[1] - $y) -gt 2) {
    throw "$down 原位 ($x,$y) 已偏离标题「⋯」或被遮挡"
  }
  M "hit:$down ($x,$y) 标题图标 + ⋯"
  M $down; LDown; Start-Sleep -Milliseconds 90; M $up; LUp
  Note 's29' "$down ($x,$y) pid=$script:appPid 标题「⋯」中心 ($($center -join ','))"
}

# ── 程序 ──
function Wins { if ($script:appPid) { return , ([Audit.W]::WindowsOf([uint32]$script:appPid)) } else { return , (New-Object 'System.Collections.Generic.List[int[]]') } }
function MainRect { $w = Wins; if ($w.Count -gt 0) { return $w[0] } else { return $null } }
function Say([string]$label) {
  $l = @(); foreach ($w in (Wins)) { $l += "($($w[0]),$($w[1]) $($w[2])x$($w[3]))" }
  Log "$label：窗口 $($l -join ' ')"
}
function Ball {
  # 收起时小球窗口默认 120×120：取它的中心；展开了就返回 $null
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
  # 只量初启和配置后的首次重启，不改变后续场景的等待方式。
  $measure = $script:cpuEvidence -and $script:starts -lt 2
  $errPath = Join-Path $Out "app-stderr-$($script:starts).txt"
  $outPath = Join-Path $Out "app-stdout-$($script:starts).txt"
  if ($measure) {
    $wr = New-Object Audit.W+RECT
    $pollMs = 20; $lastMiss = '无'
    $launch = [Diagnostics.Stopwatch]::StartNew()
  }
  $script:proc = Start-Process -FilePath $ExeFull -PassThru -RedirectStandardError $errPath -RedirectStandardOutput $outPath
  $script:starts++
  $script:appPid = $script:proc.Id
  if ($measure) {
    # 首次观测到可见主窗，非首帧或可交互时间。调度可能超出目标间隔，另记上次未命中时刻。
    $visible = $false
    while ($launch.ElapsedMilliseconds -lt 20000) {
      $hw = [Audit.W]::NamedWindow([uint32]$script:appPid, '悬浮球')
      if ($hw -ne [IntPtr]::Zero -and [Audit.W]::IsWindowVisible($hw) -and [Audit.W]::GetWindowRect($hw, [ref]$wr)) {
        $launch.Stop(); $visible = $true; break
      }
      $lastMiss = $launch.ElapsedMilliseconds
      Start-Sleep -Milliseconds $pollMs
    }
    if (-not $visible) { Shot '00_没有窗口'; throw "启动 #$script:starts pid=$script:appPid：20 秒内未观测到可见的「悬浮球」主窗及矩形" }
    Note 'startup' "启动 #$script:starts pid=$script:appPid Start-Process → 首见「悬浮球」 $($launch.ElapsedMilliseconds) ms（非首帧，整毫秒，轮询目标 $pollMs ms，上次未命中 ms=$lastMiss）；LTRB=$($wr.Left),$($wr.Top),$($wr.Right),$($wr.Bottom)"
  } else {
    for ($i = 0; $i -lt 40 -and -not (MainRect); $i++) { Start-Sleep -Milliseconds 500 }
  }
  if (-not (MainRect)) { Shot '00_没有窗口'; throw '等了 20 秒，悬浮球的窗口没有出现' }
  Start-Sleep -Seconds 3
  Say '启动后'
  if ($measure) { MemoryNote "启动 #$script:starts 首见后等 3 秒" (TreePids $script:appPid) }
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
    $o = & $py (Join-Path $PSScriptRoot 'audit_patch_config.py') $f ($BX - 60) ($BY - 60) 2>&1
    $ErrorActionPreference = 'Stop'
    Log "配置：$o"
    $done = $true
  }
  if (-not $done) { Note 'setup' '没找到程序写的 config.json，假模型没配上：思考/工作/等确认等场景会失败' }
}
function Reset-App { Stop-App; Patch-Config; Start-App; MoveTo 120 700; Start-Sleep -Milliseconds 600 }
function Ensure-Collapsed {
  for ($k = 0; $k -lt 3 -and -not (Ball); $k++) { Esc; Start-Sleep -Milliseconds 700 }
}

# ── CPU：程序进程 + 它的 WebView2 子进程（整棵进程树）在一段时间里用掉的 CPU 时间 ÷ 墙钟时间 = 占一个核的百分之几 ──
function TreePids([int]$root) {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
  $ids = New-Object 'System.Collections.Generic.List[int]'; $ids.Add($root)
  for ($i = 0; $i -lt $ids.Count; $i++) {
    foreach ($p in $all) { if ([int]$p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
  }
  return , $ids
}
# 计时区间外取样；工作集相加可能重复计算共享页，PrivateMemorySize64 是私有提交量，不是私有工作集。
function MemoryNote([string]$label, $ids) {
  $ws = 0L; $privateBytes = 0L; $count = 0
  foreach ($id in $ids) {
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $p) { continue }
    try {
      $w = $p.WorkingSet64; $b = $p.PrivateMemorySize64
      if ($null -eq $w -or $null -eq $b) { continue }
      $ws += $w; $privateBytes += $b; $count++
    } catch { }   # 已退出的不当作 0 样本，报告实取数量
  }
  if (-not $count) { Note 'memory' "$label pid=$script:appPid 无有效内存样本"; return }
  Note 'memory' "$label pid=$script:appPid 进程树实取 $count/$($ids.Count)，工作集合计 $ws B，私有提交量合计 $privateBytes B"
}
function CpuMs($ids, $probe) {
  $t = 0.0
  if ($probe) { foreach ($id in $ids) { $t += CpuOne $id $probe }; return $t }
  foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { try { $t += $p.TotalProcessorTime.TotalMilliseconds } catch { } } }
  return $t
}
# 每个进程一个短名：floatball（Rust 主进程）/ 浏览器主进程 / renderer（网页）/ gpu-process（合成）/ utility……，分开看 CPU 花在哪
function ProcKind([int]$id, $probe) {
  if ($id -eq $script:appPid) { return 'floatball' }
  $c = (Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue).CommandLine
  if ($probe -and -not $c) { throw "无法核实分项类别 pid=$id" }
  if ($c -match '--type=([\w-]+)') { return $Matches[1] } else { return 'webview-main' }
}
function CpuOne([int]$id, $probe) {
  # 新对照的四次读数（分项前、总前、总后、分项后）都必须来自同一实例，不用 0 代替失败。
  if ($probe) {
    $p = Get-Process -Id $id -ErrorAction Stop
    $value = $p.TotalProcessorTime.TotalMilliseconds
    $key = "$id@$($p.StartTime.ToUniversalTime().Ticks)"
    if ($null -eq $value) { throw "CPU 读数缺失 $key" }
    if ($probe.last.ContainsKey($id)) {
      if ($probe.last[$id].key -ne $key -or $value -lt $probe.last[$id].ms) { throw "进程更替或 CPU 读数倒退 $key" }
    }
    $probe.last[$id] = @{ key = $key; ms = $value }
    return $value
  }
  $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { try { return $p.TotalProcessorTime.TotalMilliseconds } catch { } }; return 0.0
}
function CpuPhase([string]$name, [int]$ms, [scriptblock]$act, $probe) {
  $ids = TreePids $script:appPid   # 先取好进程树，量的时候不再查（查进程树本身也费 CPU，但算在 PowerShell 头上）
  $kinds = @{}; foreach ($id in $ids) { $kinds[$id] = ProcKind $id $probe }
  if ($probe) {
    $probe.before = CpuStillPosition $probe
    if ($probe.before -ne $probe.landed) { throw '预停期间有输入或光标移动' }
    $probe.start_utc = [DateTime]::UtcNow.ToString('o')
  }
  # 计时器不能叫 $sw：PowerShell 变量名不分大小写，会盖住屏幕宽 $SW（MoveTo 里要用）
  $per0 = @{}; foreach ($id in $ids) { $per0[$id] = CpuOne $id $probe }
  $c0 = CpuMs $ids $probe; $clock = [Diagnostics.Stopwatch]::StartNew()
  & $act
  while ($clock.ElapsedMilliseconds -lt $ms) { Start-Sleep -Milliseconds 50 }
  $c1 = CpuMs $ids $probe; $wall = $clock.ElapsedMilliseconds
  $byKind = [ordered]@{}; foreach ($id in $ids) { $k = $kinds[$id]; $v = [Math]::Round(100.0 * ((CpuOne $id $probe) - $per0[$id]) / [Math]::Max(1, $wall), 2); if ($byKind.Contains($k)) { $byKind[$k] += $v } else { $byKind[$k] = $v } }
  if ($probe) {
    $probe.end_utc = [DateTime]::UtcNow.ToString('o')
    $probe.wall_ms = $wall
    $probe.after = CpuStillPosition $probe
    $probe.tree = ($ids | Sort-Object | ForEach-Object { "$($probe.last[$_].key):$($kinds[$_])" }) -join ','
    $probe.end_pids = ((TreePids $script:appPid) | Sort-Object) -join ','
    if ($probe.end_pids -ne (($ids | Sort-Object) -join ',')) { throw '段内进程树成员变化' }
    if ($probe.after -ne $probe.before) { throw '段内有输入或光标移动' }
  }
  $pct = 100.0 * ($c1 - $c0) / [Math]::Max(1, $wall)
  $parts = ($byKind.Keys | ForEach-Object { '{0} {1:n2}%' -f $_, $byKind[$_] }) -join '，'
  Log ("CPU {0}：{1:n2}% 单核（{2:n0} ms CPU / {3} ms，进程树 {4} 个进程：{5}）" -f $name, $pct, ($c1 - $c0), $wall, $ids.Count, $parts)
  $script:cpu += [pscustomobject]@{ phase = $name; pct_of_one_core = [Math]::Round($pct, 2); cpu_ms = [Math]::Round($c1 - $c0); wall_ms = $wall; processes = $ids.Count; by_process = $byKind }
  if ($script:cpuEvidence) { MemoryNote "$name 段末" $ids }
}
# 只接受本次审计的默认收起窗。以实际矩形核对球心；非 100% 缩放不把物理像素冒充逻辑像素。
function CpuStillBall {
  $hw = [Audit.W]::NamedWindow([uint32]$script:appPid, '悬浮球')
  $r = New-Object Audit.W+RECT
  if ($script:proc.HasExited -or $hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw) -or
      -not [Audit.W]::GetWindowRect($hw, [ref]$r)) { throw '未找到本次可见球窗' }
  $dpi = [Audit.W]::GetDpiForWindow($hw)
  $box = "hwnd=$hw dpi=$dpi LTRB=$($r.Left),$($r.Top),$($r.Right),$($r.Bottom)"
  if ($dpi -ne 96 -or $r.Left -ne $BX - 60 -or $r.Right -ne $BX + 60 -or
      $r.Top -ne $BY - 60 -or $r.Bottom -ne $BY + 60 -or [Audit.W]::RootAt($BX, $BY) -ne $hw) {
    throw "球位、尺寸、DPI 或球心命中异常：$box"
  }
  return $box
}
function CpuStillPosition($probe) {
  $box = CpuStillBall
  if ($box -ne $probe.ball) { throw "球窗变化：$box" }
  $pt = New-Object Audit.W+POINT
  $last = New-Object Audit.W+LASTINPUTINFO; $last.cbSize = 8
  if (-not [Audit.W]::GetPhysicalCursorPos([ref]$pt) -or -not [Audit.W]::GetLastInputInfo([ref]$last)) { throw '未读到实际光标或最后输入时间' }
  $pos = "cursor=$($pt.X),$($pt.Y) last_input=$($last.dwTime)"
  if ($pt.X -ne $BX - $probe.dx -or $pt.Y -ne $BY) { throw "光标不在目标点：$pos" }
  return $pos
}
function CpuStillAudit {
  # cursor.rs：gap < 120 才走 3ms 分支。两点都在球外、同一水平线、同属眼睛 NEAR (<=360)。
  # 两轮交错，预停、几何核对和树枚举均在计时区外；不在测量中移鼠、录帧或轮询桌面。
  $rows = @()
  foreach ($round in 1, 2) {
    foreach ($dx in 140, 240) {
      $zone = if ($dx -eq 140) { '近' } else { '远' }
      $name = "待机·同水平$($zone)静 #$round"
      $probe = @{ dx = $dx; gap = $dx - 48; last = @{}; valid = $false }
      $index = $script:cpu.Count
      try {
        $probe.ball = CpuStillBall
        MoveTo ($BX - $dx) $BY
        Start-Sleep -Milliseconds 50   # 等 MoveTo 的绝对移动事件送达，再核对落点并起算预停
        $probe.landed = CpuStillPosition $probe
        $settle = [Diagnostics.Stopwatch]::StartNew(); Start-Sleep -Seconds 2
        $probe.settle_ms = $settle.ElapsedMilliseconds
        CpuPhase $name 10000 { } $probe
        $probe.valid = $true
      } catch {
        $probe.failed_utc = [DateTime]::UtcNow.ToString('o')
        $probe.reason = $_.Exception.Message
        Note 'cpu_still' "$name 无效：$($probe.reason)"
        if ($script:cpu.Count -eq $index) { $script:cpu += [pscustomobject]@{ phase = $name } }
      }
      $probe.Remove('last')
      $script:cpu[$index] | Add-Member -NotePropertyName still -NotePropertyValue $probe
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
# 指针绕 (cx,cy) 半径 r 转圈，持续 ms 毫秒（每 30ms 一步，像手在动）
function Circle([int]$cx, [int]$cy, [int]$r, [int]$ms) {
  $clock = [Diagnostics.Stopwatch]::StartNew(); $i = 0
  while ($clock.ElapsedMilliseconds -lt $ms) { $a = $i * 0.08; MoveTo ([int]($cx + $r * [Math]::Cos($a))) ([int]($cy + $r * [Math]::Sin($a))); $i++; Start-Sleep -Milliseconds 30 }
}
# 资源：程序和它的 WebView2 子进程，$sec 秒内的 CPU（占一个核的百分比）和结束时的工作集
function AppProcs {
  $all = @(Get-CimInstance Win32_Process)
  $ids = @([uint32]$script:appPid); $more = $true
  while ($more) { $more = $false; foreach ($p in $all) { if (($ids -contains $p.ParentProcessId) -and -not ($ids -contains $p.ProcessId)) { $ids += $p.ProcessId; $more = $true } } }
  return @($ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
}
function Res([string]$label, [int]$sec) {
  $ps = AppProcs; $c0 = 0; foreach ($p in $ps) { $c0 += $p.TotalProcessorTime.TotalMilliseconds }
  $t0 = Get-Date; Start-Sleep -Seconds $sec
  $c1 = 0; $ws = 0; foreach ($p in $ps) { try { $p.Refresh(); $c1 += $p.TotalProcessorTime.TotalMilliseconds; $ws += $p.WorkingSet64 } catch {} }
  $ms = ((Get-Date) - $t0).TotalMilliseconds
  Note 'res' ("{0}：{1} 个进程，{2} 秒内 CPU {3:n2}%（一个核），工作集 {4:n0} MB" -f $label, $ps.Count, $sec, (100 * ($c1 - $c0) / $ms), ($ws / 1MB))
}

# ── 一个场景：开始录 → 动作 → 收尾等待 → 停 → 存帧 ──
function Scene([string]$id, [string]$title, [string]$region, [int]$fps, [int]$tail, [scriptblock]$act) {
  # 注意：PowerShell 变量名不分大小写，参数不能叫 $reg（会盖住 $REG）
  if (-not (Want $id)) { return }
  Log "场景 $id $title 开始"
  $dlg = [Audit.W]::CloseDialogs(); if ($dlg) { Log "关掉了提示框：$dlg"; Start-Sleep -Milliseconds 300 }
  $r = $REG[$region]
  $watchWindows = $id -match '^s(26|28|36)_'   # s36 同时留每帧主窗矩形，不能拿光标轨迹冒充球轨迹
  $rec.Start($r[0], $r[1], $r[2], $r[3], $fps, $watchWindows, [uint32]$script:appPid)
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

# s36 只在独立调度时录一次。Windows 默认小窗 120、悬停窗 200，二者都以球心为中心。
# 只在首轮等待时允许空结果；固定身份后绝不按同名重选窗口。先验 PID，才读标题和矩形。
function GrabRect([IntPtr]$hw, [switch]$Probing) {
  if ($script:proc.HasExited -or $script:proc.Id -ne $script:appPid) { throw 's36 未验：本次启动的进程不可用' }
  $owner = [uint32]0
  $title = New-Object Text.StringBuilder 64
  $rect = New-Object Audit.W+RECT
  if ($hw -ne [IntPtr]::Zero -and [Audit.W]::GetWindowThreadProcessId($hw, [ref]$owner) -and
      $owner -eq $script:appPid -and [Audit.W]::IsWindowVisible($hw) -and
      [Audit.W]::GetWindowTextW($hw, $title, $title.Capacity) -and $title.ToString() -ceq '悬浮球' -and
      [Audit.W]::GetWindowRect($hw, [ref]$rect)) { return $rect }
  if (-not $Probing) { throw "s36 未验：已确认球窗不可用 PID=$script:appPid HWND=$hw" }
}
# 从已核对的根窗取按钮；不能再用 D2Target 按标题找一次（可能有隐藏的同名 HWND）。
function GrabPoint([IntPtr]$hw, [string]$name) {
  try {
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
    $condition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
    foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
      $info = $el.Current
      if ($info.ControlType -ne [System.Windows.Automation.ControlType]::Button -or $info.IsOffscreen -or -not $info.IsEnabled) { continue }
      $r = $info.BoundingRectangle
      if ($r.IsEmpty -or $r.Width -lt 1 -or $r.Height -lt 1) { continue }
      $x = [int]($r.X + $r.Width / 2); $y = [int]($r.Y + $r.Height / 2)
      if ([Audit.W]::RootAt($x, $y) -eq $hw) { return @{ x = $x; y = $y; hwnd = $hw } }
    }
  } catch [System.Windows.Automation.ElementNotAvailableException] { return }
}
function GrabAtHome($box) {
  return ($box.Left -eq ($BX - 60) -and $box.Right -eq ($BX + 60) -and
          $box.Top -eq ($BY - 60) -and $box.Bottom -eq ($BY + 60))
}
function Wait-GrabBall($timer, [string]$orbName) {
  # 从 Start-App 起共 45s。首见可能很晚；16px 辅助窗、隐藏窗、换 HWND、临时 136px 宽及
  # 首启提示 (602,250 380x180，6s 后再淡出 220ms) 均不算就绪。等原位小窗和 UIA 一起稳定。
  $held = [IntPtr]::Zero; $since = 0; $last = '尚未命中本次可见球窗'
  while ($timer.ElapsedMilliseconds -lt 45000) {
    $hw = [Audit.W]::RootAt($BX, $BY)
    $box = GrabRect $hw -Probing
    $ready = $false
    if ($box) {
      $last = "HWND=$hw LTRB=$($box.Left),$($box.Top),$($box.Right),$($box.Bottom)"
      if (GrabAtHome $box) {
        # 枚举 UIA 时原窗也可能刚好被替换。仅候选期可重试，诊断不输出控件内容。
        try {
          $point = GrabPoint $hw $orbName
          $ready = $point -and [Math]::Abs($point.x - $BX) -le 8 -and [Math]::Abs($point.y - $BY) -le 8
          $last += " UIA球心=$ready"
        } catch { $last += " UIA异常=$($_.Exception.GetType().Name)" }
      }
    }
    if (-not $ready) { $held = [IntPtr]::Zero }
    elseif ($held -ne $hw) { $held = $hw; $since = $timer.ElapsedMilliseconds }
    elseif ($timer.ElapsedMilliseconds - $since -ge 4000 -and $timer.ElapsedMilliseconds -lt 45000) {
      Log "s36 初始球窗稳定：PID=$script:appPid $last 耗时=$($timer.ElapsedMilliseconds)ms"
      return $held
    }
    Start-Sleep -Milliseconds 150
  }
  Say 's36 超时，本次进程可见窗'
  $reason = "s36 未验：45s 内未等到初始球窗稳定，PID=$script:appPid 最后观测：$last"
  $reason | Set-Content -Encoding UTF8 (Join-Path $Out 's36-startup.txt')
  throw $reason
}
function GrabAudit {
  Add-Type -AssemblyName WindowsBase, UIAutomationClient, UIAutomationTypes
  MoveTo 120 700
  Patch-Config
  $startup = [Diagnostics.Stopwatch]::StartNew()
  Start-App
  $orbName = '悬浮球：点一下打开，拖动换位置，右键更多'
  $main = Wait-GrabBall $startup $orbName
  Scene 's36_四泡展开后起拖' '四泡展开后从球心一次平移，松手看球心' 'drag' 30 300 {
    $box = GrabRect $main
    if (-not (GrabAtHome $box)) { throw '初始球窗位置或尺寸已变化' }
    $orb = GrabPoint $main $orbName
    if ($orb.hwnd -ne $main -or [Math]::Abs($orb.x - $BX) -gt 8 -or [Math]::Abs($orb.y - $BY) -gt 8) { throw '初始球心不符' }
    MoveTo $BX $BY; M 'onto'; Start-Sleep -Milliseconds 1500
    # 不能只看扩窗或只等定时器：四个可见、可命中的按钮须各自落在默认 77px 弧上。
    $ys = @()
    foreach ($name in '截屏提问', '发送当前窗口', '语音输入', '新对话') {
      $p = D2Wait { GrabRect $main | Out-Null; GrabPoint $main $name } "四泡未展开：$name" 1000
      $dx = $p.x - $BX; $dy = $p.y - $BY
      if ($p.hwnd -ne $main -or $dx -ge 0 -or [Math]::Abs([Math]::Sqrt($dx*$dx + $dy*$dy) - 77) -gt 8 -or
          @($ys | Where-Object { [Math]::Abs($_ - $p.y) -lt 20 }).Count) { throw "四泡未展开：$name ($($p.x),$($p.y))" }
      $ys += $p.y
      M "bubble:$name,$($p.x),$($p.y)"
    }
    M 'ready'; Start-Sleep -Milliseconds 120   # 按下前留一帧已核实的四泡
    $box = GrabRect $main
    $cursor = [System.Windows.Forms.Cursor]::Position
    if ($box.Left -ne ($BX - 100) -or $box.Right -ne ($BX + 100) -or $box.Top -ne ($BY - 100) -or $box.Bottom -ne ($BY + 100) -or
        $cursor.X -ne $BX -or $cursor.Y -ne $BY -or [Audit.W]::RootAt($BX, $BY) -ne $main) { throw '按下前球窗或落点变化' }
    # 与原型共用按下后的目标时刻，避免逐步累加调度耗时。末步后直接松手，不再甩动。
    $clock = [Diagnostics.Stopwatch]::StartNew()
    try {
      M 'down'; LDown
      for ($i = 1; $i -le 16; $i++) {
        $wait = 60 + ($i - 1) * 25 - $clock.ElapsedMilliseconds
        if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
        if ($i -eq 1) { M 'move' }
        if ($i -eq 16) { M 'last' }
        MoveTo ($BX - 14*$i) ($BY + 2*$i)
      }
    } finally { M 'release'; LUp }
    Start-Sleep -Milliseconds 900
    $box = GrabRect $main
    $size = $box.Right - $box.Left
    if ($size -notin 120, 200 -or $box.Bottom - $box.Top -ne $size) { throw '松手后不能由主窗确定球心，见 windows.tsv' }
    M "final:$($box.Left + $size/2),$($box.Top + $size/2)"
  }
}

# ── D2 技能库补录：用真控件定位，只用鼠标和键盘激活 ──
function D2Window([string]$title) { [Audit.W]::NamedWindow([uint32]$script:appPid, $title) }
function D2Wait([scriptblock]$probe, [string]$missing, [int]$ms = 5000) {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  do {
    $value = & $probe
    if ($value) { return $value }
    Start-Sleep -Milliseconds 100
  } while ($clock.ElapsedMilliseconds -lt $ms)
  throw $missing
}
function D2Target([string]$title, [string]$name, [int]$ms = 5000, [switch]$Scroll, [switch]$Prefix, [string]$Control = '') {
  $condition = if ($Prefix) {
    New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
  } else {
    New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
  }
  D2Wait {
    $hw = D2Window $title
    if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { return }
    try {
      $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
      foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        if ($Prefix -and -not $el.Current.Name.StartsWith($name)) { continue }
        if ($Control -and $el.Current.ControlType.ProgrammaticName -ne "ControlType.$Control") { continue }
        if (-not $el.Current.IsEnabled) { continue }
        $pt = New-Object System.Windows.Point
        if (-not $el.Current.IsOffscreen -and $el.TryGetClickablePoint([ref]$pt)) {
          $x = [int]$pt.X; $y = [int]$pt.Y
          if ([Audit.W]::RootAt($x, $y) -eq $hw) { return @{ x = $x; y = $y; hwnd = $hw } }
        }
        $r = $el.Current.BoundingRectangle
        if (-not $el.Current.IsOffscreen -and -not $r.IsEmpty -and $r.Width -ge 1 -and $r.Height -ge 1) {
          $x = [int]($r.X + $r.Width / 2); $y = [int]($r.Y + $r.Height / 2)
          if ([Audit.W]::RootAt($x, $y) -eq $hw) { return @{ x = $x; y = $y; hwnd = $hw } }
        }
        if ($Scroll) {
          $pattern = $null
          if ($el.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$pattern)) { $pattern.ScrollIntoView() }
          else { $el.SetFocus() }   # 只用无障碍导航滚到控件，不调用可绕过命中的 InvokePattern
          return   # 下一次重取边界
        }
      }
    } catch [System.Windows.Automation.ElementNotAvailableException] { }
  } "窗口「$title」内未找到可点的控件「$name」" $ms
}
function D2Click($point, [string]$mark = '') {
  MoveTo $point.x $point.y; Start-Sleep -Milliseconds 120
  if ([Audit.W]::RootAt($point.x, $point.y) -ne $point.hwnd) { throw '目标控件被遮住或窗口已变化' }
  LDown; Start-Sleep -Milliseconds 90
  if ($mark) { M $mark }
  LUp
}
function D2Menu { RClick $BX $BY; Start-Sleep -Milliseconds 500 }
function D2SettingsSkill([int]$ms = 5000) {
  D2Click (D2Target '悬浮球设置' 'Agents' $ms)
  D2Click (D2Target '悬浮球设置' '编辑 主控' $ms -Scroll)
  D2Target '悬浮球设置' '技能库 ›' $ms -Scroll
}
# Explorer 的按钮与 FloatBall 自己的 HWND 不同，必须在通知区域 / 折叠窗 UIA 子树里找到真落点。
function D2TrayPoint([IntPtr]$root, [string[]]$names, [string[]]$ids = @(), [switch]$NotificationOnly) {
  if ($root -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($root)) { return }
  try {
    $desktop = [System.Windows.Automation.AutomationElement]::RootElement
    $handleCondition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NativeWindowHandleProperty, $root.ToInt32())
    $window = $desktop.FindFirst([System.Windows.Automation.TreeScope]::Children, $handleCondition)
    if (-not $window) { $window = [System.Windows.Automation.AutomationElement]::FromHandle($root) }
    if (-not $window) { return }
    $conditions = @(
      foreach ($name in $names) { New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name) }
      foreach ($id in $ids) { New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty, $id) }
    )
    $condition = if ($conditions.Count -eq 1) { $conditions[0] } else { [System.Windows.Automation.OrCondition]::new([System.Windows.Automation.Condition[]]$conditions) }
    $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
    foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
      $state = $el.Current
      if (-not $state.IsEnabled -or $state.IsOffscreen) { continue }
      if ($state.ControlType.ProgrammaticName -in 'ControlType.Text', 'ControlType.ToolTip', 'ControlType.Window') { continue }
      if ($NotificationOnly) {
        $inTray = $false
        for ($node = $el; $node -and -not $node.Equals($window); $node = $walker.GetParent($node)) {
          $cur = $node.Current
          if ($cur.ClassName -match 'TrayNotifyWnd|SystemTray' -or $cur.AutomationId -match '^SystemTray|^NotifyIcon' -or $cur.Name -in 'Notification Area', 'User Promoted Notification Area', 'System tray', '通知区域', '系统托盘') { $inTray = $true; break }
        }
        if (-not $inTray) { continue }
      }
      $pt = New-Object System.Windows.Point
      if (-not $el.TryGetClickablePoint([ref]$pt)) {
        $r = $state.BoundingRectangle
        if ($r.IsEmpty -or $r.Width -lt 1 -or $r.Height -lt 1) { continue }
        $pt = New-Object System.Windows.Point(($r.X + $r.Width / 2), ($r.Y + $r.Height / 2))
        # 代理没给可点坐标时，还须 UIA 命中原控件，不能仅凭窗口范围或固定坐标点。
        $hit = [System.Windows.Automation.AutomationElement]::FromPoint($pt)
        while ($hit -and -not $hit.Equals($window) -and -not $hit.Equals($el)) { $hit = $walker.GetParent($hit) }
        if (-not $hit -or -not $hit.Equals($el)) { continue }
      }
      $x = [int]$pt.X; $y = [int]$pt.Y
      if ([Audit.W]::RootAt($x, $y) -eq $root) { return @{ x = $x; y = $y; hwnd = $root; name = $state.Name; automationId = $state.AutomationId } }
    }
  } catch [System.Windows.Automation.ElementNotAvailableException] { }
    catch [System.Runtime.InteropServices.COMException] { Log ('s30 UIA 提供端错误：' + $_.Exception.Message) }
}
function D2TrayStart {
  # PowerShell 会把 $null 转成空字符串；FindWindowW 需要真正的 NULL 来忽略标题。
  $bar = [Audit.W]::FindWindowW('Shell_TrayWnd', [NullString]::Value)
  if ($bar -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($bar)) { throw '未验托盘：没有可见的 Shell_TrayWnd；设置路径独立看 s26' }
  $icon = D2TrayPoint $bar @('悬浮球') -NotificationOnly
  if (-not $icon) {
    $chevron = D2TrayPoint $bar @('Show hidden icons', '显示隐藏的图标', '显示隐藏图标') @('SystemTrayIconOverflowButton', 'NotifyItemIconOverflowButton', 'SystemTray.ChevronIcon', 'ChevronIcon')
    if ($chevron) {
      Note 's30' ("通知区域折叠按钮 UIA「{0}」，AutomationId={1}，坐标 {2},{3}" -f $chevron.name, $chevron.automationId, $chevron.x, $chevron.y)
    } else {
      $xy = [Audit.W]::VerifiedTrayChevron($bar, $SW, $SH)
      if (-not $xy) { throw '未验托盘：UIA 没找到折叠按钮，且未匹配已核实的任务栏范围、归属与箭头图形；设置路径独立看 s26' }
      $chevron = @{ x = $xy[0]; y = $xy[1]; hwnd = $bar }
      Note 's30' ("折叠按钮由 Server 2025 任务栏范围、HWND 归属及上尖角像素确认，坐标 {0},{1}" -f $xy[0], $xy[1])
    }
    D2Click $chevron 'tray_overflow'
    $trayPng = Join-Path $PSScriptRoot '..\src-tauri\icons\tray.png'  # 与 Windows 产品 TrayIconBuilder 使用同一素材
    # D2Wait 每次以子作用域调用探针，相邻探针间隔至少 100 ms；用同一对象保存上次取样。
    $traySample = @{ last = $null }
    $icon = D2Wait {
      foreach ($class in 'NotifyIconOverflowWindow', 'TopLevelWindowForOverflowXamlIsland') {
        $hit = D2TrayPoint ([Audit.W]::FindWindowW($class, [NullString]::Value)) @('悬浮球')
        if ($hit) { return $hit }
      }
      if ($env:GITHUB_ACTIONS -eq 'true' -and (Test-Path -LiteralPath $trayPng -PathType Leaf)) {
        $owner = [IntPtr]::Zero
        $xy = [Audit.W]::VerifiedTrayOverflowIcon($bar, $SW, $SH, $chevron.x, $trayPng, [ref]$owner)
        if ($xy) {
          $previous = $traySample.last
          $traySample.last = @{ x = $xy[0]; y = $xy[1]; hwnd = $owner; pixels = $true }
          if ($previous -and $previous.hwnd -eq $owner -and $previous.x -eq $xy[0] -and $previous.y -eq $xy[1]) {
            return $traySample.last
          }
          return
        }
      }
      $traySample.last = $null
    } '未验托盘：折叠区 UIA 没找到「悬浮球」，同属 Shell 的折叠窗内也未连续两次唯一匹配同一图标落点；设置路径独立看 s26' 1800
  }
  if ($icon.pixels) {
    Note 's30' ("托盘图标匹配项目 tray.png，坐标 {0},{1}，折叠窗 HWND={2}" -f $icon.x, $icon.y, $icon.hwnd)
  } else {
    Note 's30' ("托盘 UIA 图标「{0}」，AutomationId={1}，坐标 {2},{3}" -f $icon.name, $icon.automationId, $icon.x, $icon.y)
  }
  if ([Audit.W]::IsWindowVisible((D2Window '悬浮球设置'))) { throw '未验托盘：打开菜单前设置窗口已经可见' }
  MoveTo $icon.x $icon.y; Start-Sleep -Milliseconds 150
  if ($icon.pixels) {
    $owner = [IntPtr]::Zero
    $again = [Audit.W]::VerifiedTrayOverflowIcon($bar, $SW, $SH, $chevron.x, $trayPng, [ref]$owner)
    if (-not $again -or $owner -ne $icon.hwnd -or $again[0] -ne $icon.x -or $again[1] -ne $icon.y) { throw '未验托盘：移动到折叠框后，项目图标像素未在同一落点再次匹配' }
  }
  if ([Audit.W]::RootAt($icon.x, $icon.y) -ne $icon.hwnd) { throw '未验托盘：图标被遮挡或位置已变化' }
  [Audit.W]::mouse_event(0x0008, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 90
  M 'tray_icon'; [Audit.W]::mouse_event(0x0010, 0, 0, 0, [UIntPtr]::Zero)
  $setting = D2Wait {
    $point = $null
    foreach ($row in (Wins)) {
      $menu = [IntPtr]$row[4]
      $xy = [Audit.W]::NativePopupItem($menu, [uint32]$script:appPid, '设置')
      if (-not $xy) { continue }
      if ($point) { return }   # 多个弹出窗均命中，不点击
      $point = @{ x = $xy[0]; y = $xy[1]; hwnd = $menu }
    }
    $point
  } '未验托盘：当前 FloatBall 的原生弹出菜单没有唯一、可用且落点可核对的「设置」；设置路径独立看 s26' 1800
  Note 's30' ("托盘原生菜单「设置」PID={0}，HWND={1}，菜单项矩形中心 {2},{3}" -f $script:appPid, $setting.hwnd, $setting.x, $setting.y)
  D2Click $setting 'tray_settings'
  [void](D2Target '悬浮球设置' 'Agents' 3500)
  M 'settings_visible'
  D2SettingsSkill 3000
}
function Stop-D2App {
  if ($script:appPid -and $script:proc -and -not $script:proc.HasExited) {
    Stop-Process -Id $script:proc.Id -Force -ErrorAction SilentlyContinue
    [void]$script:proc.WaitForExit(5000)
  }
  $script:appPid = 0
}
function D2Audits {
  # 补录只接受指定前缀的调度，避免把全量旧审计的产物再撑大。
  if (-not $Only -or -not ((Want 's25') -or (Want 's26') -or (Want 's27') -or (Want 's28') -or (Want 's30'))) { return }
  Note 'd2_tray_gap' '没有托盘 → 技能库直达：src-tauri/src/commands/window.rs 的 build_menu(for_tray) 不含技能，只有设置可间接进入；原型 design-reference/index.html 的 #hzDrop 也无技能项。未用小球右键冒充托盘。'
  Add-Type -AssemblyName WindowsBase, UIAutomationClient, UIAutomationTypes
  if ($script:appPid) { Stop-App }
  $saveName = 'D2 Audit Skill'
  $runs = @(
    @{ id = 's25_技能库预建与Esc关闭'; title = '小球右键 → 技能 → 开窗稳态 → Esc 关闭'; prep = {
        D2Menu; D2Target '悬浮球菜单' '技能'
      } },
    @{ id = 's26_设置入口开技能库'; title = '小球右键 → 设置 → Agents → 编辑主控 → 技能库'; prep = {
        D2Menu; D2Click (D2Target '悬浮球菜单' '设置')
        D2SettingsSkill
      } },
    @{ id = 's27_回答存为技能后开库'; title = '假模型回答 → 存为技能 → 保存技能 → 打开并选中'; prep = {
        if ($mockErr) { throw "本地假模型不可用：$mockErr" }
        Click $BX $BY; Start-Sleep -Milliseconds 1400
        D2Click (D2Target '悬浮球' '输入问题'); TypeText 'Search and summarize the PDF'; Key 0x0D
        D2Click (D2Target '悬浮球' '存为技能' 12000 -Scroll)
        D2Click (D2Target '悬浮球' '名字'); TypeText '^a'; TypeText $saveName
        D2Target '悬浮球' '保存技能'
      } },
    @{ id = 's28_任务入口开技能库'; title = '小球右键 → 定时任务 → 任务页底部技能库'; prep = {
        D2Menu; D2Click (D2Target '悬浮球菜单' '定时任务')
        D2Target '悬浮球' '技能库 ›' -Scroll -Prefix
      } },
    @{ id = 's30_托盘经设置开技能库'; title = 'Windows 托盘 → 设置 → Agents → 编辑主控 → 技能库' }
  )
  foreach ($run in $runs) {
    if (-not (Want $run.id)) { continue }
    # tauri.windows.conf.json 的 ./data 相对 exe：每条路径用新的便携目录，历史、预建窗口、保存的技能互不污染。
    $ExeDir = Join-Path $work ('d2-' + [Guid]::NewGuid().ToString('N'))
    $ExeFull = Join-Path $ExeDir 'floatball.exe'
    $data = Join-Path $ExeDir 'data'; $cfg = Join-Path $data 'config.json'
    $prewarmLog = Join-Path $data 'logs\floatball.log'
    $prepErr = $null
    $fromTray = $run.id.StartsWith('s30')
    try {
      New-Item -ItemType Directory -Force $data | Out-Null
      Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $ExeFull
      [IO.File]::WriteAllText($cfg, '{"version":3,"update_check":false,"catalog_auto":false}')
      & $py (Join-Path $PSScriptRoot 'audit_patch_config.py') $cfg ($BX - 48) ($BY - 48) | Out-Null
      if ($LASTEXITCODE -ne 0) { throw '初始化隔离的本地假模型配置失败' }
      Start-App; MoveTo 120 700
      $prebuilt = D2Wait {
        $h = D2Window '技能库'
        if ($h -ne [IntPtr]::Zero -and -not [Audit.W]::IsWindowVisible($h) -and (Test-Path $prewarmLog)) {
          if (Select-String -LiteralPath $prewarmLog -Pattern '技能库窗口预先建好' -SimpleMatch -Quiet -Encoding UTF8) { $h }
        }
      } '启动后未观察到隐藏的预建技能库及其日志' 10000
      if (-not $fromTray) { $point = & $run.prep }
      if ([Audit.W]::IsWindowVisible($prebuilt)) { throw '还未触发所选入口，技能库已经可见' }
    } catch { $prepErr = $_.Exception.Message }

    $fps = if ($fromTray) { 15 } else { 25 }
    Scene $run.id $run.title 'full' $fps 225 {
      if ($prepErr) { throw $prepErr }
      M 'prewarmed'
      if ($fromTray) { $point = D2TrayStart }
      D2Click $point 'open_skill'
      Start-Sleep -Milliseconds 950
      if ((D2Window '技能库') -ne $prebuilt -or -not [Audit.W]::IsWindowVisible($prebuilt)) { throw '入口未显示启动时预建的同一个技能库窗口' }
      $expect = if ($run.id.StartsWith('s27')) { $saveName } else { '周报写法' }
      [void](D2Target '技能库' "编辑「$expect」" 1500)
      if ($run.id.StartsWith('s27')) {
        $saved = (Get-Content -LiteralPath $cfg -Raw -Encoding UTF8 | ConvertFrom-Json).skills
        if (-not ($saved | Where-Object { $_.name -ceq $saveName -and $_.src -ceq 'chat' })) { throw '未持久保存从回答派生的技能' }
      }
      M 'steady'
      if ($run.id.StartsWith('s25')) {
        Start-Sleep -Milliseconds 225
        if ([Audit.W]::GetForegroundWindow() -ne $prebuilt) { throw '技能库未拿到前台焦点，不能核验 Esc' }
        M 'esc'; Esc
        Start-Sleep -Milliseconds 700   # 留 180 ms 缩淡帧及收起后的状态
        if ((D2Window '技能库') -ne $prebuilt -or [Audit.W]::IsWindowVisible($prebuilt)) { throw 'Esc 后技能库未隐藏，或预建窗口已被销毁' }
        M 'hidden'
        Note $run.id '核对：启动已有隐藏 HWND + 预建日志；打开和 Esc 收起均为同一 HWND。'
      } else { Note $run.id "核对：实际入口打开预建窗口并选中「$expect」。" }
    }
    Stop-D2App
    if (Test-Path $prewarmLog) { Copy-Item -LiteralPath $prewarmLog -Destination (Join-Path $Out ($run.id + '.log')) }
  }
}

# ── D1 旧前缀：预算和历史走真实输入链路；s32/s33/s34b 由 main 专用别名驱动 ──
# 两条输入链路都使用全新便携目录，空输入框失焦会被收起。
# 等首轮透镜探测完成、同 PID 技能库已建好并隐藏。只等状态，绝不重放点击或提问。
function D1Ready {
  $ready = @{ reason = '尚未看到透镜底图' }
  try {
    [void](D2Wait {
      if ($script:proc.HasExited -or (D2Window '悬浮球') -ne $main) { throw '启动主窗已变化' }
      $logText = Get-Content -LiteralPath $appLog -Raw -Encoding UTF8
      if ($logText -notmatch '透镜底图探测：' -or $logText -notmatch '透镜底图 \d+×\d+：共 \d+ms，窗口不进截图') { return }
      $ready.reason = '技能库未完成预建或未隐藏'
      $skills = D2Window '技能库'
      if ($logText -match '技能库窗口预先建好' -and $skills -ne [IntPtr]::Zero -and -not [Audit.W]::IsWindowVisible($skills)) { $skills }
    } 'WebView 冷启动超时' 10000)
  } catch { throw "$($_.Exception.Message)：$($ready.reason)" }
  Start-Sleep -Milliseconds 700   # 让预建期间的焦点事件（window-glass.js 延迟 150ms 检查）先结束
}
# 每次新建的便携目录都可能首次提示截屏快捷键。startup.js 等 100ms 后尝试显示，
# peek.js 将窗口扩为 380×180，6000ms 后淡出 220ms，再恢复原窗。只观察，不点泡。
function D1BallSample {
  $hw = D2Window '悬浮球'
  if ($script:proc.HasExited -or $hw -ne $main -or -not [Audit.W]::IsWindowVisible($hw)) {
    throw "主窗不可用：预期 HWND=$main 实际 HWND=$hw"
  }
  $rect = New-Object Audit.W+RECT
  if (-not [Audit.W]::GetWindowRect($hw, [ref]$rect)) { throw "无法读取主窗 HWND=$hw 的矩形" }
  $w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
  $bounds = "HWND=$hw rect=($($rect.Left),$($rect.Top)) ${w}x${h}"
  $point = $null
  try { $point = D2Target '悬浮球' '悬浮球：点一下打开，拖动换位置，右键更多' 350 -Control Button }
  catch { $diag.last = "$bounds UIA 未就绪：$($_.Exception.Message)"; return }
  $diag.last = "$bounds UIA=($($point.x),$($point.y)) HWND=$($point.hwnd)"
  if ($point.hwnd -ne $main) { throw 'UIA 小球不属于原主窗' }
  if ($w -ne 120 -or $h -ne 120 -or [Math]::Abs($point.x - $rect.Left - 60) -gt 8 -or
      [Math]::Abs($point.y - $rect.Top - 60) -gt 8) { return }
  $point.bounds = $bounds
  return $point
}
function D1OpenBall {
  $diag = @{ last = '等待主窗'; first = $true; held = $null }
  try {
    $ballPoint = D2Wait {
      $p = D1BallSample
      if ($diag.first) { Note $run.id "启动观察：$($diag.last)"; $diag.first = $false }
      if (-not $p) { $diag.held = $null; return }
      if (-not $diag.held -or $diag.held.bounds -ne $p.bounds -or
          [Math]::Abs($diag.held.x - $p.x) -gt 8 -or [Math]::Abs($diag.held.y - $p.y) -gt 8) {
        $diag.held = $p
        $diag.timer = [Diagnostics.Stopwatch]::StartNew()
        return
      }
      if ($diag.timer.ElapsedMilliseconds -ge 350) { $p }
    } '未等到启动泡自然收回且球心稳定' 12000
    Note $run.id "收稳：$($diag.last)"
    MoveTo $ballPoint.x $ballPoint.y; Start-Sleep -Milliseconds 120
    $again = D1BallSample
    if (-not $again -or $again.bounds -ne $ballPoint.bounds -or
        [Math]::Abs($again.x - $ballPoint.x) -gt 8 -or [Math]::Abs($again.y - $ballPoint.y) -gt 8 -or
        [Audit.W]::RootAt($ballPoint.x, $ballPoint.y) -ne $main -or
        [System.Windows.Forms.Cursor]::Position.X -ne $ballPoint.x -or [System.Windows.Forms.Cursor]::Position.Y -ne $ballPoint.y) {
      throw '移入后球窗或落点已变化'
    }
  } catch { throw "$($_.Exception.Message)；$($diag.last)；未点击" }
  LDown; Start-Sleep -Milliseconds 90; LUp
}
function D1Input([string]$question, [switch]$Budget) {
  D1Ready
  D1OpenBall
  Start-Sleep -Milliseconds 1400
  if ($Budget) {
    $state = @{ last = '等待展开' }
    try {
      [void](D2Wait {
        $bounds = New-Object Audit.W+RECT
        if ((D2Window '悬浮球') -ne $main -or -not [Audit.W]::GetWindowRect($main, [ref]$bounds)) { throw '单击后主窗已变化' }
        $width = $bounds.Right - $bounds.Left; $height = $bounds.Bottom - $bounds.Top
        $focused = [Audit.W]::GetForegroundWindow() -eq $main
        $state.last = "主窗 HWND=$main rect=($($bounds.Left),$($bounds.Top)) ${width}x${height} 前台=$focused"
        # state.js：BIG_W = 340 + 12 × 2。只轮询原窗口，不补点。
        $width -eq 364 -and $height -ge 120 -and $focused
      } '单击后未保持展开或失焦，不再点击' 3000)
    } finally { Note $run.id "实点一次后：$($state.last)" }
  }
  $box = D2Target '悬浮球' '输入问题'
  Note $run.id "输入问题 HWND=$($box.hwnd) UIA=($($box.x),$($box.y))"
  if ($Budget -and ($box.hwnd -ne $main -or [Audit.W]::GetForegroundWindow() -ne $main)) { throw '输入框不在原前台主窗' }
  D2Click $box
  if ([Audit.W]::GetForegroundWindow() -ne $box.hwnd) { throw '悬浮球输入框不在前台' }
  TypeText $question
  return $box.hwnd
}
function D1Budget {
  if ([Audit.W]::GetForegroundWindow() -ne $inputWindow) { throw '输入后焦点已离开悬浮球' }
  M 'submit'; Key 0x0D
  [void](D2Target '悬浮球' '再给 2万' 10000 -Control Button)
  M 'paused'
  [void](D2Target '悬浮球' '停止' 1500 -Control Button)
  [void](D2Target '悬浮球' '已用 5.0万 / 5万 tokens，已暂停' 2000 -Control Text)
  Start-Sleep -Milliseconds 550
  D2Click (D2Target '悬浮球' '再给 2万' 1500 -Control Button) 'extend'
  [void](D2Target '悬浮球' '上限加到 7万 tokens，继续' 2000 -Control Text)
  M 'continued'
  # 不以按钮变色为继续成功：还须看到委派结束后的主控回复。
  [void](D2Target '悬浮球' 'D1 budget resumed' 6000 -Control Text)
  Start-Sleep -Milliseconds 350
  M 'resumed'
}
# history.js：li[tabindex] 包含标题、时间、删除按钮。WebView2 有时把标题合并进
# ListItem 的可访问名称，并不单独提供一个可点 Text；不能从窗口或列表中心推落点。
# 行高可能超出可见列表视口；落点必须同时落在行、列表与主窗的可见交集内。
function D1HistoryPick([hashtable]$Row, [hashtable]$List, [hashtable]$Window, [object[]]$Titles, [object[]]$Buttons) {
  $left = [Math]::Max([double]$Row.left, [Math]::Max([double]$List.left, [double]$Window.left))
  $top = [Math]::Max([double]$Row.top, [Math]::Max([double]$List.top, [double]$Window.top))
  $right = [Math]::Min([double]$Row.right, [Math]::Min([double]$List.right, [double]$Window.right))
  $bottom = [Math]::Min([double]$Row.bottom, [Math]::Min([double]$List.bottom, [double]$Window.bottom))
  if ($right - $left -lt 24 -or $bottom - $top -lt 4) {
    return @{ reason = "历史行可见区域不足 ($left,$top)-($right,$bottom)" }
  }
  $half = [Math]::Min($right, [double]$Row.left + ([double]$Row.right - [double]$Row.left) / 2)
  if ($half - $left -lt 16) { return @{ reason = '历史行左半区不可见' } }
  $xLeft = $left; $xRight = $half
  foreach ($t in $Titles) {
    if (-not $t) { continue }
    $tl = [Math]::Max($left, [double]$t.left); $tr = [Math]::Min($half, [double]$t.right)
    if ($tr - $tl -ge 8) { $xLeft = $tl; $xRight = $tr; break }
  }
  if ($xRight - $xLeft -lt 8) { return @{ reason = '历史标题横向不可见' } }
  $x = [int][Math]::Floor(($xLeft + $xRight) / 2)
  $y = [int][Math]::Floor(($top + $bottom) / 2)
  foreach ($b in $Buttons) {
    if (-not $b) { continue }
    if ($x -ge [double]$b.left -and $x -le [double]$b.right -and $y -ge [double]$b.top -and $y -le [double]$b.bottom) {
      return @{ reason = '落点与按钮相交' }
    }
  }
  return @{ x = $x; y = $y; reason = '' }
}
function D1HistoryHitCheck([object]$Hit, [object]$Item, [object]$Window, [object]$Walker, [string]$Merged) {
  if (-not $Hit) { return @{ ok = $false; reason = '落点无控件' } }
  $role = $Hit.Current.ControlType.ProgrammaticName
  $hitName = ([string]$Hit.Current.Name).Trim()
  if (-not $Hit.Equals($Item) -and $hitName -cne 'd1 history' -and $hitName -cnotmatch $Merged) {
    return @{ ok = $false; reason = "落点命中 $role，未核实属于同一历史行或标题" }
  }
  $node = $Hit
  $inside = $false
  while ($node) {
    if ($node.Equals($Item)) { $inside = $true; break }
    if ($node.Equals($Window)) { break }
    if ($node.Current.ControlType.ProgrammaticName -eq 'ControlType.Button') {
      return @{ ok = $false; reason = '落点命中按钮或按钮后代，拒绝点击' }
    }
    $node = $Walker.GetParent($node)
  }
  if (-not $inside) { return @{ ok = $false; reason = "落点命中 $role，未核实属于同一历史行或标题" } }
  return @{ ok = $true; role = $role; reason = '' }
}
function D1HistoryPoint {
  $hw = D2Window '悬浮球'
  if ($hw -ne $inputWindow -or -not [Audit.W]::IsWindowVisible($hw) -or [Audit.W]::GetForegroundWindow() -ne $hw) { return }
  try {
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
    $desc = [System.Windows.Automation.TreeScope]::Descendants
    $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
    $condition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
    $rows = @($window.FindAll($desc, $condition) | Where-Object { $_.Current.IsEnabled -and -not $_.Current.IsOffscreen })
    $diag.reason = "可见 ListItem 数 $($rows.Count)"
    if ($rows.Count -ne 1) { return }  # 本次独立目录只有一条问答
    $item = $rows[0]; $rect = $item.Current.BoundingRectangle
    if ($rect.IsEmpty -or $rect.Width -lt 160 -or $rect.Height -lt 16) { return }
    $parts = @($item.FindAll($desc, [System.Windows.Automation.Condition]::TrueCondition))
    $title = @($parts | Where-Object { $_.Current.Name.Trim() -ceq 'd1 history' -and $_.Current.ControlType -ne [System.Windows.Automation.ControlType]::Button })
    $diag.reason = "未核实标题：行名「$($item.Current.Name)」，子项 $($parts.Count)"
    $labels = @($item.Current.Name) + @($parts | Where-Object { $_.Current.ControlType -ne [System.Windows.Automation.ControlType]::Button } | ForEach-Object { $_.Current.Name })
    # 名称合并时仍须完整匹配题名和 fmtTime 的时间，不能只匹配前缀。
    $merged = '^\s*d1 history\s*(?:(?:[01]\d|2[0-3]):[0-5]\d|\d{1,2}月\d{1,2}日)\s*(?:删除)?\s*$'
    if (-not $title.Count -and -not ($labels -cmatch $merged) -and $item.Current.Name.Trim() -cne 'd1 history') { return }
    $parent = $walker.GetParent($item)
    $list = $null
    while ($parent -and -not $parent.Equals($window)) {
      if ($parent.Current.ControlType -eq [System.Windows.Automation.ControlType]::List) { $list = $parent; break }
      $parent = $walker.GetParent($parent)
    }
    if (-not $list) { $diag.reason = '未找到历史行所在的列表控件'; return }
    $listRect = $list.Current.BoundingRectangle
    $wr = New-Object Audit.W+RECT
    if ($listRect.IsEmpty -or $listRect.Width -lt 160 -or $listRect.Height -lt 4 -or
        -not [Audit.W]::GetWindowRect($hw, [ref]$wr)) {
      $diag.reason = '历史列表或主窗可见区域无效'; return
    }
    $titleRects = @(foreach ($t in $title) {
      $r = $t.Current.BoundingRectangle
      if (-not $r.IsEmpty -and $r.Width -ge 1 -and $r.Height -ge 1) {
        @{ left = $r.Left; top = $r.Top; right = $r.Right; bottom = $r.Bottom }
      }
    })
    $buttonRects = @(foreach ($part in $parts) {
      if ($part.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button) {
        $r = $part.Current.BoundingRectangle
        if (-not $r.IsEmpty -and $r.Width -ge 1 -and $r.Height -ge 1) {
          @{ left = $r.Left; top = $r.Top; right = $r.Right; bottom = $r.Bottom }
        }
      }
    })
    $pick = D1HistoryPick @{ left = $rect.Left; top = $rect.Top; right = $rect.Right; bottom = $rect.Bottom } @{ left = $listRect.Left; top = $listRect.Top; right = $listRect.Right; bottom = $listRect.Bottom } @{ left = $wr.Left; top = $wr.Top; right = $wr.Right; bottom = $wr.Bottom } $titleRects $buttonRects
    $diag.reason = $pick.reason
    if ($pick.reason) { return }
    $pt = New-Object System.Windows.Point($pick.x, $pick.y)
    if ([Audit.W]::RootAt($pick.x, $pick.y) -ne $hw) { $diag.reason = '落点不在本次主窗或已被遮挡'; return }
    $hit = [System.Windows.Automation.AutomationElement]::FromPoint($pt)
    $guard = D1HistoryHitCheck $hit $item $window $walker $merged
    $diag.reason = $guard.reason
    if (-not $guard.ok) { return }
    return @{ x = $pick.x; y = $pick.y; hwnd = $hw; role = $guard.role; item = $item }
  } catch [System.Windows.Automation.ElementNotAvailableException] { $diag.reason = 'UIA 历史行已更新' }
    catch [System.Runtime.InteropServices.COMException] { $diag.reason = $_.Exception.Message }
}
function D1History {
  D2Click (D2Target '悬浮球' '历史记录' -Control Button) 'history'
  $diag = @{ reason = '主窗口不可见或焦点不符' }
  try {
    [void](D2Wait { D1HistoryPoint } '未验历史记录' 5000)
    Start-Sleep -Milliseconds 500
    $row = D2Wait { D1HistoryPoint } '未验历史记录' 1500
  } catch { throw "未验历史记录：$($diag.reason)" }
  M 'listed'
  # hover 会显出该行的删除按钮；移入后重查 UIA 树、原控件和落点才按下。
  MoveTo $row.x $row.y; Start-Sleep -Milliseconds 150
  $again = D1HistoryPoint
  if (-not $again -or -not $again.item.Equals($row.item) -or $again.x -ne $row.x -or $again.y -ne $row.y -or
      [Audit.W]::RootAt($row.x, $row.y) -ne $inputWindow -or [System.Windows.Forms.Cursor]::Position.X -ne $row.x -or
      [System.Windows.Forms.Cursor]::Position.Y -ne $row.y) { throw '移入后不能再次确认同一历史行和安全标题落点' }
  M "hit:reopen $($again.role) ($($row.x),$($row.y)) pid=$script:appPid"
  LDown; Start-Sleep -Milliseconds 90; M 'reopen'; LUp
  $restored = D2Target '悬浮球' 'D1 history answer' 3000 -Control Text
  if ($restored.hwnd -ne $inputWindow) { throw '未在原主窗口恢复历史回答' }
  Start-Sleep -Milliseconds 500
  M 'restored'
}
function D1CheckStartupLog([string]$text, [string[]]$allowed) {
  # applog.rs 每行立即 flush。只认完整日志行；不靠目录尾缀或相同的 GUID 猜测。
  $logDirs = [regex]::Match($text, '(?m) 数据目录 ([^\r\n]+)\r?\n')
  $logCfg = [regex]::Match($text, '(?m) 配置目录 ([^\r\n]+)，划词 ([^\r\n]+)\r?\n')
  if (-not $logDirs.Success) { return '日志尚无完整数据目录行' }
  if (-not $logCfg.Success) { return '日志尚无完整配置目录/划词行' }
  foreach ($entry in @($logDirs, $logCfg)) {
    $actual = $entry.Groups[1].Value
    if ($actual.StartsWith('\\?\')) { $actual = $actual.Substring(4) }
    if ($actual -notin $allowed) { throw "启动目录不符：$($entry.Value.Trim())；预期 $($allowed -join ' / ')" }
  }
  if ($logCfg.Groups[2].Value -cne 'false') { throw '本次配置未关闭划词' }
  if ($text -match '(?m) history db: ([^\r\n]+)') { throw "程序打开历史库失败：$($Matches[1])" }
}
function D1Audits {
  Add-Type -AssemblyName WindowsBase, UIAutomationClient, UIAutomationTypes
  foreach ($run in @(
    @{ id = 's31_超出预算卡'; title = '本地假模型 → 用满 5 万 → 再给 2 万 → 继续'; act = { D1Budget } },
    @{ id = 's34_历史记录'; title = '本地合成问答 → 新对话 → 历史记录 → 回到原问答'; act = { D1History } }
  )) {
    if (-not (Want $run.id)) { continue }
    $ExeDir = Join-Path $work ('d1-' + [Guid]::NewGuid().ToString('N'))
    $ExeFull = Join-Path $ExeDir 'floatball.exe'
    $data = Join-Path $ExeDir 'data'; $cfg = Join-Path $data 'config.json'
    $appLog = Join-Path $data 'logs\floatball.log'
    $prepErr = $null
    try {
      if ($SW -ne 1024 -or $SH -ne 768) { throw 'D1 需要与原型一致的 1024×768 桌面' }
      if ($mockErr -or $mock.HasExited) { throw '未核实本次本机假模型监听，拒绝发送' }
      New-Item -ItemType Directory $data | Out-Null
      Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $ExeFull
      & $py (Join-Path $PSScriptRoot 'audit_patch_config.py') $cfg ($BX - 48) ($BY - 48) --d1 | Out-Null
      if ($LASTEXITCODE -ne 0) { throw '初始化 D1 隔离配置失败' }
      Start-App; MoveTo 120 700
      # 冷启动时会先出现两个 16×16 辅助窗，Start-App 的 MainRect 不能代表 Tauri 已经完成 setup。
      $db = Join-Path $data 'history.db'
      $longData = [Audit.W]::LongDirectory($data)
      $gate = @{ reason = '等待程序初始化' }
      try {
        $main = D2Wait {
          if ($script:proc.HasExited) { throw "便携程序提前退出，exit=$($script:proc.ExitCode)" }
          $gate.reason = '未创建本次便携日志'
          if (-not [IO.File]::Exists($appLog)) { return }
          $gate.reason = '正在核对便携启动日志'
          $gate.reason = D1CheckStartupLog (Get-Content -LiteralPath $appLog -Raw -Encoding UTF8) @($data, $longData)
          if ($gate.reason) { return }
          $h = D2Window '悬浮球'
          $gate.reason = "同 PID 主窗未就绪，HWND=$h"
          if ($h -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($h)) { return }
          # store.rs 在 setup 中启用 WAL，不能靠等首次对话或关闭连接触发 checkpoint。
          $file = [IO.FileInfo]::new($db); $wal = [IO.FileInfo]::new("$db-wal")
          $gate.reason = "主窗 HWND=$h 已可见，仍未创建本次 history.db"
          if (-not $file.Exists) { return }
          $gate.dbBytes = $file.Length
          $gate.walBytes = if ($wal.Exists) { $wal.Length } else { 0 }
          $gate.reason = "主窗 HWND=$h 已可见，history.db=$($gate.dbBytes) B，WAL=$($gate.walBytes) B，未见数据页"
          # 只有 WAL 头（32 B）和帧头（24 B）还不够。
          if ($gate.dbBytes -gt 0 -or $gate.walBytes -gt 56) { return $h }
        } '便携启动超时' 15000
      } catch { throw "D1 PID=$script:appPid，目录 $longData；$($_.Exception.Message)；$($gate.reason)" }
      Note $run.id "便携启动核实 PID=$script:appPid HWND=$main，短路径展开=$($data -ne $longData)，history.db=$($gate.dbBytes) B，WAL=$($gate.walBytes) B"
      if ($run.id.StartsWith('s31')) {
        $inputWindow = D1Input 'd1 budget' -Budget
      } else {
        $inputWindow = D1Input 'd1 history'
        if ([Audit.W]::GetForegroundWindow() -ne $inputWindow) { throw '输入后焦点已离开悬浮球' }
        Key 0x0D
        [void](D2Target '悬浮球' 'D1 history answer' 8000 -Control Text)
        [void](D2Target '悬浮球' '存为技能' 3000 -Control Button)
        D2Click (D2Target '悬浮球' '新对话' -Control Button)
        Start-Sleep -Milliseconds 700
        [void](D2Target '悬浮球' '新对话' -Control Text)
      }
    } catch { $prepErr = $_.Exception.Message }
    Scene $run.id $run.title 'full' 25 300 {
      if ($prepErr) { throw $prepErr }
      & $run.act
    }
    Stop-D2App
    if (Test-Path -LiteralPath $appLog) { Copy-Item -LiteralPath $appLog -Destination (Join-Path $Out ($run.id + '.log')) }
  }
}

# ── 准备：壁纸（填充，和原型的 cover 一样）、最小化别的窗口、假模型、要删的测试文件 ──
if ($Only -ceq 's36') {
  if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $SW -ne 1024 -or $SH -ne 768 -or
      [Diagnostics.Process]::GetProcessesByName('floatball').Length) { throw 's36 仅限无既有实例的 1024×768 GitHub 托管审计机' }
  $w = (Resolve-Path (Join-Path $Root 'design-reference/wallpaper.jpg')).Path
  if (-not $Wallpaper -or (Resolve-Path -LiteralPath $Wallpaper).Path -ne $w) { throw 's36 需要原型壁纸' }
  Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name WallpaperStyle -Value '10'
  Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name TileWallpaper -Value '0'
  if (-not [Audit.W]::SystemParametersInfoW(0x0014, 0, $w, 3)) { throw 's36 未能设置原型壁纸' }
  Start-Sleep -Seconds 2
} elseif ($Wallpaper) {
  $w = (Resolve-Path $Wallpaper).Path
  Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name WallpaperStyle -Value '10'
  Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name TileWallpaper -Value '0'
  $wallSet = [Audit.W]::SystemParametersInfoW(0x0014, 0, $w, 3)
  Log "壁纸：$w 设置结果 $wallSet"
  if ($d1Only -and -not $wallSet) { throw 'D1 未能设置同原型壁纸' }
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
if ($Only -ceq 's36') {
  # 不进旧场景、通用截图和假模型流程；只清理本次启动。并排视频由 compare 用真实帧时标生成。
  $py = (Get-Command python).Source
  $script:starts = 0
  try { GrabAudit } finally { $rec.Stop(); Stop-D2App }
  return
}
$work = Join-Path $env:TEMP 'fb-audit'; New-Item -ItemType Directory -Force $work | Out-Null
if ($d1Only) { $mockArg = '--d1' } else {
  $delFile = Join-Path $work 'dup-copy.txt'; Set-Content -Encoding UTF8 $delFile '审计：重复的文件，假模型会要求删除它'
  $mockArg = "`"$delFile`""
}
$py = (Get-Command python -ErrorAction SilentlyContinue).Source
if (-not $py) { $py = (Get-Command py -ErrorAction SilentlyContinue).Source }
# 单独量 cpu 不需要启动或探测假模型；混录仍沿用原场景的准备流程。
$mock = $null
if ($Only -cne 'cpu') {
$mockPath = Join-Path $PSScriptRoot 'audit_mock_llm.py'
$mock = Start-Process -FilePath $py -ArgumentList @("`"$mockPath`"", '8765', $mockArg) -PassThru -WindowStyle Hidden
# Python 冷启动有时超过 2 秒：最多等 15 秒
$mockErr = ''
for ($k = 0; $k -lt 15; $k++) {
  Start-Sleep -Seconds 1
  if ($d1Only) {
    $mockErr = '未找到本次启动的本机假模型监听'
    if ($mock.HasExited) { break }
    if (Get-NetTCPConnection -State Listen -LocalAddress '127.0.0.1' -LocalPort 8765 -OwningProcess $mock.Id -ErrorAction SilentlyContinue) { $mockErr = ''; break }
    continue
  }
  try { $null = Invoke-WebRequest -UseBasicParsing http://127.0.0.1:8765/v1/models -TimeoutSec 5; $mockErr = ''; Log "假模型已启动（等了 $($k + 1) 秒）"; break } catch { $mockErr = $_.Exception.Message }
}
if ($mockErr) { Note 'setup' "假模型没起来：$mockErr" }
}

$script:starts = 0
# 小球透镜底图：第一次截图时探测「窗口不进截图」要等多久才生效，写进 floatball.log（见 commands/capture.rs lens::probe_wait）
$env:FLOATBALL_LENS_PROBE = '1'
# 专门调度补录时，旧前缀的动作和未加 Want 的旧截图也不执行；混录时旧行为原样保留。
$d2Only = $Only -and -not ($Only.Split(',') | Where-Object { $_ -notin 's25', 's26', 's27', 's28', 's30' })
if ($script:S32UndoOnly) { $d2Only = $true }
if ($script:S34bOnly) { $d2Only = $true }
if ($script:S33SlashOnly) { $d2Only = $true }
try { if ($d1Only) { D1Audits } elseif (-not $d2Only) {
  Start-App; Shot '00_第一次启动'; Reset-App
  Shot '01_小球待机'

  Scene 's01_待机呼吸' '待机：呼吸、漂浮、眨眼' 'orb' 30 3000 { MoveTo 120 700 }
  if (Want 's01') { Shot '01b_小球透镜'; Res '待机（收起、桌面不变：每 3 秒按指纹查一次）' 30 }
  # 小球左下角放一个走秒的小钟（26×16，在截图区域里、窗口外面）：只变零星几个像素，不该触发重截（日志「不重截」）
  if (Want 's01') {
    $cf = New-Object System.Windows.Forms.Form
    $cf.FormBorderStyle = 'None'; $cf.TopMost = $true; $cf.ShowInTaskbar = $false; $cf.StartPosition = 'Manual'
    $cf.Location = New-Object System.Drawing.Point(($BX - 79), ($BY + 40)); $cf.Size = New-Object System.Drawing.Size(26, 16)
    $cf.BackColor = [System.Drawing.Color]::FromArgb(30, 30, 40)
    $cl = New-Object System.Windows.Forms.Label; $cl.Dock = 'Fill'; $cl.ForeColor = [System.Drawing.Color]::White
    $cl.Font = New-Object System.Drawing.Font('Consolas', 9); $cl.TextAlign = 'MiddleCenter'
    $cf.Controls.Add($cl); $cl.Text = (Get-Date).ToString('ss'); $cf.Show()
    # WinForms 第一次 Show 会把窗口撑到最小 136×39：Show 之后再设一次大小
    $cf.MinimumSize = New-Object System.Drawing.Size(1, 1); $cf.Size = New-Object System.Drawing.Size(26, 16)
    $cf.Location = New-Object System.Drawing.Point(($BX - 79), ($BY + 40))
    Log "走秒小钟出现 $($cf.Bounds)"
    # 小钟刚出现那一下是一块新窗口，该重截一次；等 12 秒（至少三次检查）让它截完，之后只变秒数
    $ct = Get-Date
    while (((Get-Date) - $ct).TotalSeconds -lt 12) { $cl.Text = (Get-Date).ToString('ss'); [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 200 }
    Log '走秒小钟开始'
    $ct = Get-Date
    while (((Get-Date) - $ct).TotalSeconds -lt 21) { $cl.Text = (Get-Date).ToString('ss'); [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 200 }
    Shot '01c_走秒小钟'
    $cf.Close(); $cf.Dispose()
    Log '走秒小钟结束'
  }

  Scene 's02_悬停眼睛跟随' '指针绕球一圈再移到球上：眼睛跟随、高光视差、好奇' 'orb' 30 1200 {
    MoveTo ($BX - 150) $BY; M 'circle'
    for ($i = 0; $i -le 60; $i++) { $a = [Math]::PI * 2 * $i / 60 + [Math]::PI; MoveTo ([int]($BX + 140 * [Math]::Cos($a))) ([int]($BY + 140 * [Math]::Sin($a))); Start-Sleep -Milliseconds 30 }
    M 'onto'; Glide ($BX - 140) $BY $BX $BY 400
  }
  MoveTo 120 700; Start-Sleep -Milliseconds 800

  if (Want 'cpu') {
    # 小球收起、醒着。每段 10 秒：远处不动（4Hz 读光标、不发事件）/ 远处一直动（4Hz）/ 球附近一直动（30Hz + 眼睛动画）
    Ensure-Collapsed; MoveTo 120 700; Start-Sleep -Seconds 2
    CpuPhase '待机·光标在远处不动' 10000 { MoveTo 120 700 }
    CpuPhase '待机·光标在远处一直动' 10000 { Circle 260 600 100 10000 }
    CpuPhase '待机·光标在球附近一直动' 10000 { Circle $BX $BY 140 10000 }
    MoveTo 120 700; Start-Sleep -Seconds 1
    CpuPhase '待机·光标在远处不动（第二次）' 10000 { MoveTo 120 700 }
    if ($script:cpuEvidence) { CpuStillAudit }
    # 睡着：cursor.rs 的 SLEEP_POLL 每 50ms 读一次光标，宽限期后移动可唤醒；静止量两段各 10 秒。
    RClick $BX $BY; Start-Sleep -Milliseconds 900
    for ($k = 0; $k -lt 10; $k++) { Key 0x28 }   # ↓ 10 次 = 第 10 项「睡眠」（同 s11）
    Key 0x0D; MoveTo 120 700; Start-Sleep -Seconds 3   # 过了入睡后 1.2 秒的宽限再量
    # 计时前只截静态球区，不动光标。两张都要人工核对睡相，不能仅凭菜单动作认定已入睡。
    if ($script:cpuEvidence) { Shot 'cpu_sleep_before_1' $REG.orb }
    CpuPhase '睡眠·光标静止' 10000 { }
    if ($script:cpuEvidence) { Shot 'cpu_sleep_before_2' $REG.orb }
    CpuPhase '睡眠·光标静止（第二次）' 10000 { }
    # 唤醒延迟：光标一动起算，多久球上不再是睡觉（用截图里眼睛的亮度判断太绕，这里看 Rust 发「动了」到网页醒的整条链：每 20ms 截一小块球心，亮度跳上去的那一帧）
    $wk = [Diagnostics.Stopwatch]::StartNew(); MoveTo 200 700; $woke = -1
    $r0 = $null
    while ($wk.ElapsedMilliseconds -lt 1500) {
      $bm = New-Object System.Drawing.Bitmap 24, 12; $g = [System.Drawing.Graphics]::FromImage($bm); $g.CopyFromScreen($BX - 12, $BY - 10, 0, 0, $bm.Size); $g.Dispose()
      $sum = 0; for ($x = 0; $x -lt 24; $x += 2) { for ($y = 0; $y -lt 12; $y += 2) { $c = $bm.GetPixel($x, $y); $sum += $c.R + $c.G + $c.B } }; $bm.Dispose()
      if ($null -eq $r0) { $r0 = $sum } elseif ($sum -gt $r0 * 1.35) { $woke = $wk.ElapsedMilliseconds; break }
      Start-Sleep -Milliseconds 20
    }
    Log ("唤醒：光标一动到球心眼睛亮起 {0} ms（-1 = 1.5 秒内没看到）" -f $woke)
    $script:cpu += [pscustomobject]@{ phase = '唤醒延迟（光标一动到眼睛亮起）'; ms = $woke }
    Start-Sleep -Milliseconds 800; MoveTo 120 700; Start-Sleep -Seconds 1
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
  if (Want 's12') {
    # 卡片随内容长高、窗口按最高留好：卡片上面透明的那一截要让给桌面（SetWindowRgn），卡片和胶囊照旧接鼠标
    $hw = [Audit.W]::MainWindowOf([uint32]$script:appPid); $wr = New-Object Audit.W+RECT
    if ($hw -ne [IntPtr]::Zero -and [Audit.W]::GetWindowRect($hw, [ref]$wr)) {
      $mx = [int](($wr.Left + $wr.Right) / 2)
      $hits = foreach ($dy in 6, 40, 80) { $y = $wr.Top + $dy; "窗口顶 +$dy → " + $(if ([Audit.W]::PidAt($mx, $y) -eq $script:appPid) { '小球' } else { '桌面/后面的窗口' }) }
      $hits += foreach ($dy in 30, 120) { $y = $wr.Bottom - $dy; "窗口底 -$dy → " + $(if ([Audit.W]::PidAt($mx, $y) -eq $script:appPid) { '小球' } else { '桌面/后面的窗口' }) }
      Note 's12' ("点击落点（窗口 {0},{1} {2}×{3}）：{4}" -f $wr.Left, $wr.Top, ($wr.Right - $wr.Left), ($wr.Bottom - $wr.Top), ($hits -join '；'))
      Shot 's12_停住'
    } else { Note 's12' '没找到小球窗口，量不了点击落点' }
  }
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

  # 截屏提问：Alt+S 打开选区 → 拖框（250,200）→（650,480）→ 动作栏；再按回车点「问问它」（焦点在它上面，和点一下一样）：
  # 缩略图飞向小球、小球吞一口、打开对话。原型 audit_proto.py 的 s18 / s18b 做同样的动作
  Scene 's18_截屏提问' 'Alt+S：截屏选区，拖框选区域，弹出动作栏' 'full' 15 900 {
    MoveTo 300 300; M 'key'; TypeText '%s'; Start-Sleep -Milliseconds 1500
    MoveTo 250 200; Start-Sleep -Milliseconds 150; M 'down'; LDown; Glide 250 200 650 480 450; Start-Sleep -Milliseconds 80; LUp; M 'up'
  }
  Shot 's18_截屏提问'
  Scene 's18b_截屏飞行' '点「问问它」：缩略图飞进小球，吞一口，打开对话' 'full' 30 3500 { M 'ask'; Key 0x0D }
  Shot 's18b_截屏飞行后'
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

  # 交给终端照原型在对话卡片的「⋯」里（不在右键菜单里）：打开对话卡片 → 点「⋯」→ 交给终端。
  # 照原型 Alt+Space 唤起只开胶囊（空对话不出卡），所以用「新对话」快捷键 Alt+N 打开卡片（原型这里点的也是开对话卡片的按钮 #chatBtn）
  Scene 's21_交给终端' '对话卡片「⋯」→ 交给终端' 'wide' 25 3000 {
    TypeText '%n'; Start-Sleep -Milliseconds 1200
    $more = D2Wait { S21More } '未验 s21：主窗内未找到唯一可点的「⋯」按钮（AutomationId=moreBtn 或精确可访问名称）' 3000
    Note 's21' "「⋯」定位 $($more.how)，中心 ($($more.x),$($more.y))"
    Click $more.x $more.y
    $item = D2Wait { S21MenuItem } '未验 s21：点「⋯」后菜单里未找到唯一可点的「交给终端」菜单项' 2500
    M 'enter'
    D2Click $item
    $panel = D2Wait { S21Panel } '未验 s21：点击「交给终端」后未打开面板' 3000
    M 'panel'
    Note 's21' "已打开交给终端面板（$($panel.how)），未点击「打开终端」"
  }
  Shot 's21_交给终端'
  Esc; Start-Sleep -Milliseconds 700; Esc; Start-Sleep -Milliseconds 500; Ensure-Collapsed

  # 技能库：右键 → 技能（第 7 项）→ 技能库窗口；再点「+ 新建技能」看编辑态
  Scene 's24_技能库' '右键 → 技能 → 技能库窗口' 'full' 15 2500 { RClick $BX $BY; Start-Sleep -Milliseconds 900; for ($k = 0; $k -lt 7; $k++) { Key 0x28 }; M 'enter'; Key 0x0D }
  Shot 's24_技能库'
  if (UiaClick '+ 新建技能') { Start-Sleep -Milliseconds 700; Shot 's24_技能库_新建' } else { Note 's24' '没找到「+ 新建技能」' }
  Esc; Start-Sleep -Milliseconds 400; Esc; Start-Sleep -Milliseconds 700; Ensure-Collapsed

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
  if (Want 's29_短卡片更多菜单') {
    Reset-App
    Scene 's29_短卡片更多菜单' '回答中短卡片：点标题「⋯」打开四项菜单，原位再点关闭' 'wide' 30 550 {
      # 假模型 slow 首字前停 2 秒，在卡片长高前完成两次点击；不借用 s12 的状态。
      AskQ 'slow please'; M 'sent'; Start-Sleep -Milliseconds 650
      $point = MorePoint
      $cx = $point[0]; $cy = $point[1]
      MoveTo $cx $cy; Start-Sleep -Milliseconds 150
      MoreClick 'moreDown' 'moreOpen' $cx $cy
      Start-Sleep -Milliseconds 520
      MoreClick 'againDown' 'moreClose' $cx $cy
    }
  }
}
  if (-not $d1Only) { D2Audits }
  if ($script:S32UndoOnly) { Invoke-S32UndoAudit }
  if ($script:S34bOnly) { Invoke-S34bFavAudit }
  if ($script:S33SlashOnly) { Invoke-S33SlashAudit }
} catch {
  Write-Host "::error::审计脚本出错：$($_.Exception.Message)"
  Write-Host $_.InvocationInfo.PositionMessage
  Write-Host $_.ScriptStackTrace
  Shot 'zz_出错时'
} finally {
  if ($rec) { try { $rec.Stop() } catch { } }
  if ($d2Only -or $d1Only) { Stop-D2App } else { Stop-App }
  if ($mock -and -not $mock.HasExited) { Stop-Process -Id $mock.Id -Force -ErrorAction SilentlyContinue }
}

# 日志：D1/D2 每个实录场景已单独留日志；旧录制照常收集其程序日志与配置。
if (-not ($d2Only -or $d1Only)) {
  $logs = Get-ChildItem $ExeDir, $env:LOCALAPPDATA, $env:APPDATA -Recurse -Filter floatball.log -ErrorAction SilentlyContinue | Where-Object { $_.FullName -notmatch 'fblog-' }
  $n = 0
  foreach ($f in $logs) { $n++; Copy-Item $f.FullName (Join-Path $Out "floatball-$n.log"); Log "日志 $($f.FullName)"; Get-Content $f.FullName -Encoding UTF8 | ForEach-Object { Write-Host "LOG $_" } }
  foreach ($f in (CfgFiles)) { if (Test-Path $f) { Copy-Item $f (Join-Path $Out ("config-" + (Split-Path (Split-Path $f) -Leaf) + ".json")) } }
}
$ml = Join-Path $Root 'audit_mock_llm.log'
if (Test-Path $ml) { Copy-Item $ml (Join-Path $Out 'audit_mock_llm.log') }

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
