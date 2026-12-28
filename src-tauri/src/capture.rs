//! 截屏提问：截鼠标所在的那块屏幕，缩到最长边 1600 像素，转成 JPEG data URL 交给前端。
//! macOS 第一次会弹屏幕录制权限；在 系统设置 → 隐私与安全性 → 屏幕与系统录音（旧版叫「屏幕录制」）里打开本应用后需重启应用。
//! Windows 不需要授权。

use base64::Engine;
use image::{imageops::FilterType, DynamicImage, ImageFormat};
use std::io::Cursor;

pub const MAX_SIDE: u32 = 1600;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // 只有 macOS 的权限检查用到
pub const SCREEN_PERMISSION: &str = "screen_permission";
pub const WINDOW_UNAVAILABLE: &str = "这个窗口截不了，改用截屏提问";

pub fn check_permission() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGPreflightScreenCaptureAccess() -> bool;
            fn CGRequestScreenCaptureAccess() -> bool;
        }
        if unsafe { !CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess() } {
            return Err(SCREEN_PERMISSION.into());
        }
    }
    Ok(())
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WindowKey {
    pub id: u32,
    pub pid: u32,
}

fn window_key(w: &xcap::Window) -> Option<WindowKey> {
    Some(WindowKey {
        id: w.id().ok()?,
        pid: w.pid().ok()?,
    })
}

fn eligible(pid: u32, own: u32, title: &str, width: u32, height: u32, minimized: bool) -> bool {
    pid != own && !title.trim().is_empty() && width > 0 && height > 0 && !minimized
}

fn find_window<T>(
    windows: impl IntoIterator<Item = T>,
    key: WindowKey,
    id: impl Fn(&T) -> Option<WindowKey>,
) -> Option<T> {
    windows.into_iter().find(|w| id(w) == Some(key))
}

#[cfg(windows)]
mod foreground {
    use super::WindowKey;
    use std::sync::Mutex;
    use windows::Win32::{
        Foundation::HWND,
        UI::{
            Accessibility::{SetWinEventHook, HWINEVENTHOOK},
            WindowsAndMessaging::{
                GetForegroundWindow, GetWindowThreadProcessId, EVENT_SYSTEM_FOREGROUND,
                WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
            },
        },
    };

    static LAST: Mutex<Option<WindowKey>> = Mutex::new(None);

    fn key(hwnd: HWND) -> Option<WindowKey> {
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        (pid != 0).then_some(WindowKey {
            id: hwnd.0 as u32,
            pid,
        })
    }

    extern "system" fn changed(
        _: HWINEVENTHOOK,
        _: u32,
        hwnd: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        if let Some(key) = key(hwnd) {
            *LAST.lock().unwrap() = Some(key);
        }
    }

    pub fn watch() {
        let active = current();
        *LAST.lock().unwrap() = active;
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.0.is_null() {
            log::warn!("无法跟踪前台窗口");
        }
    }

    pub fn current() -> Option<WindowKey> {
        let active = key(unsafe { GetForegroundWindow() })?;
        if active.pid == std::process::id() {
            *LAST.lock().unwrap()
        } else {
            Some(active)
        }
    }
}

#[cfg(windows)]
pub use foreground::current as foreground_window;
#[cfg(windows)]
pub use foreground::watch as watch_foreground;

#[cfg(not(windows))]
pub fn foreground_window() -> Option<WindowKey> {
    let windows = xcap::Window::all().ok()?;
    let own = std::process::id();
    let mut fallback = None;
    for w in windows {
        let Some(key) = window_key(&w) else { continue };
        if !eligible(
            key.pid,
            own,
            &w.title().unwrap_or_default(),
            w.width().unwrap_or(0),
            w.height().unwrap_or(0),
            w.is_minimized().unwrap_or(true),
        ) {
            continue;
        }
        if w.is_focused().unwrap_or(false) {
            return Some(key);
        }
        if fallback.is_none() {
            fallback = Some(key);
        }
    }
    fallback
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Window { key: WindowKey },
    Screen { id: u32 },
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(serde::Serialize)]
pub struct Source {
    target: Target,
    title: String,
    thumbnail: Option<String>,
}

pub fn sources() -> Result<Vec<Source>, String> {
    let screens = xcap::Monitor::all().map_err(|e| e.to_string())?;
    let num_screens = screens.len();
    let mut sources: Vec<_> = screens
        .into_iter()
        .enumerate()
        .filter_map(|(i, screen)| {
            let id = screen.id().ok()?;
            let title = if num_screens == 1 {
                "整个屏幕".into()
            } else {
                format!("整个屏幕 {}", i + 1)
            };
            Some(Source {
                target: Target::Screen { id },
                title,
                thumbnail: None,
            })
        })
        .collect();
    for window in xcap::Window::all().map_err(|e| e.to_string())? {
        let Some(key) = window_key(&window) else {
            continue;
        };
        let title = window.title().unwrap_or_default();
        if !eligible(
            key.pid,
            std::process::id(),
            &title,
            window.width().unwrap_or(0),
            window.height().unwrap_or(0),
            window.is_minimized().unwrap_or(true),
        ) {
            continue;
        }
        let thumbnail = window
            .capture_image()
            .ok()
            .and_then(|img| encode(DynamicImage::ImageRgba8(img).thumbnail(112, 72)).ok());
        sources.push(Source {
            target: Target::Window { key },
            title,
            thumbnail,
        });
    }
    Ok(sources)
}

pub fn capture_window(key: WindowKey) -> Result<String, String> {
    let unavailable = || WINDOW_UNAVAILABLE.to_string();
    let windows = xcap::Window::all().map_err(|_| unavailable())?;
    let window = find_window(windows, key, window_key)
        .filter(|_| key.pid != std::process::id())
        .ok_or_else(unavailable)?;
    if window.is_minimized().unwrap_or(true) {
        return Err(unavailable());
    }
    let img = window.capture_image().map_err(|_| unavailable())?;
    if img.pixels().all(|p| p.0[..3] == [0, 0, 0]) {
        return Err(unavailable());
    }
    encode(DynamicImage::ImageRgba8(img))
}

pub fn capture_monitor(id: u32) -> Result<String, String> {
    let monitor = xcap::Monitor::all()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|m| m.id().ok() == Some(id))
        .ok_or("找不到共享的屏幕")?;
    let img = monitor.capture_image().map_err(|e| e.to_string())?;
    encode(DynamicImage::ImageRgba8(img))
}

/// 自动提问用：看一眼共享的内容，缩成 PEEK_W×PEEK_H 的灰度（不编码、不保存、不外传），
/// 前端拿两次的差别判断画面变没变。x、y、w、h 是被看的窗口 / 屏幕在桌面上的位置（物理像素），眼睛瞥向它。
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(serde::Serialize, Debug)]
pub struct SharePeek {
    pub sig: Vec<u8>,
    /// Cells touched by our own pixels, including the triangle filter footprint.
    pub mask: Vec<bool>,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub const PEEK_W: u32 = 32;
pub const PEEK_H: u32 = 18;

/// own：本程序自己的遮挡物（xcap 的屏幕坐标，macOS 是 point）。共享整个屏幕时它们一直在动（眼睛、光弧、计时），
/// 先涂黑再比，不然画面永远「在变」
pub fn peek(target: Target, own: &[(i32, i32, u32, u32)]) -> Result<SharePeek, String> {
    match target {
        Target::Window { key } => {
            let unavailable = || WINDOW_UNAVAILABLE.to_string();
            let windows = xcap::Window::all().map_err(|_| unavailable())?;
            let window = find_window(windows, key, window_key)
                .filter(|_| key.pid != std::process::id())
                .ok_or_else(unavailable)?;
            if window.is_minimized().unwrap_or(true) {
                return Err(unavailable());
            }
            let img = window.capture_image().map_err(|_| unavailable())?;
            let (x, y) = (window.x().unwrap_or(0), window.y().unwrap_or(0));
            Ok(signature(img, x, y, &[]))
        }
        Target::Screen { id } => {
            let monitor = xcap::Monitor::all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|m| m.id().ok() == Some(id))
                .ok_or("找不到共享的屏幕")?;
            let scale = if cfg!(target_os = "macos") {
                monitor.scale_factor().map_err(|e| e.to_string())? as f64
            } else {
                1.0
            };
            let shot = Rect {
                x: monitor.x().map_err(|e| e.to_string())?,
                y: monitor.y().map_err(|e| e.to_string())?,
                w: monitor.width().map_err(|e| e.to_string())?,
                h: monitor.height().map_err(|e| e.to_string())?,
            };
            let x = (shot.x as f64 * scale).round() as i32;
            let y = (shot.y as f64 * scale).round() as i32;
            let img = monitor.capture_image().map_err(|e| e.to_string())?;
            let mapped: Vec<_> = own
                .iter()
                .map(|&(ox, oy, w, h)| {
                    let r =
                        win_in_image(Rect { x: ox, y: oy, w, h }, shot, img.width(), img.height());
                    (x + r.x, y + r.y, r.w, r.h)
                })
                .collect();
            Ok(signature(img, x, y, &mapped))
        }
    }
}

pub fn signature(
    mut img: image::RgbaImage,
    x: i32,
    y: i32,
    own: &[(i32, i32, u32, u32)],
) -> SharePeek {
    let (w, h) = img.dimensions();
    let mut mask = vec![false; (PEEK_W * PEEK_H) as usize];
    for &(ox, oy, ow, oh) in own {
        let (l, t) = ((ox - x).clamp(0, w as i32), (oy - y).clamp(0, h as i32));
        let r = (ox - x).saturating_add(ow as i32).clamp(0, w as i32);
        let b = (oy - y).saturating_add(oh as i32).clamp(0, h as i32);
        if l >= r || t >= b {
            continue;
        }
        let cell_w = w as f64 / PEEK_W as f64;
        let cell_h = h as f64 / PEEK_H as f64;
        for cy in 0..PEEK_H {
            let y = (cy as f64 + 0.5) * cell_h;
            for cx in 0..PEEK_W {
                let x = (cx as f64 + 0.5) * cell_w;
                if x + cell_w > l as f64
                    && x - cell_w < r as f64
                    && y + cell_h > t as f64
                    && y - cell_h < b as f64
                {
                    mask[(cy * PEEK_W + cx) as usize] = true;
                }
            }
        }
        for py in t..b {
            for px in l..r {
                img.put_pixel(px as u32, py as u32, image::Rgba([0, 0, 0, 255]));
            }
        }
    }
    let sig = DynamicImage::ImageRgba8(img)
        .resize_exact(PEEK_W, PEEK_H, FilterType::Triangle)
        .to_luma8()
        .into_raw();
    SharePeek {
        sig,
        mask,
        x,
        y,
        w,
        h,
    }
}

pub fn capture_at(x: i32, y: i32) -> Result<String, String> {
    let monitor = xcap::Monitor::from_point(x, y)
        .or_else(|_| {
            xcap::Monitor::all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .next()
                .ok_or_else(|| "没有找到显示器".to_string())
        })
        .map_err(|e| e.to_string())?;
    let img = monitor.capture_image().map_err(|e| {
        format!("截屏失败（macOS 请检查「屏幕与系统录音」或「屏幕录制」权限）：{e}")
    })?;
    encode(DynamicImage::ImageRgba8(img))
}

/// 卡片毛玻璃的底图：截下 (px, py) 所在的屏幕，取出窗口将要盖住的那一块，缩小并模糊。
/// x、y、w、h 是相对这块屏幕左上角的物理像素。只在 Windows 上用（macOS 截屏要授权，不为了好看去要权限）。
#[cfg(windows)]
pub fn backdrop_at(px: i32, py: i32, x: i32, y: i32, w: u32, h: u32) -> Result<String, String> {
    let monitor = xcap::Monitor::from_point(px, py).map_err(|e| e.to_string())?;
    let img = monitor.capture_image().map_err(|e| e.to_string())?;
    blur_region(DynamicImage::ImageRgba8(img), x, y, w, h)
}

/// 截下 (px, py) 所在的整块屏幕，连同这块屏幕左上角的物理坐标（右键菜单按下时预先截好，见 ctx_prefetch）
#[cfg(windows)]
pub fn monitor_shot_at(px: i32, py: i32) -> Result<(i32, i32, DynamicImage), String> {
    let monitor = xcap::Monitor::from_point(px, py).map_err(|e| e.to_string())?;
    let (x, y) = (
        monitor.x().map_err(|e| e.to_string())?,
        monitor.y().map_err(|e| e.to_string())?,
    );
    let img = monitor.capture_image().map_err(|e| e.to_string())?;
    Ok((x, y, DynamicImage::ImageRgba8(img)))
}

/// 设置窗口的玻璃底：整块屏幕缩到八分之一、模糊、提饱和度。x、y、w、h 是这块屏幕的物理像素位置和大小，
/// 页面按自己窗口的位置把对应那一块露出来。
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct ScreenBackdrop {
    pub url: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[cfg(windows)]
pub fn screen_backdrop(px: i32, py: i32) -> Result<ScreenBackdrop, String> {
    let monitor = xcap::Monitor::from_point(px, py)
        .or_else(|_| {
            xcap::Monitor::all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .next()
                .ok_or_else(|| "没有找到显示器".to_string())
        })
        .map_err(|e| e.to_string())?;
    let (x, y) = (
        monitor.x().map_err(|e| e.to_string())?,
        monitor.y().map_err(|e| e.to_string())?,
    );
    let img = monitor.capture_image().map_err(|e| e.to_string())?;
    screen_backdrop_of(x, y, DynamicImage::ImageRgba8(img))
}

/// 已经截好的整块屏幕（左上角在 x, y）做成玻璃底图
#[cfg(windows)]
pub fn screen_backdrop_of(x: i32, y: i32, img: DynamicImage) -> Result<ScreenBackdrop, String> {
    let (w, h) = (img.width(), img.height());
    Ok(ScreenBackdrop {
        url: blur_region(img, 0, 0, w, h)?,
        x,
        y,
        w,
        h,
    })
}

/// 取出一块、缩到八分之一再模糊：图很小，又快又省内存，放大回去正好是毛玻璃的糊。
#[cfg(any(windows, test))]
pub fn blur_region(img: DynamicImage, x: i32, y: i32, w: u32, h: u32) -> Result<String, String> {
    let inside = x >= 0
        && y >= 0
        && w >= 8
        && h >= 8
        && (x as u32).checked_add(w).is_some_and(|r| r <= img.width())
        && (y as u32).checked_add(h).is_some_and(|b| b <= img.height());
    if !inside {
        return Err("窗口不完全在这块屏幕里".into());
    }
    let small = img
        .crop_imm(x as u32, y as u32, w, h)
        .resize_exact(w / 8, h / 8, FilterType::Triangle)
        .blur(2.5);
    encode(saturate(small, 1.65))
}

/// 照原型 .x-glassy 的 backdrop-filter: saturate(165%)：按 CSS 滤镜规范的饱和度矩阵调色，让透过玻璃的桌面颜色更鲜一点
#[cfg(any(windows, test))]
pub fn saturate(img: DynamicImage, s: f32) -> DynamicImage {
    let mut rgb = img.to_rgb8();
    let m = [
        [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
    ];
    for p in rgb.pixels_mut() {
        let [r, g, b] = [p[0] as f32, p[1] as f32, p[2] as f32];
        for (i, row) in m.iter().enumerate() {
            p[i] = (row[0] * r + row[1] * g + row[2] * b)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
    DynamicImage::ImageRgb8(rgb)
}

// ── 小球透镜的底图（照原型：透镜把球身后的桌面折射进球里）──
// 截球心周围一块（物理像素），截之前先让窗口不进截图（见 commands::capture::lens_backdrop），
// 再按「窗口以外的像素」算指纹，桌面没变就不用重截。图只在内存里，不落盘、不上传。

/// 一块矩形：物理像素（macOS 上换算前是 point）
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl AsRef<[Rect]> for Rect {
    fn as_ref(&self) -> &[Rect] {
        std::slice::from_ref(self)
    }
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
impl Rect {
    fn right(&self) -> i64 {
        self.x as i64 + self.w as i64
    }
    fn bottom(&self) -> i64 {
        self.y as i64 + self.h as i64
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && (x as i64) < self.right() && y >= self.y && (y as i64) < self.bottom()
    }
}

/// 透镜底图：x、y、w、h 是实际截下的那块（物理像素，已裁到显示器里）；url 为空表示指纹没变、不用换图
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct LensShot {
    pub url: Option<String>,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub sig: u64,
}

/// 区域裁到显示器里（同一坐标系）；剩下不到 8×8 就不截
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn clip_rect(r: Rect, m: Rect) -> Option<Rect> {
    let x0 = (r.x as i64).max(m.x as i64);
    let y0 = (r.y as i64).max(m.y as i64);
    let x1 = r.right().min(m.right());
    let y1 = r.bottom().min(m.bottom());
    (x1 - x0 >= 8 && y1 - y0 >= 8).then_some(Rect {
        x: x0 as i32,
        y: y0 as i32,
        w: (x1 - x0) as u32,
        h: (y1 - y0) as u32,
    })
}

/// 窗口矩形换算到截图里（截图可能比物理区域大，比如 Retina 屏按 point 截出 2 倍图）
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn win_in_image(win: Rect, shot: Rect, iw: u32, ih: u32) -> Rect {
    let kx = iw as f64 / shot.w.max(1) as f64;
    let ky = ih as f64 / shot.h.max(1) as f64;
    let x0 = ((win.x - shot.x) as f64 * kx).floor();
    let y0 = ((win.y - shot.y) as f64 * ky).floor();
    let x1 = ((win.right() - shot.x as i64) as f64 * kx).ceil();
    let y1 = ((win.bottom() - shot.y as i64) as f64 * ky).ceil();
    Rect {
        x: x0 as i32,
        y: y0 as i32,
        w: (x1 - x0).max(0.0) as u32,
        h: (y1 - y0).max(0.0) as u32,
    }
}

/// 截图里窗口以外像素的指纹（FNV-1a）。win 是截图里的窗口矩形：小球自己在动（呼吸、眨眼），不能算进去。
/// 只留低 53 位：前端的 number 能原样带回来
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn sig_outside(img: &image::RgbaImage, win: impl AsRef<[Rect]>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for b in img
        .width()
        .to_le_bytes()
        .into_iter()
        .chain(img.height().to_le_bytes())
    {
        eat(b);
    }
    for (x, y, p) in img.enumerate_pixels() {
        if win.as_ref().iter().any(|r| r.contains(x as i32, y as i32)) {
            continue;
        }
        for b in &p.0[..3] {
            eat(*b);
        }
    }
    h & ((1u64 << 53) - 1)
}

/// 窗口以外变了的像素（任一通道差超过 tol）占窗口以外像素的比例（0–1）；大小不同算全变。
/// 透镜底图用它判断「桌面变了多少」：时钟秒数、光标旁的小提示这类零星变化不值得重截一次（重截时小球会从别人的录屏里消失约 50ms）
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn changed_outside(
    a: &image::RgbaImage,
    b: &image::RgbaImage,
    win: impl AsRef<[Rect]>,
    tol: u8,
) -> f64 {
    if a.dimensions() != b.dimensions() {
        return 1.0;
    }
    let (mut changed, mut n) = (0u64, 0u64);
    for (x, y, p) in a.enumerate_pixels() {
        if win.as_ref().iter().any(|r| r.contains(x as i32, y as i32)) {
            continue;
        }
        n += 1;
        let q = b.get_pixel(x, y);
        let mut d = 0u8;
        for (u, v) in p.0[..3].iter().zip(&q.0[..3]) {
            d = d.max(u.abs_diff(*v));
        }
        if d > tol {
            changed += 1;
        }
    }
    if n == 0 {
        0.0
    } else {
        changed as f64 / n as f64
    }
}

/// 排除自身没生效的样子：老系统（Windows 10 2004 之前）不认「不进截图」，窗口那块截出来是全黑
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn window_blacked_out(img: &image::RgbaImage, win: Rect) -> bool {
    let mut n = 0;
    for (x, y, p) in img.enumerate_pixels() {
        if win.contains(x as i32, y as i32) {
            if p.0[..3].iter().any(|&c| c > 3) {
                return false;
            }
            n += 1;
        }
    }
    n > 0
}

/// 用一张干净的旧截图（只有桌面，窗口当时不进截图）补上新截图里窗口盖住的那几块，这样不用再把窗口设成「不进截图」，
/// 别人的录屏 / 共享屏幕里小球不会闪没一下。plain、rect 是新截的图和它的区域，masks 是新图里窗口的矩形。
/// 只有这几种情况才补：旧图每像素对应的屏幕大小和新图一样、旧图盖住全部窗口矩形、窗口四周 band 像素宽的一圈
/// （新图里看得见的桌面）和旧图比变了的（任一通道差 > tol）不到 area —— 窗口挪过来、视频贴着球放都会过不了这一关，返回空，照旧藏窗口重截
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub fn fill_from_clean(
    plain: &image::RgbaImage,
    rect: Rect,
    masks: &[Rect],
    clean: &image::RgbaImage,
    clean_rect: Rect,
    band: u32,
    tol: u8,
    area: f64,
) -> Option<image::RgbaImage> {
    let kx = plain.width() as f64 / rect.w.max(1) as f64;
    let ky = plain.height() as f64 / rect.h.max(1) as f64;
    let cx = clean.width() as f64 / clean_rect.w.max(1) as f64;
    let cy = clean.height() as f64 / clean_rect.h.max(1) as f64;
    if (kx - cx).abs() > 0.01 || (ky - cy).abs() > 0.01 {
        return None;
    }
    let dx = ((rect.x as i64 - clean_rect.x as i64) as f64 * kx).round() as i64;
    let dy = ((rect.y as i64 - clean_rect.y as i64) as f64 * ky).round() as i64;
    let (cw, ch) = (clean.width() as i64, clean.height() as i64);
    let old = |x: u32, y: u32| {
        let (u, v) = (x as i64 + dx, y as i64 + dy);
        if u >= 0 && v >= 0 && u < cw && v < ch {
            Some(*clean.get_pixel(u as u32, v as u32))
        } else {
            None
        }
    };
    let b = band as i32;
    let ring: Vec<Rect> = masks
        .iter()
        .map(|m| Rect {
            x: m.x - b,
            y: m.y - b,
            w: m.w + 2 * band,
            h: m.h + 2 * band,
        })
        .collect();
    let mut out = plain.clone();
    let (mut changed, mut n) = (0u64, 0u64);
    for (x, y, p) in out.enumerate_pixels_mut() {
        let (xi, yi) = (x as i32, y as i32);
        if masks.iter().any(|r| r.contains(xi, yi)) {
            *p = old(x, y)?;
        } else if ring.iter().any(|r| r.contains(xi, yi)) {
            let q = old(x, y)?;
            n += 1;
            let d = p.0[..3]
                .iter()
                .zip(&q.0[..3])
                .map(|(u, v)| u.abs_diff(*v))
                .max()
                .unwrap_or(0);
            if d > tol {
                changed += 1;
            }
        }
    }
    if n >= 64 && (changed as f64) < area * n as f64 {
        Some(out)
    } else {
        None
    }
}

/// 两张同样大小的截图在窗口那块的平均差（0–255），探测排除自身要等多久时用
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn window_diff(a: &image::RgbaImage, b: &image::RgbaImage, win: Rect) -> f64 {
    if a.dimensions() != b.dimensions() {
        return 255.0;
    }
    let (mut t, mut n) = (0u64, 0u64);
    for (x, y, p) in a.enumerate_pixels() {
        if win.contains(x as i32, y as i32) {
            let q = b.get_pixel(x, y);
            for (u, v) in p.0[..3].iter().zip(&q.0[..3]) {
                t += u.abs_diff(*v) as u64;
            }
            n += 3;
        }
    }
    if n == 0 {
        0.0
    } else {
        t as f64 / n as f64
    }
}

/// 截下一块（物理像素，整个虚拟桌面的坐标）：找到区域中心所在的显示器，裁到显示器里再截。
/// 返回实际截下的那块（物理像素）和图。macOS 的显示器坐标是 point，换算时除以 scale_factor
#[cfg(any(windows, target_os = "macos"))]
pub fn grab_region(r: Rect) -> Result<Option<(Rect, image::RgbaImage)>, String> {
    let (cx, cy) = (r.x + r.w as i32 / 2, r.y + r.h as i32 / 2);
    for m in xcap::Monitor::all().map_err(|e| e.to_string())? {
        let s = if cfg!(target_os = "macos") {
            m.scale_factor().unwrap_or(1.0).max(0.5) as f64
        } else {
            1.0
        };
        let (mx, my, mw, mh) = (
            m.x().map_err(|e| e.to_string())?,
            m.y().map_err(|e| e.to_string())?,
            m.width().map_err(|e| e.to_string())?,
            m.height().map_err(|e| e.to_string())?,
        );
        let phys = Rect {
            x: (mx as f64 * s).round() as i32,
            y: (my as f64 * s).round() as i32,
            w: (mw as f64 * s).round() as u32,
            h: (mh as f64 * s).round() as u32,
        };
        if !phys.contains(cx, cy) {
            continue;
        }
        let Some(c) = clip_rect(r, phys) else {
            return Ok(None);
        };
        // 换成相对显示器的坐标（macOS 是 point），向外取整后再裁一次
        let px0 = (((c.x - phys.x) as f64) / s).floor().max(0.0) as u32;
        let py0 = (((c.y - phys.y) as f64) / s).floor().max(0.0) as u32;
        let px1 = ((((c.right() - phys.x as i64) as f64) / s).ceil() as u32).min(mw);
        let py1 = ((((c.bottom() - phys.y as i64) as f64) / s).ceil() as u32).min(mh);
        if px1 <= px0 || py1 <= py0 {
            return Ok(None);
        }
        let img = m
            .capture_region(px0, py0, px1 - px0, py1 - py0)
            .map_err(|e| e.to_string())?;
        let actual = Rect {
            x: phys.x + (px0 as f64 * s).round() as i32,
            y: phys.y + (py0 as f64 * s).round() as i32,
            w: ((px1 - px0) as f64 * s).round() as u32,
            h: ((py1 - py0) as f64 * s).round() as u32,
        };
        return Ok(Some((actual, img)));
    }
    Ok(None)
}

/// 透镜底图转成 PNG data URL（无损：透镜逐像素取样，JPEG 的方块在球里会被放大）
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn encode_png(img: image::RgbaImage) -> Result<String, String> {
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .to_rgb8()
        .write_to(&mut buf, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(buf.into_inner())
    ))
}

/// macOS：只看有没有屏幕录制权限，不弹授权（不为了好看去要权限）；Windows 不需要
#[cfg(any(windows, target_os = "macos"))]
pub fn screen_access() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGPreflightScreenCaptureAccess() -> bool;
        }
        unsafe { CGPreflightScreenCaptureAccess() }
    }
    #[cfg(windows)]
    {
        true
    }
}

pub fn encode(img: DynamicImage) -> Result<String, String> {
    let (w, h) = (img.width(), img.height());
    let img = if w.max(h) > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle)
    } else {
        img
    };
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img.to_rgb8())
        .write_to(&mut buf, ImageFormat::Jpeg)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(buf.into_inner())
    ))
}

/// 拖进来的文件：只读文本，最多 200 KB
pub fn read_text_file(path: &str) -> Result<(String, String), crate::error::AppError> {
    use crate::error::{AppError, ErrorKind};
    let p = std::path::Path::new(path);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let meta = std::fs::metadata(p)?;
    if meta.is_dir() {
        return Err(AppError::new(
            ErrorKind::Invalid,
            format!("「{name}」是文件夹，暂时只支持文本文件"),
        ));
    }
    if meta.len() > 200 * 1024 {
        return Err(AppError::new(
            ErrorKind::Invalid,
            format!("「{name}」超过 200 KB，暂时只读小文本文件"),
        ));
    }
    let bytes = std::fs::read(p)?;
    let text = String::from_utf8(bytes).map_err(|_| {
        AppError::new(
            ErrorKind::Invalid,
            format!("「{name}」不是文本文件（PDF、图片等之后支持）"),
        )
    })?;
    Ok((name, text))
}

/// 截屏选区（原型 openGrab）：截下 (x, y) 所在的整块屏幕，连同这块屏幕的位置、缩放和上面各窗口的位置。
/// 整张图留在内存里，选好区域后按选区裁（见 crop_logical）；显示用的那份不缩小，选区窗口里看着和屏幕一样清楚。
pub struct GrabShot {
    pub img: image::RgbaImage,
    /// 这块屏幕左上角（物理像素）
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub windows: Vec<GrabWin>,
}

/// 屏幕上的一个窗口，相对这块屏幕左上角的逻辑像素（= 选区窗口里的 CSS 像素）；第一个在最上面
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct GrabWin {
    pub l: f64,
    pub t: f64,
    pub w: f64,
    pub h: f64,
    pub title: String,
}

/// 窗口的外框（Windows 用 DWM 的可见外框，不含看不见的拖拽边；xcap 给的是客户区，不含标题栏）
#[cfg(windows)]
fn frame_of(w: &xcap::Window) -> Option<(i32, i32, u32, u32)> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    let hwnd = w.id().ok()? as usize as HWND;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            &mut r as *mut RECT as *mut core::ffi::c_void,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    (hr == 0 && r.right > r.left && r.bottom > r.top).then(|| {
        (
            r.left,
            r.top,
            (r.right - r.left) as u32,
            (r.bottom - r.top) as u32,
        )
    })
}

#[cfg(not(windows))]
fn frame_of(w: &xcap::Window) -> Option<(i32, i32, u32, u32)> {
    Some((w.x().ok()?, w.y().ok()?, w.width().ok()?, w.height().ok()?))
}

/// 把一个窗口外框（物理像素）换成相对屏幕 (mx, my) 的逻辑像素，并裁到屏幕 mw×mh 以内；整个不在这块屏幕上就不要
pub fn to_logical(
    frame: (i32, i32, u32, u32),
    screen: (i32, i32, u32, u32),
    scale: f64,
) -> Option<(f64, f64, f64, f64)> {
    let (fx, fy, fw, fh) = frame;
    let (mx, my, mw, mh) = screen;
    let l = (fx - mx).max(0);
    let t = (fy - my).max(0);
    let r = (fx + fw as i32 - mx).min(mw as i32);
    let b = (fy + fh as i32 - my).min(mh as i32);
    if r - l < 8 || b - t < 8 {
        return None;
    }
    let s = if scale > 0.0 { scale } else { 1.0 };
    Some((
        l as f64 / s,
        t as f64 / s,
        (r - l) as f64 / s,
        (b - t) as f64 / s,
    ))
}

fn grab_monitor(x: i32, y: i32) -> Result<xcap::Monitor, String> {
    xcap::Monitor::from_point(x, y)
        .or_else(|_| {
            xcap::Monitor::all()
                .map_err(|e| e.to_string())?
                .into_iter()
                .next()
                .ok_or_else(|| "没有找到显示器".to_string())
        })
        .map_err(|e| e.to_string())
}

fn grab_image(monitor: &xcap::Monitor) -> Result<image::RgbaImage, String> {
    monitor
        .capture_image()
        .map_err(|e| format!("截屏失败（macOS 请检查「屏幕与系统录音」或「屏幕录制」权限）：{e}"))
}

/// 选区窗口里垫在底下的那张：小球还显示着时截的（原型里球留在遮罩下面一起变暗），只用来显示，不拿来裁
#[cfg(not(windows))] // Windows 截屏时小球不进截图（见 commands::capture::grab_start_live），用不着这张
pub fn grab_backdrop(x: i32, y: i32) -> Result<image::RgbaImage, String> {
    grab_image(&grab_monitor(x, y)?)
}

/// 小球中心（物理像素）换成相对屏幕 (mx, my) 的逻辑像素；不在这块屏幕上就不要
pub fn point_logical(
    p: (i32, i32),
    screen: (i32, i32, u32, u32),
    scale: f64,
) -> Option<(f64, f64)> {
    let (mx, my, mw, mh) = screen;
    let (x, y) = (p.0 - mx, p.1 - my);
    if x < 0 || y < 0 || x >= mw as i32 || y >= mh as i32 {
        return None;
    }
    let s = if scale > 0.0 { scale } else { 1.0 };
    Some((x as f64 / s, y as f64 / s))
}

pub fn grab_shot(x: i32, y: i32) -> Result<GrabShot, String> {
    let monitor = grab_monitor(x, y)?;
    let (mx, my) = (
        monitor.x().map_err(|e| e.to_string())?,
        monitor.y().map_err(|e| e.to_string())?,
    );
    let scale = monitor.scale_factor().map(f64::from).unwrap_or(1.0);
    #[cfg(target_os = "macos")]
    let (mx, my) = (
        (mx as f64 * scale).round() as i32,
        (my as f64 * scale).round() as i32,
    );
    let img = grab_image(&monitor)?;
    let own = std::process::id();
    let screen = (mx, my, img.width(), img.height());
    let windows = xcap::Window::all()
        .unwrap_or_default()
        .iter()
        .filter_map(|w| {
            let title = w.title().unwrap_or_default();
            // 桌面本身（Program Manager）盖满整块屏幕，不算窗口
            if title == "Program Manager"
                || !eligible(
                    w.pid().ok()?,
                    own,
                    &title,
                    w.width().unwrap_or(0),
                    w.height().unwrap_or(0),
                    w.is_minimized().unwrap_or(true),
                )
            {
                return None;
            }
            let frame = frame_of(w)?;
            #[cfg(target_os = "macos")]
            let frame = (
                (frame.0 as f64 * scale).round() as i32,
                (frame.1 as f64 * scale).round() as i32,
                (frame.2 as f64 * scale).round() as u32,
                (frame.3 as f64 * scale).round() as u32,
            );
            let (l, t, w, h) = to_logical(frame, screen, scale)?;
            Some(GrabWin { l, t, w, h, title })
        })
        .collect();
    Ok(GrabShot {
        img,
        x: mx,
        y: my,
        scale,
        windows,
    })
}

/// 选区窗口里显示的整屏截图：不缩小（缩到 1600 会糊），质量 85 的 JPEG
pub fn encode_full(img: &image::RgbaImage) -> Result<String, String> {
    let mut buf = Cursor::new(Vec::new());
    let rgb = DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85)
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(buf.into_inner())
    ))
}

/// 按选区（逻辑像素）从整屏截图里裁出来，交给模型的那份照常缩到最长边 1600
pub fn crop_logical(
    img: &image::RgbaImage,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
) -> Result<String, String> {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let (iw, ih) = (img.width(), img.height());
    let px = ((x * s).round().max(0.0) as u32).min(iw.saturating_sub(1));
    let py = ((y * s).round().max(0.0) as u32).min(ih.saturating_sub(1));
    let pw = ((w * s).round().max(1.0) as u32).min(iw - px);
    let ph = ((h * s).round().max(1.0) as u32).min(ih - py);
    encode(DynamicImage::ImageRgba8(
        image::imageops::crop_imm(img, px, py, pw, ph).to_image(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_peek_masks_own_windows() {
        let mut img = image::RgbaImage::from_pixel(640, 360, image::Rgba([200, 200, 200, 255]));
        let plain = signature(img.clone(), 100, 50, &[]);
        assert_eq!(plain.sig.len(), (PEEK_W * PEEK_H) as usize);
        assert_eq!((plain.x, plain.y, plain.w, plain.h), (100, 50, 640, 360));
        // 小球所在的那块变了：涂黑之后两次一样
        for px in 300..380 {
            for py in 100..180 {
                img.put_pixel(px, py, image::Rgba([10, 30, 90, 255]));
            }
        }
        let own = [(100 + 290, 50 + 90, 100, 100)];
        let a = signature(
            image::RgbaImage::from_pixel(640, 360, image::Rgba([200, 200, 200, 255])),
            100,
            50,
            &own,
        );
        let b = signature(img.clone(), 100, 50, &own);
        assert_eq!(a.sig, b.sig);
        // 别处变了：看得出来
        assert_ne!(signature(img, 100, 50, &[]).sig, plain.sig);
        // 窗口在屏幕外、比屏幕还大：不越界
        let edge = signature(
            image::RgbaImage::new(64, 36),
            0,
            0,
            &[(-50, -50, 400, 400), (1000, 1000, 10, 10)],
        );
        assert!(edge.sig.iter().all(|&v| v == 0));
    }

    #[test]
    fn shared_window_requires_external_visible_content() {
        assert!(eligible(3, 7, "编辑器", 800, 600, false));
        assert!(!eligible(7, 7, "悬浮球", 800, 600, false));
        assert!(!eligible(3, 7, "  ", 800, 600, false));
        assert!(!eligible(3, 7, "编辑器", 0, 600, false));
        assert!(!eligible(3, 7, "编辑器", 800, 0, false));
        assert!(!eligible(3, 7, "编辑器", 800, 600, true));
    }

    #[test]
    fn matches_foreground_by_window_and_process() {
        let target = WindowKey { id: 8, pid: 2 };
        let reused = WindowKey { id: 8, pid: 3 };
        let sibling = WindowKey { id: 6, pid: 2 };
        assert_eq!(
            find_window([reused, sibling, target], target, |w| Some(*w)),
            Some(target)
        );
        assert_eq!(find_window([reused, sibling], target, |w| Some(*w)), None);
    }

    #[test]
    fn saturate_keeps_grey_and_boosts_color() {
        let mut img = image::RgbImage::new(2, 1);
        img.put_pixel(0, 0, image::Rgb([128, 128, 128]));
        img.put_pixel(1, 0, image::Rgb([200, 120, 100]));
        let out = saturate(DynamicImage::ImageRgb8(img), 1.65).to_rgb8();
        assert_eq!(out.get_pixel(0, 0).0, [128, 128, 128]);
        let p = out.get_pixel(1, 0).0;
        assert!(p[0] > 200 && p[2] < 100, "{p:?}");
    }

    #[test]
    fn encode_downscales() {
        let img = DynamicImage::new_rgba8(3200, 1800);
        let url = encode(img).unwrap();
        assert!(url.starts_with("data:image/jpeg;base64,"));
        let b = base64::engine::general_purpose::STANDARD
            .decode(url.trim_start_matches("data:image/jpeg;base64,"))
            .unwrap();
        let back = image::load_from_memory(&b).unwrap();
        assert_eq!((back.width(), back.height()), (1600, 900));
    }

    #[test]
    fn blur_region_crops_and_rejects_outside() {
        let img = DynamicImage::new_rgba8(400, 300);
        let url = blur_region(img.clone(), 80, 40, 160, 80).unwrap();
        let b = base64::engine::general_purpose::STANDARD
            .decode(url.trim_start_matches("data:image/jpeg;base64,"))
            .unwrap();
        let back = image::load_from_memory(&b).unwrap();
        assert_eq!((back.width(), back.height()), (20, 10));
        assert!(blur_region(img.clone(), 300, 40, 160, 80).is_err());
        assert!(blur_region(img.clone(), -1, 0, 160, 80).is_err());
        assert!(blur_region(img, 0, 0, 4, 4).is_err());
    }

    fn solid(w: u32, h: u32, c: [u8; 4]) -> image::RgbaImage {
        image::RgbaImage::from_pixel(w, h, image::Rgba(c))
    }

    #[test]
    fn fill_from_clean_patches_window_without_hiding() {
        // 新图 40×40：四周桌面灰 100，窗口那块（10..30）是小球的白；旧图更大、整块是桌面灰 100、窗口位置画个记号 50
        let mut plain = solid(40, 40, [100, 100, 100, 255]);
        for y in 10..30 {
            for x in 10..30 {
                plain.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        let rect = Rect {
            x: 200,
            y: 300,
            w: 40,
            h: 40,
        };
        let mask = Rect {
            x: 10,
            y: 10,
            w: 20,
            h: 20,
        };
        let mut clean = solid(80, 80, [100, 100, 100, 255]);
        // 屏幕 (210, 310) = 新图 (10, 10)
        clean.put_pixel(30, 30, image::Rgba([50, 50, 50, 255]));
        let clean_rect = Rect {
            x: 180,
            y: 280,
            w: 80,
            h: 80,
        };
        let out = fill_from_clean(&plain, rect, &[mask], &clean, clean_rect, 6, 16, 0.05).unwrap();
        assert_eq!(out.get_pixel(10, 10).0, [50, 50, 50, 255]);
        assert_eq!(out.get_pixel(20, 20).0, [100, 100, 100, 255]);
        assert_eq!(out.get_pixel(0, 0).0, [100, 100, 100, 255]);
        // 窗口四周那圈变了（别的窗口挪过来）：不补
        let mut moved = plain.clone();
        for y in 4..36 {
            for x in 4..10 {
                moved.put_pixel(x, y, image::Rgba([10, 200, 10, 255]));
            }
        }
        assert!(fill_from_clean(&moved, rect, &[mask], &clean, clean_rect, 6, 16, 0.05).is_none());
        // 圈外远处变了（视频在角上放）：照样补
        let mut far = plain.clone();
        far.put_pixel(0, 0, image::Rgba([0, 0, 0, 255]));
        assert!(fill_from_clean(&far, rect, &[mask], &clean, clean_rect, 6, 16, 0.05).is_some());
        // 旧图没盖住窗口：不补
        let small = Rect {
            x: 215,
            y: 280,
            w: 80,
            h: 80,
        };
        assert!(fill_from_clean(&plain, rect, &[mask], &clean, small, 6, 16, 0.05).is_none());
        // 每像素对应的屏幕大小不一样（一张 2 倍图）：不补
        let big = solid(160, 160, [100, 100, 100, 255]);
        assert!(fill_from_clean(&plain, rect, &[mask], &big, clean_rect, 6, 16, 0.05).is_none());
    }

    #[test]
    fn lens_region_clips_to_monitor() {
        let m = Rect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        let inside = Rect {
            x: 100,
            y: 100,
            w: 340,
            h: 340,
        };
        assert_eq!(clip_rect(inside, m), Some(inside));
        assert_eq!(
            clip_rect(
                Rect {
                    x: -100,
                    y: 900,
                    w: 340,
                    h: 340
                },
                m
            ),
            Some(Rect {
                x: 0,
                y: 900,
                w: 240,
                h: 180
            })
        );
        // 第二块屏幕在左边（负坐标）
        let left = Rect {
            x: -2560,
            y: 0,
            w: 2560,
            h: 1440,
        };
        assert_eq!(
            clip_rect(
                Rect {
                    x: -100,
                    y: 10,
                    w: 340,
                    h: 340
                },
                left
            ),
            Some(Rect {
                x: -100,
                y: 10,
                w: 100,
                h: 340
            })
        );
        assert_eq!(
            clip_rect(
                Rect {
                    x: 1915,
                    y: 0,
                    w: 340,
                    h: 340
                },
                m
            ),
            None
        );
        assert_eq!(
            clip_rect(
                Rect {
                    x: 5000,
                    y: 0,
                    w: 340,
                    h: 340
                },
                m
            ),
            None
        );
    }

    #[test]
    fn lens_window_maps_into_retina_image() {
        let shot = Rect {
            x: 100,
            y: 200,
            w: 340,
            h: 340,
        };
        let win = Rect {
            x: 222,
            y: 322,
            w: 96,
            h: 96,
        };
        assert_eq!(
            win_in_image(win, shot, 340, 340),
            Rect {
                x: 122,
                y: 122,
                w: 96,
                h: 96
            }
        );
        assert_eq!(
            win_in_image(win, shot, 680, 680),
            Rect {
                x: 244,
                y: 244,
                w: 192,
                h: 192
            }
        );
    }

    #[test]
    fn lens_sig_ignores_the_window_itself() {
        let win = Rect {
            x: 10,
            y: 10,
            w: 20,
            h: 20,
        };
        let a = solid(40, 40, [200, 120, 90, 255]);
        let mut b = a.clone();
        b.put_pixel(15, 15, image::Rgba([0, 0, 0, 255])); // 小球在呼吸：窗口里变了
        assert_eq!(sig_outside(&a, win), sig_outside(&b, win));
        let mut c = a.clone();
        c.put_pixel(2, 35, image::Rgba([201, 120, 90, 255])); // 桌面变了一个像素
        assert_ne!(sig_outside(&a, win), sig_outside(&c, win));
        assert!(sig_outside(&a, win) < (1u64 << 53));
    }

    #[test]
    fn lens_sig_is_stable() {
        let mut img = solid(64, 48, [0, 0, 0, 255]);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x * 3) as u8, (y * 5) as u8, (x ^ y) as u8, 255]);
        }
        let win = Rect {
            x: 20,
            y: 10,
            w: 24,
            h: 24,
        };
        let s = sig_outside(&img, win);
        assert_eq!(s, sig_outside(&img.clone(), win));
        // 大小不同（裁到屏幕边）就是另一张图
        assert_ne!(
            sig_outside(&solid(10, 10, [1, 2, 3, 255]), win),
            sig_outside(&solid(10, 11, [1, 2, 3, 255]), win)
        );
    }

    #[test]
    fn lens_changed_area_ignores_window_and_small_changes() {
        let win = Rect {
            x: 40,
            y: 40,
            w: 80,
            h: 80,
        };
        let a = solid(160, 160, [200, 120, 90, 255]);
        // 窗口里（小球自己）全变了：不算
        let mut b = a.clone();
        for y in 40..120 {
            for x in 40..120 {
                b.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        assert_eq!(changed_outside(&a, &b, win, 16), 0.0);
        // 时钟秒数那么大一块（12×10）变了：不到 1%
        for y in 2..12 {
            for x in 2..14 {
                b.put_pixel(x, y, image::Rgba([20, 20, 20, 255]));
            }
        }
        let f = changed_outside(&a, &b, win, 16);
        assert!(f > 0.0 && f < 0.01, "{f}");
        // 轻微噪声（每个通道差不超过 tol）不算
        let mut c = a.clone();
        for p in c.pixels_mut() {
            p.0[0] += 10;
        }
        assert_eq!(changed_outside(&a, &c, win, 16), 0.0);
        // 换了一大片（窗口挪过来、视频画面）：全变
        let d = solid(160, 160, [40, 110, 230, 255]);
        assert_eq!(changed_outside(&a, &d, win, 16), 1.0);
        // 大小不同（裁到屏幕边）就是另一张图
        let e = solid(160, 150, [200, 120, 90, 255]);
        assert_eq!(changed_outside(&a, &e, win, 16), 1.0);
    }

    #[test]
    fn lens_detects_blacked_out_window_and_diffs() {
        let win = Rect {
            x: 4,
            y: 4,
            w: 8,
            h: 8,
        };
        let mut img = solid(16, 16, [180, 90, 70, 255]);
        assert!(!window_blacked_out(&img, win));
        for y in 4..12 {
            for x in 4..12 {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        assert!(window_blacked_out(&img, win));
        let back = solid(16, 16, [180, 90, 70, 255]);
        assert!(window_diff(&img, &back, win) > 100.0);
        assert_eq!(window_diff(&back, &back, win), 0.0);
        let url = encode_png(back).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
    }

    #[test]
    fn grab_window_rects_are_logical_and_clipped() {
        // 屏幕在 (1920, 0)，2 倍缩放；窗口一半伸出左边
        let screen = (1920, 0, 2560, 1440);
        assert_eq!(
            to_logical((1820, 100, 600, 400), screen, 2.0),
            Some((0.0, 50.0, 250.0, 200.0))
        );
        assert_eq!(to_logical((0, 0, 800, 600), screen, 2.0), None);
        assert_eq!(
            to_logical((1920, 0, 100, 100), screen, 0.0),
            Some((0.0, 0.0, 100.0, 100.0))
        );
    }

    #[test]
    fn grab_orb_point_is_logical() {
        let screen = (1920, 0, 2560, 1440);
        assert_eq!(point_logical((2020, 200), screen, 2.0), Some((50.0, 100.0)));
        assert_eq!(point_logical((100, 200), screen, 2.0), None);
        assert_eq!(point_logical((1920 + 2560, 10), screen, 1.0), None);
    }

    #[test]
    fn grab_crops_by_scale() {
        let img = image::RgbaImage::new(400, 300);
        let url = crop_logical(&img, 2.0, (10.0, 10.0, 60.0, 40.0)).unwrap();
        let b = base64::engine::general_purpose::STANDARD
            .decode(url.trim_start_matches("data:image/jpeg;base64,"))
            .unwrap();
        let back = image::load_from_memory(&b).unwrap();
        assert_eq!((back.width(), back.height()), (120, 80));
        // 超出屏幕的部分裁掉
        let url = crop_logical(&img, 1.0, (380.0, 280.0, 100.0, 100.0)).unwrap();
        let b = base64::engine::general_purpose::STANDARD
            .decode(url.trim_start_matches("data:image/jpeg;base64,"))
            .unwrap();
        let back = image::load_from_memory(&b).unwrap();
        assert_eq!((back.width(), back.height()), (20, 20));
        assert!(encode_full(&img)
            .unwrap()
            .starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn text_file_rules() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.md");
        std::fs::write(&f, "# 你好").unwrap();
        assert_eq!(
            read_text_file(f.to_str().unwrap()).unwrap(),
            ("a.md".into(), "# 你好".into())
        );
        let b = d.path().join("b.bin");
        std::fs::write(&b, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_text_file(b.to_str().unwrap()).is_err());
        assert!(read_text_file(d.path().to_str().unwrap()).is_err());
    }
}
