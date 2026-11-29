use crate::error::AppError;
use crate::*;

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn undo_change(
    app: AppHandle,
    id: String,
    confirm_changed: bool,
) -> Result<bool, AppError> {
    let state = app.state::<AppState>();
    let changes = state.changes.clone();
    let trash = state.data_dir.join("回收站");
    tauri::async_runtime::spawn_blocking(move || changes.undo(&id, confirm_changed, &trash))
        .await
        .map_err(|e| e.to_string())?
}

/// 某一轮（task：前端发起 chat 时的 id）改过的文件，按改动先后排。
/// 重启后打开历史对话时用它恢复收据里的改动清单和撤回按钮；status 说明能不能撤回。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn list_changes(state: State<'_, AppState>, task: String) -> Vec<crate::changes::Change> {
    state.changes.list(&task)
}
