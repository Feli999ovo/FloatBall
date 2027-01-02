use crate::*;
use std::path::Path;

/// 更新和诊断包只在设置窗口里用：别的窗口（小球、菜单、划词条）调用时拒绝
pub(crate) fn settings_only(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "settings" {
        Ok(())
    } else {
        Err("只能在设置窗口里操作".into())
    }
}

/// 现在的更新状态（设置「通用」页打开时读一次，之后听 update 事件）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn update_status(ups: State<'_, update::Updates>) -> update::UpdateInfo {
    ups.info()
}

/// 设置页点「检查更新」：马上查一次（只查，不下载）
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn update_check(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<update::UpdateInfo, String> {
    settings_only(&window)?;
    Ok(update::check(&app, true).await)
}

/// 设置页点「立即更新」：下载、校验签名、安装，然后重启
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn update_install(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    settings_only(&window)?;
    update::install(&app).await
}

/// 「自动检查更新」开关
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_update_prefs(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    update_check: bool,
) -> Result<(), String> {
    settings_only(&window)?;
    let mut next = state.cfg.lock().unwrap().clone();
    next.update_check = update_check;
    commit(&app, &state, next)
}

/// 在写锁保护下创建目录并写诊断包；停写后直接拒绝，不落盘。
fn write_diag_package(dir: &Path, out: &Path, refs: &[(&str, Vec<u8>)]) -> Result<(), String> {
    let _guard = wipe::lock_writes()?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    diag::write_zip(out, refs)
}

/// 导出诊断包：生成 zip 放进下载文件夹，在文件管理器里选中它。返回保存的路径。不上传。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub async fn diag_export(app: AppHandle, window: WebviewWindow) -> Result<String, String> {
    settings_only(&window)?;
    let state = app.state::<AppState>();
    let cfg_path = Config::path(&state.cfg_dir);
    let fallback_dir = state.data_dir.clone();
    let primary = app.primary_monitor().ok().flatten().map(|m| *m.position());
    let monitors = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| diag::Monitor {
            width: m.size().width,
            height: m.size().height,
            scale: m.scale_factor(),
            primary: primary == Some(*m.position()),
        })
        .collect::<Vec<_>>();
    let log_dir = app.path().app_log_dir().ok();
    let out_dir = app.path().download_dir().ok().filter(|d| d.is_dir());
    let path = tauri::async_runtime::spawn_blocking(move || -> Result<PathBuf, String> {
        let scan = handoff::scan();
        let now = chrono::Local::now();
        let facts = diag::Facts {
            app_version: env!("CARGO_PKG_VERSION").into(),
            config_version: config::CONFIG_VERSION,
            os: std::env::consts::OS.into(),
            os_version: diag::os_version(),
            arch: std::env::consts::ARCH.into(),
            monitors,
            cli_tools: scan.tools.iter().map(|t| t.name.clone()).collect(),
            terminals: scan.terms.iter().map(|t| t.name.clone()).collect(),
            created: now.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
        };
        let config_raw = std::fs::read_to_string(&cfg_path).ok();
        let mut logs = vec![];
        if let Some(dir) = &log_dir {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("log") {
                    continue;
                }
                if let (Some(name), Ok(data)) = (
                    p.file_name().and_then(|n| n.to_str()).map(str::to_string),
                    std::fs::read(&p),
                ) {
                    logs.push((name, data));
                }
            }
        }
        logs.sort_by(|a, b| a.0.cmp(&b.0));
        let entries = diag::entries(&facts, config_raw.as_deref(), &logs);
        let refs: Vec<(&str, Vec<u8>)> = entries
            .iter()
            .map(|(n, b)| (n.as_str(), b.clone()))
            .collect();
        let dir = out_dir.unwrap_or(fallback_dir);
        let out = dir.join(format!(
            "floatball-diagnostics-{}.zip",
            now.format("%Y%m%d-%H%M%S")
        ));
        write_diag_package(&dir, &out, &refs)?;
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())??;
    log::info!("导出诊断包 {}", path.display());
    if let Err(e) = diag::reveal(&path) {
        log::warn!("在文件管理器里显示诊断包失败：{e}");
    }
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHILD: &str = "FLOATBALL_TEST_DIAG_WIPE_CHILD";
    const DONE: &str = "FLOATBALL_TEST_DIAG_WIPE_CHILD_OK";

    #[test]
    fn diag_export_stop_write_blocks_new_package() {
        let exe = std::env::current_exe().unwrap();
        let output = std::process::Command::new(exe)
            .args([
                "commands::update::tests::diag_export_stop_write_child",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "子进程停写导出回归失败：stdout={stdout} stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            stdout.contains(DONE),
            "子进程没有执行验收断言（--exact 未命中会 0 tests 也返回 0）：stdout={stdout} stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    // 只由父测试通过子进程显式调用（带 CHILD 环境变量）来隔离全局停写状态；
    // 正常测试会运行父测试，不会跳过任何现有测试。
    #[test]
    #[ignore]
    fn diag_export_stop_write_child() {
        if std::env::var_os(CHILD).is_none() {
            panic!("diag_export_stop_write_child 只由父测试通过子进程调用");
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("not-yet-created");
        let out = dir.join("diag.zip");
        assert!(!dir.exists());
        wipe::block_writes();
        let err = write_diag_package(&dir, &out, &[]).unwrap_err();
        assert!(err.contains("正在清除全部数据和密钥"), "{err}");
        assert!(!dir.exists(), "停写后不应创建诊断目录");
        assert!(!out.exists(), "停写后不应创建诊断包");
        println!("{DONE}");
    }
}
