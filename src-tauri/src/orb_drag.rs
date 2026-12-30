//! 小球的拖动和贴边状态机。唯一的时钟、按键和位置来源是 cursor.rs。
//! IPC 只排入有序的按下/松手/取消；采样者独占 Motion，投递事件时不持锁。

use crate::cursor::{self, Sample};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Runtime, WebviewWindow};
use tokio::sync::oneshot;

type Point = (f64, f64);
type Circle = (f64, f64, f64);
const THRESHOLD: f64 = 4.0;
const PRESS_FRESH: Duration = Duration::from_millis(600);

#[derive(Default)]
pub(crate) struct OrbDrag {
    gen: AtomicU64,
    input: Mutex<Input>,
}

#[derive(Default)]
struct Input {
    area: Option<Circle>,
    armed: bool,
    applied_margin: u32,
    events: VecDeque<Event>,
}

enum Event {
    Begin {
        grab: Point,
        small: u32,
        press: Point,
        at: Instant,
    },
    End(oneshot::Sender<()>),
    Cancel,
}

impl OrbDrag {
    pub(crate) fn watch<R: Runtime>(&self, win: WebviewWindow<R>, area: Circle) {
        if win.label() != "main" {
            return;
        }
        self.input.lock().unwrap().area = (area.2 > 0.0).then_some(area);
        cursor::wake();
    }

    pub(crate) fn begin<R: Runtime>(
        &self,
        win: WebviewWindow<R>,
        grab: Point,
        small: u32,
    ) -> Result<(), String> {
        if win.label() != "main" || !cursor::running() {
            return Err("小球无法跟随光标".into());
        }
        // 网页收到按下时光标可能已经移动；按下点不能用下一帧的光标代替。
        let pos = win.inner_position().map_err(|e| e.to_string())?;
        let s = win.scale_factor().unwrap_or(1.0);
        let press = (pos.x as f64 + grab.0 * s, pos.y as f64 + grab.1 * s);
        let mut i = self.input.lock().unwrap();
        self.gen.fetch_add(1, Ordering::SeqCst);
        i.armed = true;
        i.applied_margin = 0;
        i.events.push_back(Event::Begin {
            grab,
            small,
            press,
            at: Instant::now(),
        });
        drop(i);
        cursor::wake();
        Ok(())
    }

    pub(crate) fn moved(&self, margin: u32) {
        self.input.lock().unwrap().applied_margin = margin;
    }

    pub(crate) async fn end(&self) -> u32 {
        let rx = {
            let mut i = self.input.lock().unwrap();
            self.gen.fetch_add(1, Ordering::SeqCst);
            if !std::mem::take(&mut i.armed) {
                return i.applied_margin;
            }
            let (tx, rx) = oneshot::channel();
            i.events.push_back(Event::End(tx));
            rx
        };
        cursor::wake();
        // 由采样者放完最后一步再通知吸边；不阻塞 UI，也不轮询等待。
        let _ = tokio::time::timeout(Duration::from_millis(60), rx).await;
        self.input.lock().unwrap().applied_margin
    }

    pub(crate) fn cancel(&self, destroyed: bool) {
        let mut i = self.input.lock().unwrap();
        if destroyed {
            i.area = None;
        }
        i.armed = false;
        self.gen.fetch_add(1, Ordering::SeqCst);
        i.events.push_back(Event::Cancel);
        drop(i);
        cursor::wake();
    }

    pub(crate) fn poll(&self, motion: &mut Motion) -> Batch {
        let (area, events, generation) = {
            let mut i = self.input.lock().unwrap();
            (
                i.area,
                std::mem::take(&mut i.events),
                self.gen.load(Ordering::SeqCst),
            )
        };
        let mut batch = Batch {
            area,
            generation,
            ..Batch::default()
        };
        for event in events {
            motion.input(event, &mut batch);
        }
        batch
    }

    pub(crate) fn current(&self, b: &Batch) -> bool {
        self.gen.load(Ordering::SeqCst) == b.generation
    }
}

#[derive(Default)]
pub(crate) struct Batch {
    pub area: Option<Circle>,
    generation: u64,
    pub cancelled: bool,
    releases: Vec<oneshot::Sender<()>>,
}

impl Batch {
    pub fn finish(self) {
        for ack in self.releases {
            let _ = ack.send(());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct DragStep {
    pub dx: f64,
    pub dy: f64,
    pub dt: f64,
    pub at: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct DragStart {
    pub dx: f64,
    pub dy: f64,
    pub at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(crate) struct Hover {
    pub on: bool,
    pub x: f64,
    pub y: f64,
}

fn in_window(cursor: Point, win: Point, scale: f64) -> Point {
    cursor::relative(cursor, win, scale)
}

pub(crate) fn hover_gap(cursor: Point, win: Point, scale: f64, area: Circle) -> f64 {
    let (x, y) = in_window(cursor, win, scale);
    (x - area.0).hypot(y - area.1) - area.2
}

fn crossed(press: Point, now: Point, scale: f64) -> Option<Point> {
    let (dx, dy) = in_window(now, press, scale);
    (dx.hypot(dy) > THRESHOLD).then_some((dx, dy))
}

fn drag_target(cursor: Point, grab: Point, scale: f64) -> (i32, i32) {
    (
        (cursor.0 - grab.0 * scale).round() as i32,
        (cursor.1 - grab.1 * scale).round() as i32,
    )
}

fn drag_step(prev: Point, now: Point, scale: f64, dt_ms: f64, at_ms: f64) -> Option<DragStep> {
    if prev == now {
        return None;
    }
    let (dx, dy) = in_window(now, prev, scale);
    Some(DragStep {
        dx,
        dy,
        dt: dt_ms.max(1.0),
        at: at_ms,
    })
}

struct Drag {
    grab: Point,
    small: u32,
    press: Point,
    at: Instant,
    held: Option<Instant>,
    prev: Option<(Point, Instant)>,
    last: Option<(i32, i32)>,
    force: u8,
    ending: bool,
}

#[derive(Default)]
pub(crate) struct Motion {
    drag: Option<Drag>,
    inside: bool,
    down: bool,
    pressed: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Output {
    pub start: Option<DragStart>,
    pub step: Option<DragStep>,
    pub target: Option<(i32, i32)>,
    pub margin: u32,
    pub released: bool,
    pub hover: Option<Hover>,
}

impl Motion {
    fn input(&mut self, event: Event, b: &mut Batch) {
        match event {
            Event::Begin {
                grab,
                small,
                press,
                at,
            } => {
                self.drag = Some(Drag {
                    grab,
                    small,
                    press,
                    at,
                    held: self
                        .pressed
                        .take()
                        .filter(|t| at.saturating_duration_since(*t) < PRESS_FRESH),
                    prev: None,
                    last: None,
                    force: 4,
                    ending: false,
                });
            }
            Event::End(ack) => {
                if let Some(d) = &mut self.drag {
                    d.ending = true;
                }
                b.releases.push(ack);
            }
            Event::Cancel => {
                b.cancelled |= self.drag.take().is_some();
                self.pressed = None;
                self.down = false;
            }
        }
    }

    pub fn active(&self) -> bool {
        self.drag.is_some()
    }
    pub fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.prev.is_some())
    }

    pub fn reset(&mut self) -> Option<Hover> {
        let old = std::mem::take(self);
        old.inside.then_some(Hover {
            on: false,
            x: -1.0,
            y: -1.0,
        })
    }

    pub fn step(&mut self, s: &Sample, area: Option<Circle>) -> Output {
        let mut out = Output::default();
        if let Some(mut d) = self.drag.take() {
            let released = s.down == Some(false);
            let ending = d.ending || released;
            let ms = |t| s.at.saturating_duration_since(t).as_secs_f64() * 1000.0;
            if let Some((prev, time)) = d.prev {
                out.step = drag_step(prev, s.cursor, s.scale, ms(time), ms(d.at));
                if out.step.is_some() {
                    d.prev = Some((s.cursor, s.at));
                }
            } else if !ending {
                if let Some((dx, dy)) = crossed(d.press, s.cursor, s.scale) {
                    out.start = Some(DragStart {
                        dx,
                        dy,
                        at: ms(d.at),
                        held: d.held.map(ms),
                    });
                    d.prev = Some((s.cursor, s.at));
                }
            }
            if d.prev.is_some() {
                // 松手当轮也放到最后位置；贴边滑出末帧可能还在挪窗口，开头强制放四次。
                // 只在采样确认扩窗后才调整抓取点。快甩、系统退路、扩窗失败仍用原点。
                let extra = s.size.0 / s.scale - d.small as f64;
                if d.small > 0 && (extra - 32.0).abs() < 2.0 && (s.size.1 - s.size.0).abs() < 2.0 {
                    out.margin = 16;
                }
                let pad = out.margin as f64;
                let grab = (d.grab.0 + pad, d.grab.1 + pad);
                let to = drag_target(s.cursor, grab, s.scale);
                if d.force > 0 || d.last != Some(to) {
                    d.force = d.force.saturating_sub(1);
                    d.last = Some(to);
                    out.target = Some(to);
                }
                out.released = released && !d.ending;
            }
            if !ending {
                self.drag = Some(d);
            }
        }
        let gap = area.map(|a| hover_gap(s.cursor, s.win, s.scale, a));
        let inside = gap.is_some_and(|g| g <= 0.0);
        if inside != self.inside {
            self.inside = inside;
            let (x, y) = in_window(s.cursor, s.win, s.scale);
            out.hover = Some(Hover { on: inside, x, y });
        }
        let down = s.down == Some(true);
        if !down {
            self.pressed = None;
        }
        if down && !self.down && gap.is_some_and(|g| g <= 2.0) && !self.active() {
            self.pressed = Some(s.at);
        }
        self.down = down;
        out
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
        // 150%：物理坐标先减窗口位置再除缩放；窗口一部分在屏幕外（负坐标）也照算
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

    #[test]
    fn only_a_confirmed_drag_resize_changes_the_grab_point() {
        let mut m = Motion::default();
        let t = Instant::now();
        let mut s = Sample::test(t, (140.0, 120.0));
        s.scale = 2.0;
        s.size = (240.0, 240.0);
        m.input(
            Event::Begin {
                grab: (60.0, 60.0),
                small: 120,
                press: (120.0, 120.0),
                at: t,
            },
            &mut Batch::default(),
        );
        let initial = m.step(&s, None);
        assert_eq!(initial.margin, 0);
        assert_eq!(initial.target, Some((20, 0)));
        s.size = (304.0, 304.0);
        let expanded = m.step(&s, None);
        assert_eq!(expanded.margin, 16);
        assert_eq!(expanded.target, Some((-12, -32)));
    }

    #[test]
    fn replay_press_drag_release_and_cancel() {
        let mut m = Motion::default();
        let mut b = Batch::default();
        let t = Instant::now();
        let area = Some((20.0, 20.0, 15.0));
        let mut s = Sample::test(t, (20.0, 20.0));
        s.down = Some(true);
        assert!(m.step(&s, area).hover.unwrap().on);
        let begin = || Event::Begin {
            grab: (20.0, 20.0),
            small: 0,
            press: (20.0, 20.0),
            at: t,
        };
        m.input(begin(), &mut b);
        s.at += Duration::from_millis(40);
        s.cursor.0 = 24.0;
        assert!(m.step(&s, area).start.is_none());
        s.cursor.0 = 25.0;
        assert_eq!(m.step(&s, area).start.unwrap().held, Some(40.0));
        s.cursor = (-800.0, 90.0);
        s.scale = 1.5;
        s.down = Some(false);
        let last = m.step(&s, area);
        assert_eq!(last.target, Some((-830, 60)));
        assert!(!last.hover.unwrap().on);
        assert!(last.released && !m.active());
        assert!(!m.step(&s, area).released);
        m.input(begin(), &mut b);
        m.input(Event::End(oneshot::channel().0), &mut b);
        s.down = None;
        assert!(m.step(&s, area).start.is_none());
        assert!(!m.active());
        m.input(begin(), &mut b);
        m.input(Event::Cancel, &mut b);
        assert!(b.cancelled && !m.active());
        assert!(m.step(&s, area).target.is_none());
    }
}
