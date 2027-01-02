use crate::*;
use std::path::Path;

/// 加系统提示词；模型不支持图片时把图片换成一句说明
pub(crate) fn prepare_messages(
    system_prompt: &str,
    vision: bool,
    messages: Vec<Value>,
) -> Vec<Value> {
    let mut out = Vec::with_capacity(messages.len() + 1);
    if !system_prompt.trim().is_empty() {
        out.push(json!({"role":"system","content":system_prompt}));
    }
    for mut m in messages {
        if !vision {
            if let Some(parts) = m.get("content").and_then(Value::as_array).cloned() {
                let text: Vec<String> = parts
                    .iter()
                    .filter_map(|p| match p.get("type").and_then(Value::as_str) {
                        Some("text") => p.get("text").and_then(Value::as_str).map(str::to_string),
                        Some("image_url") => {
                            Some("[附了一张截图，但当前模型设置为不支持图片]".into())
                        }
                        _ => None,
                    })
                    .collect();
                m["content"] = Value::String(text.join("\n"));
            }
        }
        out.push(m);
    }
    out
}

pub(crate) fn review_agent_for(cfg: &Config, id: &str) -> Result<config::Agent, String> {
    let mut agent = cfg
        .agents
        .iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or("找不到这个 Agent")?;
    if !agent.tools.iter().any(|tool| tool == "读文件") {
        agent.tools.push("读文件".into());
    }
    Ok(agent)
}

/// 提问交给主控（agent.rs）：主控用自己的指令和模型，可以用工具、把步骤交给别的 Agent。
/// 主模型出错（还没回一个字）时换备用模型再试一次。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
#[allow(clippy::too_many_arguments)] // Tauri 命令的参数由前端传入，不能合并
pub fn chat(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    mut messages: Vec<Value>,
    temporary: Option<bool>,
    plan: Option<bool>,
    routine_run: Option<routine::RoutineStart>,
    review_agent: Option<String>,
    skill: Option<String>,
    on_event: Channel<ChatEvent>,
) -> Result<(), String> {
    let review = review_agent.is_some();
    let auto_share = agent::share_budget::take_auto_share(&mut messages)?;
    if auto_share.is_some() && (review || routine_run.is_some()) {
        return Err("自动提问不能用于定时任务或审查模式".into());
    }
    let protected = commands::routine::protected_paths(&state);
    let (cfg, messages, routine_access) = if let Some(start) = routine_run {
        if review {
            return Err("定时任务不能以审查模式运行".into());
        }
        let (cfg, r) = commands::routine::claim_run(&app, &state, &start)?;
        let folder = r.approved_folder(&protected);
        let messages = vec![json!({"role":"user","content":r.prompt})];
        let handle = app.clone();
        let access = agent::RoutineAccess {
            folder,
            kinds: r.allow,
            current: Arc::new(move || {
                let state = handle.state::<AppState>();
                let cfg = state.cfg.lock().unwrap();
                cfg.routines
                    .iter()
                    .any(|r| r.id == start.id && r.approval == start.approval && r.is_approved())
            }),
        };
        (cfg, messages, Some(access))
    } else {
        (state.cfg.lock().unwrap().clone(), messages, None)
    };
    let mut lead = match review_agent {
        Some(id) => review_agent_for(&cfg, &id)?,
        None => cfg.lead().clone(),
    };
    let plan = review || (routine_access.is_none() && plan.unwrap_or_default());
    // 只给主控的普通提问带可选技能；审查和定时任务忽略。是否有效在 Task 里按配置和分配校验。
    let forced_skill = if routine_access.is_none() && !review {
        skill
    } else {
        None
    };
    let catalog = state.catalog.lock().unwrap().clone();
    // 仅自动提问：用后端目录价格与模型明确支持的上下文上限，在真正发请求前复核最坏费用。
    let auto_plan = match &auto_share {
        Some(req) => {
            let model = cfg
                .effective_model_for(&lead)
                .ok_or_else(|| "还没有设置模型。右键小球 → 设置，添加一个模型。".to_string())?;
            Some(agent::share_budget::validate_auto_share(
                &cfg, &catalog, model, req,
            )?)
        }
        None => None,
    };
    if let Some(plan) = &auto_plan {
        js_log(format!("自动提问预估约 ¥{:.2}", plan.estimate_cny));
        // 自动提问不换备用模型（即使配置了备用也不偷偷重试）。
        lead.fallback = 0;
    }
    let auto_max = auto_plan.as_ref().map(|p| p.max_output_tokens);
    let got = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (g2, ch) = (got.clone(), on_event.clone());
    // 每轮的 Done / Usage 不转给界面，整个任务结束时发一次
    let emit: Arc<dyn Fn(ChatEvent) + Send + Sync> = Arc::new(move |ev: ChatEvent| {
        if matches!(
            ev,
            ChatEvent::Done
                | ChatEvent::Usage { .. }
                | ChatEvent::UsagePartial { .. }
                | ChatEvent::ToolCall { .. }
        ) {
            return;
        }
        if !matches!(ev, ChatEvent::Error { .. }) {
            g2.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let _ = ch.send(ev);
    });
    let app2 = app.clone();
    let app3 = app.clone();
    let memory = if routine_access.is_none() && temporary == Some(false) {
        Some(Box::new(AppMemory(app.clone())) as Box<dyn agent::MemoryStore>)
    } else {
        None
    };
    let world: Arc<dyn agent::World> = Arc::new(agent::RealWorld {
        memory,
        remember: Box::new(move |a: config::Allow| {
            let st = app2.state::<AppState>();
            let mut cfg = st.cfg.lock().unwrap();
            if cfg.always_allow.contains(&a) {
                return;
            }
            let mut next = cfg.clone();
            next.always_allow.push(a);
            if next.save(&st.cfg_dir).is_ok() {
                *cfg = next;
                drop(cfg);
                notify_config(&app2);
                let _ = app2.emit_to("settings", "config", ());
            }
        }),
        skill_used: Box::new(move |id: &str| {
            let st = app3.state::<AppState>();
            let mut cfg = st.cfg.lock().unwrap();
            let mut next = cfg.clone();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if next.skill_used(id, now) && next.save(&st.cfg_dir).is_ok() {
                *cfg = next;
                drop(cfg);
                let _ = app3.emit("skills:changed", ());
            }
        }),
        skill_files: crate::commands::config::skill_files_dir(&state.data_dir),
    });
    let trash = state.data_dir.join("回收站");
    let mcp = state.mcp.clone();
    let asks = state.asks.clone();
    let changes = state.changes.clone();
    let backup = state
        .data_dir
        .join("改动备份")
        .join(uuid::Uuid::new_v4().to_string());
    // 读文件的边界：自己的设置和数据目录算敏感；这次拖进来的文件直接放行
    let mut boundary = agent::guard::Boundary::default();
    boundary.protected = protected;
    if routine_access.is_none() {
        boundary.granted = std::mem::take(&mut *state.dropped.lock().unwrap());
    }
    let task_id = id.clone();
    let task = tauri::async_runtime::spawn(async move {
        let t = agent::Task::new(
            cfg.clone(),
            world.clone(),
            asks.clone(),
            trash.clone(),
            emit.clone(),
            plan,
            routine_access.clone(),
            changes.clone(),
            backup.clone(),
        );
        if let Some(max) = auto_max {
            t.set_auto_max_tokens(max);
        }
        let _ = t.task_id.set(task_id.clone());
        *t.catalog.lock().unwrap() = Some(catalog.clone());
        t.use_mcp(mcp.clone());
        *t.boundary.lock().unwrap() = boundary;
        t.set_forced_skill(forced_skill.clone());
        let mut r = t.run(&lead, messages.clone(), !review).await;
        let mut prompt = t.prompt.load(std::sync::atomic::Ordering::Relaxed);
        let mut completion = t.completion.load(std::sync::atomic::Ordering::Relaxed);
        let mut estimate = t.estimate();
        let has_fallback = cfg
            .models
            .iter()
            .any(|m| m.id == lead.fallback && Some(m.id) != cfg.model_for(&lead).map(|x| x.id));
        if let (Err(e), true, false) = (
            &r,
            has_fallback,
            got.load(std::sync::atomic::Ordering::Relaxed),
        ) {
            js_log(format!("主模型出错，换备用模型：{e}"));
            let mut l2 = lead.clone();
            l2.model = lead.fallback;
            l2.auto = false;
            let t2 = agent::Task::new(
                cfg,
                world,
                asks,
                trash,
                emit,
                plan,
                routine_access,
                changes,
                backup,
            );
            let _ = t2.task_id.set(task_id);
            *t2.catalog.lock().unwrap() = Some(catalog);
            t2.use_mcp(mcp);
            // 备用模型接着同一次提问：读过的本地内容、拖进来的文件照旧算
            *t2.boundary.lock().unwrap() = t.boundary.lock().unwrap().clone();
            t2.set_forced_skill(forced_skill);
            r = t2.run(&l2, messages, !review).await;
            prompt += t2.prompt.load(std::sync::atomic::Ordering::Relaxed);
            completion += t2.completion.load(std::sync::atomic::Ordering::Relaxed);
            estimate = match (estimate, t2.estimate()) {
                (Some(a), Some(b)) => Some(a + b),
                _ => None,
            };
        }
        match r {
            Ok(_) => {
                let _ = on_event.send(ChatEvent::Usage { prompt, completion });
                let _ = on_event.send(ChatEvent::Cost { amount: estimate });
                let _ = on_event.send(ChatEvent::Done);
            }
            Err(message) => {
                let _ = on_event.send(ChatEvent::Error { message });
            }
        }
    });
    let mut chats = state.chats.lock().unwrap();
    chats.retain(|_, h| !h.inner().is_finished());
    chats.insert(id, task);
    Ok(())
}

/// 确认卡片上的选择
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn answer_ask(state: State<'_, AppState>, ask: u64, answer: agent::Answer) -> bool {
    state.asks.answer(ask, answer)
}

/// 权限页：选择 Agent 权限和可写文件夹、撤销「总是允许」、设置离开时暂停
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn save_perm(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    always_allow: Option<Vec<config::Allow>>,
    pause_away: Option<bool>,
    permission_mode: Option<String>,
    write_folder: Option<String>,
) -> Result<(), String> {
    if window.label() != "settings" {
        return Err("只能在设置窗口里操作".into());
    }
    let folder = match write_folder.as_deref() {
        None => None,
        Some("clear") => Some(None),
        Some("choose") => {
            let start = state
                .cfg
                .lock()
                .unwrap()
                .auto_write_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            // 只接收系统选择器确认的目录，IPC 不接受界面指定的路径。
            let Some(path) = commands::handoff::handoff_pick(start).await? else {
                return Ok(());
            };
            let protected = [&state.cfg_dir, &state.data_dir]
                .map(|d| agent::guard::canon(d).unwrap_or_else(|_| d.to_path_buf()));
            let dir = agent::guard::auto_write_dir(Path::new(&path), &protected)
                .ok_or("请选择非敏感的本机项目文件夹，不能选根目录或主文件夹")?;
            Some(Some(dir))
        }
        Some(_) => return Err("未知的文件夹操作".into()),
    };
    commit(&app, &state, |next| {
        apply_perm(next, always_allow, pause_away, permission_mode.as_deref())?;
        if let Some(folder) = folder {
            next.auto_write_dir = folder;
        }
        Ok(())
    })
}

fn apply_perm(
    cfg: &mut Config,
    keep: Option<Vec<config::Allow>>,
    pause_away: Option<bool>,
    mode: Option<&str>,
) -> Result<(), String> {
    if let Some(mode) = mode {
        cfg.permission_mode =
            config::PermissionMode::from_setting(mode).ok_or("未知的 Agent 权限模式")?;
    }
    if let Some(keep) = keep {
        // 这个入口只能撤销。新的范围只能从工具确认卡上的明确授权获得。
        cfg.always_allow.retain(|a| keep.contains(a));
    }
    if let Some(away) = pause_away {
        cfg.pause_away = away;
    }
    Ok(())
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn cancel_chat(state: State<'_, AppState>, id: String) {
    if let Some(h) = state.chats.lock().unwrap().remove(&id) {
        h.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_settings_can_only_revoke_existing_grants() {
        let mut cfg = Config::default();
        let old = config::Allow {
            kind: "写入".into(),
            scope: "旧范围".into(),
        };
        let forged = config::Allow {
            kind: "删除".into(),
            scope: "未获授权".into(),
        };
        cfg.always_allow.push(old.clone());
        apply_perm(
            &mut cfg,
            Some(vec![old.clone(), forged]),
            None,
            Some("auto"),
        )
        .unwrap();
        assert_eq!(cfg.always_allow, vec![old]);
        assert_eq!(cfg.permission_mode, config::PermissionMode::Auto);
        let saved = cfg.clone();
        assert!(apply_perm(&mut cfg, Some(vec![]), Some(false), Some("unknown")).is_err());
        assert_eq!(cfg, saved);
        apply_perm(&mut cfg, Some(vec![]), Some(false), None).unwrap();
        assert!(cfg.always_allow.is_empty());
        assert!(!cfg.pause_away);
        assert_eq!(cfg.permission_mode, config::PermissionMode::Auto);
    }

    #[test]
    fn strips_images_for_text_models() {
        let msgs = vec![json!({"role":"user","content":[
            {"type":"text","text":"这是什么"},
            {"type":"image_url","image_url":{"url":"data:image/jpeg;base64,xx"}}
        ]})];
        let out = prepare_messages("你是助手", false, msgs.clone());
        assert_eq!(out[0]["role"], "system");
        assert!(out[1]["content"].as_str().unwrap().contains("这是什么"));
        let out = prepare_messages(" ", true, msgs);
        assert_eq!(out.len(), 1);
        assert!(out[0]["content"].is_array());
    }
}
