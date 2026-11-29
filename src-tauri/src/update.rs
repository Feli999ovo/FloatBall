//! 自动更新（tauri-plugin-updater）。
//!
//! 启动 30 秒后静默检查一次，之后每 24 小时一次；只检查，不自动下载。有新版本时小球不打扰，
//! 只在设置「通用」页显示，用户点「立即更新」才下载、校验签名、安装并重启。
//! 离线或检查失败只写日志。更新源和签名方案见 docs/decisions/updater.md。
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_updater::UpdaterExt;

/// 启动后多久做第一次检查（不和启动抢网络和 CPU）
pub const FIRST_CHECK: Duration = Duration::from_secs(30);
/// 之后每隔多久检查一次
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// 「更新说明」打开的页面：这个版本的 Release
const RELEASE_PAGE: &str = "https://github.com/Feli999ovo/FloatBall/releases/tag/v";

/// 给设置页看的更新状态
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdateInfo {
    /// 正在运行的版本
    pub current: String,
    /// idle 还没查过 / checking 正在查 / latest 已是最新 / available 有新版本 / failed 手动检查失败 / installing 正在下载安装
    pub state: String,
    /// 有新版本时：版本号、更新说明、这个版本的 Release 页面
    pub version: Option<String>,
    pub notes: Option<String>,
    pub page: Option<String>,
    /// 下载进度 0–100，不知道总大小时为空
    pub progress: Option<u8>,
}

impl UpdateInfo {
    fn idle() -> Self {
        Self {
            current: env!("CARGO_PKG_VERSION").into(),
            state: "idle".into(),
            version: None,
            notes: None,
            page: None,
            progress: None,
        }
    }
}

pub struct Updates {
    info: Mutex<UpdateInfo>,
    pending: Mutex<Option<tauri_plugin_updater::Update>>,
    installing: AtomicBool,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            info: Mutex::new(UpdateInfo::idle()),
            pending: Mutex::new(None),
            installing: AtomicBool::new(false),
        }
    }
}

impl Updates {
    pub fn info(&self) -> UpdateInfo {
        self.info.lock().unwrap().clone()
    }
}

/// 把状态告诉设置窗口（开着的话）
fn publish<R: Runtime>(app: &AppHandle<R>, info: UpdateInfo) {
    let ups = app.state::<Updates>();
    *ups.info.lock().unwrap() = info.clone();
    let _ = app.emit_to("settings", "update", info);
}

/// 检查一次。manual = 用户在设置页点了「检查更新」：失败时界面上说一声；自动检查失败只写日志。
pub async fn check<R: Runtime>(app: &AppHandle<R>, manual: bool) -> UpdateInfo {
    let ups = app.state::<Updates>();
    if ups.installing.load(Ordering::SeqCst) {
        return ups.info();
    }
    let before = ups.info();
    if manual {
        publish(
            app,
            UpdateInfo {
                state: "checking".into(),
                ..before.clone()
            },
        );
    }
    let result = match app.updater() {
        Ok(u) => u.check().await,
        Err(e) => Err(e),
    };
    let info = match result {
        Ok(Some(u)) => {
            log::info!("有新版本 {}（当前 {}）", u.version, u.current_version);
            let info = UpdateInfo {
                state: "available".into(),
                version: Some(u.version.clone()),
                notes: u.body.clone().filter(|b| !b.trim().is_empty()),
                page: Some(format!("{RELEASE_PAGE}{}", u.version)),
                progress: None,
                ..UpdateInfo::idle()
            };
            *ups.pending.lock().unwrap() = Some(u);
            info
        }
        Ok(None) => {
            log::info!("检查更新：已是最新版本");
            *ups.pending.lock().unwrap() = None;
            UpdateInfo {
                state: "latest".into(),
                ..UpdateInfo::idle()
            }
        }
        Err(e) => {
            log::warn!(
                "检查更新失败（{}）：{e}",
                if manual { "手动" } else { "自动" }
            );
            if manual {
                UpdateInfo {
                    state: "failed".into(),
                    ..before
                }
            } else {
                // 自动检查失败：界面保持原样，下次再查
                before
            }
        }
    };
    publish(app, info.clone());
    info
}

/// 后台定时检查：启动 30 秒后一次，之后每 24 小时一次。设置里关掉「自动检查更新」时跳过。
pub fn spawn<R: Runtime>(
    app: AppHandle<R>,
    enabled: impl Fn(&AppHandle<R>) -> bool + Send + 'static,
) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            if enabled(&app) {
                check(&app, false).await;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// 下载、校验签名并安装上次检查到的新版本，然后重启。只有用户在设置页点了「立即更新」才会走到这里。
pub async fn install<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let ups = app.state::<Updates>();
    let Some(update) = ups.pending.lock().unwrap().clone() else {
        return Err("没有可安装的新版本，请先检查更新".into());
    };
    if ups.installing.swap(true, Ordering::SeqCst) {
        return Err("正在更新".into());
    }
    let base = ups.info();
    publish(
        app,
        UpdateInfo {
            state: "installing".into(),
            progress: Some(0),
            ..base.clone()
        },
    );
    log::info!("开始下载新版本 {}", update.version);
    let (mut got, mut shown) = (0u64, 0u8);
    let progress_app = app.clone();
    let progress_base = base.clone();
    let r = update
        .download_and_install(
            move |chunk, total| {
                got += chunk as u64;
                let Some(total) = total.filter(|t| *t > 0) else {
                    return;
                };
                let pct = (got.saturating_mul(100) / total).min(100) as u8;
                if pct != shown {
                    shown = pct;
                    publish(
                        &progress_app,
                        UpdateInfo {
                            state: "installing".into(),
                            progress: Some(pct),
                            ..progress_base.clone()
                        },
                    );
                }
            },
            || log::info!("新版本下载完成，签名已校验，开始安装"),
        )
        .await;
    match r {
        Ok(()) => {
            log::info!("新版本 {} 已安装，重启", update.version);
            app.restart();
        }
        Err(e) => {
            log::warn!("更新失败：{e}");
            ups.installing.store(false, Ordering::SeqCst);
            publish(app, base);
            Err(format!("更新没装上：{e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_matches_settings_text() {
        assert_eq!(FIRST_CHECK.as_secs(), 30);
        assert_eq!(CHECK_EVERY.as_secs(), 86_400);
    }

    #[test]
    fn starts_idle_with_running_version() {
        let i = UpdateInfo::idle();
        assert_eq!(i.state, "idle");
        assert_eq!(i.current, env!("CARGO_PKG_VERSION"));
        assert!(i.version.is_none());
    }

    #[test]
    fn updater_config_points_at_fixed_feed_and_has_public_key() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let up = &conf["plugins"]["updater"];
        let endpoints: Vec<&str> = up["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(
            endpoints.first().copied(),
            Some("https://github.com/Feli999ovo/FloatBall/releases/download/updater/latest.json")
        );
        assert!(endpoints.iter().all(|e| e.starts_with("https://")));
        let key = up["pubkey"].as_str().unwrap();
        assert!(!key.is_empty());
        // 只放公钥：minisign 公钥解开后是 "untrusted comment: minisign public key"
        use base64::Engine;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(key)
            .unwrap();
        let text = String::from_utf8(decoded).unwrap();
        assert!(text.contains("minisign public key"), "{text}");
        assert!(!text.contains("secret"), "{text}");
    }
}
