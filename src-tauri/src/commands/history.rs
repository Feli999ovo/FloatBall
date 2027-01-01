use crate::*;

pub(crate) fn with_store<T>(
    state: &State<'_, AppState>,
    f: impl FnOnce(&store::Store) -> rusqlite::Result<T>,
) -> Result<T, String> {
    let g = state.store.lock().unwrap();
    let s = g.as_ref().ok_or("历史记录数据库打不开")?;
    f(s).map_err(|e| e.to_string())
}

pub(crate) struct AppMemory(pub(crate) AppHandle);

impl agent::MemoryStore for AppMemory {
    fn recent(&self, agent: &str) -> Vec<String> {
        with_store(&self.0.state::<AppState>(), |s| s.memory(agent, 20))
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.text)
            .collect()
    }

    fn add(&self, agent: &str, text: &str) -> Result<i64, String> {
        let state = self.0.state::<AppState>();
        let cfg = state.cfg.lock().unwrap();
        if !cfg.agents.iter().any(|a| a.id == agent) {
            return Err("这个 Agent 已被删除".into());
        }
        let id = with_store(&state, |s| s.remember(agent, text))?;
        drop(cfg);
        let _ = self.0.emit("memory:changed", agent.to_owned());
        Ok(id)
    }
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn agent_memory_counts(
    state: State<'_, AppState>,
) -> Result<std::collections::HashMap<String, u32>, String> {
    with_store(&state, store::Store::memory_counts)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn agent_memory_list(
    state: State<'_, AppState>,
    agent: String,
) -> Result<Vec<store::Memory>, String> {
    with_store(&state, |s| s.memory(&agent, 100))
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn agent_memory_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: String,
    id: Option<i64>,
) -> Result<(), String> {
    with_store(&state, |s| s.delete_memory(&agent, id))?;
    let _ = app.emit("memory:changed", agent);
    Ok(())
}

/// 撤销对话里的自动记忆，只删除指定 Agent 下这一条
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn forget_memory(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: String,
    id: i64,
) -> Result<(), String> {
    with_store(&state, |s| s.delete_memory(&agent, Some(id)))?;
    let _ = app.emit("memory:changed", agent);
    Ok(())
}

fn append_history(
    state: &State<'_, AppState>,
    conv_id: Option<i64>,
    role: String,
    content: String,
    task: Option<String>,
    title: Option<String>,
) -> Result<store::Appended, String> {
    let appended = with_store(state, |s| {
        s.append_with_title_ref(conv_id, &role, &content, task.as_deref(), title.as_deref())
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })
    })?
        .ok_or_else(|| "这个对话已不存在，不能再写入历史".to_string())?;
    // 这一轮改过的文件归到这个对话：重启后打开历史对话还能撤回；删掉对话时一起删掉
    if let Some(task) = &task {
        state.changes.link(task, appended.conv_id);
    }
    Ok(appended)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn history_append(
    state: State<'_, AppState>,
    conv_id: Option<i64>,
    role: String,
    content: String,
    task: Option<String>,
    title: Option<String>,
) -> Result<i64, String> {
    Ok(append_history(&state, conv_id, role, content, task, title)?.conv_id)
}

/// 追加消息并返回对话 id 和新消息 id；前端收藏助手回答时用返回的 msg_id 作为稳定消息标识。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
#[allow(dead_code)] // 本 PR 暂不注册到 lib.rs，接入后移除
pub fn history_append_message(
    state: State<'_, AppState>,
    conv_id: Option<i64>,
    role: String,
    content: String,
    task: Option<String>,
    title: Option<String>,
) -> Result<store::Appended, String> {
    append_history(&state, conv_id, role, content, task, title)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn history_list(state: State<'_, AppState>) -> Result<Vec<store::ConvSummary>, String> {
    with_store(&state, |s| s.list(200))
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn history_load(state: State<'_, AppState>, conv_id: i64) -> Result<Vec<store::Msg>, String> {
    with_store(&state, |s| s.load(conv_id))
}

/// 普通删除：只删对话历史，收藏快照保留（界面回退只读卡）；之后迟到写入不会重建该对话。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn history_delete(state: State<'_, AppState>, conv_id: i64) -> Result<(), String> {
    with_store(&state, |s| s.delete(conv_id))
}

/// 转临时：同一个事务里删该会话历史和该会话收藏；失败时两者都保留。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
#[allow(dead_code)] // 本 PR 暂不注册到 lib.rs，接入后移除
pub fn history_delete_temporary(state: State<'_, AppState>, conv_id: i64) -> Result<(), String> {
    with_store(&state, |s| s.delete_temporary(conv_id))
}

/// 全部清空：对话历史和收藏快照一起清空。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn history_clear(state: State<'_, AppState>) -> Result<(), String> {
    with_store(&state, |s| s.clear())
}

/// 收藏列表（按收藏时间倒序）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
#[allow(dead_code)] // 本 PR 暂不注册到 lib.rs，接入后移除
pub fn favorite_list(state: State<'_, AppState>) -> Result<Vec<store::Favorite>, String> {
    with_store(&state, store::Store::list_favorites)
}

/// 收藏一条已保存的助手回答；按（会话 id + 消息 id）定位，不按标题或正文匹配。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
#[allow(dead_code)] // 本 PR 暂不注册到 lib.rs，接入后移除
pub fn favorite_add(
    state: State<'_, AppState>,
    conv_id: i64,
    msg_id: i64,
) -> Result<store::Favorite, String> {
    with_store(&state, |s| s.add_favorite(conv_id, msg_id))?
        .ok_or_else(|| "只能收藏已保存的助手回答".to_string())
}

/// 取消收藏；按（会话 id + 消息 id）定位，重复取消不报错。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
#[allow(dead_code)] // 本 PR 暂不注册到 lib.rs，接入后移除
pub fn favorite_remove(
    state: State<'_, AppState>,
    conv_id: i64,
    msg_id: i64,
) -> Result<(), String> {
    with_store(&state, |s| s.remove_favorite(conv_id, msg_id))
}
