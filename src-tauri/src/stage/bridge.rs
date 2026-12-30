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
            self, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, RedrawWindow,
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

// 同一个预乘 DIB 最多提交两次：单独显示和真球重绘后的合成帧。
struct Surface {
    dc: Gdi::HDC,
    bmp: Gdi::HBITMAP,
    prev: Gdi::HGDIOBJ,
    dst: POINT,
    size: SIZE,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.prev.is_null() {
                SelectObject(self.dc, self.prev);
            }
            DeleteDC(self.dc);
            if !self.bmp.is_null() {
                DeleteObject(self.bmp);
            }
        }
    }
}

impl Surface {
    fn show(&self, hwnd: HWND, alpha: u8) -> bool {
        let blend = BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: 1, // AC_SRC_ALPHA
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &self.dst,
                &self.size,
                self.dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }
}

struct Layer {
    hwnd: HWND,
    surface: Option<Surface>,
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
fn is_current(id: usize) -> bool {
    HELD.with_borrow(|slot| slot.as_ref().is_some_and(|layer| layer.id == id))
}

fn release_if_current(id: usize) {
    if is_current(id) {
        release();
    }
}

extern "system" fn expire(_: HWND, _: u32, id: usize, _: u32) {
    release_if_current(id);
}

pub(super) fn present<R: Runtime>(w: WebviewWindow<R>) -> Option<oneshot::Receiver<()>> {
    let (id, hwnd, surface, rx) = HELD.with_borrow_mut(|slot| {
        let layer = slot.as_mut()?;
        let surface = layer.surface.take()?;
        let (tx, rx) = oneshot::channel();
        layer.presented = Some(tx);
        Some((layer.id, layer.hwnd, surface, rx))
    })?;
    // SetWindowRgn 成功并不等于新内容已上屏。让 WebView 子窗先处理露出的区域，
    // 再等 DWM 合成这一批更新；等合成时 UI 线程仍可处理绘制、挪窗和兜底计时器。
    if let Ok(owner) = w.hwnd() {
        let redrawn = unsafe {
            RedrawWindow(
                owner.0 as HWND,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW,
            )
        };
        // 交接帧以真球为主，临时层仅留四分之一。重绘或更新失败仍保留原层到 DWM 回执。
        // RedrawWindow 可重入，不能误更新已复用的 HWND。
        if redrawn != 0 && is_current(id) {
            surface.show(hwnd, 64);
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        unsafe { DwmFlush() };
        let _ = w.run_on_main_thread(move || release_if_current(id));
    });
    Some(rx)
}

// orb.js 的 orbitKeyframes：72 单位的脸换到 96 单位的球，圆心在 (0, -3)。
// 每颗主点和三个拖尾只算一次；同色叠加，遮挡次序不影响合成透明度。
fn orbit(phase: f64) -> [(f64, f64, f64, f64); 12] {
    let (ts, tc) = (-0.32_f64).sin_cos();
    std::array::from_fn(|n| {
        let j = n % 4;
        let angle = (phase + (n / 4) as f64 / 3.0) * std::f64::consts::TAU - j as f64 * 0.2;
        let (sin, cos) = angle.sin_cos();
        let u = cos * 18.33 * 1.2;
        let v = sin * 6.67 * 1.2;
        let radius = 4.5 + sin;
        let alpha = [1.0, 0.5, 0.3, 0.15][j];
        (u * tc - v * ts, u * ts + v * tc - 3.0, radius, alpha)
    })
}

// 透明、预乘 alpha 的 BGRA。内核只用深蓝纯色；网页只传表情参数。
fn paint(w: u32, h: u32, fade: f64, eyes: f64, arcs: f64) -> Option<Vec<u8>> {
    static GLASS: OnceLock<Option<RgbaImage>> = OnceLock::new();
    let glass = GLASS.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../../src/assets/orb.png"))
            .ok()
            .map(image::DynamicImage::into_rgba8)
    });
    let mut img = imageops::resize(glass.as_ref()?, w, h, imageops::FilterType::Nearest);
    // sendRegion：眼和弧互斥，只有思考时两项都正，分别表示透明度和相位 (0, 1]。
    let dots = (eyes > 0.0 && arcs > 0.0).then(|| orbit(arcs));
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let x = ((x as f64 + 0.5) / w as f64 - 0.5) * 96.0;
        let y = ((y as f64 + 0.5) / h as f64 - 0.5) * 96.0;
        if x * x + y * y > 48.0 * 48.0 {
            pixel.0 = [0; 4];
            continue;
        }
        let [r, g, b, a] = pixel.0;
        let glass = a as f64 / 255.0;
        let base = (1.0 - glass) * fade * (0.62 - (x * x + y * y) / 4000.0).max(0.0);
        let dx = x.abs() - 12.6;
        let face = if let Some(dots) = &dots {
            let mut opacity = 0.0;
            for &(u, v, radius, alpha) in dots {
                let (dx, dy) = (x - u, y - v);
                let d2 = dx * dx + dy * dy;
                if d2 < (radius + 0.5).powi(2) {
                    opacity += (1.0 - opacity) * alpha * (radius + 0.5 - d2.sqrt()).min(1.0);
                }
            }
            eyes * opacity
        } else if arcs > eyes {
            let arc = (2.4 - ((dx * dx + y * y).sqrt() - 8.0).abs()).clamp(0.0, 1.0);
            arcs * arc * (-y).clamp(0.0, 1.0)
        } else {
            let dy = y + 3.0;
            let eye = (6.5 - (dx * dx + (dy.abs() - 8.0).max(0.0).powi(2)).sqrt()).clamp(0.0, 1.0);
            eyes * eye
        };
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

// CSS .need 的暖白圆底和深蓝叹号。按屏幕坐标并入 DIB，不裁掉球面以外的部分。
fn badge(pixels: Vec<u8>, dst: &mut POINT, size: &mut SIZE, [x, y, d, a]: [f64; 4]) -> Vec<u8> {
    let r = d / 2.0;
    let left = (x - r).floor() as i32;
    let top = (y - r).floor() as i32;
    let right = (x + r).ceil() as i32;
    let bottom = (y + r).ceil() as i32;
    let glass = RgbaImage::from_raw(size.cx as u32, size.cy as u32, pixels).unwrap();
    size.cx = (dst.x + size.cx).max(right) - dst.x.min(left);
    size.cy = (dst.y + size.cy).max(bottom) - dst.y.min(top);
    let mut img = RgbaImage::new(size.cx as u32, size.cy as u32);
    let dx = (dst.x - left).max(0);
    let dy = (dst.y - top).max(0);
    imageops::replace(&mut img, &glass, dx.into(), dy.into());
    dst.x -= dx;
    dst.y -= dy;
    for j in top..bottom {
        for i in left..right {
            let u = i as f64 + 0.5 - x;
            let v = j as f64 + 0.5 - y;
            let alpha = a * (r + 0.5 - u.hypot(v)).clamp(0.0, 1.0);
            let t = v / r;
            let mark = (-0.52..0.15).contains(&t) || (0.29..0.52).contains(&t);
            let color = if mark && u.abs() < r * 0.12 {
                [64, 22, 26, 255]
            } else {
                [220, 241, 255, 255]
            };
            let px = img.get_pixel_mut((i - dst.x) as u32, (j - dst.y) as u32);
            for (out, c) in px.0.iter_mut().zip(color) {
                *out = (*out as f64 * (1.0 - alpha) + c as f64 * alpha).round() as u8;
            }
        }
    }
    img.into_raw()
}

pub(super) fn hold<R: Runtime>(
    w: &WebviewWindow<R>,
    ball: [f64; 12],
    scale: f64,
    p: PhysicalPosition<i32>,
) -> bool {
    release();
    let Ok(guard) = EXCLUSION.try_lock() else {
        return false;
    };
    let Ok(owner) = w.hwnd() else { return false };
    let owner = owner.0 as HWND;
    let [left, top, side, width, height, fade, eyes, arcs, bx, by, d, a] = ball;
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
    let mut dst = POINT {
        x: p.x + ((left + (side - width) / 2.0) * scale).round() as i32,
        y: p.y + ((top + (side - height) / 2.0) * scale).round() as i32,
    };
    let mut size = SIZE { cx, cy };
    let in_ball = (0.0..=side).contains(&bx) && (0.0..=side).contains(&by);
    let visible = a > 0.0 && valid(a) && (1.0..=32.0).contains(&d);
    let pixels = if visible && in_ball && scale <= 8.0 {
        let x = p.x as f64 + (left + bx) * scale;
        let y = p.y as f64 + (top + by) * scale;
        badge(pixels, &mut dst, &mut size, [x, y, d * scale, a])
    } else {
        pixels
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
            size.cx,
            size.cy,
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
        info.bmiHeader.biWidth = size.cx;
        info.bmiHeader.biHeight = -size.cy;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut surface = Surface {
            dc,
            bmp,
            prev: null_mut(),
            dst,
            size,
        };
        if bmp.is_null() || bits.is_null() {
            DestroyWindow(h);
            return false;
        }
        // 预乘 BGRA，DIB 每行正好 size.cx × 4 字节。
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast(), pixels.len());
        surface.prev = SelectObject(dc, bmp);
        let ok = !surface.prev.is_null() && surface.show(h, 255);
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
                surface: Some(surface),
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
    fn thinking_keeps_the_three_moving_dots_and_translucent_trail() {
        let bare = paint(96, 96, 1.0, 0.0, 0.0).unwrap();
        let start = paint(96, 96, 1.0, 1.0, 1.0).unwrap();
        let quarter = paint(96, 96, 1.0, 1.0, 0.25).unwrap();
        let pixel = |img: &[u8], x: usize, y: usize| img.as_chunks::<4>().0[y * 96 + x];
        let white = [220, 241, 255, 255];
        // orbitKeyframes 的 0 圈和 1/4 圈，不能在交接帧补一双静止的眼睛。
        for (x, y) in [(68, 38), (39, 55), (35, 41)] {
            assert_eq!(pixel(&start, x, y), white);
            assert_eq!(pixel(&quarter, x, y), pixel(&bare, x, y));
        }
        assert_eq!(pixel(&quarter, 50, 52), white);
        assert_eq!(pixel(&start, 60, 45), pixel(&bare, 60, 45));
        // 只有第二颗的 t3 覆盖这个像素，红色通道按 15% 混合（允许一次舍入）。
        let red = pixel(&bare, 55, 52)[2] as f64;
        let tail = pixel(&start, 55, 52)[2] as f64;
        assert!(red < 240.0 && (tail - (red * 0.85 + 255.0 * 0.15)).abs() <= 1.0);
    }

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
