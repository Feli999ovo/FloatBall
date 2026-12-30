use crate::*;

fn publish(app: &AppHandle) {
    let _ = app.emit_to("main", "config", ());
    let _ = app.emit_to("settings", "config", ());
}

pub(super) fn protected_paths(state: &AppState) -> Vec<PathBuf> {
    [&state.cfg_dir, &state.data_dir]
        .into_iter()
        .map(|d| agent::guard::canon(d).unwrap_or_else(|_| d.clone()))
        .collect()
}

/// 定时任务：新增或修改（id 为空就是新的），返回 id
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn save_routine(
    app: AppHandle,
    state: State<'_, AppState>,
    routine: routine::Routine,
) -> Result<String, String> {
    let mut r = routine::clean(routine);
    if r.prompt.is_empty() {
        return Err("要写上每次让它做什么".into());
    }
    let now = chrono::Local::now();
    if r.every == "once" {
        let when = routine::once_at(&r, &chrono::Local).ok_or("请选择有效的日期和时间")?;
        if when <= now {
            return Err("这个时间已经过了".into());
        }
    }
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    if let Some(old) = next
        .routines
        .iter_mut()
        .find(|x| !r.id.is_empty() && x.id == r.id)
    {
        // 改了时间不补跑之前的：从现在开始算
        if old.every != r.every
            || old.time != r.time
            || old.weekday != r.weekday
            || old.monthday != r.monthday
            || old.date != r.date
            || !old.on && r.on
        {
            r.last = now.timestamp();
        } else {
            r.last = old.last;
        }
        r.runs = old.runs.clone();
        r.keep_approval(old);
        *old = r.clone();
    } else {
        if next.routines.len() >= routine::MAX_ROUTINES {
            return Err(format!("最多 {} 个定时任务", routine::MAX_ROUTINES));
        }
        r.id = (1..)
            .map(|i| format!("rt{i}"))
            .find(|id| !next.routines.iter().any(|x| &x.id == id))
            .unwrap();
        r.last = now.timestamp(); // 新建的从下一次到点开始
        r.approval.clear();
        r.runs.clear();
        next.routines.push(r.clone());
    }
    next.save(&state.cfg_dir)?;
    *cfg = next;
    drop(cfg);
    publish(&app);
    Ok(r.id)
}

/// 首次运行前批准界面上显示的已保存配置；配置过期或存盘失败都不能放行。
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn approve_routine(
    app: AppHandle,
    state: State<'_, AppState>,
    expected: routine::Routine,
) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    let r = next
        .routines
        .iter_mut()
        .find(|r| r.id == expected.id)
        .ok_or("找不到这个定时任务")?;
    r.approve(&expected, &protected_paths(&state))?;
    next.save(&state.cfg_dir)?;
    *cfg = next;
    drop(cfg);
    publish(&app);
    Ok(())
}

#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn delete_routine(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    next.routines.retain(|r| r.id != id);
    next.save(&state.cfg_dir)?;
    *cfg = next;
    drop(cfg);
    publish(&app);
    Ok(())
}

/// 各个定时任务下一次的时间（秒，本地时区算），界面显示「下次 明天 09:00」
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn routine_next(state: State<'_, AppState>) -> HashMap<String, i64> {
    state
        .cfg
        .lock()
        .unwrap()
        .routines
        .iter()
        .filter(|r| r.on)
        .filter_map(|r| Some((r.id.clone(), routine::next_local(r)?)))
        .collect()
}

/// 定时任务跑完（界面报回来）：记一条运行记录
#[tauri::command]
#[cfg_attr(feature = "gen-ipc", specta::specta)]
pub fn routine_done(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    approval: String,
    ok: bool,
    note: String,
) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    let Some(r) = next
        .routines
        .iter_mut()
        .find(|r| r.id == id && r.approval == approval && r.is_approved())
    else {
        return Ok(());
    };
    r.runs.insert(
        0,
        routine::Run {
            at: chrono::Local::now().timestamp(),
            ok,
            note: note.chars().take(60).collect(),
        },
    );
    r.runs.truncate(5);
    next.save(&state.cfg_dir)?;
    *cfg = next;
    drop(cfg);
    publish(&app);
    Ok(())
}

/// chat 启动前用后端保存的批准再次核对；自动派发必须先落盘去重，不能仅靠界面事件。
pub(super) fn claim_run(
    app: &AppHandle,
    state: &AppState,
    start: &routine::RoutineStart,
) -> Result<(Config, routine::Routine), String> {
    let mut cfg = state.cfg.lock().unwrap();
    let mut next = cfg.clone();
    let r = next
        .routines
        .iter_mut()
        .find(|r| r.id == start.id)
        .ok_or("找不到这个定时任务")?;
    let now = chrono::Local::now();
    r.verify_start(start, &now)?;
    if start.due != 0 && !routine::mark_due(r, &now) {
        return Err("这次定时任务已派发、暂停或过期".into());
    }
    let r = r.clone();
    if start.due != 0 {
        next.save(&state.cfg_dir)?;
        *cfg = next.clone();
        drop(cfg);
        publish(app);
    }
    Ok((next, r))
}

/// 每 30 秒通知小球到点的任务；未批准只作提醒，不销账（尤其不能把只运行一次的任务关掉）。
pub(crate) fn spawn_routines(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut notified = std::collections::HashSet::new();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            let now = chrono::Local::now();
            let routines = app.state::<AppState>().cfg.lock().unwrap().routines.clone();
            let mut pending = std::collections::HashSet::new();
            for r in routines {
                let Some(at) = routine::due(&r, &now) else {
                    continue;
                };
                if r.is_approved() {
                    let _ = app.emit_to("main", "routine", (&r, at));
                } else {
                    if !notified.contains(&r.id) {
                        let _ = app.emit_to("main", "routine:pending", &r);
                    }
                    pending.insert(r.id);
                }
            }
            notified = pending;
        }
    });
}
