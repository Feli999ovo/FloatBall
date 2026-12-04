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
    let (w, h) = (img.width(), img.height());
    Ok(ScreenBackdrop {
        url: blur_region(DynamicImage::ImageRgba8(img), 0, 0, w, h)?,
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
            let (l, t, w, h) = to_logical(frame_of(w)?, screen, scale)?;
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
