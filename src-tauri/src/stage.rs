//! Main-window geometry. Only UI-thread transactions change the host/region. The cursor,
//! file drop and capture paths read a committed frame, never the transparent host rectangle.
use crate::{capture::Rect, cursor, AppState};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewWindow};

#[cfg(windows)]
pub(crate) mod bridge;

static NEXT: AtomicU64 = AtomicU64::new(1);
/// 「整个窗口」的区域：比任何显示器都大的矩形（物理像素），窗口长大也不会被它裁掉
const WHOLE: u32 = 1 << 15;
static STAGE: Mutex<Option<Stage>> = Mutex::new(None);

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Copy, Serialize)]
pub struct Host {
    pub generation: u64,
    pub origin: [i32; 2],
    pub size: [u32; 2],
    pub monitor: [i32; 2],
    pub work: [i32; 4],
    pub scale: f64,
    pub center: [i32; 2],
}

/// Logical client x, y, width, height, corner radius.
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Copy, Deserialize)]
pub struct Shape(pub f64, pub f64, pub f64, pub f64, pub f64);

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Deserialize)]
pub struct Frame {
    pub generation: u64,
    pub frame: u64,
    pub orb: Shape,
    pub card: Option<Shape>,
    pub visible: Vec<Shape>,
    pub hit: Vec<Shape>,
    pub drops: Vec<Shape>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Outline {
    pub rect: Rect,
    radius: i32,
}

impl Outline {
    fn contains(&self, x: f64, y: f64) -> bool {
        let r = self.rect;
        let (l, t) = (r.x as f64, r.y as f64);
        let (right, bottom) = (l + r.w as f64, t + r.h as f64);
        let k = self.radius as f64;
        if x < l || x >= right || y < t || y >= bottom {
            return false;
        }
        let dx = x - x.clamp(l + k, right - k);
        let dy = y - y.clamp(t + k, bottom - k);
        dx * dx + dy * dy <= k * k
    }
}

impl Shape {
    fn map(self, h: Host) -> Result<Outline, String> {
        let Shape(x, y, w, b, r) = self;
        if ![x, y, w, b, r]
            .iter()
            .all(|v| v.is_finite() && v.abs() < 8192.0)
            || w <= 0.0
            || b <= 0.0
            || r < 0.0
        {
            return Err("invalid stage shape".into());
        }
        let scale = h.scale;
        let (l, t) = ((x * scale).floor(), (y * scale).floor());
        let rect = Rect {
            x: h.origin[0] + l as i32,
            y: h.origin[1] + t as i32,
            w: (((x + w) * scale).ceil() - l) as u32,
            h: (((y + b) * scale).ceil() - t) as u32,
        };
        let radius = ((r * scale).round() as i32).min(rect.w.min(rect.h) as i32 / 2);
        Ok(Outline { rect, radius })
    }
}

#[derive(Clone)]
pub(crate) struct StageLayout {
    pub host: Host,
    pub frame: u64,
    pub orb: Rect,
    pub card: Option<Rect>,
    pub visible: Vec<Outline>,
    hit: Vec<Outline>,
    drops: Vec<Outline>,
}

impl StageLayout {
    fn from_frame(h: Host, f: Frame) -> Result<Self, String> {
        if f.hit.is_empty()
            || f.visible.is_empty()
            || f.hit.len() + f.visible.len() + f.drops.len() > 128
        {
            return Err("invalid stage regions".into());
        }
        let map = |shapes: Vec<Shape>| {
            shapes
                .into_iter()
                .map(|v| v.map(h))
                .collect::<Result<Vec<_>, _>>()
        };
        let orb = f.orb.map(h)?.rect;
        let hit = map(f.hit)?;
        if !hit.iter().any(|v| {
            v.contains(
                (orb.x + orb.w as i32 / 2) as f64,
                (orb.y + orb.h as i32 / 2) as f64,
            )
        }) {
            return Err("missing orb".into());
        }
        let layout = Self {
            host: h,
            frame: f.frame,
            orb,
            card: f.card.map(|v| v.map(h).map(|s| s.rect)).transpose()?,
            visible: map(f.visible)?,
            hit,
            drops: map(f.drops)?,
        };
        // Do not let an invisible drop rectangle or a detached card enlarge the host.
        let center = layout.center();
        if (0..2).any(|i| !(0..h.size[i] as i32).contains(&(center[i] - h.origin[i])))
            || layout.drops.iter().any(|d| !layout.hit.contains(d))
            || layout
                .card
                .is_some_and(|c| !layout.visible.iter().any(|v| v.rect == c))
        {
            return Err("inconsistent stage geometry".into());
        }
        Ok(layout)
    }

    pub fn center(&self) -> [i32; 2] {
        [
            self.orb.x + self.orb.w as i32 / 2,
            self.orb.y + self.orb.h as i32 / 2,
        ]
    }
}

struct Stage {
    host: Host,
    layout: Option<StageLayout>,
    shown: bool,
    grab: Option<[f64; 2]>,
    #[cfg(target_os = "macos")]
    ignore: Option<bool>,
}

impl Stage {
    fn accepts(&self, f: &Frame) -> bool {
        f.generation == self.host.generation
            && f.frame > self.layout.as_ref().map_or(0, |l| l.frame)
    }
}

/// None = legacy small window; Err = between host generations, do not sample the host.
pub(crate) fn layout() -> Result<Option<StageLayout>, String> {
    STAGE
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| s.layout.clone().ok_or_else(|| "stage pending".to_owned()))
        .transpose()
}

pub fn destroy() {
    #[cfg(windows)]
    bridge::release();
    *STAGE.lock().unwrap() = None;
}

pub fn pending() -> bool {
    STAGE.lock().unwrap().as_ref().is_some_and(|s| !s.shown)
}

fn place<R: Runtime>(
    w: &WebviewWindow<R>,
    center: [i32; 2],
    source_scale: f64,
) -> Result<Host, String> {
    // Tao's macOS monitor_from_point passes through to CGDisplayBounds (points).
    // The input center is physical in the source window's coordinate system.
    let point = center.map(|v| {
        if cfg!(target_os = "macos") {
            v as f64 / source_scale
        } else {
            v as f64
        }
    });
    let monitor = w
        .monitor_from_point(point[0], point[1])
        .ok()
        .flatten()
        .or_else(|| w.current_monitor().ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten())
        .ok_or("no screen")?;
    let s = monitor.scale_factor();
    let a = monitor.work_area();
    let work = [
        a.position.x,
        a.position.y,
        a.size.width as i32,
        a.size.height as i32,
    ];
    let size = [
        (856.0 * s).round().min(work[2] as f64) as u32,
        (728.0 * s).round().min(work[3] as f64) as u32,
    ];
    // A centered ball still needs room for the capsule on at least one side
    // (288 - 56/2), and for a readable minimum card above or below it.
    if size[0] < (520.0 * s).ceil() as u32 || size[1] < (480.0 * s).ceil() as u32 {
        return Err("small screen".into());
    }
    let mut center = if cfg!(target_os = "macos") {
        point.map(|v| (v * s).round() as i32)
    } else {
        center
    };
    for i in 0..2 {
        center[i] = center[i].clamp(work[i] + 1, work[i] + work[i + 2] - 1);
    }
    let axis = |i: usize| {
        (center[i] - size[i] as i32 / 2).clamp(work[i], work[i] + work[2 + i] - size[i] as i32)
    };
    // Reserve space on the longer vertical side for the card, without moving the ball.
    let preferred_y = if center[1] - work[1] >= work[3] / 2 {
        center[1] - size[1] as i32 + (128.0 * s) as i32
    } else {
        center[1] - (128.0 * s) as i32
    };
    let origin = [
        axis(0),
        preferred_y.clamp(work[1], work[1] + work[3] - size[1] as i32),
    ];
    let actual = w.inner_size().map_err(|e| e.to_string())?;
    let resized = [actual.width, actual.height] != size;
    let rescaled = (w.scale_factor().map_err(|e| e.to_string())? - s).abs() > 0.001;
    #[cfg(target_os = "macos")]
    if resized || rescaled {
        w.set_size(PhysicalSize::new(size[0], size[1]).to_logical::<f64>(s))
            .map_err(|e| e.to_string())?;
    }
    let current = w.inner_position().map_err(|e| e.to_string())?;
    if [current.x, current.y] != origin || rescaled || (cfg!(target_os = "macos") && resized) {
        let outer = w.outer_position().map_err(|e| e.to_string())?;
        let target = PhysicalPosition::new(
            origin[0] + outer.x - current.x,
            origin[1] + outer.y - current.y,
        );
        #[cfg(target_os = "macos")]
        let target = target.to_logical::<f64>(s);
        w.set_position(target).map_err(|e| e.to_string())?;
    }
    // Win32 may resize the window as a side effect of crossing a DPI boundary.
    #[cfg(not(target_os = "macos"))]
    if resized || rescaled {
        w.set_size(PhysicalSize::new(size[0], size[1]))
            .map_err(|e| e.to_string())?;
    }
    // AppKit enqueues both updates. Check the actual client bounds on stage_hit,
    // not synchronously here, where they may still describe the previous host.
    Ok(Host {
        generation: NEXT.fetch_add(1, Ordering::Relaxed),
        origin,
        size,
        center,
        scale: s,
        monitor: [monitor.position().x, monitor.position().y],
        work,
    })
}

/// Use the saved small-window position directly, without moving a temporary window first.
pub fn prepare<R: Runtime>(
    w: &WebviewWindow<R>,
    orb: u32,
    p: tauri::LogicalPosition<f64>,
    scale: f64,
) -> bool {
    if !cfg!(any(windows, target_os = "macos"))
        || std::env::var("FLOATBALL_STAGE_V2").as_deref() != Ok("1")
    {
        return false;
    }
    let half = crate::small_side(orb) / 2.0;
    let center = [p.x, p.y].map(|v| ((v + half) * scale).round() as i32);
    let Ok(host) = place(w, center, scale) else {
        return false;
    };
    *STAGE.lock().unwrap() = Some(Stage {
        host,
        layout: None,
        shown: false,
        grab: None,
        #[cfg(target_os = "macos")]
        ignore: None,
    });
    let win = w.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        let _ = on_ui(win, move |w| {
            let timed_out = STAGE
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|s| !s.shown && s.host.generation == host.generation);
            if timed_out {
                restore(&w)?;
            }
            Ok(())
        })
        .await;
    });
    true
}

async fn on_ui<R: Runtime, T: Send + 'static>(
    win: WebviewWindow<R>,
    f: impl FnOnce(WebviewWindow<R>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if win.label() != "main" {
        return Err("not main".into());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let w = win.clone();
    win.run_on_main_thread(move || {
        let _ = tx.send(f(w));
    })
    .map_err(|e| e.to_string())?;
    rx.await.map_err(|e| e.to_string())?
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn stage_host(
    window: WebviewWindow,
    generation: Option<u64>,
    center: Option<[i32; 2]>,
) -> Result<Option<Host>, String> {
    on_ui(window, move |w| {
        let Some(old) = STAGE.lock().unwrap().as_ref().map(|s| s.host) else {
            return Ok(None);
        };
        let Some(c) = center else {
            return Ok(Some(old));
        };
        if generation != Some(old.generation) {
            return Ok(None);
        }
        let h = place(&w, c, old.scale)?;
        if let Some(s) = STAGE.lock().unwrap().as_mut() {
            s.host = h;
            s.layout = None;
            #[cfg(target_os = "macos")]
            {
                s.ignore = None;
            }
        }
        cursor::invalidate();
        Ok(Some(h))
    })
    .await
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn stage_hit(
    window: WebviewWindow,
    frame: Option<Frame>,
    strip: Option<[f64; 2]>,
    bridge: Option<[f64; 12]>,
) -> Result<bool, String> {
    #[cfg(not(windows))]
    let _ = bridge;
    let (applied, presented) = on_ui(window, move |w| {
        let Some(f) = frame else {
            if STAGE.lock().unwrap().is_some() {
                return Ok((false, None));
            }
            let [top, bottom] = strip.ok_or("missing strip")?;
            let s = w.scale_factor().map_err(|e| e.to_string())?;
            let p = w.inner_position().map_err(|e| e.to_string())?;
            // 喂文件：整窗命中 + 托球。网页自己藏旧版面；裁到 1px 会让 OLE 丢失拖放目标。
            // 换完版面照常发不带 bridge 的整窗区域，走下面的 present。
            #[cfg(windows)]
            if let (true, Some(ball)) = (top == 0.0 && bottom == 0.0, bridge) {
                return Ok((bridge::hold(&w, ball, s, p), None));
            }
            let size = w.inner_size().map_err(|e| e.to_string())?;
            // 不限制（bottom <= top）时也设一块盖住整个窗口的大矩形，不把区域去掉：Windows 11 上 SetWindowRgn(NULL)
            // 会让 DWM 给这个透明窗口画回一圈边框（真机审计 s03 展开、s04 收起时录到过）；有区域的窗口它不画
            let shape = match crate::commands::window::region_px(top, bottom, s) {
                Some((a, b)) => Outline {
                    rect: Rect {
                        x: p.x,
                        y: p.y + a,
                        w: size.width,
                        h: (b - a).max(0) as u32,
                    },
                    radius: 0,
                },
                None => Outline {
                    rect: Rect {
                        x: p.x,
                        y: p.y,
                        w: WHOLE,
                        h: WHOLE,
                    },
                    radius: 0,
                },
            };
            // 托住旧画面与裁掉旧版面在同一次 UI 调用；还原裁区后等合成，不能当场撤。
            #[cfg(windows)]
            let hidden = top == 0.0 && bottom == 1.0;
            #[cfg(windows)]
            if let (true, Some(ball)) = (hidden, bridge) {
                bridge::hold(&w, ball, s, p);
            }
            let result = set_region(&w, &[shape]);
            #[cfg(windows)]
            if result.is_err() {
                bridge::release();
            }
            result?;
            #[cfg(windows)]
            let presented = if hidden { None } else { bridge::present(w) };
            #[cfg(not(windows))]
            let presented = None::<tokio::sync::oneshot::Receiver<()>>;
            return Ok((true, presented));
        };
        let host = {
            let g = STAGE.lock().unwrap();
            let Some(s) = g.as_ref().filter(|s| s.accepts(&f)) else {
                return Ok((false, None));
            };
            s.host
        };
        let layout = StageLayout::from_frame(host, f)?;
        let p = w.inner_position().map_err(|e| e.to_string())?;
        let size = w.inner_size().map_err(|e| e.to_string())?;
        if host.origin != [p.x, p.y]
            || host.size != [size.width, size.height]
            || (w.scale_factor().map_err(|e| e.to_string())? - host.scale).abs() > 0.001
        {
            return Err("host changed".into());
        }
        let mut shapes = layout.visible.clone();
        for shape in &layout.hit {
            if !shapes.contains(shape) {
                shapes.push(*shape);
            }
        }
        set_region(&w, &shapes)?;
        let first = {
            let mut g = STAGE.lock().unwrap();
            let Some(s) = g.as_mut() else {
                return Ok((false, None));
            };
            s.layout = Some(layout);
            !std::mem::replace(&mut s.shown, true)
        };
        if first {
            // Stay transparent to input until the shared sampler resolves the first point.
            #[cfg(target_os = "macos")]
            w.set_ignore_cursor_events(true)
                .map_err(|e| e.to_string())?;
            if !crate::ball_hide::hidden() {
                w.show().map_err(|e| e.to_string())?;
            }
        }
        cursor::wake();
        Ok((true, None))
    })
    .await?;
    // 撤掉临时层后再通知网页继续伸展，不让新旧两种轮廓叠在一起。只等实际换窗的那一笔。
    if let Some(rx) = presented {
        let _ = rx.await;
    }
    Ok(applied)
}

fn restore<R: Runtime>(w: &WebviewWindow<R>) -> Result<(), String> {
    let Some((host, center)) = STAGE.lock().unwrap().as_ref().map(|s| {
        (
            s.host,
            s.layout.as_ref().map_or(s.host.center, |l| l.center()),
        )
    }) else {
        return Ok(());
    };
    w.hide().map_err(|e| e.to_string())?;
    let orb = w.state::<AppState>().cfg.lock().unwrap().orb_size;
    let half = (crate::small_side(orb) * host.scale / 2.0).round() as i32;
    crate::fit_small(w, orb);
    w.set_position(PhysicalPosition::new(center[0] - half, center[1] - half))
        .map_err(|e| e.to_string())?;
    set_region(w, &[])?;
    #[cfg(target_os = "macos")]
    w.set_ignore_cursor_events(false)
        .map_err(|e| e.to_string())?;
    destroy();
    cursor::invalidate();
    let _ = w.emit_to("main", "stage:reset", ());
    if !crate::ball_hide::hidden() {
        w.show().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn stage_abort(window: WebviewWindow, generation: u64) -> Result<(), String> {
    on_ui(window, move |w| {
        if STAGE
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| s.host.generation == generation)
        {
            restore(&w)?;
        }
        Ok(())
    })
    .await
}

#[cfg(not(windows))]
fn set_region<R: Runtime>(_: &WebviewWindow<R>, _: &[Outline]) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn set_region<R: Runtime>(w: &WebviewWindow<R>, shapes: &[Outline]) -> Result<(), String> {
    use windows_sys::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_ERROR,
        RGN_OR,
    };
    let hwnd = w.hwnd().map_err(|e| e.to_string())?.0 as windows_sys::Win32::Foundation::HWND;
    let p = w.outer_position().map_err(|e| e.to_string())?;
    // SetWindowRgn owns the union only on success. Parts are always ours.
    unsafe {
        let mut union = std::ptr::null_mut();
        if !shapes.is_empty() {
            union = CreateRectRgn(0, 0, 0, 0);
            if union.is_null() {
                return Err("region allocation".into());
            }
            for shape in shapes {
                let r = shape.rect;
                let (x, y) = (r.x - p.x, r.y - p.y);
                let (right, bottom) = (x + r.w as i32, y + r.h as i32);
                let d = shape.radius * 2;
                let part = if d == 0 {
                    CreateRectRgn(x, y, right, bottom)
                } else {
                    CreateRoundRectRgn(x, y, right + 1, bottom + 1, d, d)
                };
                let ok = !part.is_null() && CombineRgn(union, union, part, RGN_OR) != RGN_ERROR;
                if !part.is_null() {
                    DeleteObject(part);
                }
                if !ok {
                    DeleteObject(union);
                    return Err("region union".into());
                }
            }
        }
        if SetWindowRgn(hwnd, union, 1) == 0 {
            if !union.is_null() {
                DeleteObject(union);
            }
            return Err("region rejected".into());
        }
    }
    Ok(())
}

pub fn begin_drag() {
    if let Some(s) = STAGE.lock().unwrap().as_mut() {
        s.grab = s.layout.as_ref().map(|l| {
            let c = l.center();
            [
                (c[0] - s.host.origin[0]) as f64 / s.host.scale,
                (c[1] - s.host.origin[1]) as f64 / s.host.scale,
            ]
        });
    }
}

/// Motion's unconstrained host target + original local ball center = desired screen ball center.
pub fn move_drag<R: Runtime>(w: &WebviewWindow<R>, x: i32, y: i32, scale: f64) -> bool {
    let offset = STAGE.lock().unwrap().as_ref().map(|s| s.grab);
    match offset {
        None => w.set_position(PhysicalPosition::new(x, y)).is_ok(),
        Some(Some([cx, cy])) => w
            .emit_to(
                "main",
                "stage:drag",
                [
                    x + (cx * scale).round() as i32,
                    y + (cy * scale).round() as i32,
                ],
            )
            .is_ok(),
        Some(None) => false,
    }
}

#[cfg(windows)]
pub fn accepts_drop(x: i32, y: i32) -> bool {
    let g = STAGE.lock().unwrap();
    g.as_ref().is_none_or(|s| {
        s.layout
            .as_ref()
            .is_some_and(|l| l.drops.iter().any(|v| v.contains(x as f64, y as f64)))
    })
}

#[cfg(target_os = "macos")]
pub fn watching() -> bool {
    STAGE.lock().unwrap().as_ref().is_some_and(|s| s.shown)
}

#[cfg(target_os = "macos")]
pub fn pointer<R: Runtime>(app: &tauri::AppHandle<R>, point: Option<(f64, f64)>, captured: bool) {
    let (generation, frame, ignore) = {
        let mut g = STAGE.lock().unwrap();
        let Some(s) = g.as_mut() else { return };
        let Some(l) = &s.layout else { return };
        let ignore =
            !captured && !point.is_some_and(|(x, y)| l.hit.iter().any(|r| r.contains(x, y)));
        if s.ignore == Some(ignore) {
            return;
        }
        s.ignore = Some(ignore);
        (s.host.generation, l.frame, ignore)
    };
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let _ = app.run_on_main_thread(move || {
        let valid = STAGE.lock().unwrap().as_ref().is_some_and(|s| {
            s.host.generation == generation
                && s.ignore == Some(ignore)
                && s.layout.as_ref().is_some_and(|l| l.frame >= frame)
        });
        if valid && w.set_ignore_cursor_events(ignore).is_err() {
            let _ = restore(&w);
        }
    });
}

#[cfg(test)]
mod tests;
