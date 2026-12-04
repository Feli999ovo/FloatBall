use crate::error::{AppError, ErrorKind};
use crate::*;

/// 卡片的毛玻璃底图（见 capture::backdrop_at）。拿不到就返回空，前端用不透明的底。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn backdrop(px: i32, py: i32, x: i32, y: i32, w: u32, h: u32) -> Option<String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || capture::backdrop_at(px, py, x, y, w, h))
            .await
            .ok()
            .and_then(|r| r.ok())
    }
    #[cfg(not(windows))]
    {
        let _ = (px, py, x, y, w, h);
        None
    }
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn capture_screen(app: AppHandle) -> Result<String, AppError> {
    let (cx, cy) = app
        .cursor_position()
        .map(|p| (p.x as i32, p.y as i32))
        .unwrap_or((0, 0));
    capture_without_ball(&app, move || capture::capture_at(cx, cy)).await
}

pub(crate) async fn capture_without_ball(
    app: &AppHandle,
    take: impl FnOnce() -> Result<String, String> + Send + 'static,
) -> Result<String, AppError> {
    check_permission()?;
    let state = app.state::<AppState>();
    let _guard = state.screen_capture.lock().await;
    let win = main_window(app).ok_or_else(|| AppError::new(ErrorKind::Internal, "no window"))?;
    let was_visible = win.is_visible().unwrap_or(false);
    let was_focused = win.is_focused().unwrap_or(false);
    if was_visible {
        hide_win(&win);
        tokio::time::sleep(std::time::Duration::from_millis(220)).await;
    }
    let res = tauri::async_runtime::spawn_blocking(take).await;
    if was_visible {
        show_win(&win);
    }
    if was_focused {
        let _ = win.set_focus();
    }
    Ok(res.map_err(|e| e.to_string())??)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn capture_window(app: AppHandle) -> Result<String, AppError> {
    let key = app
        .state::<AppState>()
        .current_window
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| AppError::new(ErrorKind::Invalid, capture::WINDOW_UNAVAILABLE))?;
    check_permission()?;
    Ok(
        tauri::async_runtime::spawn_blocking(move || capture::capture_window(key))
            .await
            .map_err(|e| e.to_string())??,
    )
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn share_sources() -> Result<Vec<capture::Source>, AppError> {
    check_permission()?;
    Ok(tauri::async_runtime::spawn_blocking(capture::sources)
        .await
        .map_err(|e| e.to_string())??)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn capture_shared(
    app: AppHandle,
    target: capture::Target,
) -> Result<Option<String>, AppError> {
    let supported = {
        let state = app.state::<AppState>();
        let cfg = state.cfg.lock().unwrap();
        cfg.effective_model_for(cfg.lead())
            .is_some_and(|model| model.vision)
    };
    if !supported {
        return Ok(None);
    }
    let image = match target {
        capture::Target::Screen { id } => {
            capture_without_ball(&app, move || capture::capture_monitor(id)).await?
        }
        capture::Target::Window { key } => {
            check_permission()?;
            tauri::async_runtime::spawn_blocking(move || capture::capture_window(key))
                .await
                .map_err(|e| e.to_string())??
        }
    };
    Ok(Some(image))
}

/// 自动提问：看一眼共享的内容有没有变（缩成 32×18 的灰度，不编码、不外传）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn share_probe(
    app: AppHandle,
    target: capture::Target,
) -> Result<capture::SharePeek, AppError> {
    check_permission()?;
    // 小球和共享胶囊自己一直在动：共享整个屏幕时把它们那块涂黑
    let own: Vec<(i32, i32, u32, u32)> = ["main", "sharecap"]
        .iter()
        .filter_map(|label| {
            let w = app.get_webview_window(label)?;
            if !w.is_visible().unwrap_or(false) {
                return None;
            }
            let p = w.outer_position().ok()?;
            let s = w.outer_size().ok()?;
            Some((p.x, p.y, s.width, s.height))
        })
        .collect();
    Ok(
        tauri::async_runtime::spawn_blocking(move || capture::peek(target, &own))
            .await
            .map_err(|e| e.to_string())??,
    )
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn open_screen_privacy() -> Result<(), String> {
    if cfg!(target_os = "macos") {
        open_external(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        )
    } else {
        Ok(())
    }
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Serialize)]
pub(crate) struct TextFile {
    name: String,
    text: String,
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn read_text_file(state: State<'_, AppState>, path: String) -> Result<TextFile, AppError> {
    let (name, text) = capture::read_text_file(&path)?;
    // 记下用户亲手拖进来的文件：这次提问里 Agent 再读它不用问（见 agent/guard.rs）
    if let Ok(real) = agent::guard::canon(std::path::Path::new(&path)) {
        let mut d = state.dropped.lock().unwrap();
        d.retain(|p| p != &real);
        d.push(real);
        let n = d.len();
        d.drain(..n.saturating_sub(20));
    }
    Ok(TextFile { name, text })
}

/// 前端的报错打到终端（npm run dev 时能看到），方便排查
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn js_log(msg: String) {
    eprintln!("[前端] {msg}");
    log::warn!("[前端] {msg}");
}

fn check_permission() -> Result<(), AppError> {
    capture::check_permission().map_err(|_| {
        AppError::new(
            ErrorKind::Permission,
            "请在系统设置里允许屏幕与系统录音（旧版 macOS 叫屏幕录制）",
        )
    })
}
