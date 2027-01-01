//! 设置 → 通用「清除所有数据和密钥」：只接受受信设置窗口的两步确认。
//! 先 wipe_prepare 拿一次性口令，再 wipe_all_data 校验口令后停写、清理；成功后退出应用。

use crate::*;
use std::time::Duration;

fn settings_only(window: &WebviewWindow) -> Result<(), String> {
    crate::commands::update::settings_only(window)
}

fn build_roots(app: &AppHandle) -> Result<wipe::Roots, String> {
    let config_dir = app
        .path()
        .app_config_dir()
        .map_err(|_| "拿不到配置目录".to_string())?;
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|_| "拿不到数据目录".to_string())?;
    let log_dir = app
        .path()
        .app_log_dir()
        .map_err(|_| "拿不到日志目录".to_string())?;
    let mut cache_dirs = vec![];
    if let Ok(dir) = app.path().app_cache_dir() {
        cache_dirs.push(dir);
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        for parent in ["WebKit", "HTTPStorages"] {
            let dir = PathBuf::from(&home)
                .join("Library")
                .join(parent)
                .join("com.floatball.desktop");
            if dir.exists() {
                cache_dirs.push(dir);
            }
        }
    }
    Ok(wipe::Roots {
        config_dir,
        data_dir,
        log_dir,
        cache_dirs,
    })
}

fn forbidden_roots() -> Vec<PathBuf> {
    let mut list = vec![];
    for key in ["HOME", "USERPROFILE"] {
        if let Some(value) = std::env::var_os(key) {
            list.push(PathBuf::from(value));
        }
    }
    if let (Some(drive), Some(path)) = (
        std::env::var_os("HOMEDRIVE"),
        std::env::var_os("HOMEPATH"),
    ) {
        let mut joined = drive;
        joined.push(path);
        list.push(PathBuf::from(joined));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            list.push(dir.to_path_buf());
        }
    }
    list
}

async fn stop_runtime(state: &State<'_, AppState>) {
    let handles: Vec<_> = {
        let mut chats = state.chats.lock().unwrap();
        chats.drain().map(|(_, handle)| handle).collect()
    };
    for handle in &handles {
        handle.abort();
    }
    drop(handles);
    tokio::time::sleep(Duration::from_millis(50)).await;
    state.mcp.shutdown(Duration::from_secs(5)).await;
    {
        let mut store = state.store.lock().unwrap();
        *store = None;
    }
    state.changes.close_for_wipe();
    crate::applog::close();
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn wipe_prepare(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<wipe::WipeChallenge, String> {
    settings_only(&window)?;
    let mut gate = state.wipe_gate.lock().unwrap();
    let token = gate.prepare()?;
    Ok(wipe::WipeChallenge {
        token,
        expires_in: wipe::CONFIRM_TTL.as_secs(),
    })
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn wipe_all_data(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    token: String,
) -> Result<wipe::WipeReport, String> {
    settings_only(&window)?;
    {
        let mut gate = state.wipe_gate.lock().unwrap();
        gate.begin(&token)?;
    }
    let roots = match build_roots(&app) {
        Ok(roots) => roots,
        Err(e) => {
            state.wipe_gate.lock().unwrap().finish();
            return Err(e);
        }
    };
    let cfg = state.cfg.lock().unwrap().clone();
    let mcp_config_users: Vec<String> = cfg
        .mcp
        .iter()
        .flat_map(|server| server.secret_entries())
        .collect();

    wipe::block_writes();
    {
        let mut current = state.cfg.lock().unwrap();
        current.save_blocked = Some("正在清除全部数据和密钥".into());
    }
    crate::ball_hide::reset_for_wipe();
    state.dropped.lock().unwrap().clear();
    stop_runtime(&state).await;

    let forbidden = forbidden_roots();
    let result = tauri::async_runtime::spawn_blocking(move || {
        wipe::run_wipe(
            &roots,
            &mcp_config_users,
            &forbidden,
            &wipe::SystemSecrets,
            &wipe::SystemTrash,
        )
    })
    .await;
    let report = match result {
        Ok(report) => report,
        Err(_) => {
            state.wipe_gate.lock().unwrap().finish();
            return Err("清除失败，请重试".into());
        }
    };
    if report.complete {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(800)).await;
            app.exit(0);
        });
    } else {
        state.wipe_gate.lock().unwrap().finish();
    }
    Ok(report)
}
