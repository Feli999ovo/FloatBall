//! 小球唯一的光标采样线程。一次平台读数先交拖动/贴边，再按独立节拍发给眼睛。
//! WebView 的订阅、捕获变化和退出都能打断等待。没有消费者时完全停在条件变量上。
//! Windows：等越过 4px 约 2ms，拖动 8ms，近球悬停 3ms（指针静止约 2 秒后 25ms，一动即恢复），远端悬停最迟 25ms。
//! 眼睛：近且刚动 30Hz，近但不动 10Hz，远 4Hz；睡眠检查 20Hz。

use crate::orb_drag::{hover_gap, Motion};
use serde::Serialize;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// 原型：指针离球边 300px 以内才有反应；再多留 60px，进入范围前就已经是高频
pub const NEAR: f64 = 300.0 + 60.0;
pub const FAST: Duration = Duration::from_millis(33);
pub const MID: Duration = Duration::from_millis(100);
pub const SLOW: Duration = Duration::from_millis(250);
/// 近球读光标：指针在动，或刚停下还不到 NEAR_IDLE
pub const NEAR_POLL: Duration = Duration::from_millis(3);
/// 近球连续静止 NEAR_IDLE 后的读光标间隔，与远处相同；移动最多晚 25ms 发现并立即回到 NEAR_POLL
pub const NEAR_REST: Duration = Duration::from_millis(25);
/// 指针连续静止约 2 秒后才放慢近球采样（C2）
pub const NEAR_IDLE: Duration = Duration::from_secs(2);
/// 不读的时候（隐藏、最小化、全屏）多久再看一眼
pub const PAUSED: Duration = Duration::from_millis(500);
/// 停了这么久算「停着」，从 30Hz 降到 10Hz
pub const STILL: Duration = Duration::from_millis(500);
/// 睡着时多久读一次：20Hz。原来每帧（16ms）读，睡着时整个程序的 CPU 比醒着还高（Windows 审计 1.86% 对 0.62%）；
/// 50ms 一次，指针一动最多晚 50ms 发现，加上网页换表情，0.3 秒内照样已经醒了（audit-windows cpu 段量唤醒延迟）
pub const SLEEP_POLL: Duration = Duration::from_millis(50);
/// 刚睡下这么久里指针动了不算（照原型 sleptAt：右键「睡眠」后挪开鼠标不会马上醒）
pub const GRACE: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Watch {
    pub on: bool,
    pub sleeping: bool,
    pub auto_sleep: bool,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    on: false,
    sleeping: false,
    auto_sleep: false,
});
static WAKE: Condvar = Condvar::new();
static SIGNAL: Mutex<Signal> = Mutex::new(Signal {
    ticket: 0,
    layout: 0,
    stop: false,
});
static WORKER: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Signal {
    ticket: u64,
    layout: u64,
    stop: bool,
}

pub fn wake() {
    SIGNAL.lock().unwrap().ticket += 1;
    WAKE.notify_one();
}

pub fn invalidate() {
    SIGNAL.lock().unwrap().layout += 1;
    wake();
}

// 小球的表情变更由 orb.js 的 syncWatch 同步；右键菜单打开时复用这份睡眠状态。
pub fn sleeping() -> bool {
    WATCH.lock().unwrap().sleeping
}

pub fn set(w: Watch) {
    *WATCH.lock().unwrap() = w;
    wake();
}

/// 发给小球窗口的光标位置：相对窗口左上角的逻辑像素。moved = 和上一次比真的动了（刚开始读的第一下是 false）
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Pos {
    pub x: f64,
    pub y: f64,
    pub moved: bool,
}

/// 屏幕上的物理像素 → 相对窗口左上角的逻辑像素
pub fn relative(cursor: (f64, f64), win: (f64, f64), scale: f64) -> (f64, f64) {
    let s = if scale > 0.0 { scale } else { 1.0 };
    ((cursor.0 - win.0) / s, (cursor.1 - win.1) / s)
}

/// 点到窗口（左上角 0,0，宽 w 高 h，逻辑像素）的距离；在窗口里面是 0
pub fn edge(p: (f64, f64), w: f64, h: f64) -> f64 {
    let dx = (-p.0).max(p.0 - w).max(0.0);
    let dy = (-p.1).max(p.1 - h).max(0.0);
    dx.hypot(dy)
}

/// 节流：决定这一次要不要发、多久后再读
#[derive(Default)]
pub struct Pace {
    /// 只有手动睡眠需要吸收挪开菜单的动作，自动入睡后第一次真移动就通知网页。
    auto_sleep: bool,
    last: Option<(f64, f64)>,
    /// 上一次真的动是什么时候（还没动过 = 停着）
    moved_at: Option<Instant>,
    /// 这一觉从什么时候开始（醒着 = None）
    slept_at: Option<Instant>,
    /// 睡着时上一次发「动了」是什么时候：网页醒来要过一会儿才告诉这边，这中间不连发
    woke_at: Option<Instant>,
}

impl Pace {
    pub fn new() -> Self {
        Self::default()
    }

    /// 停下不读了（展开、隐藏……）：下次开始读时第一下只同步位置，不算动
    pub fn reset(&mut self) {
        self.last = None;
    }

    /// p：屏幕物理像素；near：在球附近；返回（要发的位置，下次多久后读）
    pub fn step(
        &mut self,
        now: Instant,
        p: (f64, f64),
        near: bool,
        sleeping: bool,
    ) -> (Option<Pos>, Duration) {
        let moved = self
            .last
            .is_some_and(|q| (q.0 - p.0).abs() >= 0.5 || (q.1 - p.1).abs() >= 0.5);
        if sleeping {
            // 睡着：50ms 读一次、位置随时记下，手动睡眠的前 1.2 秒不发移动。
            let since = *self.slept_at.get_or_insert(now);
            let first = self.last.is_none();
            self.last = Some(p);
            let out = if first {
                Some(Pos {
                    x: p.0,
                    y: p.1,
                    moved: false,
                })
            } else if moved
                && (self.auto_sleep || now.duration_since(since) >= GRACE)
                && self.woke_at.is_none_or(|t| now.duration_since(t) >= SLOW)
            {
                self.woke_at = Some(now);
                self.moved_at = Some(now);
                Some(Pos {
                    x: p.0,
                    y: p.1,
                    moved: true,
                })
            } else {
                None
            };
            return (out, SLEEP_POLL);
        }
        self.slept_at = None;
        self.woke_at = None;
        let out = match self.last {
            None => Some(Pos {
                x: p.0,
                y: p.1,
                moved: false,
            }),
            Some(_) if moved => {
                self.moved_at = Some(now);
                Some(Pos {
                    x: p.0,
                    y: p.1,
                    moved: true,
                })
            }
            Some(_) => None,
        };
        if out.is_some() {
            self.last = Some(p);
        }
        let next = if !near {
            SLOW
        } else if self.moved_at.is_some_and(|t| now.duration_since(t) < STILL) {
            FAST
        } else {
            MID
        };
        (out, next)
    }
}

/// 一次读数，物理像素。down=None 表示该平台使用有序的网页捕获事件。
#[derive(Clone, Copy)]
pub(crate) struct Sample {
    pub seq: u64,
    pub layout: u64,
    pub at: Instant,
    pub down: Option<bool>,
    pub cursor: (f64, f64),
    pub win: (f64, f64),
    pub(crate) size: (f64, f64),
    pub scale: f64,
}

#[cfg(test)]
impl Sample {
    pub fn test(at: Instant, cursor: (f64, f64)) -> Self {
        Self {
            seq: 1,
            layout: 0,
            at,
            down: None,
            cursor,
            win: (0.0, 0.0),
            size: (96.0, 96.0),
            scale: 1.0,
        }
    }
}

pub fn running() -> bool {
    WORKER
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|w| !w.is_finished())
}

pub fn spawn<R: Runtime>(app: AppHandle<R>) {
    let mut worker = WORKER.lock().unwrap();
    if worker.is_some() {
        return;
    }
    match std::thread::Builder::new()
        .name("cursor".into())
        .spawn(move || run(app))
    {
        Ok(w) => *worker = Some(w),
        Err(e) => log::warn!("小球光标线程没起来：{e}"),
    }
}

pub fn shutdown() {
    SIGNAL.lock().unwrap().stop = true;
    WAKE.notify_all();
    if let Some(w) = WORKER.lock().unwrap().take() {
        // 平台查询可能正在等 UI；不能在 UI 回调里 join。
        tauri::async_runtime::spawn_blocking(move || {
            let _ = w.join();
        });
    }
}

fn wait(ticket: u64, next: Option<Duration>) {
    let g = SIGNAL.lock().unwrap();
    let idle = |g: &mut Signal| !g.stop && g.ticket == ticket;
    if let Some(delay) = next {
        drop(WAKE.wait_timeout_while(g, delay, idle).unwrap());
    } else {
        drop(WAKE.wait_while(g, idle).unwrap());
    }
}

#[derive(Default)]
struct Eyes {
    pace: Pace,
    due: Option<Instant>,
    last: u64,
    origin: Option<(f64, f64)>,
    sleeping: bool,
    near: bool,
}

impl Eyes {
    fn step(&mut self, s: &Sample, near: bool, sleeping: bool) -> (Option<Pos>, Duration) {
        if let Some(due) = self.due {
            if s.seq <= self.last
                || (s.at < due && sleeping == self.sleeping && (!near || self.near))
            {
                return (None, due.saturating_duration_since(s.at));
            }
        }
        self.last = s.seq;
        self.sleeping = sleeping;
        self.near = near;
        // 按屏幕坐标判定真移动，避免窗口自己挪动叫醒球；发给眼睛时才转为窗口坐标。
        let shifted = self.origin.replace(s.win) != Some(s.win);
        let (out, delay) = self.pace.step(s.at, s.cursor, near, sleeping);
        let out = if out.is_some() || (shifted && !sleeping) {
            let (x, y) = relative(s.cursor, s.win, s.scale);
            Some(Pos {
                x,
                y,
                moved: out.is_some_and(|p| p.moved),
            })
        } else {
            None
        };
        self.due = Some(s.at + delay);
        (out, delay)
    }

    fn pause(&mut self) {
        self.pace.reset();
        self.due = None;
    }
}

/// 近球读光标的静止计时：指针、窗口或按键有活动就重新计约 2 秒。
#[derive(Default)]
struct Rest {
    cursor: Option<(f64, f64)>,
    win: Option<(f64, f64)>,
    since: Option<Instant>,
}

impl Rest {
    fn reset(&mut self) {
        self.cursor = None;
        self.win = None;
        self.since = None;
    }

    /// 记录这一帧；返回是否已连续静止约 2 秒（可放慢近球读光标）。
    /// active = 正在拖动或鼠标按着，算活动，不进入静止。
    fn observe(
        &mut self,
        now: Instant,
        cursor: (f64, f64),
        win: (f64, f64),
        active: bool,
    ) -> bool {
        let moved = self
            .cursor
            .is_some_and(|q| (q.0 - cursor.0).abs() >= 0.5 || (q.1 - cursor.1).abs() >= 0.5);
        let shifted = self
            .win
            .is_some_and(|q| (q.0 - win.0).abs() >= 0.5 || (q.1 - win.1).abs() >= 0.5);
        if self.cursor.is_none() || self.win.is_none() || moved || shifted || active {
            self.since = Some(now);
        }
        // 只在首次或真的越过 0.5px 时移动锚点，连续小步慢动才能累计到阈值。
        if self.cursor.is_none() || moved {
            self.cursor = Some(cursor);
        }
        if self.win.is_none() || shifted {
            self.win = Some(win);
        }
        self.since
            .is_some_and(|t| now.saturating_duration_since(t) >= NEAR_IDLE)
    }
}

fn interval(m: &Motion, gap: Option<f64>, sleeping: bool, idle: bool) -> Option<Duration> {
    if m.active() {
        return Some(Duration::from_millis(if m.dragging() { 8 } else { 2 }));
    }
    gap.map(|g| {
        if sleeping {
            SLEEP_POLL
        } else if g < 120.0 && !idle {
            NEAR_POLL
        } else {
            NEAR_REST
        }
    })
}

fn run<R: Runtime>(app: AppHandle<R>) {
    let drag = app.state::<crate::AppState>().orb_drag.clone();
    let mut eyes = Eyes {
        pace: Pace::new(),
        ..Eyes::default()
    };
    let mut rest = Rest::default();
    let mut motion = Motion::default();
    let mut src = Source::default();
    let mut seq = 0;
    let mut layout = 0;
    #[cfg(windows)]
    let mut fine = None;
    loop {
        let signal = *SIGNAL.lock().unwrap();
        if signal.stop {
            break;
        }
        if layout != signal.layout {
            layout = signal.layout;
            src = Source::default();
            eyes.pause();
            rest.reset();
        }
        let b = drag.poll(&mut motion);
        if b.cancelled {
            let _ = app.emit_to("main", "orb-drag-cancel", ());
        }
        let w = *WATCH.lock().unwrap();
        let hover = b.area.filter(|_| cfg!(windows));
        #[cfg(target_os = "macos")]
        let passthrough = crate::stage::watching();
        #[cfg(not(target_os = "macos"))]
        let passthrough = false;
        let needed = w.on || motion.active() || hover.is_some() || passthrough;
        seq += 1;
        let sample = if needed {
            src.sample(&app, seq, layout)
        } else {
            None
        };
        let Some(s) = sample else {
            #[cfg(target_os = "macos")]
            crate::stage::pointer(&app, None, false);
            #[cfg(windows)]
            {
                fine = None;
            }
            if motion.active() {
                let event = if motion.dragging() {
                    "orb-drag-cancel"
                } else {
                    "orb-drag-unavailable"
                };
                let _ = app.emit_to("main", event, ());
            }
            if let Some(h) = motion.reset() {
                let _ = app.emit_to("main", "orb-hover", h);
            }
            eyes.pause();
            rest.reset();
            b.finish();
            wait(signal.ticket, needed.then_some(PAUSED));
            continue;
        };
        if s.layout != SIGNAL.lock().unwrap().layout || !drag.current(&b) {
            b.finish();
            continue;
        }
        let out = motion.step(&s, hover);
        if let Some(start) = out.start {
            let _ = app.emit_to("main", "orb-drag-start", start);
        }
        if let Some((x, y)) = out.target {
            if !app
                .get_webview_window("main")
                .is_some_and(|win| crate::stage::move_drag(&win, x, y, s.scale))
            {
                motion.reset();
                let _ = app.emit_to("main", "orb-drag-cancel", ());
                b.finish();
                #[cfg(windows)]
                {
                    fine = None;
                }
                continue;
            }
            drag.moved(out.margin);
        }
        if let Some(step) = out.step {
            let _ = app.emit_to("main", "orb-drag", step);
        }
        if out.released {
            let _ = app.emit_to("main", "orb-drag-end", ());
        }
        if let Some(h) = out.hover {
            let _ = app.emit_to("main", "orb-hover", h);
        }
        #[cfg(target_os = "macos")]
        crate::stage::pointer(&app, Some(s.cursor), motion.active());
        let active = s.down == Some(true) || motion.active();
        let idle = rest.observe(s.at, s.cursor, s.win, active);
        let gap = b.area.map(|a| hover_gap(s.cursor, s.win, s.scale, a));
        let mut next = interval(&motion, gap.filter(|_| hover.is_some()), w.sleeping, idle);
        if passthrough && !motion.active() {
            next = Some(if w.sleeping {
                SLEEP_POLL
            } else {
                Duration::from_millis(16)
            });
        }
        if w.on && !motion.active() {
            let near = gap.map_or_else(
                || {
                    let p = relative(s.cursor, s.win, s.scale);
                    edge(p, s.size.0 / s.scale, s.size.1 / s.scale) <= NEAR
                },
                |g| g <= NEAR,
            );
            eyes.pace.auto_sleep = w.auto_sleep;
            let (out, delay) = eyes.step(&s, near, w.sleeping);
            if let Some(p) = out {
                let _ = app.emit_to("main", "orb:cursor", p);
            }
            next = Some(next.map_or(delay, |d| d.min(delay)));
        } else {
            eyes.pause();
            rest.reset();
        }
        b.finish();
        #[cfg(windows)]
        {
            if next.is_some_and(|d| d <= Duration::from_millis(8)) {
                if fine.is_none() {
                    fine = FineTimer::start();
                }
            } else {
                fine = None;
            }
        }
        wait(
            signal.ticket,
            next.map(|d| d.saturating_sub(s.at.elapsed())),
        );
    }
}

#[cfg(windows)]
struct FineTimer;
#[cfg(windows)]
impl FineTimer {
    fn start() -> Option<Self> {
        if unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) } == 0 {
            Some(Self)
        } else {
            None
        }
    }
}
#[cfg(windows)]
impl Drop for FineTimer {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::Media::timeEndPeriod(1) };
    }
}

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
        GetAsyncKeyState(vk as i32) < 0
    }
}

/// 前台是全屏程序（游戏、放映、全屏视频）：Windows 的「请勿打扰」判断（macOS 见 front_fullscreen）
#[cfg(windows)]
pub fn fullscreen_state(q: i32) -> bool {
    use windows_sys::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    q == QUNS_BUSY || q == QUNS_RUNNING_D3D_FULL_SCREEN || q == QUNS_PRESENTATION_MODE
}

#[cfg(windows)]
#[derive(Default)]
struct Source {
    hwnd: Option<isize>,
    /// 全屏判断一秒查一次
    full: Option<(Instant, bool)>,
}

#[cfg(windows)]
impl Source {
    fn sample<R: Runtime>(&mut self, app: &AppHandle<R>, seq: u64, layout: u64) -> Option<Sample> {
        use windows_sys::Win32::Foundation::{POINT, RECT};
        use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
        use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetClientRect, GetCursorPos, IsIconic, IsWindowVisible,
        };
        if self.hwnd.is_none() {
            let w = app.get_webview_window("main")?;
            self.hwnd = Some(w.hwnd().ok()?.0 as isize);
        }
        let hwnd = self.hwnd? as windows_sys::Win32::Foundation::HWND;
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return None;
            }
        }
        if self.fullscreen() {
            return None;
        }
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut p = POINT { x: 0, y: 0 };
        let mut origin = POINT { x: 0, y: 0 };
        let dpi = unsafe {
            if GetClientRect(hwnd, &mut r) == 0
                || ClientToScreen(hwnd, &mut origin) == 0
                || GetCursorPos(&mut p) == 0
            {
                return None;
            }
            GetDpiForWindow(hwnd)
        };
        Some(Sample {
            seq,
            layout,
            at: Instant::now(),
            down: Some(primary_down()),
            cursor: (p.x as f64, p.y as f64),
            win: (origin.x as f64, origin.y as f64),
            size: ((r.right - r.left) as f64, (r.bottom - r.top) as f64),
            scale: if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 },
        })
    }

    fn fullscreen(&mut self) -> bool {
        use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
        let now = Instant::now();
        if let Some((at, v)) = self.full {
            if now.duration_since(at) < Duration::from_secs(1) {
                return v;
            }
        }
        let mut q = 0;
        let v = unsafe { SHQueryUserNotificationState(&mut q) } >= 0 && fullscreen_state(q);
        self.full = Some((now, v));
        v
    }
}

#[cfg(not(windows))]
#[derive(Default)]
struct Source {
    /// 全屏判断一秒查一次（macOS）
    #[cfg(target_os = "macos")]
    full: Option<(Instant, bool)>,
}

#[cfg(not(windows))]
impl Source {
    fn sample<R: Runtime>(&mut self, app: &AppHandle<R>, seq: u64, layout: u64) -> Option<Sample> {
        let w = app.get_webview_window("main")?;
        if !w.is_visible().unwrap_or(false) || w.is_minimized().unwrap_or(false) {
            return None;
        }
        #[cfg(target_os = "macos")]
        {
            let now = Instant::now();
            let v = match self.full {
                Some((at, v)) if now.duration_since(at) < Duration::from_secs(1) => v,
                _ => {
                    let v = mac::fullscreen();
                    self.full = Some((now, v));
                    v
                }
            };
            if v {
                return None;
            }
        }
        let c = app.cursor_position().ok()?;
        // Tao converts AppKit's bottom-left origin to top-left and scales the pointer
        // by the primary monitor; window coordinates use the window's backing scale.
        #[cfg(target_os = "macos")]
        let c = c
            .to_logical::<f64>(w.primary_monitor().ok()??.scale_factor())
            .to_physical::<f64>(w.scale_factor().ok()?);
        let p = w.inner_position().ok()?;
        let z = w.inner_size().ok()?;
        Some(Sample {
            seq,
            layout,
            at: Instant::now(),
            down: None,
            cursor: (c.x, c.y),
            win: (p.x as f64, p.y as f64),
            size: (z.width as f64, z.height as f64),
            scale: w.scale_factor().unwrap_or(1.0),
        })
    }
}

/// 屏幕上的一个窗口（CGWindowList 的一项）：属于哪个进程、哪一层（0 = 普通窗口）、透明度、位置大小（全局坐标，点）
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug)]
pub struct Win {
    pub pid: i64,
    pub layer: i64,
    pub alpha: f64,
    pub rect: (f64, f64, f64, f64),
}

/// macOS 的「前台是全屏程序」：最前面的普通窗口（第 0 层、不是自己、看得见）正好盖满某一块屏幕。
/// 全屏的视频、放映、游戏和系统全屏都是这样；只是放大到最大的窗口留着菜单栏，不算。wins 按从前到后的顺序
#[cfg(any(target_os = "macos", test))]
pub fn front_fullscreen(wins: &[Win], displays: &[(f64, f64, f64, f64)], own: i64) -> bool {
    let Some(w) = wins.iter().find(|w| {
        w.layer == 0 && w.pid != own && w.alpha > 0.01 && w.rect.2 > 1.0 && w.rect.3 > 1.0
    }) else {
        return false;
    };
    let same = |a: f64, b: f64| (a - b).abs() <= 1.0;
    displays.iter().any(|d| {
        same(w.rect.0, d.0) && same(w.rect.1, d.1) && same(w.rect.2, d.2) && same(w.rect.3, d.3)
    })
}

/// macOS：用 CoreGraphics 的窗口列表判断前台全屏（只读窗口的位置大小，不读标题、不截图，不需要屏幕录制权限）
#[cfg(target_os = "macos")]
mod mac {
    #![allow(non_upper_case_globals, non_snake_case)]
    use super::{front_fullscreen, Win};
    use std::ffi::c_void;

    type Ref = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(a: Ref) -> isize;
        fn CFArrayGetValueAtIndex(a: Ref, i: isize) -> Ref;
        fn CFDictionaryGetValue(d: Ref, k: Ref) -> Ref;
        fn CFNumberGetValue(n: Ref, kind: isize, out: *mut c_void) -> u8;
        fn CFRelease(r: Ref);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        static kCGWindowLayer: Ref;
        static kCGWindowBounds: Ref;
        static kCGWindowOwnerPID: Ref;
        static kCGWindowAlpha: Ref;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> Ref;
        fn CGRectMakeWithDictionaryRepresentation(d: Ref, rect: *mut CGRect) -> bool;
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
    }

    const ON_SCREEN_ONLY: u32 = 1;
    const EXCLUDE_DESKTOP: u32 = 1 << 4;
    const SINT64: isize = 4;
    const FLOAT64: isize = 6;

    unsafe fn int(d: Ref, k: Ref) -> Option<i64> {
        let n = CFDictionaryGetValue(d, k);
        if n.is_null() {
            return None;
        }
        let mut v: i64 = 0;
        CFNumberGetValue(n, SINT64, (&mut v as *mut i64).cast());
        Some(v)
    }

    unsafe fn float(d: Ref, k: Ref) -> Option<f64> {
        let n = CFDictionaryGetValue(d, k);
        if n.is_null() {
            return None;
        }
        let mut v: f64 = 0.0;
        CFNumberGetValue(n, FLOAT64, (&mut v as *mut f64).cast());
        Some(v)
    }

    pub fn fullscreen() -> bool {
        unsafe {
            let mut ids = [0u32; 16];
            let mut n = 0u32;
            if CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) != 0 {
                return false;
            }
            let displays: Vec<_> = ids[..(n as usize).min(16)]
                .iter()
                .map(|&d| {
                    let r = CGDisplayBounds(d);
                    (r.origin.x, r.origin.y, r.size.width, r.size.height)
                })
                .collect();
            let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
            if list.is_null() {
                return false;
            }
            let mut wins = Vec::new();
            for i in 0..CFArrayGetCount(list) {
                let d = CFArrayGetValueAtIndex(list, i);
                if d.is_null() {
                    continue;
                }
                let b = CFDictionaryGetValue(d, kCGWindowBounds);
                let mut r = CGRect::default();
                if b.is_null() || !CGRectMakeWithDictionaryRepresentation(b, &mut r) {
                    continue;
                }
                wins.push(Win {
                    pid: int(d, kCGWindowOwnerPID).unwrap_or(-1),
                    layer: int(d, kCGWindowLayer).unwrap_or(-1),
                    alpha: float(d, kCGWindowAlpha).unwrap_or(1.0),
                    rect: (r.origin.x, r.origin.y, r.size.width, r.size.height),
                });
            }
            CFRelease(list);
            front_fullscreen(&wins, &displays, std::process::id() as i64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_converts_physical_to_logical() {
        // 150% 缩放：窗口在 (1500, 300)，光标在 (1350, 450) → 窗口左边 100、下边 100 逻辑像素
        assert_eq!(
            relative((1350.0, 450.0), (1500.0, 300.0), 1.5),
            (-100.0, 100.0)
        );
        assert_eq!(relative((10.0, 20.0), (0.0, 0.0), 1.0), (10.0, 20.0));
        // 拿不到缩放（0）时按 1 算，不除以 0
        assert_eq!(relative((10.0, 20.0), (0.0, 0.0), 0.0), (10.0, 20.0));
        // 副屏在主屏左边：物理坐标是负的
        assert_eq!(
            relative((-1900.0, 100.0), (-2000.0, 0.0), 2.0),
            (50.0, 50.0)
        );
    }

    #[test]
    fn edge_is_distance_to_window() {
        assert_eq!(edge((48.0, 48.0), 96.0, 96.0), 0.0);
        assert_eq!(edge((-30.0, 48.0), 96.0, 96.0), 30.0);
        assert_eq!(edge((96.0 + 300.0, 48.0), 96.0, 96.0), 300.0);
        assert_eq!(edge((-3.0, -4.0), 96.0, 96.0), 5.0);
        assert!(edge((96.0 + 361.0, 0.0), 96.0, 96.0) > NEAR);
    }

    #[test]
    fn first_sample_syncs_without_counting_as_movement() {
        let t = Instant::now();
        let mut p = Pace::new();
        let (out, _) = p.step(t, (10.0, 10.0), true, false);
        assert_eq!(
            out,
            Some(Pos {
                x: 10.0,
                y: 10.0,
                moved: false
            })
        );
        // 没动：不发
        let (out, _) = p.step(t + FAST, (10.2, 10.0), true, false);
        assert_eq!(out, None);
        // 动了：发，moved = true
        let (out, _) = p.step(t + FAST * 2, (12.0, 10.0), true, false);
        assert_eq!(out.map(|o| o.moved), Some(true));
        // 停下不读再开始：第一下又不算动（不会把刚睡着的球叫醒）
        p.reset();
        let (out, _) = p.step(t + FAST * 3, (400.0, 10.0), true, false);
        assert_eq!(out.map(|o| o.moved), Some(false));
    }

    #[test]
    fn pace_is_fast_only_near_and_moving() {
        let t = Instant::now();
        let mut p = Pace::new();
        p.step(t, (0.0, 0.0), true, false);
        // 附近、刚动过：30Hz
        let (_, next) = p.step(t + FAST, (5.0, 0.0), true, false);
        assert_eq!(next, FAST);
        // 附近、停了 0.5 秒以上：10Hz
        let (_, next) = p.step(t + FAST + STILL, (5.0, 0.0), true, false);
        assert_eq!(next, MID);
        // 一动又回到 30Hz
        let (_, next) = p.step(t + FAST + STILL + MID, (9.0, 0.0), true, false);
        assert_eq!(next, FAST);
        // 离得远：4Hz，动不动都一样
        let (_, next) = p.step(t + STILL * 4, (900.0, 0.0), false, false);
        assert_eq!(next, SLOW);
    }

    #[test]
    fn auto_sleep_wakes_on_first_real_move_not_window_motion_or_sync() {
        let mut eyes = Eyes::default();
        eyes.pace.auto_sleep = true;
        let mut s = Sample::test(Instant::now(), (900.0, 100.0));
        s.scale = 3.0;
        let (first, delay) = eyes.step(&s, false, true);
        assert_eq!((first.unwrap().moved, delay), (false, SLEEP_POLL));
        s.seq += 1;
        s.at += SLEEP_POLL;
        s.win.0 += 30.0;
        assert!(eyes.step(&s, false, true).0.is_none());
        s.seq += 1;
        s.at += SLEEP_POLL;
        s.cursor.0 += 1.0;
        let moved = eyes.step(&s, false, true).0.unwrap();
        assert!(moved.moved);
        assert_eq!(moved.x, 871.0 / 3.0);
    }

    #[test]
    fn sleeping_polls_at_20hz_and_wakes_once() {
        let t = Instant::now();
        let mut p = Pace::new();
        p.step(t, (0.0, 0.0), false, false);
        // 刚睡下：50ms 读一次，但 1.2 秒内动了不发（不会把刚睡下的球叫醒）
        let (out, next) = p.step(t + SLEEP_POLL, (50.0, 0.0), false, true);
        assert_eq!((out, next), (None, SLEEP_POLL));
        let (out, _) = p.step(t + GRACE, (80.0, 0.0), true, true);
        assert_eq!(out, None);
        // 过了 1.2 秒、停着：不发
        let (out, _) = p.step(t + GRACE * 2, (80.0, 0.0), false, true);
        assert_eq!(out, None);
        // 一动：这一帧就发「动了」，远处近处一样
        let (out, next) = p.step(t + GRACE * 2 + SLEEP_POLL, (81.0, 0.0), false, true);
        assert_eq!((out.map(|o| o.moved), next), (Some(true), SLEEP_POLL));
        // 网页还没醒过来时接着动：不连发
        let (out, _) = p.step(t + GRACE * 2 + SLEEP_POLL * 2, (90.0, 0.0), false, true);
        assert_eq!(out, None);
        // 醒了：回到平常的档位
        let (out, next) = p.step(t + GRACE * 3, (95.0, 0.0), true, false);
        assert_eq!((out.map(|o| o.moved), next), (Some(true), FAST));
        // 再睡：重新算 1.2 秒
        let (out, _) = p.step(t + GRACE * 4, (99.0, 0.0), true, true);
        assert_eq!(out, None);
    }

    #[test]
    fn at_most_thirty_reads_a_second() {
        // 一直在附近晃：一秒最多读 31 次；停着：10 次；远处：4 次
        let count = |near: bool, moving: bool| {
            let t0 = Instant::now();
            let mut p = Pace::new();
            let (mut t, mut n, mut x) = (t0, 0, 0.0);
            while t < t0 + Duration::from_secs(1) {
                if moving {
                    x += 3.0;
                }
                let (_, next) = p.step(t, (x, 0.0), near, false);
                t += next;
                n += 1;
            }
            n
        };
        assert!(count(true, true) <= 31);
        assert!(count(true, false) <= 10);
        assert!(count(false, true) <= 4);
        // 睡着：一秒最多 21 次（50ms 一次）
        let t0 = Instant::now();
        let mut p = Pace::new();
        let (mut t, mut n) = (t0, 0);
        while t < t0 + Duration::from_secs(1) {
            let (_, next) = p.step(t, (0.0, 0.0), false, true);
            t += next;
            n += 1;
        }
        assert!(n <= 21);
    }

    #[cfg(windows)]
    #[test]
    fn fullscreen_states() {
        use windows_sys::Win32::UI::Shell::{
            QUNS_ACCEPTS_NOTIFICATIONS, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
        };
        assert!(fullscreen_state(QUNS_BUSY));
        assert!(fullscreen_state(QUNS_RUNNING_D3D_FULL_SCREEN));
        assert!(!fullscreen_state(QUNS_ACCEPTS_NOTIFICATIONS));
    }

    #[test]
    fn mac_fullscreen_is_front_window_covering_a_display() {
        let disp = [(0.0, 0.0, 1512.0, 982.0), (1512.0, -200.0, 2560.0, 1440.0)];
        let w = |pid, layer, rect| Win {
            pid,
            layer,
            alpha: 1.0,
            rect,
        };
        // 菜单栏（第 25 层）、自己的小球都跳过；最前面的普通窗口盖满副屏 = 全屏
        let full = [
            w(1, 25, (0.0, 0.0, 1512.0, 24.0)),
            w(7, 0, (100.0, 100.0, 96.0, 96.0)),
            w(2, 0, (1512.0, -200.0, 2560.0, 1440.0)),
            w(3, 0, (0.0, 24.0, 800.0, 600.0)),
        ];
        assert!(front_fullscreen(&full, &disp, 7));
        // 放大到最大的窗口留着菜单栏：不算
        let zoomed = [w(2, 0, (0.0, 24.0, 1512.0, 958.0))];
        assert!(!front_fullscreen(&zoomed, &disp, 7));
        // 后面有全屏窗口、前面是普通窗口：不算（只看前台）
        let behind = [
            w(3, 0, (0.0, 24.0, 800.0, 600.0)),
            w(2, 0, (0.0, 0.0, 1512.0, 982.0)),
        ];
        assert!(!front_fullscreen(&behind, &disp, 7));
        // 透明的盖板窗口不算
        let ghost = [Win {
            alpha: 0.0,
            ..w(4, 0, (0.0, 0.0, 1512.0, 982.0))
        }];
        assert!(!front_fullscreen(&ghost, &disp, 7));
        assert!(!front_fullscreen(&[], &disp, 7));
    }

    #[test]
    fn shared_ticks_do_not_flood_eyes_or_keep_sleep_fast() {
        let mut s = Sample::test(Instant::now(), (12.0, 12.0));
        let mut e = Eyes::default();
        let m = Motion::default();
        assert_eq!(interval(&m, None, false, false), None);
        assert_eq!(
            interval(&m, Some(500.0), false, false),
            Some(Duration::from_millis(25))
        );
        assert_eq!(interval(&m, Some(0.0), true, false), Some(SLEEP_POLL));
        let tick = interval(&m, Some(0.0), false, false).unwrap();
        let mut n = 0;
        for _ in 0..333 {
            if e.step(&s, true, false).0.is_some() {
                n += 1;
            }
            assert!(e.step(&s, true, false).0.is_none());
            s.at += tick;
            s.seq += 1;
            s.cursor.0 += 1.0;
        }
        assert!((26..=31).contains(&n));
    }

    #[test]
    fn near_static_slows_after_two_seconds_and_moves_back_fast() {
        let t = Instant::now();
        let m = Motion::default();
        let mut rest = Rest::default();
        // 第一帧开始计静止；2 秒内仍按 3ms 读
        let idle = rest.observe(t, (100.0, 100.0), (0.0, 0.0), false);
        assert!(!idle);
        assert_eq!(interval(&m, Some(0.0), false, idle), Some(NEAR_POLL));
        let idle = rest.observe(
            t + NEAR_IDLE - Duration::from_millis(1),
            (100.0, 100.0),
            (0.0, 0.0),
            false,
        );
        assert!(!idle);
        assert_eq!(interval(&m, Some(0.0), false, idle), Some(NEAR_POLL));
        // 满 2 秒后放慢到 25ms（和远处相同）
        let idle = rest.observe(t + NEAR_IDLE, (100.0, 100.0), (0.0, 0.0), false);
        assert!(idle);
        assert_eq!(interval(&m, Some(0.0), false, idle), Some(NEAR_REST));
        assert_eq!(interval(&m, Some(92.0), false, idle), Some(NEAR_REST));
        // 动 1px 的当帧就恢复 3ms
        let t1 = t + NEAR_IDLE + NEAR_REST;
        let idle = rest.observe(t1, (101.0, 100.0), (0.0, 0.0), false);
        assert!(!idle);
        assert_eq!(interval(&m, Some(0.0), false, idle), Some(NEAR_POLL));
        // 不到 0.5px 的抖动不算动，仍然静止
        let idle = rest.observe(
            t1 + NEAR_IDLE - Duration::from_millis(1),
            (101.2, 100.0),
            (0.0, 0.0),
            false,
        );
        assert!(!idle);
        let idle = rest.observe(t1 + NEAR_IDLE, (101.2, 100.0), (0.0, 0.0), false);
        assert!(idle);
        // 按住鼠标 / 窗口移动都算活动，重新计 2 秒
        let idle = rest.observe(
            t1 + NEAR_IDLE + NEAR_REST,
            (101.2, 100.0),
            (0.0, 0.0),
            true,
        );
        assert!(!idle);
        let t2 = t1 + NEAR_IDLE + NEAR_REST + NEAR_IDLE;
        let idle = rest.observe(t2, (101.2, 100.0), (5.0, 0.0), false);
        assert!(!idle);
        // 远处/睡眠档位不变
        assert_eq!(interval(&m, Some(200.0), false, true), Some(NEAR_REST));
        assert_eq!(interval(&m, Some(0.0), true, true), Some(SLEEP_POLL));
    }

    #[test]
    fn near_static_reads_drop_after_idle_window() {
        let t0 = Instant::now();
        let m = Motion::default();
        let mut rest = Rest::default();
        let (mut t, mut reads) = (t0, 0);
        let mut idle_at: Option<Duration> = None;
        while t < t0 + Duration::from_secs(10) {
            let idle = rest.observe(t, (10.0, 10.0), (0.0, 0.0), false);
            if idle && idle_at.is_none() {
                idle_at = Some(t.saturating_duration_since(t0));
            }
            let next = interval(&m, Some(0.0), false, idle).unwrap();
            t += next;
            reads += 1;
        }
        assert!(idle_at.is_some_and(|d| d >= NEAR_IDLE && d <= NEAR_IDLE + NEAR_POLL));
        // 原来 10 秒约 3334 次（3ms）；前 2 秒 3ms、后 8 秒 25ms，约 987 次
        assert!((950..=1020).contains(&reads), "reads={reads}");
    }

    #[test]
    fn subpixel_slow_motion_accumulates_to_restore_fast() {
        let t0 = Instant::now();
        let mut rest = Rest::default();
        let mut x = 0.0;
        assert!(!rest.observe(t0, (x, 0.0), (0.0, 0.0), false));
        let mut t = t0;
        // 每 100ms 移 0.2px，持续 2.4 秒：每累计 0.6px 才重置活动时刻。
        // 若逐帧重置锚点，0.2px 的单步永远不达 0.5px，2 秒后会被误判为静止。
        for i in 1..=24 {
            t += Duration::from_millis(100);
            x += 0.2;
            assert!(!rest.observe(t, (x, 0.0), (0.0, 0.0), false), "step {i}");
        }
    }

    #[test]
    fn watch_wakes_the_thread() {
        set(Watch {
            on: true,
            sleeping: true,
            auto_sleep: true,
        });
        assert_eq!(
            *WATCH.lock().unwrap(),
            Watch {
                on: true,
                sleeping: true,
                auto_sleep: true
            }
        );
        assert!(sleeping());
        set(Watch::default());
        assert!(!sleeping());
        assert!(!WATCH.lock().unwrap().on);
    }
}
