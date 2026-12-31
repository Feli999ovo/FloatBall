//! 设置「Agents」页的「MCP 服务器」：列表、增删改、启用 / 只读开关、状态、测试连接
use crate::config::{self, McpServer};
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
/// 界面拿不到环境变量和请求头的值：发回来是空的就沿用原来存的。新填的值存进系统钥匙串，config.json 里只有引用
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_mcp_server(
    app: AppHandle,
    state: State<'_, AppState>,
    server: McpServer,
    old: Option<String>,
) -> Result<(), String> {
    if crate::wipe::is_wiping() {
        return Err("正在清除全部数据和密钥".into());
    }
    // 钥匙串操作不能占用配置锁。只准备 MCP 列表，提交时核对其基线。
    let original = state.cfg.lock().unwrap().mcp.clone();
    let mut prepared = config::Config::default();
    prepared.mcp.clone_from(&original);
    let before = original
        .iter()
        .flat_map(|s| s.secret_entries())
        .collect::<Vec<_>>();
    let dir = state.cfg_dir.clone();
    let stale = prepared.upsert_mcp(server, old.as_deref().filter(|o| !o.is_empty()), &dir)?;
    if let Err(e) = commit(&app, &state, |next| {
        if next.mcp != original {
            return Err("MCP 服务器列表已变更，请刷新后重试".into());
        }
        next.mcp.clone_from(&prepared.mcp);
        Ok(())
    }) {
        // 没存上：这次新存进钥匙串的条目撤掉，旧的还被原来的 config 引用着，不动
        let made: Vec<String> = prepared
            .mcp
            .iter()
            .flat_map(|s| s.secret_entries())
            .filter(|u| !before.contains(u))
            .collect();
        config::forget_mcp_secrets(&dir, &made);
        return Err(e);
    }
    config::forget_mcp_secrets(&dir, &stale);
    Ok(())
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn delete_mcp_server(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<(), String> {
    if crate::wipe::is_wiping() {
        return Err("正在清除全部数据和密钥".into());
    }
    let gone = commit(&app, &state, |next| Ok(next.remove_mcp(&name)))?;
    config::forget_mcp_secrets(&state.cfg_dir, &gone);
    Ok(())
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
    if crate::wipe::is_wiping() {
        return Err("正在清除全部数据和密钥".into());
    }
    let mut s = server.normalized()?;
    s.reject_refs()?;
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
