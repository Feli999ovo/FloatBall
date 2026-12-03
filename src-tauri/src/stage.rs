//! 舞台窗口：小球窗口一直是展开、悬停小泡、拖文件这些动画要用到的最大尺寸，平时只有小球那一块「算数」。
//!
//! 以前展开 / 收起 / 拖文件时改窗口大小和位置，WebView 下一帧画面和窗口变化不同步：窗口往左上长的那一帧，
//! 画面还是旧的、贴在新窗口左上角，小球跳到别处（藏起来就是空一帧）。现在窗口不动，网页在窗口里挪版面，
//! 每一帧都是网页自己画的，和窗口无关。
//!
//! 透明的地方不能挡住桌面：网页把「算数」的矩形（窗口里的逻辑像素）传过来，
//! - Windows：设成窗口区域（SetWindowRgn）。区域外系统直接把鼠标交给后面的窗口，不用轮询，静止时没有开销；
//! - macOS：起一个线程每 33ms 看一次光标在不在矩形里，不在就让窗口忽略鼠标（set_ignore_cursor_events），在就恢复；
//! - 其他平台（Linux）：不支持，网页照旧改窗口大小。

#[cfg(target_os = "macos")]
use std::sync::Mutex;
use tauri::{Runtime, WebviewWindow};

/// 窗口里的一个矩形：x、y、宽、高（逻辑像素）
pub(crate) type Rect = [f64; 4];

/// 网页传来的 "x,y,w,h;x,y,w,h"（逻辑像素）。空串 = 整个窗口都算数（去掉区域）
pub(crate) fn parse(s: &str) -> Result<Vec<Rect>, String> {
    let mut out = vec![];
    for part in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let v: Vec<f64> = part
            .split(',')
            .map(|n| n.trim().parse::<f64>())
            .collect::<Result<_, _>>()
            .map_err(|e| format!("区域写法不对「{part}」：{e}"))?;
        if v.len() != 4 || v.iter().any(|n| !n.is_finite()) || v[2] < 0.0 || v[3] < 0.0 {
            return Err(format!("区域写法不对「{part}」"));
        }
        out.push([v[0], v[1], v[2], v[3]]);
    }
    Ok(out)
}

/// 逻辑像素的矩形 → 物理像素的左、上、右、下（往外取整，不裁掉边上半个像素）
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn to_px(r: &Rect, scale: f64) -> (i32, i32, i32, i32) {
    let s = if scale > 0.0 { scale } else { 1.0 };
    (
        (r[0] * s).floor() as i32,
        (r[1] * s).floor() as i32,
        ((r[0] + r[2]) * s).ceil() as i32,
        ((r[1] + r[3]) * s).ceil() as i32,
    )
}

/// 点（窗口里的逻辑像素）在不在任何一个矩形里
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn hits(rects: &[Rect], x: f64, y: f64) -> bool {
    rects
        .iter()
        .any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
}

pub(crate) fn supported() -> bool {
    cfg!(any(windows, target_os = "macos"))
}

#[cfg(windows)]
pub(crate) fn apply<R: Runtime>(win: &WebviewWindow<R>, rects: &[Rect]) -> Result<(), String> {
    use windows_sys::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR,
    };
    let h = win.hwnd().map_err(|e| e.to_string())?;
    let hwnd: windows_sys::Win32::Foundation::HWND = h.0;
    let scale = win.scale_factor().unwrap_or(1.0);
    unsafe {
        if rects.is_empty() {
            SetWindowRgn(hwnd, std::ptr::null_mut(), 1);
            return Ok(());
        }
        let all = CreateRectRgn(0, 0, 0, 0);
        if all.is_null() {
            return Err("建不了窗口区域".into());
        }
        for r in rects {
            let (l, t, rr, b) = to_px(r, scale);
            let one = CreateRectRgn(l, t, rr, b);
            if !one.is_null() {
                CombineRgn(all, all, one, RGN_OR);
                DeleteObject(one);
            }
        }
        // 设成功以后区域归系统管，不能再删
        if SetWindowRgn(hwnd, all, 1) == 0 {
            DeleteObject(all);
            return Err("设不了窗口区域".into());
        }
    }
    Ok(())
}

/// macOS：现在算数的矩形；None = 还没开始（不轮询）
#[cfg(target_os = "macos")]
static RECTS: Mutex<Option<Vec<Rect>>> = Mutex::new(None);

#[cfg(target_os = "macos")]
pub(crate) fn apply<R: Runtime>(win: &WebviewWindow<R>, rects: &[Rect]) -> Result<(), String> {
    let first = {
        let mut g = RECTS.lock().unwrap();
        let first = g.is_none();
        *g = Some(rects.to_vec());
        first
    };
    if first {
        let win = win.clone();
        std::thread::spawn(move || poll(win));
    }
    Ok(())
}

/// 每 33ms 看一次光标：在算数的矩形里就收鼠标，不在就让给后面的窗口。只在状态变了时才调系统
#[cfg(target_os = "macos")]
fn poll<R: Runtime>(win: WebviewWindow<R>) {
    let mut last: Option<bool> = None;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(33));
        let rects = RECTS.lock().unwrap().clone().unwrap_or_default();
        let (Ok(c), Ok(p)) = (win.cursor_position(), win.outer_position()) else {
            // 拿不到光标：别让窗口一直忽略鼠标，恢复成整个窗口都收
            if last != Some(true) && win.set_ignore_cursor_events(false).is_ok() {
                last = Some(true);
            }
            continue;
        };
        let s = win.scale_factor().unwrap_or(1.0);
        let inside =
            rects.is_empty() || hits(&rects, (c.x - p.x as f64) / s, (c.y - p.y as f64) / s);
        if last != Some(inside) && win.set_ignore_cursor_events(!inside).is_ok() {
            last = Some(inside);
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn apply<R: Runtime>(_win: &WebviewWindow<R>, _rects: &[Rect]) -> Result<(), String> {
    Err("这个平台不支持舞台窗口".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rect_lists() {
        assert_eq!(parse("").unwrap(), Vec::<Rect>::new());
        assert_eq!(
            parse("308,316,96,96").unwrap(),
            vec![[308.0, 316.0, 96.0, 96.0]]
        );
        assert_eq!(
            parse(" 1.5,2,3,4 ; 0,0,10,10;").unwrap(),
            vec![[1.5, 2.0, 3.0, 4.0], [0.0, 0.0, 10.0, 10.0]]
        );
        assert!(parse("1,2,3").is_err());
        assert!(parse("1,2,x,4").is_err());
        assert!(parse("1,2,-3,4").is_err());
        assert!(parse("1,2,NaN,4").is_err());
    }

    #[test]
    fn rounds_outwards_to_physical_pixels() {
        assert_eq!(
            to_px(&[308.0, 316.0, 96.0, 96.0], 1.0),
            (308, 316, 404, 412)
        );
        // 125%：左上往下取整、右下往上取整
        assert_eq!(to_px(&[10.3, 10.3, 20.0, 20.0], 1.25), (12, 12, 38, 38));
        // 缩放读不到按 1
        assert_eq!(to_px(&[1.0, 2.0, 3.0, 4.0], 0.0), (1, 2, 4, 6));
    }

    #[test]
    fn hit_test_is_half_open() {
        let r = vec![[10.0, 10.0, 20.0, 20.0]];
        assert!(hits(&r, 10.0, 10.0));
        assert!(hits(&r, 29.9, 29.9));
        assert!(!hits(&r, 30.0, 15.0));
        assert!(!hits(&r, 9.9, 15.0));
        assert!(!hits(&[], 0.0, 0.0));
    }
}
