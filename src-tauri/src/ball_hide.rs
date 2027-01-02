//! 用户选择的隐藏期限与截屏时暂时让开的窗口分开。计时放在原生侧，隐藏的 WebView 可能被挂起。
use crate::{show_ball, AppState};
use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use std::{fs, sync::Mutex, time::Duration};
use tauri::{AppHandle, Manager, Runtime};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Hide {
    Hour(i64),
    Today(i32),
    Boot,
    Call,
}

impl Hide {
    fn new(mode: &str, now: &DateTime<impl TimeZone>) -> Option<Self> {
        match mode {
            "hide_hour" => Some(Self::Hour(now.timestamp_millis() + 3_600_000)),
            "hide_today" => Some(Self::Today(now.num_days_from_ce())),
            "hide_boot" => Some(Self::Boot),
            "hide_call" => Some(Self::Call),
            _ => None,
        }
    }

    // 按当地日期判断跨日，而不是从现在起算 24 小时；休眠或调钟后也要重新看墙钟。
    fn remaining(self, now: &DateTime<impl TimeZone>) -> Option<i64> {
        match self {
            Self::Hour(until) => Some(until.saturating_sub(now.timestamp_millis())),
            Self::Today(day) if day == now.num_days_from_ce() => {
                let ms = now.num_seconds_from_midnight() * 1000 + now.timestamp_subsec_millis();
                Some(86_400_000 - i64::from(ms))
            }
            Self::Today(_) => Some(0),
            Self::Boot | Self::Call => None,
        }
    }

    fn survives_restart(self, now: &DateTime<impl TimeZone>) -> bool {
        self != Self::Boot && self.remaining(now).is_none_or(|ms| ms > 0)
    }
}

static HIDDEN: Mutex<Option<Hide>> = Mutex::new(None);

pub fn hidden() -> bool {
    HIDDEN.lock().unwrap().is_some()
}

fn path<R: Runtime>(app: &AppHandle<R>) -> std::path::PathBuf {
    app.state::<AppState>().data_dir.join("ball-hide.json")
}

pub fn load<R: Runtime>(app: &AppHandle<R>) {
    let saved = fs::read(path(app))
        .ok()
        .and_then(|v| serde_json::from_slice::<Hide>(&v).ok())
        .filter(|h| h.survives_restart(&Local::now()));
    *HIDDEN.lock().unwrap() = saved;
    if let Some(hide) = saved {
        watch(app, hide);
    }
}

fn save<R: Runtime>(app: &AppHandle<R>, hide: Option<Hide>) {
    let Ok(_guard) = crate::wipe::lock_writes() else {
        return;
    };
    if let Err(e) = fs::write(path(app), serde_json::to_vec(&hide).unwrap()) {
        log::warn!("无法保存小球隐藏期限：{e}");
    }
}

/// 清除数据前停掉内存里的隐藏状态，不再写 ball-hide.json
pub fn reset_for_wipe() {
    *HIDDEN.lock().unwrap() = None;
}

pub fn clear<R: Runtime>(app: &AppHandle<R>) -> bool {
    if HIDDEN.lock().unwrap().take().is_none() {
        return false;
    }
    save(app, None);
    true
}

pub fn start<R: Runtime>(app: &AppHandle<R>, mode: &str) -> bool {
    let Some(hide) = Hide::new(mode, &Local::now()) else {
        return false;
    };
    *HIDDEN.lock().unwrap() = Some(hide);
    save(app, Some(hide));
    watch(app, hide);
    true
}

fn watch<R: Runtime>(app: &AppHandle<R>, hide: Hide) {
    if matches!(hide, Hide::Boot | Hide::Call) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ms) = hide.remaining(&Local::now()) {
            if *HIDDEN.lock().unwrap() != Some(hide) {
                return;
            }
            if ms <= 0 {
                // 叫回后又隐藏：过期的旧计时器不能打断新的选择。
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if *HIDDEN.lock().unwrap() == Some(hide) {
                        show_ball(&handle);
                    }
                });
                return;
            }
            tokio::time::sleep(Duration::from_millis(ms.min(60_000) as u64)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_duration_and_restart_follow_choice() {
        let now = DateTime::parse_from_rfc3339("2026-12-31T23:59:59+08:00").unwrap();
        let midnight = now + chrono::Duration::seconds(1);
        let hour = Hide::new("hide_hour", &now).unwrap();
        let today = Hide::new("hide_today", &now).unwrap();
        assert_eq!(today.remaining(&now), Some(1000));
        assert!(!today.survives_restart(&midnight));
        assert_eq!(hour.remaining(&midnight), Some(3_599_000));
        assert!(!hour.survives_restart(&(now + chrono::Duration::hours(1))));
        assert!(!Hide::new("hide_boot", &now).unwrap().survives_restart(&now));
        assert!(Hide::new("hide_call", &now).unwrap().survives_restart(&now));
        assert_eq!(Hide::new("toggle_ball", &now), None);
    }
}
