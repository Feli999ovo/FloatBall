//! 拖动小球：程序自己跟着光标挪窗口，同时把光标每一步的位移发给网页，网页据此做速度拉伸、高光滞后（照原型）。
//!
//! 以前用系统的拖动（startDragging）：Windows 进入系统自己的移动循环，网页在拖动期间收不到任何指针事件，
//! 也就拿不到速度。现在小球一按下就起一个线程（orb_drag_begin），分两段：
//! 一、等越过：每 2ms 读一次光标，离按下点超过 4 个逻辑像素（原型的阈值）就发 orb-drag-start
//!    （按下点到这一刻的位移、离线程开始的毫秒），从这一刻起挪窗口。网页自己收到越过 4px 的 pointermove
//!    常比光标实际移动晚 30–50ms，等它再开始，拖动在弹簧里就短了一截；所以由这里判定、报真实时刻。
//!    没越过就松手（点击）、或网页转去长按说话，线程不挪窗口、不发事件就退出。
//! 二、跟随：约 120 次/秒读光标位置（物理像素），把窗口放到「光标 − 按下时光标在窗口里的位置 × 当前缩放」，
//!    所以跨两块缩放不同的屏幕时，光标仍按在小球的同一点上。每一步的位移换成逻辑像素（÷ 缩放），
//!    连同间隔毫秒、离线程开始的毫秒发给网页（orb-drag 事件），只在光标真的动了时发。
//! 结束：网页松手时调 orb_drag_end；Windows 上线程自己也看主键是否还按着（松手事件万一丢了也不会一直粘在光标上）。
//!
//! 悬停与按下（Windows，orb_hover_watch）：网页收到指针事件比光标实际移动晚 30–40ms（WebView2 的输入延迟），
//! 贴边的球滑出就晚 1–2 帧，按下事件的 timeStamp 也偏晚，越过 4px 那一步算出来的间隔只有实际的三分之一、
//! 第一次速度偏大、松手回弹偏深。所以收起时另起一个线程直接读光标（GetCursorPos，不经主线程）：
//! 光标离小球远时约 40 次/秒，靠近时约 300 次/秒；进出小球的圆时发 orb-hover（进 / 出和光标在窗口里的位置），
//! 在小球上按下主键时记下时刻，越过 4px 时连同「按下到越过」的毫秒（held）一起报，网页拿它当第一步的间隔。

use serde::Serialize;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, PhysicalPosition, Runtime, WebviewWindow};

/// 轮询间隔：约 120Hz，比常见的 60Hz 屏幕刷新快一倍，窗口跟手不掉帧
const TICK: Duration = Duration::from_millis(8);
/// 等越过 4px 时的轮询间隔：越过的时刻误差不超过 2ms
const ARM_TICK: Duration = Duration::from_millis(2);
/// 越过多少逻辑像素算拖动（原型 Math.hypot(dx, dy) > 4）
const THRESHOLD: f64 = 4.0;
/// 线程记下的按下时刻，过了这么久还没调 orb_drag_begin 就不算（不是这一次按下）
const PRESS_FRESH: Duration = Duration::from_millis(600);

#[derive(Default)]
pub(crate) struct OrbDrag {
    /// 每次开始拖动加一；线程发现它变了就退出（松手或者又开始了新的一次）
    gen: AtomicU64,
    /// 还在跑的线程数（松手时等它停下再吸边，免得最后一步挪窗口落在吸边之后）
    running: AtomicUsize,
    /// 悬停线程看的圆：小球圆心和半径（窗口内的逻辑像素）；None = 不看（展开时）
    #[cfg_attr(not(windows), allow(dead_code))]
    area: Mutex<Option<(f64, f64, f64)>>,
    /// 悬停线程起了没有（只起一次）
    #[cfg_attr(not(windows), allow(dead_code))]
    watching: std::sync::atomic::AtomicBool,
    /// 悬停线程看到主键在小球上按下的时刻
    pressed: Mutex<Option<Instant>>,
}

/// 网页收到的一步：逻辑像素的位移、间隔毫秒、这一步读到光标的时刻（离线程开始的毫秒）
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct DragStep {
    pub dx: f64,
    pub dy: f64,
    pub dt: f64,
    pub at: f64,
}

/// 越过 4px 的那一下：按下点到此刻光标的位移（逻辑像素）、此刻离线程开始的毫秒；
/// held：悬停线程看到的按下时刻到此刻的毫秒（没看到就不带，网页用按下事件的 timeStamp 算）
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct DragStart {
    pub dx: f64,
    pub dy: f64,
    pub at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<f64>,
}

/// 悬停线程报给网页的一次进出：on 进来 / 离开，x、y 是这时光标在窗口里的位置（逻辑像素，网页据此判断
/// 离开时是不是停在小球和屏幕边之间让出来的那一条里）
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct Hover {
    pub on: bool,
    pub x: f64,
    pub y: f64,
}

/// 光标（物理像素）在窗口里的位置（逻辑像素）。win：窗口左上角（物理像素）
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn in_window(cursor: (f64, f64), win: (f64, f64), scale: f64) -> (f64, f64) {
    let s = if scale > 0.0 { scale } else { 1.0 };
    ((cursor.0 - win.0) / s, (cursor.1 - win.1) / s)
}

/// 光标（物理像素）离小球圆边的逻辑像素距离，在圆里为负。win：窗口左上角（物理像素），
/// area：圆心、半径（窗口内逻辑像素）
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn hover_gap(
    cursor: (f64, f64),
    win: (f64, f64),
    scale: f64,
    area: (f64, f64, f64),
) -> f64 {
    let (x, y) = in_window(cursor, win, scale);
    (x - area.0).hypot(y - area.1) - area.2
}

/// 光标（物理像素）离按下点（物理像素）是否超过 4 个逻辑像素；超过时返回逻辑像素的位移
pub(crate) fn crossed(press: (f64, f64), now: (f64, f64), scale: f64) -> Option<(f64, f64)> {
    let s = if scale > 0.0 { scale } else { 1.0 };
    let (dx, dy) = ((now.0 - press.0) / s, (now.1 - press.1) / s);
    (dx.hypot(dy) > THRESHOLD).then_some((dx, dy))
}

/// 窗口左上角应在的物理坐标：光标 − 按下点（窗口内的逻辑坐标）× 当前缩放
pub(crate) fn drag_target(cursor: (f64, f64), grab: (f64, f64), scale: f64) -> (i32, i32) {
    (
        (cursor.0 - grab.0 * scale).round() as i32,
        (cursor.1 - grab.1 * scale).round() as i32,
    )
}

/// 两次读到的光标（物理像素）之间的一步；没动返回 None（原型只在 pointermove 时更新速度）
pub(crate) fn drag_step(
    prev: (f64, f64),
    now: (f64, f64),
    scale: f64,
    dt_ms: f64,
    at_ms: f64,
) -> Option<DragStep> {
    if prev == now {
        return None;
    }
    let s = if scale > 0.0 { scale } else { 1.0 };
    Some(DragStep {
        dx: (now.0 - prev.0) / s,
        dy: (now.1 - prev.1) / s,
        dt: dt_ms.max(1.0),
        at: at_ms,
    })
}

/// Windows：主键（考虑左右键互换）是否还按着
#[cfg(windows)]
fn primary_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    unsafe {
        let vk = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        (GetAsyncKeyState(vk as i32) as u16) & 0x8000 != 0
    }
}

/// Windows：拖动期间把本进程的系统计时器精度调到 1ms（离开作用域时还原）。
/// 默认约 15.6ms，sleep(8ms) 实际要睡 15.6ms，窗口跟手和速度采样都只有约 64 次/秒
#[cfg(windows)]
struct FineTimer;
#[cfg(windows)]
impl FineTimer {
    fn new() -> Self {
        unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
        FineTimer
    }
}
#[cfg(windows)]
impl Drop for FineTimer {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Media::timeEndPeriod(1) };
    }
}

/// Windows：窗口左上角（物理像素）和缩放；窗口没了或藏着时 None
#[cfg(windows)]
fn win_rect(hwnd: isize) -> Option<((f64, f64), f64)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};
    let h = hwnd as windows_sys::Win32::Foundation::HWND;
    unsafe {
        if IsWindowVisible(h) == 0 {
            return None;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut r) == 0 {
            return None;
        }
        let dpi = GetDpiForWindow(h);
        let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
        Some(((r.left as f64, r.top as f64), scale))
    }
}

/// Windows：光标位置（物理像素），直接问系统，不经主线程
#[cfg(windows)]
fn cursor_now() -> Option<(f64, f64)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x as f64, p.y as f64))
}

impl OrbDrag {
    /// 收起时告诉程序小球在窗口里的圆（圆心、半径，逻辑像素）；r ≤ 0 表示不看（展开了）。
    /// Windows 上第一次调时起悬停线程（见文件头），之后只换圆；别的平台只记下，不起线程
    pub(crate) fn watch<R: Runtime>(
        self: &Arc<Self>,
        win: WebviewWindow<R>,
        area: (f64, f64, f64),
    ) {
        if let Ok(mut a) = self.area.lock() {
            *a = (area.2 > 0.0).then_some(area);
        }
        self.spawn_hover(win);
    }

    #[cfg(windows)]
    fn spawn_hover<R: Runtime>(self: &Arc<Self>, win: WebviewWindow<R>) {
        if self.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let Ok(hwnd) = win.hwnd() else {
            self.watching.store(false, Ordering::SeqCst);
            return;
        };
        let hwnd = hwnd.0 as isize;
        let me = self.clone();
        std::thread::spawn(move || me.hover_loop(win, hwnd));
    }

    #[cfg(not(windows))]
    fn spawn_hover<R: Runtime>(self: &Arc<Self>, _win: WebviewWindow<R>) {}

    /// 悬停线程：光标离小球 ≤ 120 逻辑像素时每 3ms 看一次（拖动线程同款 1ms 计时器），远时每 25ms
    #[cfg(windows)]
    fn hover_loop<R: Runtime>(self: Arc<Self>, win: WebviewWindow<R>, hwnd: isize) {
        let label = win.label().to_string();
        let (mut was_in, mut was_down) = (false, primary_down());
        let mut fine: Option<FineTimer> = None;
        loop {
            let area = self.area.lock().ok().and_then(|a| *a);
            let seen = area.and_then(|a| Some((a, win_rect(hwnd)?, cursor_now()?)));
            let Some((a, (pos, scale), c)) = seen else {
                if was_in {
                    was_in = false;
                    let off = Hover {
                        on: false,
                        x: -1.0,
                        y: -1.0,
                    };
                    let _ = win.emit_to(label.as_str(), "orb-hover", off);
                }
                fine = None;
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let gap = hover_gap(c, pos, scale, a);
            let inside = gap <= 0.0;
            if inside != was_in {
                was_in = inside;
                let (x, y) = in_window(c, pos, scale);
                let h = Hover { on: inside, x, y };
                let _ = win.emit_to(label.as_str(), "orb-hover", h);
            }
            let down = primary_down();
            if down && !was_down && gap <= 2.0 {
                *self.pressed.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            }
            was_down = down;
            if gap < 120.0 {
                if fine.is_none() {
                    fine = Some(FineTimer::new());
                }
                std::thread::sleep(Duration::from_millis(3));
            } else {
                fine = None;
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }

    /// 按下小球 win：grab 是按下点在窗口里的位置（逻辑像素）。先等越过 4px，再跟着光标挪窗口
    pub(crate) fn begin<R: Runtime>(
        self: &Arc<Self>,
        win: WebviewWindow<R>,
        grab: (f64, f64),
    ) -> Result<(), String> {
        // 拿不到光标位置（如 Linux Wayland）就报错，网页退回系统拖动
        win.cursor_position().map_err(|e| e.to_string())?;
        // 按下点（物理像素）= 窗口位置 + 按下点 × 缩放；不用此刻的光标：网页报来按下时光标可能已经动了
        let pos = win.outer_position().map_err(|e| e.to_string())?;
        let s0 = win.scale_factor().unwrap_or(1.0);
        let press = (pos.x as f64 + grab.0 * s0, pos.y as f64 + grab.1 * s0);
        // 悬停线程刚看到的按下时刻（Windows）：越过 4px 时报「按下到越过」的真实毫秒
        let pressed = self
            .pressed
            .lock()
            .ok()
            .and_then(|mut p| p.take())
            .filter(|t| t.elapsed() < PRESS_FRESH);
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let me = self.clone();
        self.running.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            #[cfg(windows)]
            let _fine = FineTimer::new();
            let label = win.label().to_string();
            let t0 = Instant::now();
            let ms = |t: Instant| t.duration_since(t0).as_secs_f64() * 1000.0;
            // 一、等越过 4px
            let mut prev = None;
            loop {
                if me.gen.load(Ordering::SeqCst) != gen {
                    break;
                }
                // Windows：没越过就松开了（点击）
                #[cfg(windows)]
                let up = !primary_down();
                #[cfg(not(windows))]
                let up = false;
                if up {
                    break;
                }
                let Ok(c) = win.cursor_position() else { break };
                let now = Instant::now();
                let scale = win.scale_factor().unwrap_or(1.0);
                if let Some((dx, dy)) = crossed(press, (c.x, c.y), scale) {
                    let start = DragStart {
                        dx,
                        dy,
                        at: ms(now),
                        held: pressed.map(|p| now.duration_since(p).as_secs_f64() * 1000.0),
                    };
                    let _ = win.emit_to(label.as_str(), "orb-drag-start", start);
                    prev = Some(((c.x, c.y), now));
                    break;
                }
                std::thread::sleep(ARM_TICK);
            }
            // 二、跟随
            if let Some((mut p, mut t)) = prev {
                let mut last: Option<(i32, i32)> = None;
                // 刚越过时贴边滑出的动画可能还有一步在挪窗口：头几轮不管位置变没变都放一次
                let mut force: u8 = 4;
                loop {
                    // 先看是否该停（网页松手调了 orb_drag_end，或 Windows 上主键已经松开），
                    // 但这一轮照样把窗口挪到光标最后的位置再停：快速甩出去时最后一步不能丢
                    let stopped = me.gen.load(Ordering::SeqCst) != gen;
                    #[cfg(windows)]
                    let released = !stopped && !primary_down();
                    #[cfg(not(windows))]
                    let released = false;
                    let Ok(c) = win.cursor_position() else { break };
                    let now_t = Instant::now();
                    let scale = win.scale_factor().unwrap_or(1.0);
                    let now = (c.x, c.y);
                    let to = drag_target(now, grab, scale);
                    if force > 0 || last != Some(to) {
                        if win.set_position(PhysicalPosition::new(to.0, to.1)).is_err() {
                            break;
                        }
                        last = Some(to);
                        force = force.saturating_sub(1);
                    }
                    let dt = now_t.duration_since(t).as_secs_f64() * 1000.0;
                    if let Some(step) = drag_step(p, now, scale, dt, ms(now_t)) {
                        let _ = win.emit_to(label.as_str(), "orb-drag", step);
                        p = now;
                        t = now_t;
                    }
                    if released {
                        let _ = win.emit_to(label.as_str(), "orb-drag-end", ());
                    }
                    if stopped || released {
                        break;
                    }
                    std::thread::sleep(TICK);
                }
            }
            me.running.fetch_sub(1, Ordering::SeqCst);
        });
        Ok(())
    }

    /// 松手：让线程挪完最后一步后停下，最多等 60ms
    pub(crate) async fn end(&self) {
        self.gen.fetch_add(1, Ordering::SeqCst);
        for _ in 0..30 {
            if self.running.load(Ordering::SeqCst) == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_keeps_the_grab_point_under_the_cursor() {
        // 100% 缩放：光标 (500,300)，按在窗口内 (48,40) → 窗口左上角 (452,260)
        assert_eq!(drag_target((500.0, 300.0), (48.0, 40.0), 1.0), (452, 260));
        // 150%：按下点换成物理像素再减
        assert_eq!(drag_target((1500.0, 900.0), (48.0, 40.0), 1.5), (1428, 840));
        // 125%：四舍五入到整像素
        assert_eq!(drag_target((1001.0, 0.0), (48.0, 48.0), 1.25), (941, -60));
    }

    #[test]
    fn step_is_logical_pixels_and_skips_no_motion() {
        assert_eq!(drag_step((10.0, 10.0), (10.0, 10.0), 1.0, 8.0, 50.0), None);
        let s = drag_step((0.0, 0.0), (30.0, -15.0), 1.5, 8.0, 50.0).unwrap();
        assert_eq!(
            s,
            DragStep {
                dx: 20.0,
                dy: -10.0,
                dt: 8.0,
                at: 50.0
            }
        );
        // 间隔太短按 1ms 算（原型 Math.max(dt, 1)）；缩放读不到按 1
        let s = drag_step((0.0, 0.0), (4.0, 0.0), 0.0, 0.2, 3.0).unwrap();
        assert_eq!(
            s,
            DragStep {
                dx: 4.0,
                dy: 0.0,
                dt: 1.0,
                at: 3.0
            }
        );
    }

    #[test]
    fn crossing_is_more_than_4_logical_pixels_from_the_press_point() {
        // 100%：正好 4px 不算，4.1 算，返回位移
        assert_eq!(crossed((100.0, 100.0), (104.0, 100.0), 1.0), None);
        assert_eq!(
            crossed((100.0, 100.0), (103.0, 103.0), 1.0),
            Some((3.0, 3.0))
        );
        // 200%：物理 8px = 逻辑 4px 不算，物理 10px = 逻辑 5px 算
        assert_eq!(crossed((0.0, 0.0), (8.0, 0.0), 2.0), None);
        assert_eq!(crossed((0.0, 0.0), (-10.0, 0.0), 2.0), Some((-5.0, 0.0)));
        // 缩放读不到按 1
        assert_eq!(crossed((0.0, 0.0), (0.0, 5.0), 0.0), Some((0.0, 5.0)));
    }

    #[test]
    fn hover_gap_is_logical_pixels_from_the_circle_edge() {
        // 100%：窗口 (100,100)，圆心 (48,48) 半径 36 → 光标在圆心时 −36，正右方 40px 处 +4
        assert_eq!(
            hover_gap((148.0, 148.0), (100.0, 100.0), 1.0, (48.0, 48.0, 36.0)),
            -36.0
        );
        assert_eq!(
            hover_gap((188.0, 148.0), (100.0, 100.0), 1.0, (48.0, 48.0, 36.0)),
            4.0
        );
        assert_eq!(in_window((188.0, 148.0), (100.0, 100.0), 2.0), (44.0, 24.0));
        // 150%：物理像素先减窗口位置再除缩放；窗口一部分在屏幕外（负坐标）也照算
        assert_eq!(
            hover_gap((-30.0, 72.0), (-120.0, 0.0), 1.5, (48.0, 48.0, 36.0)),
            -24.0
        );
    }

    #[test]
    fn start_omits_held_when_the_press_was_not_seen() {
        let s = DragStart {
            dx: 5.0,
            dy: 0.0,
            at: 3.0,
            held: None,
        };
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"dx":5.0,"dy":0.0,"at":3.0}"#
        );
    }

    #[test]
    fn end_without_begin_returns_at_once() {
        let d = Arc::new(OrbDrag::default());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let t = Instant::now();
        rt.block_on(d.end());
        assert!(t.elapsed() < Duration::from_millis(30));
        assert_eq!(d.gen.load(Ordering::SeqCst), 1);
    }
}
