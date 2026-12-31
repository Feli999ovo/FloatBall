use crate::*;

/// 给界面看的设置：config.json 里的内容，加上每个模型有没有存 Key、默认模型能不能用。Key 本身不给界面。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn get_config(app: AppHandle, state: State<'_, AppState>) -> Value {
    let cfg = state.cfg.lock().unwrap().clone();
    let has_key = |id: u32| config::get_api_key(id).is_some();
    let catalog = state.catalog.lock().unwrap();
    let mut v = serde_json::to_value(&cfg).unwrap_or_default();
    for m in v["models"].as_array_mut().into_iter().flatten() {
        let id = m["id"].as_u64().unwrap_or(0) as u32;
        m["has_key"] = json!(has_key(id));
        let base = m["base_url"].as_str().unwrap_or("");
        let model = m["model"].as_str().unwrap_or("");
        let provider = m["provider"].as_str().unwrap_or("");
        if let Some((input, output)) = catalog.price(base, model, provider) {
            m["input_cost"] = json!(input);
            m["output_cost"] = json!(output);
        }
    }
    drop(catalog);
    v["ready"] = json!(cfg.current().is_some_and(|m| m.no_key || has_key(m.id)));
    v["lead_vision"] = json!(cfg.effective_model_for(cfg.lead()).map(|m| m.vision));
    v["autostart"] = json!(app.autolaunch().is_enabled().unwrap_or(false));
    v["platform"] = json!(std::env::consts::OS);
    // fx：系统自带的毛玻璃（只有 macOS 用；Windows 的亚克力在 Server、远程桌面、省电模式下会变成一块灰，改用和卡片同一种截图玻璃）
    v["fx"] = json!(cfg!(target_os = "macos") && system_glass());
    v["catalog_date"] = json!(state.catalog.lock().unwrap().fetched.clone());
    // MCP 的环境变量和请求头值是密钥：界面只拿到名字
    v["mcp"] = json!(cfg
        .mcp
        .iter()
        .map(config::McpServer::masked)
        .collect::<Vec<_>>());
    if let Some(notice) = &state.config_notice {
        v["config_notice"] = json!(notice);
    }
    v["shortcut_notice"] = json!(state.shortcut_notice);
    let shortcuts = state.shortcuts.lock().unwrap();
    if shortcuts.toggle_fallback {
        v["shortcut_fallback"] = json!(config::TOGGLE_FALLBACK);
    }
    if let Some(warning) = &shortcuts.warning {
        v["shortcut_warning"] = json!(warning);
    }
    v
}

/// 系统毛玻璃能不能用：macOS 总能；Windows 要看「设置 → 个性化 → 颜色 → 透明效果」，关掉时亚克力会变成一块灰，
/// 这时设置窗口不铺亚克力，改用不透明的墨色底（settings.css 的 body:not(.fx)）。Linux 没有。
pub(crate) fn system_glass() -> bool {
    #[cfg(target_os = "macos")]
    {
        true
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
        };
        let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
            .encode_utf16()
            .collect();
        let name: Vec<u16> = "EnableTransparency\0".encode_utf16().collect();
        let mut v: u32 = 1;
        let mut n = std::mem::size_of::<u32>() as u32;
        // 读不到（老系统没有这个值）就当开着，和系统默认一致
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                &mut v as *mut u32 as *mut _,
                &mut n,
            )
        };
        r != 0 || v != 0
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        false
    }
}

/// 存盘，并告诉小球窗口设置变了
pub(crate) fn commit(app: &AppHandle, state: &AppState, next: Config) -> Result<(), String> {
    commit_with(app, state, next, || ())
}

fn commit_with<T>(
    app: &AppHandle,
    state: &AppState,
    mut next: Config,
    after_save: impl FnOnce() -> T,
) -> Result<T, String> {
    let mut cfg = state.cfg.lock().unwrap();
    // 定时任务和批准只由 commands/routine.rs 在同一把锁内更新；其他设置的旧快照不能覆盖它们。
    next.routines = cfg.routines.clone();
    next.save(&state.cfg_dir)?;
    let out = after_save();
    let mcp = (cfg.mcp != next.mcp).then(|| (state.mcp.clone(), next.mcp.clone()));
    *cfg = next;
    drop(cfg);
    if let Some((m, servers)) = mcp {
        tauri::async_runtime::spawn(async move { m.sync(&servers) });
    }
    selection::wake();
    let _ = app.emit_to("main", "config", ());
    let _ = app.emit_to("selbar", "config", ()); // 划词工具栏缓存着配置（弹出时不再现取，省一次往返）
    Ok(out)
}

/// 新增或修改模型库里的一个模型。api_key：None 表示不改；Some("") 表示删除。返回模型的编号。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model: Model,
    api_key: Option<String>,
) -> Result<u32, String> {
    let mut next = state.cfg.lock().unwrap().clone();
    let (id, new) = next.upsert(model)?;
    // 新模型用的可能是以前删掉的那个编号：先把那个编号下的 Key 清掉，不能让它接着用别的模型的 Key
    if new {
        config::set_api_key(id, "")?;
    }
    if let Some(k) = api_key {
        config::set_api_key(id, k.trim())?;
    }
    commit(&app, &state, next)?;
    Ok(id)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn delete_model(app: AppHandle, state: State<'_, AppState>, id: u32) -> Result<(), String> {
    let mut next = state.cfg.lock().unwrap().clone();
    next.remove(id);
    commit(&app, &state, next)?;
    config::set_api_key(id, "")
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn set_default_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: u32,
) -> Result<(), String> {
    let mut next = state.cfg.lock().unwrap().clone();
    if !next.models.iter().any(|m| m.id == id) {
        return Err("这个模型已经不在了".into());
    }
    next.default_model = id;
    commit(&app, &state, next)
}

/// 查模型能力（models.dev 资料）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn model_caps(
    state: State<'_, AppState>,
    provider: String,
    base_url: String,
    model: String,
) -> catalog::Caps {
    state
        .catalog
        .lock()
        .unwrap()
        .lookup(&provider, &base_url, &model)
}

/// 联网时更新模型资料：用户在设置里打开了才更新，每天最多一次，失败就继续用旧的
pub(crate) fn refresh_catalog(app: &AppHandle, force: bool) {
    let st = app.state::<AppState>();
    if !st.cfg.lock().unwrap().catalog_auto {
        return;
    }
    if !force && !Catalog::stale(&st.data_dir) {
        return;
    }
    {
        let mut busy = st.catalog_busy.lock().unwrap();
        if *busy {
            return;
        }
        *busy = true;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let today = today();
        let res = Catalog::fetch(&today).await;
        let st = app.state::<AppState>();
        match res {
            Ok(c) => {
                if let Err(e) = c.save(&st.data_dir) {
                    log::warn!("模型资料保存失败：{e}");
                }
                *st.catalog.lock().unwrap() = c;
                let _ = app.emit("catalog-updated", today);
            }
            Err(e) => log::info!("模型资料没更新（继续用旧的）：{e}"),
        }
        *st.catalog_busy.lock().unwrap() = false;
    });
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn catalog_refresh(app: AppHandle) {
    refresh_catalog(&app, false);
}

/// 今天的日期（UTC，YYYY-MM-DD），只用来标记资料版本
pub(crate) fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86400)
        .unwrap_or(0) as i64;
    // 公历换算（Howard Hinnant 算法）
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Deserialize)]
pub(crate) struct Prefs {
    shortcut: String,
    capture_shortcut: String,
    win_shortcut: Option<String>,
    share_shortcut: Option<String>,
    feed_shortcut: Option<String>,
    usd_cny: Option<f64>,
    #[serde(default)]
    new_shortcut: Option<String>,
    #[serde(default)]
    tasks_shortcut: Option<String>,
    orb_size: u32,
    glass: u8,
    eye: String,
    #[serde(default)]
    idle_ms: Option<u64>,
    #[serde(default)]
    follow_system: Option<bool>,
    #[serde(default)]
    auto_dock: Option<bool>,
    #[serde(default)]
    calm: Option<bool>,
    #[serde(default)]
    hover: Option<config::Hover>,
    #[serde(default)]
    screen: Option<String>,
    #[serde(default)]
    screen_slide: Option<bool>,
    #[serde(default)]
    catalog_auto: Option<bool>,
    #[serde(default)]
    sel: Option<config::Sel>,
    #[serde(default)]
    voice: Option<config::Voice>,
    #[serde(default)]
    talk_shortcut: Option<String>,
}

/// 多显示器：鼠标位置和所有屏幕（都是物理像素），给小球判断该待在哪块屏幕
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Serialize)]
pub(crate) struct Screen {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    scale: f64,
    primary: bool,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Serialize)]
pub(crate) struct Screens {
    cursor: Option<(f64, f64)>,
    list: Vec<Screen>,
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn screens(app: AppHandle) -> Screens {
    let prim = app.primary_monitor().ok().flatten().map(|m| *m.position());
    let list = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let (p, z) = (m.position(), m.size());
            Screen {
                x: p.x,
                y: p.y,
                w: z.width,
                h: z.height,
                scale: m.scale_factor(),
                primary: prim == Some(*p),
            }
        })
        .collect();
    Screens {
        cursor: app.cursor_position().ok().map(|c| (c.x, c.y)),
        list,
    }
}

/// 模型以外的设置。返回 Some(提示)：已经保存，但有快捷键被别的程序占用了
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_prefs(
    app: AppHandle,
    state: State<'_, AppState>,
    prefs: Prefs,
) -> Result<Option<String>, String> {
    let mut next = state.cfg.lock().unwrap().clone();
    next.shortcut = prefs.shortcut.trim().to_string();
    next.capture_shortcut = prefs.capture_shortcut.trim().to_string();
    if let Some(v) = prefs.win_shortcut {
        next.win_shortcut = v.trim().to_string();
    }
    if let Some(v) = prefs.share_shortcut {
        next.share_shortcut = v.trim().to_string();
    }
    if let Some(v) = prefs.feed_shortcut {
        next.feed_shortcut = v.trim().to_string();
    }
    if let Some(v) = prefs
        .usd_cny
        .filter(|v| v.is_finite() && *v > 0.0 && *v <= 1000.0)
    {
        next.usd_cny = v;
    }
    if let Some(v) = prefs.new_shortcut {
        next.new_shortcut = v.trim().to_string();
    }
    if let Some(v) = prefs.tasks_shortcut {
        next.tasks_shortcut = v.trim().to_string();
    }
    next.orb_size = prefs.orb_size.clamp(56, 96);
    next.glass = prefs.glass.min(60);
    if prefs.eye.len() == 7
        && prefs.eye.starts_with('#')
        && prefs.eye[1..].chars().all(|c| c.is_ascii_hexdigit())
    {
        next.eye = prefs.eye;
    }
    if let Some(v) = prefs.idle_ms {
        next.idle_ms = v.min(24 * 3600 * 1000);
    }
    if let Some(v) = prefs.follow_system {
        next.follow_system = v;
    }
    if let Some(v) = prefs.auto_dock {
        next.auto_dock = v;
    }
    if let Some(v) = prefs.calm {
        next.calm = v;
    }
    if let Some(v) = prefs.hover {
        next.hover = v.normalized();
    }
    if let Some(v) = prefs.sel {
        next.sel = v.normalized();
    }
    if let Some(v) = prefs.voice {
        next.voice = v.normalized();
    }
    if let Some(v) = prefs.talk_shortcut {
        next.talk_shortcut = v.trim().to_string();
    }
    if let Some(v) = prefs.screen {
        if matches!(v.as_str(), "mouse" | "main" | "last") {
            next.screen = v;
        }
    }
    if let Some(v) = prefs.screen_slide {
        next.screen_slide = v;
    }
    let turned_on = prefs.catalog_auto == Some(true) && !next.catalog_auto;
    if let Some(v) = prefs.catalog_auto {
        next.catalog_auto = v;
    }
    let plan = next.shortcut_plan()?;
    // 存盘失败时保留原来的注册；占用只影响实际注册，不改用户写下的快捷键。
    let busy = commit_with(&app, &state, next, || {
        let shortcuts = register_shortcuts(&app, &plan);
        let busy = shortcuts.warning.clone();
        *state.shortcuts.lock().unwrap() = shortcuts;
        busy
    })?;
    if turned_on {
        refresh_catalog(&app, false);
    }
    Ok(busy)
}

/// 新建或修改一个 Agent，返回它的 id
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_agent(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: config::Agent,
) -> Result<String, String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    let id = next.upsert_agent(agent)?;
    next.save(&state.cfg_dir)?;
    *cfg = next;
    drop(cfg);
    selection::wake();
    let _ = app.emit_to("main", "config", ());
    let _ = app.emit_to("selbar", "config", ()); // 划词工具栏缓存着配置（弹出时不再现取，省一次往返）
    Ok(id)
}

/// 新建或修改一个技能（对话里「存为技能」、技能库），返回它的 id
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    skill: config::Skill,
) -> Result<String, String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    let id = next.save_skill(skill)?;
    next.save(&state.cfg_dir)?;
    *cfg = next;
    let keep = skill_file_keys(&cfg);
    drop(cfg);
    sweep_skill_files(&state.data_dir, &keep);
    let _ = app.emit("skills:changed", ());
    Ok(id)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn delete_skill(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    next.remove_skill(&id);
    next.save(&state.cfg_dir)?;
    *cfg = next;
    let keep = skill_file_keys(&cfg);
    drop(cfg);
    sweep_skill_files(&state.data_dir, &keep);
    let _ = app.emit("skills:changed", ());
    Ok(())
}

/// 技能库「谁能用」：哪些 Agent 会这个技能（改的是各个 Agent 的「会的技能」）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn set_skill_agents(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    agents: Vec<String>,
) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    next.set_skill_agents(&id, &agents)?;
    next.save(&state.cfg_dir)?;
    *cfg = next;
    drop(cfg);
    let _ = app.emit("skills:changed", ());
    Ok(())
}

/// 技能的附带文件放在数据目录的「技能文件」下，每个文件一个子目录
pub(crate) fn skill_files_dir(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join("技能文件")
}

const SKILL_FILE_MAX: usize = 2 * 1024 * 1024;

/// 技能库「+ 添加文件」/「导入」：界面读出文件内容（base64）交过来，复制一份进技能文件目录。
/// 还没保存的技能也先放进去；保存或删除技能时，没被任何技能用到的会被清掉
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn skill_file_put(
    state: State<'_, AppState>,
    name: String,
    data: String,
) -> Result<config::SkillFile, String> {
    use base64::Engine;
    let name: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control() && *c != ':')
        .take(80)
        .collect();
    if name.is_empty() || name == "." || name == ".." {
        return Err("文件名不能为空".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.as_bytes())
        .map_err(|_| "文件读不出来".to_string())?;
    if bytes.len() > SKILL_FILE_MAX {
        return Err("附带文件最大 2 MB".into());
    }
    let dir = uuid::Uuid::new_v4().simple().to_string();
    let key = format!("{dir}/{name}");
    if !config::skill_file_key_ok(&key) {
        return Err("文件名不能用".into());
    }
    let folder = skill_files_dir(&state.data_dir).join(&dir);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    std::fs::write(folder.join(&name), &bytes).map_err(|e| e.to_string())?;
    Ok(config::SkillFile {
        kind: skill_file_kind(&name).into(),
        key,
        name,
        size: bytes.len() as u32,
    })
}

/// 脚本按扩展名认；名字里有「模板 / template」算模板；其余算示例
pub(crate) fn skill_file_kind(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or_default();
    if lower.contains('.')
        && matches!(
            ext,
            "py" | "sh" | "js" | "mjs" | "ts" | "ps1" | "bat" | "cmd" | "rb" | "pl" | "applescript"
        )
    {
        "script"
    } else if lower.contains("模板") || lower.contains("template") || lower.contains("tpl") {
        "tpl"
    } else {
        "ex"
    }
}

fn skill_file_keys(cfg: &Config) -> std::collections::HashSet<String> {
    cfg.skills
        .iter()
        .flat_map(|s| {
            s.files
                .iter()
                .map(|f| f.key.split('/').next().unwrap_or_default().to_string())
        })
        .collect()
}

/// 清掉没有技能用到、而且放了超过一小时的附带文件（一小时内的可能是还没保存的草稿）
fn sweep_skill_files(data_dir: &std::path::Path, keep: &std::collections::HashSet<String>) {
    let Ok(rd) = std::fs::read_dir(skill_files_dir(data_dir)) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if keep.contains(&name) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d.as_secs() > 3600);
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn delete_agent(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap();
    // 与 AppMemory::add 一样先锁配置再锁数据库，删除期间不能再写入这个 Agent 的记忆。
    remove_agent_with_memory(
        &mut cfg,
        &state.cfg_dir,
        state.store.lock().unwrap().as_ref(),
        &id,
    )?;
    drop(cfg);
    selection::wake();
    let _ = app.emit_to("main", "config", ());
    let _ = app.emit_to("selbar", "config", ()); // 划词工具栏缓存着配置（弹出时不再现取，省一次往返）
    let _ = app.emit("memory:changed", id);
    Ok(())
}

fn remove_agent_with_memory(
    cfg: &mut Config,
    dir: &std::path::Path,
    store: Option<&store::Store>,
    id: &str,
) -> Result<(), String> {
    let mut next = cfg.clone();
    next.remove_agent(id)?;
    next.ensure_save_allowed()?;
    let tx = store
        .ok_or("历史记录数据库打不开，未删除 Agent，请重试")?
        .stage_memory_deletion(id)
        .map_err(|e| format!("清理记忆失败，未删除 Agent，请重试：{e}"))?;
    // 写盘失败时丢弃事务，原记忆仍在。
    next.save(dir)
        .map_err(|e| format!("保存设置失败，未删除 Agent，请重试：{e}"))?;
    if let Err(e) = tx.commit() {
        // SQLite 在提交时也可能失败。保留内存中的原 Agent 供重试，并补偿已落盘的设置。
        if let Err(restore) = cfg.save(dir) {
            return Err(format!(
                "提交记忆清理失败（{e}），恢复原设置也失败（{restore}），请在退出前重试删除"
            ));
        }
        return Err(format!("提交记忆清理失败，已恢复原设置，请重试：{e}"));
    }
    *cfg = next;
    Ok(())
}

#[cfg(test)]
#[test]
fn agent_removal_blocked_or_failed_save_keeps_agent_and_memory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let store = store::Store::from_conn(db).unwrap();
    let row = store.remember("research", "原记忆").unwrap();
    // 目录占住 config.json，读取和备份均失败，得到禁止保存的配置。
    std::fs::create_dir(Config::path(dir)).unwrap();
    let mut blocked = Config::load(dir);
    let err = remove_agent_with_memory(&mut blocked, dir, Some(&store), "research").unwrap_err();
    assert!(err.contains("禁止保存"));
    assert!(blocked.agents.iter().any(|a| a.id == "research"));
    assert!(Config::path(dir).is_dir());

    // 用普通文件占住设置目录，让真正的 save 在事务开始后失败。
    let file = dir.join("not-a-dir");
    std::fs::write(&file, b"keep").unwrap();
    let mut cfg = Config::default();
    let err = remove_agent_with_memory(&mut cfg, &file, Some(&store), "research").unwrap_err();
    assert!(err.contains("保存设置失败"));
    assert_eq!(std::fs::read(&file).unwrap().as_slice(), b"keep");
    assert_eq!(cfg, Config::default());
    assert_eq!(store.memory("research", 1).unwrap()[0].id, row);
}

#[cfg(test)]
#[test]
fn agent_removal_sqlite_failures_allow_retry_and_only_remove_target_memory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut cfg = Config::default();
    cfg.save(dir).unwrap();
    let before = std::fs::read(Config::path(dir)).unwrap();
    let old = cfg
        .agents
        .iter()
        .find(|a| a.id == "research")
        .unwrap()
        .clone();
    let store = store::Store::open(dir).unwrap();
    let row = store.remember("research", "原记忆").unwrap();
    let other = store.remember("lead", "主控记忆").unwrap();
    let db = rusqlite::Connection::open(dir.join("history.db")).unwrap();
    assert!(remove_agent_with_memory(&mut cfg, dir, Some(&store), "lead").is_err());
    assert!(remove_agent_with_memory(&mut cfg, dir, None, "research").is_err());
    // 分别在 DELETE 和 COMMIT 处失败，后者必须补偿已经写入的配置。
    db.execute_batch(
        "CREATE TRIGGER stop_delete BEFORE DELETE ON agent_memory
         BEGIN SELECT RAISE(ABORT, 'stop'); END;
         CREATE TABLE guard(row_id INTEGER REFERENCES agent_memory(id)
                            DEFERRABLE INITIALLY DEFERRED);",
    )
    .unwrap();
    db.execute("INSERT INTO guard VALUES (?1)", [row]).unwrap();
    for expected in ["清理记忆失败", "提交记忆清理失败"] {
        let err = remove_agent_with_memory(&mut cfg, dir, Some(&store), "research").unwrap_err();
        assert!(err.starts_with(expected), "{err}");
        assert_eq!(cfg, Config::default());
        assert_eq!(std::fs::read(Config::path(dir)).unwrap(), before);
        assert_eq!(store.memory("research", 1).unwrap()[0].id, row);
        db.execute_batch("DROP TRIGGER IF EXISTS stop_delete")
            .unwrap();
    }
    db.execute_batch("DROP TABLE guard").unwrap();
    remove_agent_with_memory(&mut cfg, dir, Some(&store), "research").unwrap();
    assert_eq!(Config::load(dir), cfg);
    assert!(!cfg.agents.iter().any(|a| a.id == "research"));
    assert!(store.memory("research", 1).unwrap().is_empty());
    assert_eq!(store.memory("lead", 1).unwrap()[0].id, other);
    // 即使从旧表单再保存，已不存在的预设 id 也不能交给新 Agent。
    let new_id = cfg.upsert_agent(old).unwrap();
    assert_ne!(new_id, "research");
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_limits(
    app: AppHandle,
    state: State<'_, AppState>,
    limits: config::Limits,
) -> Result<(), String> {
    let mut next = state.cfg.lock().unwrap().clone();
    next.limits = config::Limits {
        tokens: limits.tokens,
        steps: limits.steps.clamp(1, 500),
        parallel: limits.parallel.clamp(1, 10),
    };
    commit(&app, &state, next)
}

/// 记忆偏好：只保存是否在记住前询问
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_memory_prefs(
    app: AppHandle,
    state: State<'_, AppState>,
    memory_ask: bool,
) -> Result<(), String> {
    let mut next = state.cfg.lock().unwrap().clone();
    next.memory_ask = memory_ask;
    commit(&app, &state, next)
}

/// 交给终端偏好：只保存设置，不打开终端或运行自定义命令
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_handoff_prefs(
    app: AppHandle,
    state: State<'_, AppState>,
    custom: String,
    hint: bool,
) -> Result<(), String> {
    let mut next = state.cfg.lock().unwrap().clone();
    next.handoff.custom = custom;
    next.handoff.hint = hint;
    commit(&app, &state, next)
}

/// 表单里填了 Key 就用填的；没填就用这个模型已经存的
pub(crate) fn key_for(api_key: Option<String>, id: Option<u32>) -> Option<String> {
    api_key
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .or_else(|| id.and_then(config::get_api_key))
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn test_connection(
    base_url: String,
    model: String,
    api_key: Option<String>,
    id: Option<u32>,
) -> Result<String, crate::error::AppError> {
    let m = Model {
        base_url,
        model,
        ..Model::default()
    };
    llm::test_connection(
        &m.endpoint(),
        key_for(api_key, id).as_deref(),
        m.model.trim(),
    )
    .await
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn list_models(
    base_url: String,
    api_key: Option<String>,
    id: Option<u32>,
) -> Result<Vec<String>, crate::error::AppError> {
    let m = Model {
        base_url,
        ..Model::default()
    };
    llm::list_models(&m.base(), key_for(api_key, id).as_deref()).await
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn set_autostart(app: AppHandle, on: bool) -> Result<bool, String> {
    let al = app.autolaunch();
    if on { al.enable() } else { al.disable() }.map_err(|e| e.to_string())?;
    let now = al.is_enabled().unwrap_or(on);
    refresh_menus(&app);
    Ok(now)
}
