//! 设置 → 通用「清除所有数据和密钥」：只接受受信设置窗口的两步确认。
//! 先 wipe_prepare 拿一次性口令，再 wipe_all_data 校验口令后停写、清 localStorage、清理。
//! 清完且没有缓存残留时自动退出；有残留或失败时留在界面显示，可重试或点退出应用。
//! 不立即重启新建配置。

use crate::*;
use std::time::{Duration, Instant};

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
        if dir.file_name().and_then(|n| n.to_str()) == Some(wipe::APP_ID) {
            cache_dirs.push(dir);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        for parent in ["WebKit", "HTTPStorages"] {
            let dir = PathBuf::from(&home)
                .join("Library")
                .join(parent)
                .join(wipe::APP_ID);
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

/// 停掉所有可能写应用数据的运行时：先关数据库/日志和内存状态，再中止聊天并等它们真正结束，
/// 同时等 MCP 连接、握手和测试子进程退出。任何一步没停干净都不进入删除阶段。
async fn stop_runtime(state: &State<'_, AppState>) -> Result<(), String> {
    {
        let mut store = state.store.lock().unwrap();
        *store = None;
    }
    state.changes.close_for_wipe();
    crate::applog::close();

    let mut items: Vec<_> = {
        let mut chats = state.chats.lock().unwrap();
        chats.drain().collect()
    };
    for (_, handle) in &items {
        handle.abort();
    }
    let mcp_ok = state.mcp.shutdown(Duration::from_secs(5)).await;
    let deadline = Instant::now() + Duration::from_secs(3);
    while !items.iter().all(|(_, h)| h.inner().is_finished()) {
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let unfinished: Vec<_> = items
        .into_iter()
        .filter(|(_, h)| !h.inner().is_finished())
        .collect();
    if !unfinished.is_empty() {
        let mut chats = state.chats.lock().unwrap();
        for (id, handle) in unfinished {
            chats.insert(id, handle);
        }
        return Err("仍有任务未停止，未删除数据，请重试或重启应用".into());
    }
    if !mcp_ok {
        return Err("MCP 子进程未能停止，未删除数据，请重试或重启应用".into());
    }
    Ok(())
}

/// 在活跃主 WebView 里清掉输入历史 localStorage，等它确认后再删应用数据；
/// 不强行删正在使用的 WebView 数据库。
async fn clear_ask_history(app: &AppHandle) -> Result<(), String> {
    let Some(window) = app.get_webview_window("main") else {
        return Err("找不到小球窗口，未删除数据，请重试或重启应用".into());
    };
    let token = wipe::local_ack_prepare();
    let script = format!(
        "(function(){{try{{localStorage.removeItem(\"fb.askHistory\");}}catch(e){{}}try{{var p=window.Storage&&window.Storage.prototype;if(p&&!p.__fbWipeGuard){{var o=p.setItem;p.setItem=function(k,v){{if(k===\"fb.askHistory\")return;return o.call(this,k,v);}};p.__fbWipeGuard=true;}}}}catch(e){{}}var ok=false;try{{ok=localStorage.getItem(\"fb.askHistory\")===null;}}catch(e){{ok=false;}}if(ok){{try{{window.__TAURI__.core.invoke(\"wipe_local_cleared\",{{token:\"{token}\"}});}}catch(e){{}}}}}})();"
    );
    if window.eval(&script).is_err() {
        wipe::local_ack_clear();
        return Err(
            "未能清除输入历史缓存，未删除数据，请重试或重启应用".into(),
        );
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while !wipe::local_ack_done(&token) {
        if Instant::now() >= deadline {
            wipe::local_ack_clear();
            return Err(
                "未能清除输入历史缓存，未删除数据，请重试或重启应用".into(),
            );
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wipe::local_ack_clear();
    Ok(())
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
pub fn wipe_local_cleared(token: String) -> bool {
    wipe::local_ack(&token)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn wipe_exit(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    settings_only(&window)?;
    if !wipe::is_wiping() {
        return Err("没有正在进行的清除".into());
    }
    app.exit(0);
    Ok(())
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
    if let Err(e) = stop_runtime(&state).await {
        state.wipe_gate.lock().unwrap().finish();
        return Err(e);
    }
    if let Err(e) = clear_ask_history(&app).await {
        state.wipe_gate.lock().unwrap().finish();
        return Err(e);
    }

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
    if report.complete && report.residual.is_empty() {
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
