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

/// 提交的是修改操作，不接收锁外取得的整份配置快照。
pub(crate) fn commit<T>(
    app: &AppHandle,
    state: &AppState,
    edit: impl FnOnce(&mut Config) -> Result<T, String>,
) -> Result<T, String> {
    let (out, mcp) = config::update_locked(&state.cfg, &state.cfg_dir, |next| {
        let before = next.mcp.clone();
        let out = edit(next)?;
        Ok((out, (before != next.mcp).then(|| next.mcp.clone())))
    })?;
    if let Some(servers) = mcp {
        let m = state.mcp.clone();
        tauri::async_runtime::spawn(async move { m.sync(&servers) });
    }
    notify_config(app);
    Ok(out)
}

pub(crate) fn notify_config(app: &AppHandle) {
    selection::wake();
    let _ = app.emit_to("main", "config", ());
    let _ = app.emit_to("selbar", "config", ()); // 划词工具栏缓存着配置（弹出时不再现取，省一次往返）
}

// 编号可复用：保存和删除共用一个队列，直到写入完成或旧 Key 清理结束才能再次分配。
// 等待队列和操作钥匙串都不占用配置锁，其他设置仍能正常提交。
static MODEL_WRITES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// 新增或修改模型库里的一个模型。api_key：None 表示不改；Some("") 表示删除。返回模型的编号。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn save_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model: Model,
    api_key: Option<String>,
) -> Result<u32, String> {
    let id = store_model(&state.cfg, &state.cfg_dir, model, api_key.as_deref()).await?;
    notify_config(&app);
    Ok(id)
}

async fn store_model(
    cfg: &Mutex<Config>,
    dir: &std::path::Path,
    model: Model,
    api_key: Option<&str>,
) -> Result<u32, String> {
    let _turn = MODEL_WRITES.acquire().await.unwrap();
    store_model_with_keys(
        cfg,
        dir,
        model,
        api_key,
        config::try_get_api_key,
        config::set_api_key,
    )
}

fn store_model_with_keys(
    cfg: &Mutex<Config>,
    dir: &std::path::Path,
    model: Model,
    api_key: Option<&str>,
    read: impl FnOnce(u32) -> Result<Option<String>, String>,
    mut write: impl FnMut(u32, &str) -> Result<(), String>,
) -> Result<u32, String> {
    // 只预判钥匙串所需的编号，实际提交时在最新配置上重新校验、分配。
    let (id, new) = {
        let mut preview = cfg.lock().unwrap().clone();
        let plan = preview.upsert(model.clone())?;
        preview.ensure_save_allowed()?;
        plan
    };
    let save = || {
        config::update_locked(cfg, dir, |next| {
            if next.upsert(model)? != (id, new) {
                return Err("模型编号已变更，请刷新后重试".into());
            }
            Ok(id)
        })
    };

    // 新编号可能复用旧槽：有新值就直接覆盖，没有才清除，避免先删后写失败。
    let Some(key) = api_key.map(str::trim).or(new.then_some("")) else {
        return save();
    };
    let previous = match read(id) {
        Ok(None) => String::new(),
        Ok(Some(value)) if !value.is_empty() => value,
        // 空串在写入接口中表示删除，无法原样恢复，也不能当作不存在。
        _ => return Err("无法读取原模型密钥，未更改设置".into()),
    };
    if previous == key {
        return save();
    }
    write(id, key).map_err(|_| "更新系统钥匙串失败，未保存设置")?;
    // update_locked 返回后已释放配置锁，模型队列仍在，原编号不会被抢先复用。
    save().map_err(|error| match write(id, &previous) {
        Ok(()) => error,
        Err(_) => "保存设置失败，恢复原模型密钥也失败，请检查系统钥匙串后重试".into(),
    })
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn delete_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: u32,
) -> Result<(), String> {
    remove_model(&state.cfg, &state.cfg_dir, id, || notify_config(&app)).await
}

async fn remove_model(
    cfg: &Mutex<Config>,
    dir: &std::path::Path,
    id: u32,
    notify: impl FnOnce(),
) -> Result<(), String> {
    let turn = MODEL_WRITES.acquire().await.unwrap();
    config::update_locked(cfg, dir, |next| {
        next.remove(id);
        Ok(())
    })?;
    let cleared = config::set_api_key(id, "");
    drop(turn);
    // 即使清理失败，已落盘的删除仍要通知界面，清理错误照常返回。
    notify();
    cleared
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn set_default_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: u32,
) -> Result<(), String> {
    commit(&app, &state, |next| {
        if !next.models.iter().any(|m| m.id == id) {
            return Err("这个模型已经不在了".into());
        }
        next.default_model = id;
        Ok(())
    })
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
    let (turned_on, plan) = config::update_locked(&state.cfg, &state.cfg_dir, |next| {
        let turned_on = apply_prefs(next, prefs);
        Ok((turned_on, next.shortcut_plan()?))
    })?;
    // 存盘失败时保留原来的注册；注册和通知都在配置锁外进行。
    let shortcuts = register_shortcuts(&app, &plan);
    let busy = shortcuts.warning.clone();
    *state.shortcuts.lock().unwrap() = shortcuts;
    notify_config(&app);
    if turned_on {
        refresh_catalog(&app, false);
    }
    Ok(busy)
}

fn apply_prefs(next: &mut Config, prefs: Prefs) -> bool {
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
    turned_on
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
    let mut next = cfg.clone();
    next.remove_agent(&id)?;
    with_store(&state, |s| s.delete_memory(&id, None))?;
    next.save(&state.cfg_dir)?;
    *cfg = next;
    drop(cfg);
    selection::wake();
    let _ = app.emit_to("main", "config", ());
    let _ = app.emit_to("selbar", "config", ()); // 划词工具栏缓存着配置（弹出时不再现取，省一次往返）
    let _ = app.emit("memory:changed", id);
    Ok(())
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_limits(
    app: AppHandle,
    state: State<'_, AppState>,
    limits: config::Limits,
) -> Result<(), String> {
    commit(&app, &state, |next| {
        next.limits = config::Limits {
            tokens: limits.tokens,
            steps: limits.steps.clamp(1, 500),
            parallel: limits.parallel.clamp(1, 10),
        };
        Ok(())
    })
}

/// 记忆偏好：只保存是否在记住前询问
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_memory_prefs(
    app: AppHandle,
    state: State<'_, AppState>,
    memory_ask: bool,
) -> Result<(), String> {
    commit(&app, &state, |next| {
        next.memory_ask = memory_ask;
        Ok(())
    })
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
    commit(&app, &state, |next| {
        next.handoff.custom = custom;
        next.handoff.hint = hint;
        Ok(())
    })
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

#[cfg(test)]
#[tokio::test]
async fn model_writes_queue_creation_deletion_and_id_reuse() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let model = |name: &str| Model {
        model: name.into(),
        ..Model::default()
    };
    // 测试版钥匙串只在内存中；使用最后两个编号，不干扰其他测试的默认模型。
    let mut initial = Config::default();
    let slot = config::MAX_MODELS - 1;
    for i in 1..slot {
        initial.upsert(model(&format!("existing-{i}"))).unwrap();
    }
    let cfg = Mutex::new(initial);
    let gate = MODEL_WRITES.acquire().await.unwrap();
    let first = store_model(&cfg, dir, model("first"), Some("a"));
    let second = store_model(&cfg, dir, model("second"), Some("b"));
    let delete = remove_model(&cfg, dir, slot, || {
        assert!(cfg.try_lock().is_ok());
        assert_eq!(config::get_api_key(slot), None);
    });
    let reuse = store_model(&cfg, dir, model("reuse"), Some("c"));
    tokio::pin!(first, second, delete, reuse);
    // 先按确定顺序排队，确认四个操作都在预判编号、改钥匙串和写盘之前等待。
    assert!(futures_util::poll!(&mut first).is_pending());
    assert!(futures_util::poll!(&mut second).is_pending());
    assert!(futures_util::poll!(&mut delete).is_pending());
    assert!(futures_util::poll!(&mut reuse).is_pending());
    assert!(!Config::path(dir).exists());
    assert_eq!(config::get_api_key(slot), None);
    drop(gate);
    let (a, b, removed, c) = tokio::join!(first, second, delete, reuse);
    assert_eq!(a.unwrap(), slot);
    assert_eq!(b.unwrap(), slot + 1);
    removed.unwrap();
    assert_eq!(c.unwrap(), slot);
    assert_eq!(config::get_api_key(slot).as_deref(), Some("c"));
    assert_eq!(config::get_api_key(slot + 1).as_deref(), Some("b"));
    let saved = Config::load(dir);
    assert_eq!(saved, *cfg.lock().unwrap());
    assert_eq!(saved.models.last().unwrap().model, "reuse");
    config::set_api_key(slot, "").unwrap();
    config::set_api_key(slot + 1, "").unwrap();
}

#[cfg(test)]
mod model_save_tests {
    use super::*;

    fn model(id: u32) -> Model {
        Model {
            id,
            model: "edited".into(),
            ..Model::default()
        }
    }

    #[test]
    fn failed_save_restores_replaced_deleted_absent_and_reused_slots() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        // 挡住最后的 rename，让配置在写钥匙串后才保存失败。
        std::fs::create_dir(Config::path(dir)).unwrap();
        for (id, old, requested, expected) in [
            (1, "before", Some(" after "), "after"),
            (1, "before", Some(" "), ""),
            (1, "", Some("after"), "after"),
            (0, "stale", None, ""),
            (0, "stale", Some("after"), "after"),
        ] {
            let mut initial = Config::default();
            if id != 0 {
                let mut original = model(0);
                original.model = "original".into();
                initial.upsert(original).unwrap();
            }
            let cfg = Mutex::new(initial.clone());
            let mut calls = 0;
            let result = store_model_with_keys(
                &cfg,
                dir,
                model(id),
                requested,
                |slot| {
                    assert!(cfg.try_lock().is_ok());
                    assert_eq!(slot, 1);
                    Ok((!old.is_empty()).then(|| old.into()))
                },
                |slot, value| {
                    assert!(cfg.try_lock().is_ok());
                    assert_eq!(slot, 1);
                    assert!(value == if calls == 0 { expected } else { old });
                    calls += 1;
                    Ok(())
                },
            );
            assert!(result.is_err());
            assert_eq!(calls, 2);
            assert_eq!(*cfg.lock().unwrap(), initial);
            assert!(Config::path(dir).is_dir());
        }
    }

    #[test]
    fn model_validation_and_unchanged_keys_skip_external_work() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        fn no_read(_: u32) -> Result<Option<String>, String> {
            panic!("不应读取钥匙串")
        }
        fn no_write(_: u32, _: &str) -> Result<(), String> {
            panic!("不应修改钥匙串")
        }
        let cfg = Mutex::new(Config::default());
        let invalid = Model::default();
        let result = store_model_with_keys(&cfg, dir, invalid, Some("x"), no_read, no_write);
        assert!(result.is_err());
        cfg.lock().unwrap().upsert(model(0)).unwrap();
        let mut writes = 0;
        store_model_with_keys(
            &cfg,
            dir,
            model(1),
            Some(" same "),
            |_| Ok(None),
            |_, value| {
                assert!(value == "same");
                writes += 1;
                cfg.try_lock().unwrap().memory_ask = true;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(writes, 1);
        assert!(Config::load(dir).memory_ask);
        let mut renamed = model(1);
        renamed.name = "renamed".into();
        store_model_with_keys(&cfg, dir, renamed, None, no_read, no_write).unwrap();
        assert_eq!(Config::load(dir).models[0].name, "renamed");
        for (old, key) in [(Some("same".into()), " same "), (None, "")] {
            store_model_with_keys(&cfg, dir, model(1), Some(key), |_| Ok(old), no_write).unwrap();
        }
        assert!(Config::load(dir).models[0].name.is_empty());
        let blocked = dir.join("blocked");
        std::fs::create_dir_all(Config::path(&blocked)).unwrap();
        let cfg = Mutex::new(Config::load(&blocked));
        let result = store_model_with_keys(&cfg, &blocked, model(0), None, no_read, no_write);
        assert!(result.unwrap_err().contains("禁止保存"));
    }

    #[test]
    fn model_key_failures_are_reported_without_backend_details() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let cfg = Mutex::new(Config::default());
        for snapshot in [Err("private".into()), Ok(Some(String::new()))] {
            let err = store_model_with_keys(
                &cfg,
                dir,
                model(0),
                None,
                |_| snapshot,
                |_, _| panic!("无法备份时不应修改钥匙串"),
            )
            .unwrap_err();
            assert!(err.contains("无法读取") && !err.contains("private"));
        }
        let run = |fail_at| {
            let mut calls = 0;
            let err = store_model_with_keys(
                &cfg,
                dir,
                model(0),
                Some("after"),
                |_| Ok(Some("before".into())),
                |_, _| {
                    calls += 1;
                    if calls == fail_at {
                        return Err("private".into());
                    }
                    Ok(())
                },
            )
            .unwrap_err();
            assert_eq!(calls, fail_at);
            assert!(!err.contains("private") && !err.contains("before") && !err.contains("after"));
            assert_eq!(*cfg.lock().unwrap(), Config::default());
            err
        };
        assert!(run(1).contains("更新系统钥匙串失败"));
        assert!(!Config::path(dir).exists());
        std::fs::create_dir(Config::path(dir)).unwrap();
        assert!(run(2).contains("恢复原模型密钥也失败"));
    }
}
