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

/// 截屏选区（原型 openGrab）：进行中的那张整屏截图（藏起小球后截的，选好区域时按选区裁）；
/// ball = 截之前小球是不是显示着；url = 缩略图飞向小球时已经裁好的那张
struct Grab {
    shot: capture::GrabShot,
    ball: bool,
    url: Option<String>,
}
static GRAB: Mutex<Option<Grab>> = Mutex::new(None);

/// 截屏提问：截下鼠标所在的整块屏幕（小球不在图里，用来裁），铺满屏幕的「grab」窗口压暗屏幕让用户框选（单击窗口截整个窗口），
/// 球照原型留在遮罩下面一起变暗。Windows 先露出窗口、截图随后垫上（grab_start_live）；其他系统先截好再露出（grab_start_shot）。
/// 页面准备好后调 grab_shown 才露出窗口；选好调 grab_fly（缩略图飞向小球）再调 grab_finish，Esc / 右键调 grab_cancel。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn grab_start(app: AppHandle) -> Result<(), AppError> {
    check_permission()?;
    let overlay = app
        .get_webview_window("grab")
        .ok_or_else(|| AppError::new(ErrorKind::Internal, "no grab window"))?;
    if GRAB.lock().unwrap().is_some() {
        return Ok(());
    }
    let (cx, cy) = app
        .cursor_position()
        .map(|p| (p.x as i32, p.y as i32))
        .unwrap_or((0, 0));
    let state = app.state::<AppState>();
    let _guard = state.screen_capture.lock().await;
    let win = main_window(&app).ok_or_else(|| AppError::new(ErrorKind::Internal, "no window"))?;
    let ball = win.is_visible().unwrap_or(false);
    // 小球中心（物理像素）：前端截屏前已经收成小球，窗口中心就是球心
    let pos = win.outer_position().ok().filter(|_| ball);
    let size = win.outer_size().ok();
    let orb = pos
        .zip(size)
        .map(|(p, s)| (p.x + s.width as i32 / 2, p.y + s.height as i32 / 2));
    if let Some(bar) = app.get_webview_window("selbar") {
        selection::bar_hide(&bar);
    }
    #[cfg(windows)]
    {
        grab_start_live(&app, &overlay, &win, ball, orb, (cx, cy)).await
    }
    #[cfg(not(windows))]
    {
        grab_start_shot(&app, &overlay, &win, ball, orb, (cx, cy)).await
    }
}

/// Windows：不藏小球、不等截图编码送到页面，选区窗口尽快露出来（原型按下就出遮罩）。
/// 截屏时让小球「不进截图」（SetWindowDisplayAffinity，屏幕上照样显示），截一张干净的；
/// 选区窗口先透明露出来，压暗的是真桌面和真小球，截图编码好再用 grab:show 之后的 grab:shot 垫上（页面把球那一圈挖空）
#[cfg(windows)]
async fn grab_start_live(
    app: &AppHandle,
    overlay: &tauri::WebviewWindow,
    win: &tauri::WebviewWindow,
    ball: bool,
    orb: Option<(i32, i32)>,
    (cx, cy): (i32, i32),
) -> Result<(), AppError> {
    let t0 = std::time::Instant::now();
    if ball {
        let _ = win.set_content_protected(true);
        // 换了显示属性要等 DWM 合成一帧才生效
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    let shot = tauri::async_runtime::spawn_blocking(move || capture::grab_shot(cx, cy))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    if ball {
        let _ = win.set_content_protected(false);
    }
    let shot = shot?;
    let screen = (shot.x, shot.y, shot.img.width(), shot.img.height());
    let orb = orb
        .and_then(|p| capture::point_logical(p, screen, shot.scale))
        .map(|(x, y)| serde_json::json!({ "x": x, "y": y }));
    let _ = overlay.set_position(tauri::PhysicalPosition::new(shot.x, shot.y));
    let _ = overlay.set_size(tauri::PhysicalSize::new(
        shot.img.width(),
        shot.img.height(),
    ));
    let _ = overlay.set_ignore_cursor_events(false);
    let windows = shot.windows.clone();
    let img = shot.img.clone();
    *GRAB.lock().unwrap() = Some(Grab {
        shot,
        ball,
        url: None,
    });
    let _ = app.emit_to(
        "grab",
        "grab:show",
        serde_json::json!({ "url": null, "live": true, "windows": windows, "orb": orb }),
    );
    log::info!("截屏提问：截好 {} ms", t0.elapsed().as_millis());
    let url = tauri::async_runtime::spawn_blocking(move || capture::encode_full(&img))
        .await
        .map_err(|e| e.to_string())?;
    if let Ok(url) = url {
        let _ = app.emit_to("grab", "grab:shot", serde_json::json!({ "url": url }));
    }
    log::info!("截屏提问：截图送到页面 {} ms", t0.elapsed().as_millis());
    Ok(())
}

/// 其他系统：先截好、截图画进页面再露出窗口（小球截之前藏起来）
#[cfg(not(windows))]
async fn grab_start_shot(
    app: &AppHandle,
    overlay: &tauri::WebviewWindow,
    win: &tauri::WebviewWindow,
    ball: bool,
    orb: Option<(i32, i32)>,
    (cx, cy): (i32, i32),
) -> Result<(), AppError> {
    // 显示用的那张：小球还在（截不到就退回下面那张干净的）
    let shown = if ball {
        tauri::async_runtime::spawn_blocking(move || capture::grab_backdrop(cx, cy))
            .await
            .ok()
            .and_then(|r| r.ok())
    } else {
        None
    };
    if ball {
        hide_win(win);
    }
    // 编码显示用的那张和等小球藏好同时做
    let enc =
        tauri::async_runtime::spawn_blocking(move || shown.map(|img| capture::encode_full(&img)));
    if ball {
        tokio::time::sleep(std::time::Duration::from_millis(220)).await;
    }
    let shot = tauri::async_runtime::spawn_blocking(move || capture::grab_shot(cx, cy))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    let shot = match shot {
        Ok(v) => v,
        Err(e) => {
            if ball {
                show_win(win);
            }
            return Err(e.into());
        }
    };
    let url = match enc.await.ok().flatten().and_then(|r| r.ok()) {
        Some(u) => u,
        None => match capture::encode_full(&shot.img) {
            Ok(u) => u,
            Err(e) => {
                if ball {
                    show_win(win);
                }
                return Err(e.into());
            }
        },
    };
    let screen = (shot.x, shot.y, shot.img.width(), shot.img.height());
    let orb = orb
        .and_then(|p| capture::point_logical(p, screen, shot.scale))
        .map(|(x, y)| serde_json::json!({ "x": x, "y": y }));
    let _ = overlay.set_position(tauri::PhysicalPosition::new(shot.x, shot.y));
    let _ = overlay.set_size(tauri::PhysicalSize::new(
        shot.img.width(),
        shot.img.height(),
    ));
    let _ = overlay.set_ignore_cursor_events(false);
    let windows = shot.windows.clone();
    *GRAB.lock().unwrap() = Some(Grab {
        shot,
        ball,
        url: None,
    });
    let _ = app.emit_to(
        "grab",
        "grab:show",
        serde_json::json!({ "url": url, "windows": windows, "orb": orb }),
    );
    Ok(())
}

/// 选区页面画好截图了：露出窗口、拿焦点（Esc 才收得到）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn grab_shown(app: AppHandle) {
    if let Some(w) = app.get_webview_window("grab") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn grab_crop(g: &Grab, (x, y, w, h): (f64, f64, f64, f64)) -> Result<String, String> {
    match &g.url {
        Some(u) => Ok(u.clone()),
        None => capture::crop_logical(&g.shot.img, g.shot.scale, (x, y, w, h)),
    }
}

/// 点了「问问它 / 提取文字 / 翻译」：先裁好（返回给页面做飞向小球的缩略图），小球回来张嘴等着（原型 shoot → startFeed）；
/// 选区窗口这时不再接鼠标，页面把底图去掉、只剩飞的缩略图，飞完调 grab_finish
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn grab_fly(app: AppHandle, x: f64, y: f64, w: f64, h: f64) -> Result<String, AppError> {
    let Some(mut g) = GRAB.lock().unwrap().take() else {
        return Err(AppError::new(ErrorKind::Internal, "no grab"));
    };
    let (url, g) = tauri::async_runtime::spawn_blocking(move || {
        let url = grab_crop(&g, (x, y, w, h));
        if let Ok(u) = &url {
            g.url = Some(u.clone());
        }
        (url, g)
    })
    .await
    .map_err(|e| e.to_string())?;
    let ball = g.ball;
    *GRAB.lock().unwrap() = Some(g);
    let url = url?;
    if let Some(w) = app.get_webview_window("grab") {
        let _ = w.set_ignore_cursor_events(true);
    }
    if ball {
        let _ = app.emit_to("main", "grab:feed", ());
        show_ball(&app);
    }
    Ok(url)
}

fn grab_end(app: &AppHandle) -> Option<Grab> {
    let g = GRAB.lock().unwrap().take();
    if let Some(w) = app.get_webview_window("grab") {
        let _ = w.hide();
        let _ = w.set_ignore_cursor_events(false);
    }
    if g.as_ref().is_some_and(|g| g.ball) {
        show_ball(app);
    }
    g
}

/// 选好了：按选区（逻辑像素）裁出来交给小球（飞过的就用 grab_fly 裁好的那张）。
/// act：ask 问问它 / ocr 提取文字 / tr 翻译；title：单击的是窗口时它的标题
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn grab_finish(
    app: AppHandle,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    act: String,
    title: String,
) -> Result<(), AppError> {
    let Some(g) = grab_end(&app) else {
        return Ok(());
    };
    let fly = g.url.is_some();
    let url = tauri::async_runtime::spawn_blocking(move || grab_crop(&g, (x, y, w, h)))
        .await
        .map_err(|e| e.to_string())??;
    let _ = app.emit_to(
        "main",
        "grab:done",
        serde_json::json!({
            "url": url, "act": act, "w": w.round(), "h": h.round(), "title": title, "fly": fly
        }),
    );
    Ok(())
}

/// Esc、右键或点了「取消」：收起选区窗口，小球回来
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn grab_cancel(app: AppHandle) {
    grab_end(&app);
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
