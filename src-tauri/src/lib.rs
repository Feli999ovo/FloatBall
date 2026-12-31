//! 悬浮球主程序：一个透明、无边框、置顶的小窗口。
//! 前端（src/）负责小球、胶囊输入框和对话卡片的样子；这里负责系统能力：
//! 托盘、右键菜单、全局快捷键、开机启动、模型调用、钥匙串、历史记录、截屏。

macro_rules! floatball_commands {
    ($collector:ident) => {
        $collector![
            commands::config::get_config,
            commands::config::save_model,
            commands::config::delete_model,
            commands::config::set_default_model,
            commands::config::save_prefs,
            commands::window::settings_backdrop,
            commands::window::settings_goto,
            commands::window::open_skills,
            commands::window::skills_backdrop,
            commands::window::skills_goto,
            commands::window::skills_take_open,
            commands::window::skill_try,
            commands::config::screens,
            commands::selection::sel_status,
            commands::selection::sel_place,
            commands::selection::sel_resize,
            commands::selection::sel_hide,
            commands::selection::sel_act,
            commands::selection::sel_copy,
            commands::selection::sel_replace,
            commands::selection::sel_undo_replace,
            commands::selection::sel_extend_undo,
            commands::selection::open_url,
            commands::selection::sel_open_privacy,
            commands::config::save_agent,
            commands::config::delete_agent,
            commands::config::save_skill,
            commands::config::delete_skill,
            commands::config::set_skill_agents,
            commands::config::skill_file_put,
            commands::config::save_limits,
            commands::config::save_memory_prefs,
            commands::config::save_handoff_prefs,
            commands::handoff::handoff_scan,
            commands::handoff::handoff_pick,
            commands::handoff::handoff_go,
            commands::routine::save_routine,
            commands::routine::approve_routine,
            commands::routine::delete_routine,
            commands::routine::routine_next,
            commands::routine::routine_done,
            commands::changes::undo_change,
            commands::changes::list_changes,
            commands::changes::trash_info,
            commands::changes::open_trash,
            commands::chat::answer_ask,
            commands::chat::save_perm,
            commands::config::list_models,
            commands::config::model_caps,
            commands::config::catalog_refresh,
            commands::voice::stt_begin,
            commands::voice::stt_cancel,
            commands::window::open_settings,
            commands::window::save_position,
            commands::window::orb_drag_begin,
            commands::window::orb_drag_end,
            commands::window::orb_hover_watch,
            commands::config::test_connection,
            commands::config::set_autostart,
            commands::chat::chat,
            commands::chat::cancel_chat,
            commands::history::history_append,
            commands::history::history_list,
            commands::history::history_load,
            commands::history::history_delete,
            commands::history::history_clear,
            commands::history::favorite_list,
            commands::history::favorite_add,
            commands::history::favorite_remove,
            commands::history::agent_memory_counts,
            commands::history::agent_memory_list,
            commands::history::agent_memory_delete,
            commands::history::forget_memory,
            commands::capture::capture_screen,
            commands::capture::capture_window,
            commands::capture::grab_start,
            commands::capture::grab_shown,
            commands::capture::grab_fly,
            commands::capture::grab_finish,
            commands::capture::grab_cancel,
            commands::capture::share_sources,
            commands::capture::capture_shared,
            commands::capture::share_probe,
            commands::capture::open_screen_privacy,
            commands::capture::backdrop,
            commands::capture::lens_backdrop,
            commands::capture::read_text_file,
            commands::window::show_context_menu,
            commands::window::ctx_act,
            commands::window::ctx_prefetch,
            commands::window::hide_ball,
            commands::capture::js_log,
            commands::voice::transcribe,
            commands::update::update_status,
            commands::update::update_check,
            commands::update::update_install,
            commands::update::save_update_prefs,
            commands::update::diag_export,
            commands::mcp::mcp_status,
            commands::mcp::save_mcp_server,
            commands::mcp::delete_mcp_server,
            commands::mcp::test_mcp_server,
            commands::wipe::wipe_prepare,
            commands::wipe::wipe_all_data,
            commands::wipe::wipe_local_cleared,
            commands::wipe::wipe_exit,
            commands::window::cursor_watch,
            stage::stage_host,
            stage::stage_hit,
            stage::stage_abort,
        ]
    };
}

mod agent;
mod applog;
mod ball_hide;
mod capture;
mod catalog;
mod changes;
mod commands;
mod config;
mod cursor;
mod diag;
mod error;
mod filedrop;
mod handoff;
mod llm;
mod mcp;
mod orb_drag;
mod routine;
mod selection;
mod stage;
mod store;
mod stt;
mod update;
mod wipe;

use catalog::Catalog;
use commands::capture::*;
use commands::chat::*;
use commands::config::*;
use commands::history::*;
use commands::routine::*;
use commands::selection::*;
use commands::window::*;
use config::{Config, Model};
use llm::ChatEvent;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, Runtime, State, WebviewWindow};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub struct AppState {
    cfg: Mutex<Config>,
    cfg_dir: PathBuf,
    /// 启动时读取 config.json 失败后的提示，界面取配置时展示给用户
    config_notice: Option<String>,
    shortcut_notice: bool,
    /// models.dev 的模型资料（查能力用）；联网时每天更新一次，存在 data_dir
    catalog: Mutex<Catalog>,
    catalog_busy: Mutex<bool>,
    data_dir: PathBuf,
    store: Mutex<Option<store::Store>>,
    chats: Mutex<HashMap<String, JoinHandle<()>>>,
    asks: Arc<agent::Asks>,
    changes: Arc<changes::Changes>,
    shortcuts: Mutex<config::RegisteredShortcuts>,
    menu_window: Mutex<Option<capture::WindowKey>>,
    current_window: Mutex<Option<capture::WindowKey>>,
    screen_capture: tokio::sync::Mutex<()>,
    /// 最近出现过划词的应用（设置页「添加应用」时给候选）
    sel_recent: Mutex<Vec<String>>,
    /// 设置窗口的玻璃底图：打开窗口之前截下整块屏幕、缩小模糊（见 open_settings_window）
    settings_bd: Mutex<Option<capture::ScreenBackdrop>>,
    /// 打开设置时直接去编辑哪个 Agent（对话里 Agent 弹卡的「更换」）
    settings_goto: Mutex<Option<String>>,
    /// 技能库窗口的玻璃底图、打开时要选中的技能（同设置窗口）
    skills_bd: Mutex<Option<capture::ScreenBackdrop>>,
    skills_goto: Mutex<Option<String>>,
    /// 等待页面接单的技能库打开请求（skills_take_open）
    skills_open: Mutex<commands::window::SkillsOpenRequest>,
    /// 用户拖进来的文件（canonical）：下一次提问时交给 Agent，读它们不用再问
    dropped: Mutex<Vec<PathBuf>>,
    /// MCP 服务器的连接（设置里的列表变了就 sync）
    mcp: Arc<mcp::Manager>,
    /// 由 cursor 采样线程消费的拖动和悬停输入
    orb_drag: Arc<orb_drag::OrbDrag>,
    /// 清除数据的二次确认口令和重试状态
    wipe_gate: Mutex<wipe::Gate>,
}

impl AppState {
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    pub(crate) fn note_app(&self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let mut r = self.sel_recent.lock().unwrap();
        r.retain(|a| a != name);
        r.insert(0, name.to_string());
        r.truncate(8);
    }
}

fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window("main")
}

/// 隐藏前记下位置，显示时放回去（有的窗口管理器重新显示时会把窗口挪到别处）
static LAST_POS: Mutex<Option<tauri::PhysicalPosition<i32>>> = Mutex::new(None);

fn hide_win<R: Runtime>(w: &WebviewWindow<R>) {
    if let Ok(p) = w.outer_position() {
        *LAST_POS.lock().unwrap() = Some(p);
    }
    let _ = w.hide();
    // 共享控制胶囊（sharecap 窗口）跟着小球一起藏：隐藏小球、截屏时让开
    if w.label() == "main" {
        if let Some(c) = w.app_handle().get_webview_window("sharecap") {
            let _ = c.hide();
        }
    }
}

fn show_win<R: Runtime>(w: &WebviewWindow<R>) {
    if w.label() == "main" && (stage::pending() || ball_hide::hidden()) {
        return;
    }
    let was_hidden = !w.is_visible().unwrap_or(true);
    let _ = w.show();
    if was_hidden {
        if let Some(p) = *LAST_POS.lock().unwrap() {
            let _ = w.set_position(p);
        }
    }
    // 小球回来了：还在共享的话，小球窗口会把胶囊也叫回来（app/sharecap.js 听 ball:shown）
    if w.label() == "main" {
        let _ = w.emit_to("main", "ball:shown", ());
    }
}

fn show_ball<R: Runtime>(app: &AppHandle<R>) -> bool {
    let recalled = ball_hide::clear(app);
    if let Some(w) = main_window(app) {
        show_win(&w);
    }
    if recalled {
        refresh_menus(app);
    }
    recalled
}

// ───────── 设置 ─────────

// ───────── 划词工具栏 ─────────

// ───────── 对话 ─────────

// ───────── 历史 ─────────

// ───────── 截屏与文件 ─────────

// ───────── 菜单、托盘、快捷键 ─────────

fn register_shortcuts<R: Runtime>(
    app: &AppHandle<R>,
    plan: &[(Shortcut, &'static str)],
) -> config::RegisteredShortcuts {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        return config::RegisteredShortcuts {
            warning: Some(format!("无法更新全局快捷键（{e}）")),
            ..Default::default()
        };
    }
    config::activate_shortcuts(plan, |key| gs.register(key).map_err(|e| e.to_string()))
}

/// 首次启动或上次的位置已经不在任何屏幕上（拔了外接屏）时，放到主屏右侧中间
fn initial_position<R: Runtime>(
    w: &WebviewWindow<R>,
    saved: Option<(f64, f64)>,
    orb_size: u32,
) -> Option<(LogicalPosition<f64>, f64)> {
    let monitors = w.available_monitors().unwrap_or_default();
    if let Some((x, y)) = saved {
        let on_screen = monitors.iter().find(|m| {
            let s = m.scale_factor();
            let p = m.position().to_logical::<f64>(s);
            let z = m.size().to_logical::<f64>(s);
            x >= p.x - 40.0 && x < p.x + z.width - 40.0 && y >= p.y && y < p.y + z.height - 40.0
        });
        if let Some(m) = on_screen {
            return Some((LogicalPosition::new(x, y), m.scale_factor()));
        }
    }
    let m = w.primary_monitor().ok()??;
    let s = m.scale_factor();
    let p = m.position().to_logical::<f64>(s);
    let z = m.size().to_logical::<f64>(s);
    Some((
        LogicalPosition::new(
            p.x + z.width - small_side(orb_size) - 24.0,
            p.y + z.height * 0.45,
        ),
        s,
    ))
}

/// 收起时窗口的边长：小球直径 + 两边各 12 的留白（和前端 state.js 的 SMALL 一致）
fn small_side(orb_size: u32) -> f64 {
    orb_size as f64 + 24.0
}

#[test]
fn main_starts_hidden_for_pre_show_sizing() {
    let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let main = conf["app"]["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["label"] == "main")
        .unwrap();
    assert_eq!(main["visible"], false);
    assert_eq!(small_side(56), 80.0);
    assert_eq!(small_side(72), 96.0);
    assert_eq!(small_side(96), 120.0);
}

fn set_small_size<R: Runtime>(w: &WebviewWindow<R>, orb_size: u32) {
    let s = small_side(orb_size);
    // 最小尺寸取设置里能选的最小的球（56），换小球时窗口还能缩
    let m = small_side(56);
    let _ = w.set_min_size(Some(tauri::LogicalSize::new(m, m)));
    let _ = w.set_size(tauri::LogicalSize::new(s, s));
}

fn fit_small<R: Runtime>(w: &WebviewWindow<R>, orb_size: u32) {
    set_small_size(w, orb_size);
    let s = small_side(orb_size);
    match (w.outer_size(), w.scale_factor()) {
        (Ok(z), Ok(k)) => log::info!(
            "启动窗口 {:.0}×{:.0}（应为 {s:.0}×{s:.0}）",
            z.width as f64 / k,
            z.height as f64 / k
        ),
        _ => log::warn!("启动窗口：读不到尺寸"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    use tauri::generate_handler;
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            show_ball(app);
            if args.iter().any(|a| a == "--settings") {
                open_settings_window(app);
            } else {
                let _ = app.emit_to("main", "menu", "open".to_string());
            }
        }))
        // 自动更新：只在设置「通用」页点了「立即更新」才下载安装（update.rs）
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, sc, ev| {
                    let Some(st) = app.try_state::<AppState>() else {
                        return;
                    };
                    let act = st
                        .shortcuts
                        .lock()
                        .unwrap()
                        .active
                        .iter()
                        .find(|(s, _)| s == sc)
                        .map(|(_, a)| *a);
                    // 按住说话：按下开始、松开结束
                    if act == Some("talk") {
                        let down = ev.state() == ShortcutState::Pressed;
                        if down {
                            show_ball(app);
                        }
                        let _ = app.emit_to("main", "voice:key", down);
                        return;
                    }
                    if act == Some("feed") {
                        if ev.state() == ShortcutState::Released {
                            let app = app.clone();
                            let settings = st.cfg.lock().unwrap().sel.clone();
                            tauri::async_runtime::spawn_blocking(move || {
                                let result = selection::feed(&settings);
                                show_ball(&app);
                                let _ = app.emit_to("main", "sel:feed", result);
                            });
                        }
                        return;
                    }
                    if ev.state() != ShortcutState::Pressed {
                        return;
                    }
                    if let Some(act) = act {
                        if act == "capture_window" {
                            let key = capture::foreground_window();
                            *st.current_window.lock().unwrap() = key;
                        }
                        if show_ball(app) && act == "toggle" {
                            return; // 隐藏时第一次按唤起键只叫回小球（原型 hzShow）
                        }
                        let _ = app.emit_to("main", "menu", act.to_string());
                    }
                })
                .build(),
        )
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            match app.path().app_log_dir() {
                Ok(d) => applog::init(&d),
                Err(e) => eprintln!("拿不到日志目录：{e}"),
            }
            let cfg_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            log::info!("数据目录 {}", data_dir.display());
            let loaded = Config::load_report(&cfg_dir);
            let cfg = loaded.config;
            let config_notice = loaded.issue.as_ref().map(|issue| {
                issue.log_error();
                issue.notice()
            });
            log::info!("配置目录 {}，划词 {}", cfg_dir.display(), cfg.sel.on);
            let mcp = mcp::Manager::new(mcp::Timeouts::default());
            {
                let h = app.handle().clone();
                mcp.on_change(move || {
                    let _ = h.emit_to("settings", "mcp", ());
                });
                let (m, servers) = (mcp.clone(), cfg.mcp.clone());
                tauri::async_runtime::spawn(async move { m.sync(&servers) });
            }
            let store = store::Store::open(&data_dir)
                .map_err(|e| log::error!("history db: {e}"))
                .ok();
            // 改动清单存在同一个 history.db 里（Store 打开时已经迁移好表结构）；打不开也照常启动
            let changes = changes::Changes::open(&data_dir.join("history.db"), &data_dir);
            changes.prune(std::time::SystemTime::now());
            changes::prune_dirs(&data_dir.join("改动备份"), std::time::SystemTime::now());
            let shortcuts = match cfg.shortcut_plan() {
                Ok(plan) => register_shortcuts(app.handle(), &plan),
                Err(e) => config::RegisteredShortcuts {
                    warning: Some(e),
                    ..Default::default()
                },
            };
            if let Some(warning) = &shortcuts.warning {
                log::warn!("[快捷键] {warning}");
            }
            let shortcut_notice = loaded.issue.is_none() && config::mark_shortcut_notice(&cfg_dir);
            app.manage(AppState {
                cfg: Mutex::new(cfg.clone()),
                cfg_dir,
                config_notice,
                shortcut_notice,
                catalog: Mutex::new(Catalog::load(&data_dir)),
                catalog_busy: Mutex::new(false),
                data_dir: data_dir.clone(),
                store: Mutex::new(store),
                chats: Mutex::new(HashMap::new()),
                asks: Arc::new(agent::Asks::default()),
                changes: Arc::new(changes),
                shortcuts: Mutex::new(shortcuts),
                menu_window: Mutex::new(None),
                current_window: Mutex::new(None),
                screen_capture: tokio::sync::Mutex::new(()),
                sel_recent: Mutex::new(vec![]),
                settings_bd: Mutex::new(None),
                settings_goto: Mutex::new(None),
                skills_bd: Mutex::new(None),
                skills_goto: Mutex::new(None),
                skills_open: Mutex::default(),
                dropped: Mutex::new(vec![]),
                mcp,
                orb_drag: Arc::default(),
                wipe_gate: Mutex::new(wipe::Gate::default()),
            });
            #[cfg(windows)]
            capture::watch_foreground();
            let handle = app.handle().clone();
            ball_hide::load(&handle);
            refresh_catalog(&handle, false);
            selection::spawn(handle.clone());
            spawn_routines(handle.clone());
            app.manage(update::Updates::default());
            update::spawn(handle.clone(), |app| {
                !wipe::is_wiping() && app.state::<AppState>().cfg.lock().unwrap().update_check
            });

            // 托盘 / 菜单栏图标
            #[cfg(target_os = "macos")]
            let (tray_png, template) = (&include_bytes!("../icons/tray-template.png")[..], true);
            #[cfg(not(target_os = "macos"))]
            let (tray_png, template) = (&include_bytes!("../icons/tray.png")[..], false);
            TrayIconBuilder::with_id("main")
                .icon(tauri::image::Image::from_bytes(tray_png)?)
                .icon_as_template(template)
                .tooltip("悬浮球")
                .menu(&build_tray_menu(&handle)?)
                .show_menu_on_left_click(true)
                .build(app)?;
            app.on_menu_event(|app, ev| on_menu(app, ev.id().as_ref()));

            if let Some(w) = app.get_webview_window("main") {
                // Windows：窗口在 setup 时已建好（首次显示前 hwnd 就可用），先挂主窗消息过滤，
                // 再进入定位/首次显示或舞台准备，避免首次显示路径先触发系统重绘。
                #[cfg(windows)]
                install_main_window_filter(&w);
                let initial = initial_position(&w, cfg.position, cfg.orb_size);
                if !initial.is_some_and(|(p, s)| stage::prepare(&w, cfg.orb_size, p, s)) {
                    if let Some((p, _)) = initial {
                        let _ = w.set_position(p);
                    }
                    if !ball_hide::hidden() {
                        // Windows 建窗时可能把 120×120 抬到 136×120。定位后、首次可见前
                        // 先解除最小宽度限制并按实际球径缩回，避免右侧透明条挡点击。
                        #[cfg(windows)]
                        set_small_size(&w, cfg.orb_size);
                        w.show()?;
                    }
                    // 显示后仍兜底；隐藏启动时也要为之后的唤起设好尺寸。
                    fit_small(&w, cfg.orb_size);
                }
                // Windows：拖文件到小球上要自己挂 OLE 拖放（见 filedrop.rs）
                #[cfg(windows)]
                filedrop::watch(&w);
            }
            cursor::spawn(handle.clone());
            commands::window::prewarm_skills_window(&handle);
            // 命令行带 --settings：启动后直接打开设置窗口
            if std::env::args().any(|a| a == "--settings") {
                open_settings_window(&handle);
            }
            Ok(())
        })
        .on_window_event(|win, event| {
            if win.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::Destroyed | tauri::WindowEvent::Focused(false) => {
                    let destroyed = matches!(event, tauri::WindowEvent::Destroyed);
                    if let Some(state) = win.try_state::<AppState>() {
                        state.orb_drag.cancel(destroyed);
                    }
                    if destroyed {
                        stage::destroy();
                        cursor::set(cursor::Watch::default());
                        cursor::invalidate();
                    }
                }
                tauri::WindowEvent::ScaleFactorChanged { .. } => cursor::invalidate(),
                tauri::WindowEvent::Focused(true) => cursor::wake(),
                _ => {}
            }
        })
        .invoke_handler(floatball_commands!(generate_handler))
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, ev| {
            // 退出时结束 MCP 子进程（Windows 上还有 Job Object 兜底）
            if let tauri::RunEvent::Exit = ev {
                cursor::shutdown();
                let m = app.state::<AppState>().mcp.clone();
                let _ =
                    tauri::async_runtime::block_on(m.shutdown(std::time::Duration::from_secs(3)));
            }
        });
}

#[cfg(feature = "gen-ipc")]
pub fn export_ipc(path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    use tauri_specta::{collect_commands, Builder};
    Builder::<tauri::Wry>::new()
        .commands(floatball_commands!(collect_commands))
        .typ::<commands::window::CtxShow>()
        .typ::<selection::Picked>()
        .typ::<routine::Routine>()
        // The existing webview interface decodes JSON integers as JavaScript numbers.
        .dangerously_cast_bigints_to_number()
        .export(specta_typescript::Typescript::default(), path)?;
    Ok(())
}

// Windows：只过滤无装饰的小球主窗的消息，不影响独立窗口。
// 唤起 / 收起快捷键带 Alt（默认 Alt+Space）：RegisterHotKey 吃掉了空格，松开 Alt 时系统当成单按了一下 Alt，
// 给有焦点的窗口发 WM_SYSCOMMAND / SC_KEYMENU，DefWindowProc 进菜单的模态循环（小球没有菜单栏，看不见）。
// 这个循环是在 WebView2 转交按键的回调里开的，WebView2 的事件不重入，网页发来的程序调用全部排着不处理，
// 直到下一次按键或点击 —— 真机审计 s15b（确认卡有焦点时 Alt+Space 收起）：形变放完了，挪窗口、换回小球大小的调用一直不返回，
// 窗口停在 364×414。小球窗口没有系统菜单可用，这里直接把 SC_KEYMENU 吞掉（Alt+F4 等别的系统命令照旧）。
#[cfg(windows)]
fn install_main_window_filter(w: &tauri::WebviewWindow) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SC_KEYMENU, WM_NCACTIVATE, WM_SYSCOMMAND};
    unsafe extern "system" fn sub(
        h: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_SYSCOMMAND && (wp & 0xFFF0) == SC_KEYMENU as usize {
            return 0;
        }
        // s28：任务卡切到技能库时，失焦重绘会在无装饰的主窗上露出原生标题栏。
        // WM_NCACTIVATE 的 lParam = -1 只禁止 DefWindowProc 重绘非客户区；仍透传消息和返回值。
        let lp = if msg == WM_NCACTIVATE && wp == 0 {
            -1
        } else {
            lp
        };
        unsafe { DefSubclassProc(h, msg, wp, lp) }
    }
    let Ok(h) = w.hwnd() else { return };
    if unsafe { SetWindowSubclass(h.0 as HWND, Some(sub), 0xA17, 0) } == 0 {
        log::warn!("小球主窗挂不上窗口消息过滤");
    }
}
