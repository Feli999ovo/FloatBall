//! 设置「Agents」页的「MCP 服务器」：列表、增删改、启用 / 只读开关、状态、测试连接
use crate::config::McpServer;
use crate::mcp::McpStatus;
use crate::AppState;
use tauri::{AppHandle, State};

use super::config::commit;

/// 每个服务器的状态（已连接 · N 个工具 / 出错原因），按设置里的顺序
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn mcp_status(state: State<'_, AppState>) -> Vec<McpStatus> {
    state.mcp.status()
}

/// 新增或修改一个服务器。old：改之前的名称，新增时为空。
/// 界面拿不到环境变量和请求头的值：发回来是空的就沿用原来存的
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_mcp_server(
    app: AppHandle,
    state: State<'_, AppState>,
    server: McpServer,
    old: Option<String>,
) -> Result<(), String> {
    let mut next = state.cfg.lock().unwrap().clone();
    next.upsert_mcp(server, old.as_deref().filter(|o| !o.is_empty()))?;
    commit(&app, &state, next)
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn delete_mcp_server(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    let mut next = state.cfg.lock().unwrap().clone();
    next.remove_mcp(&name);
    commit(&app, &state, next)
}

/// 测试连接：按表单里的内容临时连一次（不保存），返回「已连接 · N 个工具」。
/// 已保存的同名服务器连接出错时，测试成功后让它重连
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn test_mcp_server(
    state: State<'_, AppState>,
    server: McpServer,
    old: Option<String>,
) -> Result<String, String> {
    let mut s = server.normalized()?;
    let saved = {
        let cfg = state.cfg.lock().unwrap();
        old.as_deref()
            .filter(|o| !o.is_empty())
            .and_then(|o| cfg.mcp_server(o).cloned())
    };
    if let Some(o) = &saved {
        s.keep_secrets(o);
    }
    let n = state.mcp.test(&s).await?;
    if let Some(o) = saved.filter(|o| o.enabled) {
        if state
            .mcp
            .status_of(&o.name)
            .is_some_and(|st| st.state == "error")
        {
            state.mcp.reconnect(&o.name);
        }
    }
    Ok(format!("已连接 · {n} 个工具"))
}
