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

/// 设置「通用」页：悬浮球回收站（数据目录/回收站）里有多少文件、多大。目录不存在时是 0/0
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn trash_info(state: State<'_, AppState>) -> Result<crate::changes::TrashInfo, String> {
    let trash = state.data_dir.join("回收站");
    tauri::async_runtime::spawn_blocking(move || crate::changes::trash_info(&trash))
        .await
        .map_err(|e| e.to_string())
}

/// 设置「通用」页「打开文件夹」：用系统文件管理器打开悬浮球回收站（不存在先建）。
/// 只打开这个固定目录，不收路径参数
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn open_trash(state: State<'_, AppState>) -> Result<(), String> {
    if crate::wipe::is_wiping() {
        return Err("正在清除全部数据和密钥".into());
    }
    let trash = state.data_dir.join("回收站");
    std::fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
    let target = trash.to_str().ok_or("回收站路径不是有效文字")?;
    crate::commands::selection::open_external(target)
}
