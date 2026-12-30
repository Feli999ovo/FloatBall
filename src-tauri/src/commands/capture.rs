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
    // 可选的 (known_sig, keep_visible)：只在换窗时禁止隐去窗口来补图。
    hint: Option<(Option<u64>, bool)>,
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
        let (known_sig, keep) = hint.unwrap_or_default();
        match lens::shot(&app, region, win, known_sig, keep).await {
            Ok(s) => s,
            Err(e) => {
                log::warn!("透镜底图没截到：{e}");
                None
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (app, x, y, w, h, wx, wy, ww, wh, hint);
        None
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod lens {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::LazyLock;
    use std::time::{Duration, Instant};
    use tokio::sync::watch;

    /// 设成不进截图后等多久再截。Windows CI 实测（FLOATBALL_LENS_PROBE）：设完立刻截就已经排除了，
    /// 留一帧（16ms）余量；截一张 162×162 在 CI 上要 30ms 左右，所以别人的录屏里小球约消失 50ms
    const WAIT_MS: u64 = 16;
    /// 排除自身不生效（老系统截出全黑块）：这次运行不再截
    static OFF: AtomicBool = AtomicBool::new(false);
    static CHECKS: AtomicU32 = AtomicU32::new(0);
    static PROBED: AtomicBool = AtomicBool::new(false);
    // 先通知正在等截图锁 / 探测中的稳态请求，再去排队。换窗本身永远拿不到排除许可。
    static HANDOFF: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::channel(()).0);

    fn exclusion(keep_visible: bool, handoff: &watch::Sender<()>) -> Option<watch::Receiver<()>> {
        if keep_visible {
            handoff.send_replace(());
            None
        } else {
            Some(handoff.subscribe())
        }
    }

    /// 指纹变了、但变化面积太小没重截的次数（日志里给出，审计看效果）
    static DROPPED: AtomicU32 = AtomicU32::new(0);
    /// 桌面变了多少才重截：窗口以外超过 2% 的像素有通道差 > 16。
    /// 162×162 的一块里 2% 约 520 像素（23×23）：时钟秒数、托盘图标闪一下不会触发，窗口挪过来、视频画面、换壁纸会
    const CHANGE_TOL: u8 = 16;
    const CHANGE_AREA: f64 = 0.02;
    /// 上一张真截图时「带小球的那张」：指纹、区域、像素。下次检查拿它比变了多大一块
    struct Reference {
        sig: u64,
        region: capture::Rect,
        image: image::RgbaImage,
        masks: Vec<capture::Rect>,
    }
    /// 小球、胶囊各截各的一块，参照各留一张（按区域找；最多留 4 张）
    static REF: std::sync::Mutex<Vec<Reference>> = std::sync::Mutex::new(Vec::new());
    /// 最近几张干净的截图（只有桌面）：之后截同一带时拿它补上窗口那块，不用再藏窗口（见 capture::fill_from_clean）
    struct Clean {
        rect: capture::Rect,
        image: image::RgbaImage,
    }
    static CLEAN: std::sync::Mutex<Vec<Clean>> = std::sync::Mutex::new(Vec::new());
    /// 补的时候看窗口四周多宽一圈、变了多少算「桌面没动」
    const FILL_BAND: u32 = 12;
    const FILL_AREA: f64 = 0.03;

    fn remember(
        sig: u64,
        rect: capture::Rect,
        plain: image::RgbaImage,
        masks: Vec<capture::Rect>,
        clean: &image::RgbaImage,
    ) {
        let entry = Reference {
            sig,
            region: rect,
            image: plain,
            masks,
        };
        if let Ok(mut g) = REF.lock() {
            g.retain(|r| r.region != rect);
            g.insert(0, entry);
            g.truncate(4);
        }
        let shot = Clean {
            rect,
            image: clean.clone(),
        };
        if let Ok(mut g) = CLEAN.lock() {
            g.retain(|c| c.rect != rect);
            g.insert(0, shot);
            g.truncate(4);
        }
    }

    fn fill(
        plain: &image::RgbaImage,
        rect: capture::Rect,
        masks: &[capture::Rect],
    ) -> Option<image::RgbaImage> {
        let g = CLEAN.lock().ok()?;
        g.iter().find_map(|c| {
            capture::fill_from_clean(
                plain, rect, masks, &c.image, c.rect, FILL_BAND, CHANGE_TOL, FILL_AREA,
            )
        })
    }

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
        keep_visible: bool,
    ) -> Result<Option<capture::LensShot>, String> {
        if OFF.load(Ordering::Relaxed) || !capture::screen_access() {
            return Ok(None);
        }
        let permit = exclusion(keep_visible, &HANDOFF);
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
        let layout = stage::layout()?;
        let staged = layout.is_some();
        let win_img = capture::win_in_image(
            layout.as_ref().map_or(win, |l| l.orb),
            rect,
            plain.width(),
            plain.height(),
        );
        let masks = layout.map_or_else(
            || vec![win_img],
            |l| {
                l.visible
                    .iter()
                    .map(|v| capture::win_in_image(v.rect, rect, plain.width(), plain.height()))
                    .collect()
            },
        );
        let sig = capture::sig_outside(&plain, &masks);
        let n = CHECKS.fetch_add(1, Ordering::Relaxed);
        // 首次真正允许排除时才探测；之前的补图命中或被打断的启动探测都不能消耗它。
        let probe = permit.is_some()
            && !PROBED.load(Ordering::Relaxed)
            && std::env::var_os("FLOATBALL_LENS_PROBE").is_some();
        let known = if probe { None } else { known };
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
                Ok(g) => match g.iter().find(|r| r.sig == k && r.region == rect) {
                    Some(prev) => {
                        let mut both = prev.masks.clone();
                        both.extend_from_slice(&masks);
                        capture::changed_outside(&prev.image, &plain, &both, CHANGE_TOL)
                    }
                    None => 1.0,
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
        // 小球周围的其它窗口（悬停菜单、气泡）也一起不进截图：透镜里只折射桌面
        let wins: Vec<_> = app
            .webview_windows()
            .into_values()
            .filter(|w| w.is_visible().unwrap_or(false))
            .collect();
        // 先试着拿之前的干净截图补上窗口那块：不藏窗口，别人的录屏 / 共享屏幕里小球不闪。
        // 只有一个窗口看得见（或舞台模式下 masks 已经是全部看得见的部分）才补，免得把悬停菜单之类截进底图
        if !probe && (staged || wins.len() <= 1) {
            if let Some(img) = fill(&plain, rect, &masks) {
                remember(sig, rect, plain, masks, &img);
                let url = capture::encode_png(img)?;
                log::info!(
                    "透镜底图 {}×{}：用之前的干净截图补上窗口那块，没藏窗口，共 {}ms",
                    rect.w,
                    rect.h,
                    t0.elapsed().as_millis()
                );
                return Ok(Some(capture::LensShot {
                    url: Some(url),
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                    sig,
                }));
            }
        }
        // 点开时不把整扇窗口排除出录屏。补不上就让胶囊用已有的毛玻璃底图。
        let Some(mut permit) = permit else {
            return Ok(None);
        };
        #[cfg(windows)]
        let _exclude_bridge = stage::bridge::EXCLUSION.lock().await;
        if permit.has_changed().unwrap_or(true) {
            return Ok(None);
        }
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
            probe_wait(region, &plain, win_img, &mut permit).await
        } else if wait(&mut permit, Duration::from_millis(WAIT_MS)).await {
            grab(region).await
        } else {
            Ok(None)
        };
        for w in &wins {
            let _ = w.set_content_protected(false);
        }
        #[cfg(windows)]
        drop(_exclude_bridge);
        let hidden_ms = t1.elapsed().as_millis();
        let Some((rect2, img)) = res? else {
            return Ok(None);
        };
        if permit.has_changed().unwrap_or(true)
            || rect2 != rect
            || img.dimensions() != plain.dimensions()
        {
            return Ok(None);
        }
        if capture::window_blacked_out(&img, win_img)
            && !capture::window_blacked_out(&plain, win_img)
        {
            OFF.store(true, Ordering::Relaxed);
            log::warn!("透镜底图：系统不支持让窗口不进截图（截出全黑），小球改用纯色底");
            return Ok(None);
        }
        if probe {
            PROBED.store(true, Ordering::Relaxed);
        }
        let ball = capture::window_diff(&plain, &img, win_img);
        remember(sig, rect, plain, masks, &img);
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

    // 只打断等待，不丢弃已发出的阻塞截图。沿 shot 的共同出口还原保护，再释放互斥锁。
    async fn wait(permit: &mut watch::Receiver<()>, delay: Duration) -> bool {
        tokio::time::timeout(delay, permit.changed()).await.is_err()
    }

    /// 探测（设了 FLOATBALL_LENS_PROBE 时第一次稳态截图）：设成不进截图后每隔一会儿截一次，
    /// 和 240ms 后那张比窗口那块的差，看要等多久才生效；日志里也给出没排除时的差
    async fn probe_wait(
        region: capture::Rect,
        plain: &image::RgbaImage,
        win: capture::Rect,
        permit: &mut watch::Receiver<()>,
    ) -> Result<Option<(capture::Rect, image::RgbaImage)>, String> {
        let t = Instant::now();
        let mut shots = Vec::new();
        for at in [0u64, 8, 16, 33, 50, 80, 120, 240] {
            let left = Duration::from_millis(at).saturating_sub(t.elapsed());
            if !wait(permit, left).await {
                return Ok(None);
            }
            if let Some((_, img)) = grab(region).await? {
                shots.push((t.elapsed().as_millis(), img));
            }
        }
        if permit.has_changed().unwrap_or(true) {
            return Ok(None);
        }
        let Some((_, last)) = shots.pop() else {
            return Ok(None);
        };
        let result = grab(region).await?;
        if result.is_none() || permit.has_changed().unwrap_or(true) {
            return Ok(None);
        }
        let line: Vec<String> = shots
            .iter()
            .map(|(ms, img)| format!("{ms}ms 差 {:.1}", capture::window_diff(img, &last, win)))
            .collect();
        log::info!(
            "透镜底图探测：和 240ms 那张比窗口那块 —— {}；带小球的截图差 {:.1}",
            line.join("，"),
            capture::window_diff(plain, &last, win)
        );
        Ok(result)
    }

    #[tokio::test]
    async fn handoff_cannot_exclude_and_interrupts_only_older_lens_requests() {
        let (handoff, _) = watch::channel(());
        let queued = exclusion(false, &handoff).unwrap();
        let mut probing = exclusion(false, &handoff).unwrap();
        assert!(exclusion(true, &handoff).is_none());
        assert!(queued.has_changed().unwrap());
        assert!(!wait(&mut probing, Duration::from_millis(240)).await);
        let stable = exclusion(false, &handoff).unwrap();
        assert!(!stable.has_changed().unwrap());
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
    #[cfg(windows)]
    let _exclude_bridge = stage::bridge::EXCLUSION.lock().await;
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

/// 截屏提问：按球心选屏（小球不在图里，用来裁），铺满屏幕的「grab」窗口压暗屏幕让用户框选（单击窗口截整个窗口），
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
    let state = app.state::<AppState>();
    let _guard = state.screen_capture.lock().await;
    let win = main_window(&app).ok_or_else(|| AppError::new(ErrorKind::Internal, "no window"))?;
    let ball = win.is_visible().unwrap_or(false);
    let center = if let Some(l) = stage::layout()? {
        let [x, y] = l.center();
        (x, y)
    } else {
        let p = win.inner_position().map_err(|e| e.to_string())?;
        let z = win.inner_size().map_err(|e| e.to_string())?;
        (p.x + z.width as i32 / 2, p.y + z.height as i32 / 2)
    };
    let orb = ball.then_some(center);
    #[cfg(target_os = "macos")]
    let (cx, cy) = {
        let s = win.scale_factor().map_err(|e| e.to_string())?;
        (
            (center.0 as f64 / s).round() as i32,
            (center.1 as f64 / s).round() as i32,
        )
    };
    #[cfg(not(target_os = "macos"))]
    let (cx, cy) = center;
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
    let _exclude_bridge = stage::bridge::EXCLUSION.lock().await;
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
    drop(_exclude_bridge);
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
    let encoded = tauri::async_runtime::spawn_blocking(move || capture::encode_full(&img))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    match encoded {
        Ok(url) => {
            let _ = app.emit_to("grab", "grab:shot", serde_json::json!({ "url": url }));
            log::info!("截屏提问：截图送到页面 {} ms", t0.elapsed().as_millis());
        }
        Err(e) => {
            log::warn!("截屏提问：整屏截图编码失败：{e}");
            let _ = app.emit_to(
                "grab",
                "grab:shot",
                serde_json::json!({ "url": null, "error": e }),
            );
        }
    }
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

/// 自动提问：看一眼共享的内容有没有变（缩成 32×18 的灰度，不编码、不外传）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn share_probe(
    app: AppHandle,
    target: capture::Target,
) -> Result<capture::SharePeek, AppError> {
    check_permission()?;
    // Selected window capture excludes our own windows. Screen capture uses just the
    // committed silhouettes and the independent share control, never a pending host.
    let screen = matches!(target, capture::Target::Screen { .. });
    let own = if screen {
        obstructions(&app)?
    } else {
        Vec::new()
    };
    let (peek, before) =
        tauri::async_runtime::spawn_blocking(move || (capture::peek(target, &own), own))
            .await
            .map_err(|e| e.to_string())?;
    if screen && obstructions(&app)? != before {
        return Err("geometry changed during probe".to_string().into());
    }
    Ok(peek?)
}

// Compare in xcap monitor coordinates. On macOS each window has its own backing
// scale, so bring both back to points before mapping into the selected display.
type Obstruction = (i32, i32, u32, u32);

fn obstructions(app: &AppHandle) -> Result<Vec<Obstruction>, String> {
    let mut own = Vec::new();
    for label in ["main", "sharecap"] {
        let Some(w) = app.get_webview_window(label) else {
            continue;
        };
        if !w.is_visible().map_err(|e| e.to_string())? {
            continue;
        }
        let p = w.inner_position().map_err(|e| e.to_string())?;
        let z = w.inner_size().map_err(|e| e.to_string())?;
        let scale = w.scale_factor().map_err(|e| e.to_string())?;
        let mut push = |r: capture::Rect| {
            let s = if cfg!(target_os = "macos") {
                scale
            } else {
                1.0
            };
            let x = (r.x as f64 / s).floor();
            let y = (r.y as f64 / s).floor();
            let right = ((r.x as f64 + r.w as f64) / s).ceil();
            let bottom = ((r.y as f64 + r.h as f64) / s).ceil();
            own.push((x as i32, y as i32, (right - x) as u32, (bottom - y) as u32));
        };
        if label == "main" {
            if let Some(l) = stage::layout()? {
                if l.host.origin != [p.x, p.y]
                    || l.host.size != [z.width, z.height]
                    || l.host.scale != scale
                {
                    return Err("stage moved".into());
                }
                for v in l.visible {
                    push(v.rect);
                }
                continue;
            }
        }
        push(capture::Rect {
            x: p.x,
            y: p.y,
            w: z.width,
            h: z.height,
        });
    }
    Ok(own)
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
