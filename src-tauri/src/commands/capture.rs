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

/// 小球透镜的底图：截球心周围一块（x、y、w、h，物理像素），窗口矩形（wx、wy、ww、wh）以外的指纹等于 known_sig 时
/// 只回指纹不回图。截图时窗口临时设成不进截图（约 50 毫秒），用户自己的屏幕上看不出来。拿不到就返回空，前端用原型的纯色底
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
#[allow(clippy::too_many_arguments)]
pub async fn lens_backdrop(
    app: AppHandle,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    wx: i32,
    wy: i32,
    ww: u32,
    wh: u32,
    known_sig: Option<u64>,
) -> Option<capture::LensShot> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let region = capture::Rect { x, y, w, h };
        let win = capture::Rect {
            x: wx,
            y: wy,
            w: ww,
            h: wh,
        };
        match lens::shot(&app, region, win, known_sig).await {
            Ok(s) => s,
            Err(e) => {
                log::warn!("透镜底图没截到：{e}");
                None
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (app, x, y, w, h, wx, wy, ww, wh, known_sig);
        None
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod lens {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    /// 设成不进截图后等多久再截。Windows CI 实测（FLOATBALL_LENS_PROBE）：设完立刻截就已经排除了，
    /// 留一帧（16ms）余量；截一张 162×162 在 CI 上要 30ms 左右，所以别人的录屏里小球约消失 50ms
    const WAIT_MS: u64 = 16;
    /// 排除自身不生效（老系统截出全黑块）：这次运行不再截
    static OFF: AtomicBool = AtomicBool::new(false);
    static CHECKS: AtomicU32 = AtomicU32::new(0);
    static PROBED: AtomicBool = AtomicBool::new(false);
    /// 指纹变了、但变化面积太小没重截的次数（日志里给出，审计看效果）
    static DROPPED: AtomicU32 = AtomicU32::new(0);
    /// 桌面变了多少才重截：窗口以外超过 2% 的像素有通道差 > 16。
    /// 162×162 的一块里 2% 约 520 像素（23×23）：时钟秒数、托盘图标闪一下不会触发，窗口挪过来、视频画面、换壁纸会
    const CHANGE_TOL: u8 = 16;
    const CHANGE_AREA: f64 = 0.02;
    /// 上一张真截图时「带小球的那张」：指纹、区域、像素。下次检查拿它比变了多大一块
    #[allow(clippy::type_complexity)]
    static REF: std::sync::Mutex<Option<(u64, capture::Rect, image::RgbaImage)>> =
        std::sync::Mutex::new(None);

    async fn grab(
        region: capture::Rect,
    ) -> Result<Option<(capture::Rect, image::RgbaImage)>, String> {
        tauri::async_runtime::spawn_blocking(move || capture::grab_region(region))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn shot(
        app: &AppHandle,
        region: capture::Rect,
        win: capture::Rect,
        known: Option<u64>,
    ) -> Result<Option<capture::LensShot>, String> {
        if OFF.load(Ordering::Relaxed) || !capture::screen_access() {
            return Ok(None);
        }
        let state = app.state::<AppState>();
        let _guard = state.screen_capture.lock().await;
        let window = main_window(app).ok_or("no window")?;
        if !window.is_visible().unwrap_or(true) {
            return Ok(None); // 小球藏起来了（托盘里「隐藏」）
        }
        let t0 = Instant::now();
        // 先照常截一次（会截到小球自己），只看窗口以外的桌面变没变
        let Some((rect, plain)) = grab(region).await? else {
            return Ok(None);
        };
        let win_img = capture::win_in_image(win, rect, plain.width(), plain.height());
        let sig = capture::sig_outside(&plain, win_img);
        let n = CHECKS.fetch_add(1, Ordering::Relaxed);
        if known == Some(sig) {
            if n < 4 || n.is_multiple_of(50) {
                log::info!(
                    "透镜底图：桌面没变（第 {n} 次检查，{}µs）",
                    t0.elapsed().as_micros()
                );
            }
            return Ok(Some(capture::LensShot {
                url: None,
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                sig,
            }));
        }
        // 指纹变了：和上一张真截图比变了多大一块，零星变化（时钟秒数等）不重截，指纹仍回上一张的，
        // 这样慢慢累积的变化也是和同一张比，攒够了照样会重截
        if let Some(k) = known {
            let f = match REF.lock() {
                Ok(g) => match g.as_ref() {
                    Some((s, r, img)) if *s == k && *r == rect => {
                        capture::changed_outside(img, &plain, win_img, CHANGE_TOL)
                    }
                    _ => 1.0,
                },
                Err(_) => 1.0,
            };
            if f < CHANGE_AREA {
                let d = DROPPED.fetch_add(1, Ordering::Relaxed) + 1;
                if d <= 3 || d.is_multiple_of(20) {
                    log::info!(
                        "透镜底图：桌面只变了 {:.2}%（不到 {}%），不重截（第 {n} 次检查，累计 {d} 次）",
                        f * 100.0,
                        CHANGE_AREA * 100.0
                    );
                }
                return Ok(Some(capture::LensShot {
                    url: None,
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                    sig: k,
                }));
            }
        }
        let probe = std::env::var_os("FLOATBALL_LENS_PROBE").is_some()
            && !PROBED.swap(true, Ordering::Relaxed);
        // 小球周围的其它窗口（悬停菜单、气泡）也一起不进截图：透镜里只折射桌面
        let wins: Vec<_> = app
            .webview_windows()
            .into_values()
            .filter(|w| w.is_visible().unwrap_or(false))
            .collect();
        for w in &wins {
            if let Err(e) = w.set_content_protected(true) {
                for w in &wins {
                    let _ = w.set_content_protected(false);
                }
                return Err(e.to_string());
            }
        }
        let t1 = Instant::now();
        let res = if probe {
            probe_wait(region, &plain, win_img).await
        } else {
            tokio::time::sleep(Duration::from_millis(WAIT_MS)).await;
            grab(region).await
        };
        for w in &wins {
            let _ = w.set_content_protected(false);
        }
        let hidden_ms = t1.elapsed().as_millis();
        let Some((rect2, img)) = res? else {
            return Ok(None);
        };
        if rect2 != rect || img.dimensions() != plain.dimensions() {
            return Ok(None);
        }
        if capture::window_blacked_out(&img, win_img)
            && !capture::window_blacked_out(&plain, win_img)
        {
            OFF.store(true, Ordering::Relaxed);
            log::warn!("透镜底图：系统不支持让窗口不进截图（截出全黑），小球改用纯色底");
            return Ok(None);
        }
        let ball = capture::window_diff(&plain, &img, win_img);
        if let Ok(mut g) = REF.lock() {
            *g = Some((sig, rect, plain));
        }
        let url = capture::encode_png(img)?;
        log::info!(
            "透镜底图 {}×{}：共 {}ms，窗口不进截图 {hidden_ms}ms，窗口那块和带小球的截图差 {ball:.1}，PNG {} KB",
            rect.w,
            rect.h,
            t0.elapsed().as_millis(),
            url.len() / 1024
        );
        Ok(Some(capture::LensShot {
            url: Some(url),
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            sig,
        }))
    }

    /// 探测（设了 FLOATBALL_LENS_PROBE 时第一次截图）：设成不进截图后每隔一会儿截一次，
    /// 和 240ms 后那张比窗口那块的差，看要等多久才生效；日志里也给出没排除时的差
    async fn probe_wait(
        region: capture::Rect,
        plain: &image::RgbaImage,
        win: capture::Rect,
    ) -> Result<Option<(capture::Rect, image::RgbaImage)>, String> {
        let t = Instant::now();
        let mut shots = Vec::new();
        for at in [0u64, 8, 16, 33, 50, 80, 120, 240] {
            let left = Duration::from_millis(at).saturating_sub(t.elapsed());
            tokio::time::sleep(left).await;
            if let Some((_, img)) = grab(region).await? {
                shots.push((t.elapsed().as_millis(), img));
            }
        }
        let Some((_, last)) = shots.pop() else {
            return Ok(None);
        };
        let line: Vec<String> = shots
            .iter()
            .map(|(ms, img)| format!("{ms}ms 差 {:.1}", capture::window_diff(img, &last, win)))
            .collect();
        log::info!(
            "透镜底图探测：和 240ms 那张比窗口那块 —— {}；带小球的截图差 {:.1}",
            line.join("，"),
            capture::window_diff(plain, &last, win)
        );
        grab(region).await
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
