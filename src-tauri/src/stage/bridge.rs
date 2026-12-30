//! 换窗时 WebView2 的新版面晚一两帧才提交。只在这两帧用应用内置的 orb.png
//! 和表情参数在原位画一个不接输入的球。不取屏幕 DC、不接收网页图片、不用透镜底图。
use image::{imageops, RgbaImage};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
    sync::OnceLock,
};
use tauri::{PhysicalPosition, Runtime, WebviewWindow};
use tokio::sync::{oneshot, Mutex, MutexGuard};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::{
        Dwm::DwmFlush,
        Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, RedrawWindow,
            SelectObject, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS,
            RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW,
        },
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, IsWindowVisible, KillTimer, SetTimer, ShowWindow,
        UpdateLayeredWindow, SW_SHOWNOACTIVATE, ULW_ALPHA, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
    },
};

// 主动截图和透镜排除期间不得创建临时层；反过来截图等临时层撤掉（不阻塞 UI 线程）。
pub(crate) static EXCLUSION: Mutex<()> = Mutex::const_new(());

struct Layer {
    hwnd: HWND,
    id: usize,
    presented: Option<oneshot::Sender<()>>,
    _guard: MutexGuard<'static, ()>,
}

thread_local! {
    static HELD: RefCell<Option<Layer>> = const { RefCell::new(None) };
    static NEXT: Cell<usize> = const { Cell::new(1) };
}

pub(super) fn release() {
    if let Some(layer) = HELD.with_borrow_mut(Option::take) {
        // 不持有 RefCell 借用调用 Win32；销毁完成后再释放截图互斥锁。
        unsafe {
            KillTimer(layer.hwnd, layer.id);
            DestroyWindow(layer.hwnd);
        }
        if let Some(tx) = layer.presented {
            let _ = tx.send(());
        }
    }
}

// HWND 可能复用。旧计时器和上一次 DWM 回执都不能撤掉下一次交接的图层。
fn release_if_current(id: usize) {
    if HELD.with_borrow(|slot| slot.as_ref().is_some_and(|layer| layer.id == id)) {
        release();
    }
}

extern "system" fn expire(_: HWND, _: u32, id: usize, _: u32) {
    release_if_current(id);
}

pub(super) fn present<R: Runtime>(w: WebviewWindow<R>) -> Option<oneshot::Receiver<()>> {
    let (id, rx) = HELD.with_borrow_mut(|slot| {
        let layer = slot.as_mut()?;
        if layer.presented.is_some() {
            return None;
        }
        let (tx, rx) = oneshot::channel();
        layer.presented = Some(tx);
        Some((layer.id, rx))
    })?;
    // SetWindowRgn 成功并不等于新内容已上屏。让 WebView 子窗先处理露出的区域，
    // 再等 DWM 合成这一批更新；等合成时 UI 线程仍可处理绘制、挪窗和兜底计时器。
    if let Ok(owner) = w.hwnd() {
        unsafe {
            RedrawWindow(
                owner.0 as HWND,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        unsafe { DwmFlush() };
        let _ = w.run_on_main_thread(move || release_if_current(id));
    });
    Some(rx)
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
            (body * (1.0 - face) + fg * face).round() as u8
        };
        pixel.0 = [
            channel(b, 64.0, 220.0),
            channel(g, 22.0, 241.0),
            channel(r, 26.0, 255.0),
            // 同一组权重合成 alpha，避免全亮眼睛的 255 被另一条浮点路径截成 254。
            channel(255, 255.0, 255.0),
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
        let id = NEXT.with(|next| {
            let id = next.get();
            next.set(id.wrapping_add(1).max(1));
            id
        });
        if !ok || SetTimer(h, id, 650, Some(expire)) == 0 {
            DestroyWindow(h);
            return false;
        }
        HELD.with_borrow_mut(|slot| {
            *slot = Some(Layer {
                hwnd: h,
                id,
                presented: None,
                _guard: guard,
            });
        });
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
