//! 换窗时 WebView2 的新版面晚一两帧才提交。只在这两帧用应用内置的 orb.png
//! 和表情参数在原位画一个不接输入的球。不取屏幕 DC、不接收网页图片、不用透镜底图。
use image::{imageops, RgbaImage};
use std::{cell::Cell, ptr::null_mut, sync::OnceLock};
use tauri::{PhysicalPosition, Runtime, WebviewWindow};
use tokio::sync::{Mutex, MutexGuard};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS,
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsWindowVisible, SetTimer, ShowWindow, UpdateLayeredWindow,
        SW_SHOWNOACTIVATE, ULW_ALPHA, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TRANSPARENT, WS_POPUP,
    },
};

// 主动截图和透镜排除期间不得创建临时层；反过来截图等临时层撤掉（不阻塞 UI 线程）。
pub(crate) static EXCLUSION: Mutex<()> = Mutex::const_new(());
thread_local! {
    static HELD: Cell<Option<(HWND, MutexGuard<'static, ()>)>> = const { Cell::new(None) };
}

pub(super) fn release() {
    if let Some((h, _guard)) = HELD.with(Cell::take) {
        unsafe { DestroyWindow(h) };
    }
}

// 页面退出或 IPC 中断也不能留下静止的球。窗口销毁时计时器随之销毁。
extern "system" fn expire(h: HWND, _: u32, _: usize, _: u32) {
    if let Some((current, guard)) = HELD.with(Cell::take) {
        if h == current {
            unsafe { DestroyWindow(h) };
        } else {
            HELD.with(|slot| slot.set(Some((current, guard))));
        }
    }
}

// 透明、预乘 alpha 的 BGRA。内核只用深蓝纯色；眼睛随网页的睁眼 / 眯眼交叉淡入。
fn paint(w: u32, h: u32, fade: f64, eyes: f64, arcs: f64) -> Option<Vec<u8>> {
    static GLASS: OnceLock<Option<RgbaImage>> = OnceLock::new();
    let glass = GLASS.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../../src/assets/orb.png"))
            .ok()
            .map(image::DynamicImage::into_rgba8)
    });
    let mut img = imageops::resize(glass.as_ref()?, w, h, imageops::FilterType::Nearest);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let x = ((x as f64 + 0.5) / w as f64 - 0.5).abs() * 96.0;
        let y = ((y as f64 + 0.5) / h as f64 - 0.5) * 96.0;
        if x * x + y * y > 48.0 * 48.0 {
            pixel.0 = [0; 4];
            continue;
        }
        let [r, g, b, a] = pixel.0;
        let glass = a as f64 / 255.0;
        let base = (1.0 - glass) * fade * (0.62 - (x * x + y * y) / 4000.0).max(0.0);
        let dx = x - 12.6;
        let dy = y + 3.0;
        let eye = (6.5 - (dx * dx + (dy.abs() - 8.0).max(0.0).powi(2)).sqrt()).clamp(0.0, 1.0);
        let arc = (2.4 - ((dx * dx + y * y).sqrt() - 8.0).abs()).clamp(0.0, 1.0);
        let face = (eyes * eye + arcs * arc * (-y).clamp(0.0, 1.0)).min(1.0);
        let channel = |v: u8, bg: f64, fg: f64| {
            let body = v as f64 * glass + bg * base;
            (body * (1.0 - face) + fg * face) as u8
        };
        pixel.0 = [
            channel(b, 64.0, 220.0),
            channel(g, 22.0, 241.0),
            channel(r, 26.0, 255.0),
            ((glass + base + (1.0 - glass - base) * face) * 255.0) as u8,
        ];
    }
    Some(img.into_raw())
}

pub(super) fn hold<R: Runtime>(
    w: &WebviewWindow<R>,
    [left, top, side, width, height, fade, eyes, arcs]: [f64; 8],
    scale: f64,
    p: PhysicalPosition<i32>,
) -> bool {
    release();
    let Ok(guard) = EXCLUSION.try_lock() else {
        return false;
    };
    let Ok(owner) = w.hwnd() else { return false };
    let owner = owner.0 as HWND;
    let cx = (width * scale).round() as i32;
    let cy = (height * scale).round() as i32;
    if !(1..=768).contains(&cx)
        || !(1..=768).contains(&cy)
        || !(1.0..=128.0).contains(&side)
        || !(-64.0..=768.0).contains(&left)
        || !(-64.0..=768.0).contains(&top)
        || unsafe { IsWindowVisible(owner) } == 0
    {
        return false;
    }
    let valid = |a| (0.0..=1.0).contains(&a);
    if !valid(fade) || !valid(eyes) || !valid(arcs) {
        return false;
    }
    let Some(pixels) = paint(cx as u32, cy as u32, fade, eyes, arcs) else {
        return false;
    };
    let dst = POINT {
        x: p.x + ((left + (side - width) / 2.0) * scale).round() as i32,
        y: p.y + ((top + (side - height) / 2.0) * scale).round() as i32,
    };
    // 所有 HWND 操作都在主窗口的 UI 线程。仅随主窗口置顶，不单独抢焦点。
    unsafe {
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
            [83u16, 84, 65, 84, 73, 67, 0].as_ptr(), // STATIC
            null_mut(),
            WS_POPUP,
            dst.x,
            dst.y,
            cx,
            cy,
            owner,
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if h.is_null() {
            return false;
        }
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            DestroyWindow(h);
            return false;
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = cx;
        info.bmiHeader.biHeight = -cy;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut ok = false;
        if !bmp.is_null() && !bits.is_null() {
            // paint 生成的正是 cx × cy 个 32 位像素，DIB 行宽已按 DWORD 对齐。
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
            let prev = SelectObject(dc, bmp);
            let blend = BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1, // AC_SRC_ALPHA
            };
            ok = !prev.is_null()
                && UpdateLayeredWindow(
                    h,
                    null_mut(),
                    &dst,
                    &SIZE { cx, cy },
                    dc,
                    &POINT { x: 0, y: 0 },
                    0,
                    &blend,
                    ULW_ALPHA,
                ) != 0;
            SelectObject(dc, prev);
        }
        DeleteDC(dc);
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        if !ok || SetTimer(h, 1, 650, Some(expire)) == 0 {
            DestroyWindow(h);
            return false;
        }
        HELD.with(|slot| slot.set(Some((h, guard))));
        ShowWindow(h, SW_SHOWNOACTIVATE);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_is_a_transparent_premultiplied_orb() {
        for (fade, eyes, arcs) in [(1.0, 1.0, 0.0), (0.0, 0.0, 1.0)] {
            let pixels = paint(96, 96, fade, eyes, arcs).unwrap();
            assert_eq!(pixels.len(), 96 * 96 * 4);
            assert_eq!(&pixels[..4], &[0; 4]);
            assert!(pixels.as_chunks::<4>().0.iter().any(|px| px[3] > 240));
            for px in pixels.as_chunks::<4>().0 {
                assert!(px[..3].iter().all(|c| *c <= px[3]));
            }
        }
    }
}
