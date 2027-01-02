use crate::*;

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_position(state: State<'_, AppState>, x: f64, y: f64) -> Result<(), String> {
    config::update_locked(&state.cfg, &state.cfg_dir, |next| {
        next.position = Some((x, y));
        Ok(())
    })
}

/// 设置是一个单独的普通窗口，已经开着就把它带到前面。
/// 另起一个线程来建：在 Windows 上，从菜单事件或同步命令里直接建窗口会卡死。
pub(crate) fn open_settings_window<R: Runtime>(app: &AppHandle<R>) {
    open_glass_window(
        app,
        GlassWin {
            label: "settings",
            url: "settings.html",
            title: "悬浮球设置",
            size: (480.0, 600.0),
            min: (440.0, 480.0),
            wait_ready: true,
        },
    );
}

/// 技能库（原型右键「技能」）：和设置窗口同一族的独立窗口，原型 .x-lbw 780×560。
/// 原型里它是页面上的浮层，点下去当帧就出来；这里要是点了才新建系统窗口（截底图 + 建 WebView + 加载页面，
/// Windows 真机约 0.5 秒，还会先闪一帧白框），所以窗口在启动后预先建好藏着（prewarm_skills_window），
/// 关掉也只是藏起来；打开时只挪位置、换底图、让页面重排一遍再淡入。
const SKILLS_SIZE: (f64, f64) = (780.0, 560.0);

/// skills:open 事件带给技能库页面的东西（x、y 是窗口左上角的物理像素）
#[derive(serde::Serialize, Clone)]
struct SkillsOpen {
    bd: Option<capture::ScreenBackdrop>,
    goto: Option<String>,
    x: i32,
    y: i32,
    scale: f64,
}

/// 一次打开的接单状态；编号确保旧计时器不会为新请求兜底。
#[derive(Default)]
pub(crate) struct SkillsOpenRequest {
    generation: u64,
    pending: bool,
}

impl SkillsOpenRequest {
    fn begin(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.pending = true;
        self.generation
    }

    fn take(&mut self) -> bool {
        std::mem::take(&mut self.pending)
    }

    fn needs_fallback(&self, generation: u64, hidden: bool) -> bool {
        hidden && self.pending && self.generation == generation
    }
}

pub(crate) fn open_skills_window<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let t0 = std::time::Instant::now();
        let Some(w) = skills_window(&app) else {
            hide_ctx_menu(&app);
            return;
        };
        let t_build = t0.elapsed();
        if w.is_visible().unwrap_or(false) {
            hide_ctx_menu(&app);
            let _ = w.unminimize();
            let _ = w.set_focus();
            return;
        }
        // Windows：玻璃底图。右键菜单弹出时已经从按下那一刻的截屏算好了一张（menu_backdrop），直接用；
        // 从别处打开（托盘、设置里的「技能库 ›」、对话里「存为技能」）才现截
        #[cfg(windows)]
        let bd = if system_glass() {
            take_menu_backdrop().or_else(|| {
                let at = app
                    .cursor_position()
                    .map(|p| (p.x as i32, p.y as i32))
                    .unwrap_or((0, 0));
                capture::screen_backdrop(at.0, at.1)
                    .map_err(|e| log::warn!("技能库窗口底图：{e}"))
                    .ok()
            })
        } else {
            None
        };
        #[cfg(not(windows))]
        let bd: Option<capture::ScreenBackdrop> = None;
        let t_bd = t0.elapsed();
        // 照原型 avoidWin：默认居中；压到小球（外扩 12）就往远离球的一侧平移，留 16 边
        let (x, y, scale) = match glass_win_rect(&app, SKILLS_SIZE) {
            Some((x, y, ww, wh, sf)) => {
                let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
                let _ = w.set_size(tauri::PhysicalSize::new(ww, wh));
                (x, y, sf)
            }
            None => {
                let _ = w.center();
                let p = w.outer_position().unwrap_or_default();
                (p.x, p.y, w.scale_factor().unwrap_or(1.0))
            }
        };
        // 页面还没加载完时收不到事件：底图、要打开都留一份，它加载完自己来取（skills_backdrop / skills_take_open）
        let state = app.try_state::<AppState>();
        let (goto, request) = match &state {
            Some(st) => {
                *st.skills_bd.lock().unwrap() = bd.clone();
                let request = st.skills_open.lock().unwrap().begin();
                (st.skills_goto.lock().unwrap().clone(), Some(request))
            }
            None => (None, None),
        };
        // Windows：窗口是透明无阴影的，页面淡入前什么都看不见，先显示再发打开：
        // 藏着的 WebView 收到事件后处理得慢（实测取数据要 50 多毫秒），显示了再处理就不被节流
        #[cfg(windows)]
        {
            let _ = w.show();
            let _ = w.set_focus();
        }
        // 页面要的东西（底图、窗口位置和缩放、要选中的技能）直接带在事件里，不用再一样一样来取；
        // 收到后换底图、淡入（原型 .x-win 的 scale .94→1）
        let _ = app.emit_to(
            "skills",
            "skills:open",
            SkillsOpen {
                bd,
                goto,
                x,
                y,
                scale,
            },
        );
        // 从右键菜单点的「技能」：窗口出来了再收菜单（见 ctx_act）
        hide_ctx_menu(&app);
        log::info!(
            "技能库打开：取窗口 {} ms，底图 {} ms，发出打开 {} ms",
            t_build.as_millis(),
            (t_bd - t_build).as_millis(),
            t0.elapsed().as_millis()
        );
        // 仅为还未接单的本次请求兜底；页面接单后藏起来是用户关闭，不再显示。
        let (Some(st), Some(request)) = (state, request) else {
            return;
        };
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let hidden = matches!(w.is_visible(), Ok(false));
        // 只读接单状态；先释放锁再操作窗口，也让迟到的页面仍能取单。
        let needs_fallback = {
            let open = st.skills_open.lock().unwrap();
            open.needs_fallback(request, hidden)
        };
        if needs_fallback {
            let _ = w.show();
            let _ = w.set_focus();
            log::warn!("技能库页面尚未接单，兜底显示");
        }
    });
}

/// 启动后预先把技能库窗口建好藏着（见 open_skills_window）
pub(crate) fn prewarm_skills_window<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let t0 = std::time::Instant::now();
        if skills_window(&app).is_some() {
            log::info!("技能库窗口预先建好：{} ms", t0.elapsed().as_millis());
        }
    });
}

static SKILLS_BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 技能库窗口：有就拿来，没有就建一个藏着的
fn skills_window<R: Runtime>(app: &AppHandle<R>) -> Option<tauri::WebviewWindow<R>> {
    let _g = SKILLS_BUILD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = app.get_webview_window("skills") {
        return Some(w);
    }
    let b = tauri::WebviewWindowBuilder::new(
        app,
        "skills",
        tauri::WebviewUrl::App("skills.html".into()),
    )
    .title("技能库")
    .inner_size(SKILLS_SIZE.0, SKILLS_SIZE.1)
    .min_inner_size(600.0, 440.0)
    .center()
    .visible(false);
    // Windows：透明无边框，而且不要系统阴影——有阴影时系统给无边框窗口画方角外框，盖住页面照原型画的 20px 圆角
    // （同设置窗口的做法，见 skills.css 的 body.win）；窗口之外画不了，原型的外投影没有
    #[cfg(windows)]
    let b = b.decorations(false).transparent(true).shadow(false);
    #[cfg(target_os = "macos")]
    let b = {
        let b = b.decorations(false).transparent(true).shadow(true);
        if system_glass() {
            use tauri::{utils::config::WindowEffectsConfig, window::Effect};
            b.effects(WindowEffectsConfig {
                effects: vec![Effect::HudWindow],
                radius: Some(12.0),
                ..Default::default()
            })
        } else {
            b
        }
    };
    b.build()
        .map_err(|e| log::error!("skills window: {e}"))
        .ok()
}

pub(crate) struct GlassWin {
    label: &'static str,
    url: &'static str,
    title: &'static str,
    size: (f64, f64),
    min: (f64, f64),
    /// 先藏着，等页面画好（底图垫好、列表排好）自己 show：免得先闪一帧空的透明窗口框
    wait_ready: bool,
}

/// 设置窗底图的异步交接：抓屏线程先把结果放进通道，页面来取时若还没好就异步等，
/// 不阻塞 UI 线程，也不提前显示无玻璃窗口。
#[cfg(any(windows, test))]
struct PendingBackdrop {
    rx: std::sync::Mutex<Option<tokio::sync::oneshot::Receiver<Option<capture::ScreenBackdrop>>>>,
}

#[cfg(any(windows, test))]
impl PendingBackdrop {
    const fn new() -> Self {
        Self {
            rx: std::sync::Mutex::new(None),
        }
    }

    fn begin(&self) -> tokio::sync::oneshot::Sender<Option<capture::ScreenBackdrop>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.rx.lock().unwrap_or_else(|e| e.into_inner()) = Some(rx);
        tx
    }

    fn clear(&self) {
        *self.rx.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// 外层 Some 表示这次打开确实有底图任务；内层 None 表示抓屏失败或被丢弃。
    async fn take(&self) -> Option<Option<capture::ScreenBackdrop>> {
        let rx = {
            let mut guard = self.rx.lock().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        match rx {
            Some(rx) => Some(rx.await.ok().flatten()),
            None => None,
        }
    }
}

#[cfg(windows)]
static SETTINGS_BACKDROP_WAIT: PendingBackdrop = PendingBackdrop::new();
#[cfg(windows)]
static SETTINGS_BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 已有设置窗仍在首次隐藏加载（页面底图未好、尚未 reveal）时只复用原流程，不提前 show；
/// 已可见或最小化的窗口才按普通重复打开带到前面。
#[cfg(any(windows, test))]
fn existing_settings_should_show(visible: bool, minimized: bool) -> bool {
    visible || minimized
}

fn open_glass_window<R: Runtime>(app: &AppHandle<R>, spec: GlassWin) {
    let app = app.clone();
    std::thread::spawn(move || {
        // 设置窗冷开串行建窗；重复打开等这一次建完后走下面的“已有窗口”分支。
        #[cfg(windows)]
        let _settings_build = (spec.label == "settings")
            .then(|| SETTINGS_BUILD.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(w) = app.get_webview_window(spec.label) {
            #[cfg(windows)]
            if spec.label == "settings"
                && !existing_settings_should_show(
                    w.is_visible().unwrap_or(false),
                    w.is_minimized().unwrap_or(false),
                )
            {
                return;
            }
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            return;
        }
        // Windows：设置窗的整屏底图与隐藏建窗并行；其他窗口保持原来的先抓底图再建窗。
        #[cfg(windows)]
        let settings_capture = if spec.label == "settings" {
            if system_glass() {
                let at = app
                    .cursor_position()
                    .map(|p| (p.x as i32, p.y as i32))
                    .unwrap_or((0, 0));
                let tx = SETTINGS_BACKDROP_WAIT.begin();
                let title = spec.title;
                Some(std::thread::spawn(move || {
                    let t0 = std::time::Instant::now();
                    let bd = capture::screen_backdrop(at.0, at.1)
                        .map_err(|e| log::warn!("{}窗口底图：{e}", title))
                        .ok();
                    let _ = tx.send(bd);
                    t0.elapsed().as_millis()
                }))
            } else {
                SETTINGS_BACKDROP_WAIT.clear();
                None
            }
        } else {
            None
        };
        // Windows：其他窗口沿用原路径（先抓底图再建窗）。
        #[cfg(windows)]
        if spec.label != "settings" && system_glass() {
            let at = app
                .cursor_position()
                .map(|p| (p.x as i32, p.y as i32))
                .unwrap_or((0, 0));
            let bd = capture::screen_backdrop(at.0, at.1)
                .map_err(|e| log::warn!("{}窗口底图：{e}", spec.title))
                .ok();
            if let Some(st) = app.try_state::<AppState>() {
                let slot = if spec.label == "skills" {
                    &st.skills_bd
                } else {
                    &st.settings_bd
                };
                *slot.lock().unwrap() = bd;
            }
        }
        // 去掉系统标题栏（界面里自己画），窗口透明。macOS 后面铺系统材质；Linux 保留系统标题栏和不透明的底。
        let b = tauri::WebviewWindowBuilder::new(
            &app,
            spec.label,
            tauri::WebviewUrl::App(spec.url.into()),
        )
        .title(spec.title)
        .inner_size(spec.size.0, spec.size.1)
        .min_inner_size(spec.min.0, spec.min.1);
        // 照原型 avoidWin：默认居中；压到小球（外扩 12）就往远离球的一侧平移，留 16 边。量不到就交给系统居中
        let b = match glass_win_pos(&app, spec.size) {
            Some((x, y)) => b.position(x, y),
            None => b.center(),
        };
        // Windows 不要系统阴影：有阴影时系统给无边框窗口画方角外框，盖不住页面 20px 圆角（技能库另建，见 skills_window）
        #[cfg(windows)]
        let b = b.decorations(false).transparent(true).shadow(false);
        #[cfg(target_os = "macos")]
        let b = b.decorations(false).transparent(true).shadow(true);
        #[cfg(target_os = "macos")]
        let b = if system_glass() {
            use tauri::{utils::config::WindowEffectsConfig, window::Effect};
            b.effects(WindowEffectsConfig {
                effects: vec![Effect::HudWindow],
                radius: Some(12.0),
                ..Default::default()
            })
        } else {
            b
        };
        let b = b.visible(!spec.wait_ready);
        #[cfg(windows)]
        let t_build = std::time::Instant::now();
        let built = b.build();
        #[cfg(windows)]
        let build_ms = t_build.elapsed().as_millis();
        #[cfg(windows)]
        if built.is_err() && spec.label == "settings" {
            SETTINGS_BACKDROP_WAIT.clear();
        }
        // 抓屏线程在兜底计时前收尾，慢抓屏时不会让 1.5 秒兜底提前露出无玻璃窗口。
        #[cfg(windows)]
        let capture_ms = settings_capture.map(|h| h.join().unwrap_or(0));
        #[cfg(windows)]
        if let Some(ms) = capture_ms {
            log::info!(
                "{}窗口：建窗 {} ms，底图 {} ms（并行）",
                spec.title,
                build_ms,
                ms
            );
        }
        // 建窗锁保持到抓屏收尾：重复打开不会在抓屏线程还在跑时去碰同一个窗口。
        #[cfg(windows)]
        drop(_settings_build);
        match built {
            Err(e) => log::error!("{} window: {e}", spec.label),
            // 页面万一没能自己 show（脚本出错），1.5 秒后兜底显示
            Ok(w) if spec.wait_ready => {
                std::thread::sleep(std::time::Duration::from_millis(1500));
                if !w.is_visible().unwrap_or(true) {
                    log::warn!("{} 窗口页面没有自己显示，兜底显示", spec.label);
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            Ok(_) => {}
        }
    });
}

/// 主窗口留给阴影的边（前端 state.js 的 PAD），逻辑像素
const ORB_PAD: f64 = 12.0;

/// 小球在屏幕上的矩形（物理像素）。收起时就是主窗口去掉阴影边；展开时按记下的收起位置算
/// （设置 / 技能库一打开，卡片失焦就收回小球，所以要避开的是收起后的球）。小球藏起来时不用避
fn orb_screen_rect<R: Runtime>(app: &AppHandle<R>) -> Option<(f64, f64, f64, f64)> {
    let w = main_window(app)?;
    if !w.is_visible().unwrap_or(false) {
        return None;
    }
    if let Some(layout) = stage::layout().ok()? {
        let r = layout.orb;
        return Some((
            r.x as f64,
            r.y as f64,
            r.x as f64 + r.w as f64,
            r.y as f64 + r.h as f64,
        ));
    }
    let sf = w.scale_factor().ok()?;
    let pos = w.outer_position().ok()?;
    let size = w.inner_size().ok()?;
    let st = app.try_state::<AppState>()?;
    let (orb, saved) = {
        let c = st.cfg.lock().unwrap();
        (c.orb_size as f64, c.position)
    };
    let small = (orb + ORB_PAD * 2.0) * sf;
    let (ox, oy) = if (size.width as f64) <= small + 2.0 * sf {
        (pos.x as f64, pos.y as f64)
    } else {
        let (x, y) = saved?;
        (x * sf, y * sf)
    };
    let (l, t) = (ox + ORB_PAD * sf, oy + ORB_PAD * sf);
    Some((l, t, l + orb * sf, t + orb * sf))
}

/// 设置 / 技能库窗口的初始位置（逻辑像素）：在鼠标所在屏幕的工作区里居中，再按原型避开小球
fn glass_win_pos<R: Runtime>(app: &AppHandle<R>, size: (f64, f64)) -> Option<(f64, f64)> {
    let (x, y, _, _, sf) = glass_win_place(app, size)?;
    Some((x as f64 / sf, y as f64 / sf))
}

/// 同上，物理像素的位置和大小（技能库窗口是预先建好的，要按目标屏幕的缩放连大小一起设）
fn glass_win_rect<R: Runtime>(
    app: &AppHandle<R>,
    size: (f64, f64),
) -> Option<(i32, i32, u32, u32, f64)> {
    glass_win_place(app, size)
}

fn glass_win_place<R: Runtime>(
    app: &AppHandle<R>,
    size: (f64, f64),
) -> Option<(i32, i32, u32, u32, f64)> {
    let c = app.cursor_position().ok()?;
    let mon = app
        .monitor_from_point(c.x, c.y)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let sf = mon.scale_factor();
    let (wp, wz) = (mon.work_area().position, mon.work_area().size);
    let work = (wp.x as f64, wp.y as f64, wz.width as f64, wz.height as f64);
    let (ww, wh) = ((size.0 * sf).round(), (size.1 * sf).round());
    let wl = (work.0 + ((work.2 - ww) / 2.0).max(0.0)).round();
    let wt = (work.1 + ((work.3 - wh) / 2.0).max(0.0)).round();
    let dx = match orb_screen_rect(app) {
        Some(o) => win_avoid((wl, wt, ww, wh), o, 12.0 * sf, 16.0 * sf, work),
        None => 0.0,
    };
    Some(((wl + dx) as i32, wt as i32, ww as u32, wh as u32, sf))
}

/// 原型 avoidWin 的平移量：窗口 (l,t,w,h) 压到小球外扩 m 的范围时，往远离球的一侧挪，离工作区边留 edge；
/// 挪不开也只挪到边为止（球始终在最上层，压住也点得到）
pub(crate) fn win_avoid(
    win: (f64, f64, f64, f64),
    orb: (f64, f64, f64, f64),
    m: f64,
    edge: f64,
    work: (f64, f64, f64, f64),
) -> f64 {
    let (wl, wt, ww, wh) = win;
    let (al, at, ar, ab) = (orb.0 - m, orb.1 - m, orb.2 + m, orb.3 + m);
    let hit = |l: f64| l < ar && l + ww > al && wt < ab && wt + wh > at;
    if !hit(wl) {
        return 0.0;
    }
    let (x0, x1) = (work.0, work.0 + work.2);
    let dx = if (orb.0 + orb.2) / 2.0 > (x0 + x1) / 2.0 {
        0f64.min((al - (wl + ww)).max(x0 + edge - wl))
    } else {
        0f64.max((ar - wl).min(x1 - edge - (wl + ww)))
    };
    if dx.abs() >= 0.5 {
        dx.round()
    } else {
        0.0
    }
}

/// 设置窗口取走它的玻璃底图（只取一次，图只在内存里）。Windows 并行抓屏尚未完成时异步等，
/// 不阻塞 UI 线程；没有挂起任务时仍走原槽位。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn settings_backdrop(
    state: State<'_, AppState>,
) -> Result<Option<capture::ScreenBackdrop>, String> {
    #[cfg(windows)]
    if let Some(bd) = SETTINGS_BACKDROP_WAIT.take().await {
        return Ok(bd);
    }
    Ok(state.settings_bd.lock().unwrap().take())
}

/// agent：直接打开这个 Agent 的编辑页（Agent 弹卡的「更换」模型）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn open_settings(app: AppHandle, agent: Option<String>) {
    if let Some(id) = agent.filter(|x| !x.is_empty()) {
        if let Some(st) = app.try_state::<AppState>() {
            *st.settings_goto.lock().unwrap() = Some(id.clone());
        }
        // 设置窗口已经开着：直接让它跳过去
        if app.get_webview_window("settings").is_some() {
            let _ = app.emit_to("settings", "settings:goto", id);
        }
    }
    open_settings_window(&app);
}

/// 设置窗口启动时取走「要去编辑的 Agent」
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn settings_goto(state: State<'_, AppState>) -> Option<String> {
    state.settings_goto.lock().unwrap().take()
}

/// 打开技能库；id：直接选中这个技能（对话里「存为技能」存好后、Agent 编辑页「技能库 ›」）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn open_skills(app: AppHandle, id: Option<String>) {
    if let Some(id) = id.filter(|x| !x.is_empty()) {
        if let Some(st) = app.try_state::<AppState>() {
            *st.skills_goto.lock().unwrap() = Some(id.clone());
        }
        if app.get_webview_window("skills").is_some() {
            let _ = app.emit_to("skills", "skills:goto", id);
        }
    }
    open_skills_window(&app);
}

/// 技能库窗口取走它的玻璃底图（只取一次）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn skills_backdrop(state: State<'_, AppState>) -> Option<capture::ScreenBackdrop> {
    state.skills_bd.lock().unwrap().take()
}

/// 技能库窗口启动时取走「要选中的技能」
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn skills_goto(state: State<'_, AppState>) -> Option<String> {
    state.skills_goto.lock().unwrap().take()
}

/// 技能库页面取走「要打开」：Rust 发 skills:open 时页面可能还没加载完，加载完再来取；取过就清掉，不会重复打开
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn skills_take_open(state: State<'_, AppState>) -> bool {
    state.skills_open.lock().unwrap().take()
}

/// 技能库「在对话里试试」：关掉技能库，展开对话，输入框里带上这个技能
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn skill_try(app: AppHandle, name: String) {
    // 技能库窗口不关，页面自己淡出再藏起来（下次打开不用重建）
    let _ = app.emit_to("skills", "skills:hide", ());
    show_ball(&app);
    let _ = app.emit_to("main", "skill:try", name);
}

// 自绘右键、系统回退菜单和托盘共用同一组动作；主窗口统一确认共享、收起后才执行。
const HIDE_ITEMS: [(&str, &str); 4] = [
    ("hide_hour", "隐藏 1 小时"),
    ("hide_today", "今天不再显示"),
    ("hide_boot", "直到下次重启"),
    ("hide_call", "隐藏，直到我叫它"),
];

fn append_hide<R: Runtime>(app: &AppHandle<R>, menu: &Menu<R>) -> tauri::Result<()> {
    if ball_hide::hidden() {
        let show = MenuItem::with_id(app, "show_ball", "显示小球", true, None::<&str>)?;
        return menu.append(&show);
    }
    let sub = tauri::menu::Submenu::new(app, "隐藏小球", true)?;
    for (id, label) in HIDE_ITEMS {
        sub.append(&MenuItem::with_id(app, id, label, true, None::<&str>)?)?;
    }
    menu.append(&sub)
}

pub(crate) fn build_tray_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let auto = app.autolaunch().is_enabled().unwrap_or(false);
    let m = Menu::new(app)?;
    append_hide(app, &m)?;
    m.append(&PredefinedMenuItem::separator(app)?)?;
    m.append(&MenuItem::with_id(
        app,
        "new_chat",
        "新对话",
        true,
        None::<&str>,
    )?)?;
    m.append(&MenuItem::with_id(
        app,
        "capture",
        "截屏提问",
        true,
        None::<&str>,
    )?)?;
    m.append(&MenuItem::with_id(
        app,
        "history",
        "历史记录",
        true,
        None::<&str>,
    )?)?;
    m.append(&PredefinedMenuItem::separator(app)?)?;
    m.append(&MenuItem::with_id(
        app,
        "settings",
        "设置",
        true,
        None::<&str>,
    )?)?;
    m.append(&CheckMenuItem::with_id(
        app,
        "autostart",
        "开机启动",
        true,
        auto,
        None::<&str>,
    )?)?;
    m.append(&PredefinedMenuItem::separator(app)?)?;
    m.append(&MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?)?;
    Ok(m)
}

pub(crate) fn refresh_menus<R: Runtime>(app: &AppHandle<R>) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), build_tray_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

pub(crate) fn on_menu<R: Runtime>(app: &AppHandle<R>, id: &str) {
    match id {
        "quit" => app.exit(0),
        "show_ball" => {
            show_ball(app);
        }
        "toggle_ball" => {
            // 旧版自绘菜单只有父项，保持重启后恢复，也经过同一共享确认。
            let _ = app.emit_to("main", "menu", "hide_boot");
        }
        id if HIDE_ITEMS.iter().any(|(key, _)| *key == id) => {
            let _ = app.emit_to("main", "menu", id.to_string());
        }
        "autostart" => {
            let al = app.autolaunch();
            let on = al.is_enabled().unwrap_or(false);
            let _ = if on { al.disable() } else { al.enable() };
            refresh_menus(app);
        }
        "settings" => open_settings_window(app),
        "skills" => open_skills_window(app),
        "capture_window" => {
            let state = app.state::<AppState>();
            let key = state
                .menu_window
                .lock()
                .unwrap()
                .take()
                .or_else(capture::foreground_window);
            *state.current_window.lock().unwrap() = key;
            show_ball(app);
            let _ = app.emit_to("main", "menu", id.to_string());
        }
        other => {
            show_ball(app);
            let _ = app.emit_to("main", "menu", other.to_string());
        }
    }
}

/// 右键菜单：照原型 .x-menu，自绘在一个透明小窗口（ctxmenu.html）里，和卡片同一种玻璃。
/// 菜单项和顺序照原型 #menu；「交给终端」照原型放在对话卡片的「⋯」里，不在这里。
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Serialize, Clone)]
pub(crate) struct CtxItem {
    id: &'static str,
    label: &'static str,
    check: Option<bool>,
    sep: bool,
}

fn ctx_items(auto: bool, sharing: bool, sleeping: bool) -> Vec<CtxItem> {
    let it = |id, label| CtxItem {
        id,
        label,
        check: None,
        sep: false,
    };
    vec![
        it("new_chat", "新对话"),
        it("new_tmp", "新临时对话"),
        it("history", "历史记录"),
        it("capture", "截屏提问"),
        it("capture_window", "发送当前窗口"),
        it(
            "share",
            if sharing {
                "停止共享"
            } else {
                "共享屏幕"
            },
        ),
        it("skills", "技能"),
        it("routines", "定时任务"),
        it("settings", "设置"),
        if sleeping {
            it("wake", "唤醒")
        } else {
            it("sleep", "睡眠")
        },
        it("toggle_ball", "隐藏小球"),
        CtxItem {
            id: "autostart",
            label: "开机启动",
            check: Some(auto),
            sep: false,
        },
        CtxItem {
            id: "quit",
            label: "退出",
            check: None,
            sep: true,
        },
    ]
}

// 自绘窗口不可用时也按同一份清单构建系统菜单，不退回项数、顺序不同的托盘菜单。
fn native_ctx_menu<R: Runtime>(app: &AppHandle<R>, items: &[CtxItem]) -> tauri::Result<Menu<R>> {
    let m = Menu::new(app)?;
    for it in items {
        if it.sep {
            m.append(&PredefinedMenuItem::separator(app)?)?;
        }
        if it.id == "toggle_ball" {
            append_hide(app, &m)?;
            continue;
        }
        let (id, label) = (it.id, it.label);
        if let Some(on) = it.check {
            let item = CheckMenuItem::with_id(app, id, label, true, on, None::<&str>)?;
            m.append(&item)?;
        } else {
            m.append(&MenuItem::with_id(app, id, label, true, None::<&str>)?)?;
        }
    }
    Ok(m)
}

/// 菜单窗口的逻辑大小：原型 .x-menu 宽 200、上下各 6 内边距、每项 38、分隔线 11；四周留 8 给阴影
pub(crate) const CTX_PAD: f64 = 8.0;

pub(crate) fn ctx_size(items: &[CtxItem]) -> (f64, f64) {
    let seps = items.iter().filter(|i| i.sep).count() as f64;
    (
        200.0 + CTX_PAD * 2.0,
        12.0 + 38.0 * items.len() as f64 + 11.0 * seps + CTX_PAD * 2.0,
    )
}

/// 放在鼠标右下方；右边或下边放不下就翻到左边、上边（和系统菜单一样）。返回物理像素的 (左, 上, 宽, 高)
pub(crate) fn ctx_rect(cx: f64, cy: f64, w: f64, h: f64, mon: (f64, f64, f64, f64)) -> (f64, f64) {
    let (mx, my, mw, mh) = mon;
    let x = if cx + w > mx + mw {
        (cx - w).max(mx)
    } else {
        cx
    };
    let y = if cy + h > my + mh {
        (cy - h).max(my)
    } else {
        cy
    };
    (x, y)
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Serialize, Clone)]
pub(crate) struct CtxShow {
    items: Vec<CtxItem>,
    hide_items: Vec<CtxItem>,
    menu_left: f64,
    bd: Option<String>,
    /// 弹出动画的缩放原点（原型：菜单在球左边就从右边长出来，向上翻就从下边）
    origin: String,
}

/// 小球（展开时连同胶囊）在主窗口里的矩形，逻辑像素：菜单要避开它（原型 orbBox）
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Deserialize, Clone, Copy)]
pub struct OrbBox {
    l: f64,
    t: f64,
    r: f64,
    b: f64,
}

/// 照原型 openMenu 放菜单（坐标都是物理像素，m = 8 个逻辑像素）：
/// 不压小球，放在球外 ≥ m；左边放得下就放左边，否则右边，竖直对齐鼠标，下面放不下就往上翻；
/// 左右都放不下就放到球的下方，下方不够就上方。返回菜单本身（不含阴影边）的左上角，和是否向左 / 向上
pub(crate) fn ctx_place(
    cur: (f64, f64),
    orb: (f64, f64, f64, f64),
    mw: f64,
    mh: f64,
    m: f64,
    work: (f64, f64, f64, f64),
) -> (f64, f64, bool, bool) {
    let (wx, wy, ww, wh) = work;
    let (ol, ot, or, ob) = orb;
    let clamp = |v: f64, lo: f64, hi: f64| v.min(hi).max(lo);
    let fl = ol - m - mw >= wx + m;
    let side = fl || or + m + mw <= wx + ww - m;
    let fu = cur.1 + mh > wy + wh - m;
    let lx = clamp(
        if fl {
            ol - m - mw
        } else if side {
            or + m
        } else {
            cur.0 - mw / 2.0
        },
        wx + m,
        wx + ww - mw - m,
    );
    let ty = if side {
        clamp(
            if fu { cur.1 - mh } else { cur.1 },
            wy + m,
            wy + wh - mh - m,
        )
    } else if ob + m + mh <= wy + wh - m {
        ob + m
    } else {
        clamp(ot - m - mh, wy + m, wy + wh - mh - m)
    };
    (lx, ty, fl, fu)
}

// 主菜单仍按原位置放；透明窗口额外包住 184px 子菜单（两层重叠 4px）。
// 优先向右，放不下向左；窄屏两边都不够时允许部分重叠。
fn ctx_envelope(x: f64, w: f64, sf: f64, work: (f64, f64, f64, f64)) -> (f64, f64) {
    let extra = (180.0 * sf).min((work.2 - w).max(0.0));
    let left = if x + w + extra > work.0 + work.2 {
        (x - extra).max(work.0)
    } else {
        x
    };
    (left, w + extra)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn show_context_menu(
    app: AppHandle,
    window: WebviewWindow,
    sharing: bool,
    orb: Option<OrbBox>,
) -> Result<(), String> {
    let key = capture::foreground_window();
    *app.state::<AppState>().menu_window.lock().unwrap() = key;
    let auto = app.autolaunch().is_enabled().unwrap_or(false);
    let items = ctx_items(auto, sharing, crate::cursor::sleeping());
    let Some(menu) = app.get_webview_window("ctxmenu") else {
        let m = native_ctx_menu(&app, &items).map_err(|e| e.to_string())?;
        return window.popup_menu(&m).map_err(|e| e.to_string());
    };
    let c = app.cursor_position().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    let c = c.to_logical::<f64>(
        app.primary_monitor()
            .map_err(|e| e.to_string())?
            .ok_or("no screen")?
            .scale_factor(),
    );
    let mon = app
        .monitor_from_point(c.x, c.y)
        .ok()
        .flatten()
        .or_else(|| window.current_monitor().ok().flatten());
    // 翻向按工作区算（不压住任务栏 / Dock）；截底图按整块显示器的坐标算
    #[cfg_attr(not(windows), allow(unused_variables))] // mrect 只在 Windows 取底图时用
    let (sf, mrect, work) = match &mon {
        Some(m) => {
            let (wp, wz) = (m.work_area().position, m.work_area().size);
            (
                m.scale_factor(),
                (m.position().x as f64, m.position().y as f64),
                (wp.x as f64, wp.y as f64, wz.width as f64, wz.height as f64),
            )
        }
        None => (
            1.0,
            (0.0, 0.0),
            (c.x - 4000.0, c.y - 4000.0, 8000.0, 8000.0),
        ),
    };
    #[cfg(target_os = "macos")]
    let c = c.to_physical::<f64>(sf);
    let (lw, lh) = ctx_size(&items);
    let (w, h) = (lw * sf, lh * sf);
    let pad = CTX_PAD * sf;
    let (mw, mh) = (w - pad * 2.0, h - pad * 2.0);
    // 小球在屏幕上的矩形（物理像素）：主窗口内容区的位置 + 页面量出来的球
    let ws = window.scale_factor().unwrap_or(sf);
    let inner = window
        .inner_position()
        .map(|p| (p.x as f64, p.y as f64))
        .ok();
    let (x, y, origin) = match (orb, inner) {
        (Some(o), Some((ix, iy))) => {
            let rect = (ix + o.l * ws, iy + o.t * ws, ix + o.r * ws, iy + o.b * ws);
            let (mx, my, fl, fu) = ctx_place((c.x, c.y), rect, mw, mh, 8.0 * sf, work);
            let origin = format!(
                "{} {}",
                if fl { "100%" } else { "0" },
                if fu { "100%" } else { "0" }
            );
            (mx - pad, my - pad, origin)
        }
        // 量不到小球：放在鼠标右下方
        _ => {
            let (x, y) = ctx_rect(c.x - pad, c.y - pad, w, h, work);
            (x, y, "0 0".to_string())
        }
    };
    let center_x = x + w / 2.0;
    let (left, w) = ctx_envelope(x, w, sf, work);
    let menu_left = CTX_PAD + (x - left) / sf;
    let x = left;
    let size = tauri::PhysicalSize::new(w.round() as u32, h.round() as u32);
    let pos = tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32);
    #[cfg(target_os = "macos")]
    let (size, pos) = (size.to_logical::<f64>(sf), pos.to_logical::<f64>(sf));
    let _ = menu.set_size(size);
    let _ = menu.set_position(pos);
    #[cfg(windows)]
    let bd = {
        let (bx, by) = ((x - mrect.0).round() as i32, (y - mrect.1).round() as i32);
        let (bw, bh) = (w.round() as u32, h.round() as u32);
        let (px, py) = ((x + w / 2.0) as i32, (y + h / 2.0) as i32);
        let (fx, fy) = (x.round() as i32, y.round() as i32);
        // 右键按下时已经开始截屏（ctx_prefetch）：用那张，省掉松手后再截的时间；没有或不合用再现截
        let pre = CTX_SHOT
            .lock()
            .unwrap()
            .take()
            .filter(|(at, _)| at.elapsed() < std::time::Duration::from_millis(1500));
        let wait = std::time::Duration::from_millis(240);
        let shot = tauri::async_runtime::spawn_blocking(move || {
            if let Some((_, rx)) = pre {
                if let Ok(Ok((ox, oy, img))) = rx.recv_timeout(wait) {
                    stash_menu_backdrop(ox, oy, img.clone());
                    if let Ok(url) = capture::blur_region(img, fx - ox, fy - oy, bw, bh) {
                        return Ok(url);
                    }
                }
            }
            capture::backdrop_at(px, py, bx, by, bw, bh)
        });
        match tokio::time::timeout(std::time::Duration::from_millis(250), shot).await {
            Ok(Ok(Ok(url))) => Some(url),
            _ => None,
        }
    };
    #[cfg(not(windows))]
    let bd = None;
    let hide_items = HIDE_ITEMS
        .into_iter()
        .map(|(id, label)| CtxItem {
            id,
            label,
            check: None,
            sep: false,
        })
        .collect();
    let _ = app.emit_to(
        "ctxmenu",
        "ctx:show",
        CtxShow {
            items,
            hide_items,
            menu_left,
            bd,
            origin,
        },
    );
    let _ = app.emit_to("main", "ctx", true);
    // 原型：菜单开着时眼睛瞥向菜单中心。换算成主窗口页面里的坐标交给小球
    if let Some((ix, iy)) = inner {
        let (gx, gy) = ((center_x - ix) / ws, (y + h / 2.0 - iy) / ws);
        let _ = app.emit_to("main", "ctx:glance", json!({ "x": gx, "y": gy }));
    }
    menu.show().map_err(|e| e.to_string())?;
    let _ = menu.set_focus();
    Ok(())
}

/// 右键按下时截好的整块屏幕（屏幕左上角 + 图），松手弹菜单时拿来做玻璃底图
#[cfg(windows)]
type CtxShot = (
    std::time::Instant,
    std::sync::mpsc::Receiver<Result<(i32, i32, image::DynamicImage), String>>,
);
#[cfg(windows)]
static CTX_SHOT: std::sync::Mutex<Option<CtxShot>> = std::sync::Mutex::new(None);

/// 菜单里点「技能」「设置」时要的整屏玻璃底图：菜单弹出后在后台用按下右键那一刻的截屏算好
/// （那时菜单还没出来，图里没有菜单），点下去就不用再截屏、模糊
#[cfg(windows)]
static MENU_BD: std::sync::Mutex<Option<(std::time::Instant, capture::ScreenBackdrop)>> =
    std::sync::Mutex::new(None);

#[cfg(windows)]
fn stash_menu_backdrop(ox: i32, oy: i32, img: image::DynamicImage) {
    *MENU_BD.lock().unwrap() = None;
    std::thread::spawn(move || {
        if let Ok(bd) = capture::screen_backdrop_of(ox, oy, img) {
            *MENU_BD.lock().unwrap() = Some((std::time::Instant::now(), bd));
        }
    });
}

/// 取走菜单算好的整屏底图（10 秒内的才用，旧了桌面可能已经变了）
#[cfg(windows)]
fn take_menu_backdrop() -> Option<capture::ScreenBackdrop> {
    MENU_BD
        .lock()
        .unwrap()
        .take()
        .filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(10))
        .map(|(_, bd)| bd)
}

/// 右键在小球上按下：菜单要等松手才弹，先在后台把鼠标所在的屏幕截下来备着（Windows 的玻璃底图），
/// 菜单就不用松手后再等截屏
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn ctx_prefetch(app: AppHandle) {
    #[cfg(windows)]
    {
        let Ok(c) = app.cursor_position() else {
            return;
        };
        let (px, py) = (c.x as i32, c.y as i32);
        let (tx, rx) = std::sync::mpsc::channel();
        *CTX_SHOT.lock().unwrap() = Some((std::time::Instant::now(), rx));
        std::thread::spawn(move || {
            let _ = tx.send(capture::monitor_shot_at(px, py));
        });
    }
    #[cfg(not(windows))]
    let _ = app;
}

fn hide_ctx_menu<R: Runtime>(app: &AppHandle<R>) {
    if let Some(m) = app.get_webview_window("ctxmenu") {
        if m.is_visible().unwrap_or(false) {
            let _ = m.hide();
        }
    }
}

/// 菜单里点了一项（或点别处、Esc 关掉时 id 为空）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn ctx_act(app: AppHandle, id: String) {
    // 「技能」：菜单留到技能库窗口显示出来再收（open_skills_window），照原型菜单收起和窗口淡入在同一刻，
    // 不先露出一段空桌面
    if id != "skills" {
        hide_ctx_menu(&app);
    }
    let _ = app.emit_to("main", "ctx", false);
    if !id.is_empty() {
        on_menu(&app, &id);
    }
    *app.state::<AppState>().menu_window.lock().unwrap() = None;
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn hide_ball(app: AppHandle, mode: Option<String>) -> Result<(), String> {
    let w = main_window(&app).ok_or("找不到小球窗口")?;
    if !ball_hide::start(&app, mode.as_deref().unwrap_or("hide_boot")) {
        return Err("未知的隐藏期限".into());
    }
    hide_win(&w);
    refresh_menus(&app);
    Ok(())
}

/// 小球眼睛跟随全局光标：on = 收起且没在拖动（这时才读光标），sleeping = 睡着了（只需要知道动没动，读得更慢）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn cursor_watch(on: bool, sleeping: bool, auto_sleep: Option<bool>) {
    crate::cursor::set(crate::cursor::Watch {
        on,
        sleeping,
        auto_sleep: auto_sleep.unwrap_or(false),
    });
}

/// 小窗回退也走 stage_hit：只把卡片上下的透明条让出去。
/// 逻辑像素的一段 → 窗口里的物理像素（往外取整，宁可多接一像素也不切掉卡片的边）
pub fn region_px(top: f64, bottom: f64, scale: f64) -> Option<(i32, i32)> {
    if bottom <= top {
        return None;
    }
    let s = if scale > 0.0 { scale } else { 1.0 };
    Some((
        (top * s).floor().max(0.0) as i32,
        (bottom * s).ceil() as i32,
    ))
}

#[cfg(test)]
mod ctx_tests {
    use super::*;
    #[test]
    fn hit_region_rounds_outward() {
        assert_eq!(region_px(0.0, 0.0, 1.5), None);
        assert_eq!(region_px(10.0, 5.0, 1.0), None);
        // 150%：10.3..200.1 逻辑像素 → 15..301 物理像素
        assert_eq!(region_px(10.3, 200.1, 1.5), Some((15, 301)));
        assert_eq!(region_px(-4.0, 96.0, 2.0), Some((0, 192)));
        assert_eq!(region_px(0.0, 96.0, 0.0), Some((0, 96)));
    }
    #[test]
    fn ctx_submenu_fits_at_either_edge() {
        let work = (-1920.0, 0.0, 1920.0, 1080.0);
        assert_eq!(ctx_envelope(-1920.0, 324.0, 1.5, work), (-1920.0, 594.0));
        assert_eq!(ctx_envelope(-324.0, 324.0, 1.5, work), (-594.0, 594.0));
        let narrow = (0.0, 0.0, 300.0, 768.0);
        assert_eq!(ctx_envelope(40.0, 216.0, 1.0, narrow), (0.0, 300.0));
    }
    #[test]
    fn ctx_menu_flips_near_edges() {
        let mon = (0.0, 0.0, 1920.0, 1080.0);
        assert_eq!(ctx_rect(100.0, 100.0, 216.0, 300.0, mon), (100.0, 100.0));
        assert_eq!(ctx_rect(1800.0, 100.0, 216.0, 300.0, mon), (1584.0, 100.0));
        assert_eq!(ctx_rect(100.0, 1000.0, 216.0, 300.0, mon), (100.0, 700.0));
        // 第二块屏幕在左边（负坐标）
        assert_eq!(
            ctx_rect(-50.0, 10.0, 216.0, 300.0, (-1920.0, 0.0, 1920.0, 1080.0)),
            (-266.0, 10.0)
        );
    }
    #[test]
    fn glass_window_moves_off_orb_like_prototype() {
        let work = (0.0, 0.0, 1024.0, 768.0);
        // 技能库 780×560 居中在 (122,104)
        let win = (122.0, 104.0, 780.0, 560.0);
        // 小球在右边压到了：往左挪，挪到窗口右边离球外扩 12 刚好不压
        let orb = (874.0, 322.0, 970.0, 418.0);
        assert_eq!(win_avoid(win, orb, 12.0, 16.0, work), -40.0);
        // 小球在中间偏左：往右挪，挪不开也只挪到离工作区右边 16
        let orb = (400.0, 322.0, 496.0, 418.0);
        assert_eq!(win_avoid(win, orb, 12.0, 16.0, work), 106.0);
        // 小球在左边：往右挪
        let orb = (60.0, 300.0, 132.0, 372.0);
        assert_eq!(win_avoid(win, orb, 12.0, 16.0, work), 22.0);
        // 不压：不动
        let orb = (930.0, 20.0, 1002.0, 92.0);
        assert_eq!(win_avoid(win, orb, 12.0, 16.0, work), 0.0);
    }
    #[test]
    fn ctx_menu_sits_beside_orb_like_prototype() {
        // 1024×768、无菜单栏；小球 (874,322)–(970,418)，鼠标在球心；菜单 200×517（14 项）
        let work = (0.0, 0.0, 1024.0, 768.0);
        let orb = (874.0, 322.0, 970.0, 418.0);
        // 球左边放得下：放左边，离球 8；下面放不下 → 往上翻，顶到工作区顶边 + 8
        assert_eq!(
            ctx_place((922.0, 370.0), orb, 200.0, 517.0, 8.0, work),
            (666.0, 8.0, true, true)
        );
        // 球在左边缘：放右边；下面放得下就对齐鼠标
        let orb = (10.0, 100.0, 106.0, 196.0);
        assert_eq!(
            ctx_place((58.0, 148.0), orb, 200.0, 300.0, 8.0, work),
            (114.0, 148.0, false, false)
        );
        // 窄屏左右都放不下：放到球的下方
        let narrow = (0.0, 0.0, 300.0, 768.0);
        let orb = (100.0, 50.0, 196.0, 146.0);
        assert_eq!(
            ctx_place((148.0, 98.0), orb, 200.0, 300.0, 8.0, narrow),
            (48.0, 154.0, false, false)
        );
    }
    #[test]
    fn ctx_menu_items_follow_prototype() {
        let ids = [
            "new_chat",
            "new_tmp",
            "history",
            "capture",
            "capture_window",
            "share",
            "skills",
            "routines",
            "settings",
            "sleep",
            "toggle_ball",
            "autostart",
            "quit",
        ];
        let src = include_str!("window.rs");
        let body =
            &src[src.find("fn ctx_items").unwrap()..src.find("/// 菜单窗口的逻辑大小").unwrap()];
        let mut at = 0;
        for id in ids {
            let i = body[at..]
                .find(&format!("\"{id}\""))
                .unwrap_or_else(|| panic!("缺 {id} 或顺序不对"));
            at += i + 1;
        }
        assert!(!body.contains("\"handoff\""));
    }
    #[test]
    fn ctx_menu_labels_and_actions_follow_orb_state() {
        // design-reference/index.html #menu、openMenu：动态项只换动作或文案，不挤掉录制用的序号。
        let items = ctx_items(false, false, false);
        let rows: Vec<_> = items.iter().map(|it| (it.id, it.label)).collect();
        assert_eq!(
            rows,
            [
                ("new_chat", "新对话"),
                ("new_tmp", "新临时对话"),
                ("history", "历史记录"),
                ("capture", "截屏提问"),
                ("capture_window", "发送当前窗口"),
                ("share", "共享屏幕"),
                ("skills", "技能"),
                ("routines", "定时任务"),
                ("settings", "设置"),
                ("sleep", "睡眠"),
                ("toggle_ball", "隐藏小球"),
                ("autostart", "开机启动"),
                ("quit", "退出"),
            ]
        );
        assert_eq!(items[11].check, Some(false));
        for (sharing, sleeping) in [(true, false), (false, true), (true, true)] {
            let menu = ctx_items(true, sharing, sleeping);
            assert_eq!(menu.len(), rows.len());
            for (i, it) in menu.iter().enumerate() {
                let expected = match i {
                    5 if sharing => ("share", "停止共享"),
                    9 if sleeping => ("wake", "唤醒"),
                    _ => rows[i],
                };
                assert_eq!((it.id, it.label), expected);
                assert_eq!(it.sep, i == 12);
                assert_eq!(it.check, (i == 11).then_some(true));
            }
        }
    }
    #[test]
    fn ctx_menu_size_matches_prototype() {
        let it = |sep| CtxItem {
            id: "a",
            label: "a",
            check: None,
            sep,
        };
        // 高：13 项×38 + 1 条分隔线×11 + 上下 6×2 + 四周 8×2 = 533；宽：200 + 8×2 = 216
        let items: Vec<_> = (0..13).map(|i| it(i == 12)).collect();
        let (w, h) = ctx_size(&items);
        assert_eq!((w, h), (216.0, 533.0));
        assert_eq!(
            ctx_rect(1000.0, 740.0, w, h, (0.0, 0.0, 1024.0, 768.0)),
            (784.0, 207.0)
        );
    }

    fn test_backdrop() -> capture::ScreenBackdrop {
        capture::ScreenBackdrop {
            url: "data:image/jpeg;base64,AA==".into(),
            x: 0,
            y: 0,
            w: 8,
            h: 8,
        }
    }

    #[test]
    fn pending_backdrop_wait_does_not_hold_a_mutex_guard() {
        fn assert_send<T: Send>(_: T) {}
        let slot = PendingBackdrop::new();
        assert_send(slot.take());
    }

    #[tokio::test]
    async fn pending_backdrop_waits_for_capture_and_takes_once() {
        let slot = PendingBackdrop::new();
        let tx = slot.begin();
        let bd = test_backdrop();
        let expected = bd.clone();
        let h = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(10));
            assert!(tx.send(Some(bd)).is_ok());
        });
        assert_eq!(slot.take().await, Some(Some(expected)));
        assert_eq!(slot.take().await, None);
        h.join().unwrap();
    }

    #[tokio::test]
    async fn pending_backdrop_failure_and_drop_return_none() {
        let slot = PendingBackdrop::new();
        let tx = slot.begin();
        tx.send(None).unwrap();
        assert_eq!(slot.take().await, Some(None));
        let tx = slot.begin();
        drop(tx);
        assert_eq!(slot.take().await, Some(None));
        assert_eq!(slot.take().await, None);
    }

    #[tokio::test]
    async fn pending_backdrop_clear_discards_previous_capture() {
        let slot = PendingBackdrop::new();
        let tx = slot.begin();
        slot.clear();
        assert!(tx.send(Some(test_backdrop())).is_err());
        assert_eq!(slot.take().await, None);
    }

    #[test]
    fn existing_settings_hidden_loading_is_not_shown_early() {
        assert!(!existing_settings_should_show(false, false));
        assert!(existing_settings_should_show(true, false));
        assert!(existing_settings_should_show(false, true));
        assert!(existing_settings_should_show(true, true));
    }
}

/// 按下小球：程序开始看光标，越过 4px 时发 orb-drag-start、从此跟着光标挪窗口，并把每一步的位移发给网页
/// （orb-drag 事件，见 orb_drag.rs）。x、y 是按下点在窗口里的位置（逻辑像素）。拿不到光标位置时报错，网页改用系统拖动。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn orb_drag_begin(
    window: WebviewWindow,
    state: State<'_, AppState>,
    x: f64,
    y: f64,
    small: u32,
) -> Result<(), String> {
    stage::begin_drag();
    state.orb_drag.begin(window, (x, y), small)
}

/// 松手（或转去长按说话）：停下跟随，等最后一步挪完再返回（网页随后吸边、记住位置）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn orb_drag_end(state: State<'_, AppState>) -> Result<u32, String> {
    Ok(state.orb_drag.end().await)
}

/// 收起时小球在窗口里的圆（圆心 cx、cy，半径 r，逻辑像素；r ≤ 0 表示展开了、不用看）。Windows 上程序据此直接读光标，进出小球时发 orb-hover，并记下按下的时刻（见 orb_drag.rs）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn orb_hover_watch(
    window: WebviewWindow,
    state: State<'_, AppState>,
    cx: f64,
    cy: f64,
    r: f64,
) -> Result<(), String> {
    state.orb_drag.watch(window, (cx, cy, r));
    Ok(())
}

#[cfg(test)]
mod skills_open_tests {
    use super::SkillsOpenRequest;

    #[test]
    fn fallback_requires_a_hidden_window_and_an_unclaimed_request() {
        let mut open = SkillsOpenRequest::default();
        assert!(!open.take()); // 仅预建隐藏时没有请求
        let request = open.begin();
        assert!(!open.needs_fallback(request, false));
        assert!(open.needs_fallback(request, true));
        assert!(open.take()); // 兜底判断不影响迟到的页面接单
        assert!(!open.take());
        assert!(!open.needs_fallback(request, true)); // 用户关掉已接单的窗口
    }

    #[test]
    fn stale_timer_cannot_show_a_new_request_early() {
        let mut open = SkillsOpenRequest::default();
        let old = open.begin();
        assert!(open.take());
        let new = open.begin();
        assert!(!open.needs_fallback(old, true));
        assert!(open.needs_fallback(new, true));
    }
}
