//! 清除本机数据和密钥（设置 → 通用）。只清悬浮球自己创建、白名单里的文件和系统凭据；
//! 不碰用户原文件、项目里的 `.floatball/handoff.md`、下载目录里的诊断包、自动启动和系统权限。
//!
//! 停写和确认由 commands/wipe.rs 管：先由设置窗口拿一次性确认口令，再凭口令执行；
//! 执行前把写入挡住、关掉数据库和日志句柄。运行中的 WebView 本地配置和界面缓存保留为残留，
//! 由界面提示退出，不立即重启。
//! 回收站和改动备份里是用户文件，尽量移到系统回收站；移不走就保留并报失败，不静默永久删除。

use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// 二次确认口令的有效期
pub const CONFIRM_TTL: Duration = Duration::from_secs(120);

static WIPING: AtomicBool = AtomicBool::new(false);
/// 所有会写应用数据目录的路径先拿这把锁；清除时在文件阶段独占它，防止删完又被写回
static WRITE_LOCK: Mutex<()> = Mutex::new(());
/// 等主 WebView 清完 localStorage 的确认
static LOCAL_CLEAR: Mutex<Option<(String, bool)>> = Mutex::new(None);
/// 本次进程已经确认清掉 localStorage 并触发停写，重试时不用再找主窗口
static LOCAL_CLEARED: AtomicBool = AtomicBool::new(false);

/// 是否已经进入清除流程（停写保护，成功后进程退出；失败后保持停写，允许重试）
pub(crate) fn is_wiping() -> bool {
    WIPING.load(Ordering::SeqCst)
}

pub(crate) fn block_writes() {
    WIPING.store(true, Ordering::SeqCst);
}

/// 写应用数据前先拿锁，再检查停写；清除进入文件阶段后不会再有任何写回
pub(crate) fn lock_writes() -> Result<MutexGuard<'static, ()>, String> {
    let guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if is_wiping() {
        return Err("正在清除全部数据和密钥".into());
    }
    Ok(guard)
}

fn lock_files_for_wipe() -> MutexGuard<'static, ()> {
    WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 主 WebView 清除 localStorage 后带口令确认
pub(crate) fn local_ack_prepare() -> String {
    let token = uuid::Uuid::new_v4().simple().to_string();
    *LOCAL_CLEAR.lock().unwrap() = Some((token.clone(), false));
    token
}

pub(crate) fn local_ack(token: &str) -> bool {
    let mut g = LOCAL_CLEAR.lock().unwrap();
    if let Some((want, done)) = g.as_mut() {
        if want == token {
            *done = true;
            return true;
        }
    }
    false
}

pub(crate) fn local_ack_done(token: &str) -> bool {
    LOCAL_CLEAR
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(want, done)| want == token && *done)
}

pub(crate) fn local_ack_clear() {
    *LOCAL_CLEAR.lock().unwrap() = None;
}

pub(crate) fn local_cleared() -> bool {
    LOCAL_CLEARED.load(Ordering::SeqCst)
}

pub(crate) fn mark_local_cleared() {
    LOCAL_CLEARED.store(true, Ordering::SeqCst);
}

/// 设置窗口的二次确认：prepare 发一次性口令，begin 校验后进入执行态
#[derive(Default)]
pub struct Gate {
    pending: Option<(String, Instant)>,
    in_progress: bool,
}

impl Gate {
    pub fn prepare(&mut self) -> Result<String, String> {
        self.prepare_at(Instant::now())
    }

    fn prepare_at(&mut self, now: Instant) -> Result<String, String> {
        if self.in_progress {
            return Err("正在清除全部数据和密钥".into());
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        self.pending = Some((token.clone(), now + CONFIRM_TTL));
        Ok(token)
    }

    pub fn begin(&mut self, token: &str) -> Result<(), String> {
        self.begin_at(Instant::now(), token)
    }

    fn begin_at(&mut self, now: Instant, token: &str) -> Result<(), String> {
        if self.in_progress {
            return Err("正在清除全部数据和密钥".into());
        }
        let Some((expected, expires)) = self.pending.take() else {
            return Err("请先确认清除操作".into());
        };
        if now > expires {
            return Err("确认已过期，请重新确认".into());
        }
        if !constant_time_eq(expected.as_bytes(), token.as_bytes()) {
            return Err("确认信息不对，请重新确认".into());
        }
        self.in_progress = true;
        Ok(())
    }

    pub fn finish(&mut self) {
        self.in_progress = false;
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Debug, Serialize)]
pub struct WipeChallenge {
    pub token: String,
    pub expires_in: u64,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Debug, Default, Serialize)]
pub struct WipeReport {
    pub complete: bool,
    pub deleted: u32,
    pub trashed: u32,
    pub residual: Vec<String>,
    pub failures: Vec<String>,
}

pub struct Roots {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
}

pub trait SecretStore {
    fn delete(&self, user: &str) -> Result<(), String>;
}

pub trait TrashMover {
    fn trash(&self, path: &Path) -> Result<(), String>;
}

pub struct SystemSecrets;

impl SecretStore for SystemSecrets {
    fn delete(&self, user: &str) -> Result<(), String> {
        crate::config::delete_secret(user)
    }
}

pub struct SystemTrash;

impl TrashMover for SystemTrash {
    fn trash(&self, path: &Path) -> Result<(), String> {
        platform::trash(path)
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows62::core::PCWSTR;
    use windows62::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows62::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, FOFX_EARLYFAILURE,
        FOFX_RECYCLEONDELETE, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    };

    pub fn trash(path: &Path) -> Result<(), String> {
        let meta = fs::symlink_metadata(path).map_err(|_| "文件不存在".to_string())?;
        if is_link_or_reparse(&meta) {
            return Err("链接不处理".into());
        }
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if init.is_err() {
            return Err("系统回收站不可用".into());
        }
        let result = (|| -> windows62::core::Result<bool> {
            let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL)? };
            unsafe {
                op.SetOperationFlags(
                    FOF_SILENT
                        | FOF_NOCONFIRMATION
                        | FOF_NOERRORUI
                        | FOFX_RECYCLEONDELETE
                        | FOFX_EARLYFAILURE,
                )?;
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None)?;
                op.DeleteItem(&item, None)?;
                op.PerformOperations()?;
                Ok(!op.GetAnyOperationsAborted()?.as_bool())
            }
        })();
        unsafe { CoUninitialize() };
        match result {
            Ok(true) => match fs::symlink_metadata(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                _ => Err("文件未移走".into()),
            },
            _ => Err("系统回收站不可用".into()),
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    pub fn trash(path: &Path) -> Result<(), String> {
        let home =
            PathBuf::from(std::env::var_os("HOME").ok_or_else(|| "找不到用户目录".to_string())?);
        let hm = fs::symlink_metadata(&home).map_err(|_| "系统回收站不可用".to_string())?;
        if is_link_or_reparse(&hm) || !hm.is_dir() {
            return Err("系统回收站不可用".into());
        }
        let trash = home.join(".Trash");
        let tm = fs::symlink_metadata(&trash).map_err(|_| "系统回收站不可用".to_string())?;
        if is_link_or_reparse(&tm) || !tm.is_dir() {
            return Err("系统回收站不可用".into());
        }
        let meta = fs::symlink_metadata(path).map_err(|_| "文件不存在".to_string())?;
        if is_link_or_reparse(&meta) {
            return Err("链接不处理".into());
        }
        let name = path
            .file_name()
            .ok_or_else(|| "路径没有文件名".to_string())?;
        let dest = trash.join(format!(
            "floatball-{}-{}",
            uuid::Uuid::new_v4().simple(),
            name.to_string_lossy()
        ));
        if fs::symlink_metadata(&dest).is_ok() {
            return Err("废纸篓目标已存在".into());
        }
        // 同卷改名进废纸篓；跨卷或失败时保留原文件，不静默永久删除
        fs::rename(path, &dest).map_err(|_| "移到废纸篓失败".to_string())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::*;

    pub fn trash(_path: &Path) -> Result<(), String> {
        Err("当前系统不支持移到系统回收站".into())
    }
}

enum TreeErr {
    Link,
    Io,
}

fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_type().is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn canonical_existing(p: &Path) -> PathBuf {
    crate::agent::guard::canon(p).unwrap_or_else(|_| p.to_path_buf())
}

fn validate_root(root: &Path, forbidden: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    let meta = match fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("无法读取应用目录".into()),
    };
    if is_link_or_reparse(&meta) {
        return Err("应用目录是链接或重解析点".into());
    }
    if !meta.is_dir() {
        return Err("应用目录不是文件夹".into());
    }
    let real = crate::agent::guard::canon(root).map_err(|_| "无法解析应用目录".to_string())?;
    if !real.components().any(|c| matches!(c, Component::Normal(_))) || real.parent().is_none() {
        return Err("拒绝清理根目录".into());
    }
    if forbidden
        .iter()
        .any(|f| crate::agent::guard::within(f, &real))
    {
        return Err("拒绝清理受保护目录".into());
    }
    Ok(Some(real))
}

fn tree_has_link(path: &Path) -> bool {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return true,
    };
    if is_link_or_reparse(&meta) {
        return true;
    }
    if meta.is_dir() {
        let Ok(rd) = fs::read_dir(path) else {
            return true;
        };
        for entry in rd {
            let Ok(entry) = entry else {
                return true;
            };
            if tree_has_link(&entry.path()) {
                return true;
            }
        }
    }
    false
}

fn delete_tree_safe(path: &Path) -> Result<u32, TreeErr> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Err(TreeErr::Io),
    };
    if is_link_or_reparse(&meta) {
        return Err(TreeErr::Link);
    }
    if meta.is_dir() {
        let mut count = 0;
        let rd = fs::read_dir(path).map_err(|_| TreeErr::Io)?;
        for entry in rd {
            let entry = entry.map_err(|_| TreeErr::Io)?;
            count += delete_tree_safe(&entry.path())?;
        }
        fs::remove_dir(path).map_err(|_| TreeErr::Io)?;
        Ok(count + 1)
    } else if meta.is_file() {
        fs::remove_file(path).map_err(|_| TreeErr::Io)?;
        Ok(1)
    } else {
        Err(TreeErr::Io)
    }
}

fn remove_file_at(path: &Path, label: &str, report: &mut WipeReport) {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) {
                report.failures.push(format!("{label} 是链接，未删除"));
                return;
            }
            if !meta.is_file() {
                report
                    .failures
                    .push(format!("{label} 不是普通文件，未删除"));
                return;
            }
            match fs::remove_file(path) {
                Ok(()) => report.deleted += 1,
                Err(_) => report.failures.push(format!("{label} 删除失败")),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => report.failures.push(format!("{label} 无法读取")),
    }
}

fn remove_cache_file_at(path: &Path, label: &str, report: &mut WipeReport) {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if is_link_or_reparse(&meta) || !meta.is_file() {
                report.residual.push(format!("{label} 未清理"));
                return;
            }
            match fs::remove_file(path) {
                Ok(()) => report.deleted += 1,
                Err(_) => report.residual.push(format!("{label} 未清理")),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => report.residual.push(format!("{label} 未清理")),
    }
}

fn remove_tree_mandatory(path: &Path, label: &str, report: &mut WipeReport) {
    match delete_tree_safe(path) {
        Ok(n) => report.deleted += n,
        Err(TreeErr::Link) => report
            .failures
            .push(format!("{label} 含链接或重解析点，未删除")),
        Err(TreeErr::Io) => report.failures.push(format!("{label} 删除失败")),
    }
}

fn trash_children(dir: &Path, label: &str, trash: &dyn TrashMover, report: &mut WipeReport) {
    let meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            report.failures.push(format!("{label} 无法读取"));
            return;
        }
    };
    if is_link_or_reparse(&meta) || !meta.is_dir() {
        report
            .failures
            .push(format!("{label} 不是普通文件夹，未处理"));
        return;
    }
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => {
            report.failures.push(format!("{label} 无法读取"));
            return;
        }
    };
    let mut failed = false;
    for entry in rd {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                report.failures.push(format!("{label} 中有文件无法读取"));
                failed = true;
                continue;
            }
        };
        let path = entry.path();
        if tree_has_link(&path) {
            report
                .failures
                .push(format!("{label} 中有链接或重解析点，未处理"));
            failed = true;
            continue;
        }
        match trash.trash(&path) {
            Ok(()) => match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => report.trashed += 1,
                _ => {
                    report.failures.push(format!("{label} 中有文件未移走"));
                    failed = true;
                }
            },
            Err(_) => {
                report
                    .failures
                    .push(format!("{label} 中有文件未能移到系统回收站"));
                failed = true;
            }
        }
    }
    if !failed && fs::read_dir(dir).is_ok_and(|mut rd| rd.next().is_none()) {
        let _ = fs::remove_dir(dir);
    }
}

fn read_ledger(root: &Path) -> Result<Vec<String>, String> {
    let path = crate::config::mcp_ledger_path(root);
    let meta = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => return Err("无法读取".into()),
    };
    if is_link_or_reparse(&meta) || !meta.is_file() {
        return Err("不是普通文件".into());
    }
    let text = fs::read_to_string(&path).map_err(|_| "读取失败".to_string())?;
    let mut names: Vec<String> = vec![];
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if !crate::config::mcp_secret_name_ok(line) {
            return Err("格式异常".into());
        }
        if !names.iter().any(|x| x == line) {
            names.push(line.to_string());
        }
    }
    Ok(names)
}

fn is_uuid_config_tmp_name(name: &str) -> bool {
    let Some(mid) = name
        .strip_prefix("config.json.")
        .and_then(|s| s.strip_suffix(".tmp"))
    else {
        return false;
    };
    if mid.len() != 36 {
        return false;
    }
    for (i, b) in mid.bytes().enumerate() {
        let ok = match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        };
        if !ok {
            return false;
        }
    }
    true
}

fn delete_config_backups(root: &Path, report: &mut WipeReport) {
    let rd = match fs::read_dir(root) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            report.failures.push("config.json 备份无法读取".into());
            return;
        }
    };
    for entry in rd {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                report.failures.push("config.json 备份无法读取".into());
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("config.json.bad-") {
            remove_file_at(&entry.path(), "config.json 备份", report);
        } else if is_uuid_config_tmp_name(&name) {
            remove_file_at(&entry.path(), "设置文件临时文件", report);
        }
    }
}

/// 执行清除。任何前置检查或凭据删除失败时不删除文件，保留配置和清单供重试。
pub fn run_wipe(
    roots: &Roots,
    mcp_config_users: &[String],
    forbidden: &[PathBuf],
    secrets: &dyn SecretStore,
    trash: &dyn TrashMover,
) -> WipeReport {
    let mut report = WipeReport::default();
    let forbidden: Vec<PathBuf> = forbidden.iter().map(|p| canonical_existing(p)).collect();

    let config_root = match validate_root(&roots.config_dir, &forbidden) {
        Ok(v) => v,
        Err(e) => {
            report.failures.push(format!("配置目录不可清理：{e}"));
            return report;
        }
    };
    let data_root = match validate_root(&roots.data_dir, &forbidden) {
        Ok(v) => v,
        Err(e) => {
            report.failures.push(format!("数据目录不可清理：{e}"));
            return report;
        }
    };
    let log_root = match validate_root(&roots.log_dir, &forbidden) {
        Ok(v) => v,
        Err(e) => {
            report.failures.push(format!("日志目录不可清理：{e}"));
            return report;
        }
    };
    // 停写后先拿写锁，排空已经开始的写入再读清单和删凭据；一直持有到文件删完。
    // 锁序只允许 WRITE_LOCK -> KEYRING_LOCK（现有写入都不在持 KEYRING_LOCK 时等 WRITE_LOCK）。
    let _files = lock_files_for_wipe();
    // 清单先严格校验；损坏或读不了时保持原样，不做任何删除
    let ledger_names = match config_root.as_ref() {
        Some(root) => match read_ledger(root) {
            Ok(v) => v,
            Err(_) => {
                report
                    .failures
                    .push("MCP 密钥清单读取失败或格式异常，已保留且未删除其他数据".into());
                return report;
            }
        },
        None => vec![],
    };

    let mut mcp_users = BTreeSet::new();
    for user in ledger_names.iter().chain(mcp_config_users.iter()) {
        if crate::config::mcp_secret_name_ok(user) {
            mcp_users.insert(user.clone());
        }
    }

    // 先删系统凭据；失败时保留配置和清单，所有文件原样不动，便于重试
    let mut credentials_ok = true;
    let mut api_failed = false;
    for user in crate::config::api_key_users() {
        if secrets.delete(&user).is_err() {
            api_failed = true;
        }
    }
    if api_failed {
        credentials_ok = false;
        report
            .failures
            .push("系统凭据中的 API Key 未能全部删除".into());
    }
    let mut mcp_failed = false;
    for user in &mcp_users {
        if secrets.delete(user).is_err() {
            mcp_failed = true;
        }
    }
    if mcp_failed {
        credentials_ok = false;
        report
            .failures
            .push("系统凭据中的 MCP 密钥未能全部删除".into());
    }
    if !credentials_ok {
        return report;
    }

    // 凭据已清完，再删文件；写锁一直持有，其他写入不能再落盘。清单在配置前删；任何一项失败都会保留其余项供重试。
    if let Some(root) = &config_root {
        remove_file_at(
            &crate::config::mcp_ledger_path(root),
            "MCP 密钥清单",
            &mut report,
        );
        remove_file_at(
            &root.join("mcp-secrets.txt.tmp"),
            "MCP 密钥清单临时文件",
            &mut report,
        );
        remove_file_at(&root.join("config.json"), "设置文件", &mut report);
        remove_file_at(
            &root.join("config.json.tmp"),
            "设置文件临时文件",
            &mut report,
        );
        remove_file_at(
            &root.join("shortcut-defaults-notified"),
            "快捷键提示记录",
            &mut report,
        );
        delete_config_backups(root, &mut report);
    }
    if let Some(root) = &data_root {
        for (name, label) in [
            ("history.db", "历史记录数据库"),
            ("history.db-wal", "历史记录数据库日志"),
            ("history.db-shm", "历史记录数据库共享文件"),
            ("history.db-journal", "历史记录数据库回滚日志"),
            ("ball-hide.json", "隐藏期限记录"),
        ] {
            remove_file_at(&root.join(name), label, &mut report);
        }
        remove_cache_file_at(&root.join("models-dev.json"), "模型资料缓存", &mut report);
        remove_cache_file_at(
            &root.join("models-dev.json.tmp"),
            "模型资料缓存临时文件",
            &mut report,
        );
        trash_children(&root.join("回收站"), "悬浮球回收站", trash, &mut report);
        trash_children(&root.join("改动备份"), "改动备份", trash, &mut report);
        remove_tree_mandatory(&root.join("技能文件"), "技能文件", &mut report);
        remove_tree_mandatory(&root.join("handoff"), "交接说明副本", &mut report);
    }
    if let Some(root) = &log_root {
        remove_file_at(&root.join("floatball.log"), "日志", &mut report);
    }
    // 运行中的 WebView 配置和界面缓存（Windows 的 EBWebView、macOS 的 WebKit/HTTPStorages/Caches）
    // 属于活跃 profile，绝不在运行中实删或部分删；保留并明确报告残留，不能声称全部清空。
    report
        .residual
        .push("WebView 本地配置和界面缓存保留，未在运行中删除".into());

    report.complete = report.failures.is_empty();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    struct FakeSecrets {
        present: Mutex<BTreeSet<String>>,
        fail: Mutex<BTreeSet<String>>,
        deleted: Mutex<Vec<String>>,
    }

    impl FakeSecrets {
        fn new(users: &[&str], fail: &[&str]) -> Self {
            Self {
                present: Mutex::new(users.iter().map(|s| s.to_string()).collect()),
                fail: Mutex::new(fail.iter().map(|s| s.to_string()).collect()),
                deleted: Mutex::new(vec![]),
            }
        }

        fn remaining(&self) -> BTreeSet<String> {
            self.present.lock().unwrap().clone()
        }
    }

    impl SecretStore for FakeSecrets {
        fn delete(&self, user: &str) -> Result<(), String> {
            if self.fail.lock().unwrap().contains(user) {
                return Err("测试里故意失败".into());
            }
            self.present.lock().unwrap().remove(user);
            self.deleted.lock().unwrap().push(user.to_string());
            Ok(())
        }
    }

    struct FakeTrash {
        dest: PathBuf,
        fail: Mutex<BTreeSet<String>>,
        moved: Mutex<Vec<PathBuf>>,
    }

    impl FakeTrash {
        fn new(dest: &Path) -> Self {
            Self {
                dest: dest.to_path_buf(),
                fail: Mutex::new(BTreeSet::new()),
                moved: Mutex::new(vec![]),
            }
        }
    }

    impl TrashMover for FakeTrash {
        fn trash(&self, path: &Path) -> Result<(), String> {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if self.fail.lock().unwrap().contains(&name) {
                return Err("测试里故意失败".into());
            }
            fs::create_dir_all(&self.dest).unwrap();
            let target = self.dest.join(&name);
            if fs::rename(path, &target).is_err() {
                return Err("测试里故意失败".into());
            }
            self.moved.lock().unwrap().push(path.to_path_buf());
            Ok(())
        }
    }

    struct Fixture {
        _tmp: tempfile::TempDir,
        roots: Roots,
        cfg: PathBuf,
        data: PathBuf,
        log: PathBuf,
        external: PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let cfg = base.join("cfg");
        let data = base.join("data");
        let log = base.join("log");
        let external = base.join("external");
        for d in [&cfg, &data, &log, &external] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(cfg.join("config.json"), "{}").unwrap();
        fs::write(cfg.join("config.json.tmp"), "tmp").unwrap();
        fs::write(cfg.join("config.json.bad-20260101-000000"), "bad").unwrap();
        fs::write(cfg.join("shortcut-defaults-notified"), "").unwrap();
        fs::write(cfg.join("mcp-secrets.txt"), "mcp-aaaaaaaa\r\n").unwrap();
        fs::write(data.join("history.db"), "db").unwrap();
        fs::write(data.join("history.db-wal"), "wal").unwrap();
        fs::write(data.join("ball-hide.json"), "{}").unwrap();
        fs::write(data.join("models-dev.json"), "{}").unwrap();
        fs::write(data.join("user-note.txt"), "keep").unwrap();
        fs::create_dir_all(data.join("回收站")).unwrap();
        fs::write(data.join("回收站").join("lost.txt"), "user file").unwrap();
        fs::create_dir_all(data.join("改动备份").join("task")).unwrap();
        fs::write(data.join("改动备份").join("task").join("old.txt"), "old").unwrap();
        fs::create_dir_all(data.join("技能文件").join("s1")).unwrap();
        fs::write(data.join("技能文件").join("s1").join("a.txt"), "skill").unwrap();
        fs::create_dir_all(data.join("handoff")).unwrap();
        fs::write(data.join("handoff").join("handoff-1.md"), "handoff").unwrap();
        fs::create_dir_all(data.join("EBWebView")).unwrap();
        fs::write(data.join("EBWebView").join("cache.bin"), "cache").unwrap();
        fs::write(log.join("floatball.log"), "log").unwrap();
        fs::write(external.join("keep.txt"), "keep").unwrap();
        Fixture {
            _tmp: tmp,
            roots: Roots {
                config_dir: cfg.clone(),
                data_dir: data.clone(),
                log_dir: log.clone(),
            },
            cfg,
            data,
            log,
            external,
        }
    }

    fn wipe_fixture(f: &Fixture, secrets: &FakeSecrets, trash: &FakeTrash) -> WipeReport {
        run_wipe(&f.roots, &["mcp-bbbbbbbb".into()], &[], secrets, trash)
    }

    #[test]
    fn gate_requires_two_steps_and_rejects_expiry_and_reuse() {
        let mut gate = Gate::default();
        let now = Instant::now();
        let token = gate.prepare_at(now).unwrap();
        assert!(gate.begin_at(now, "wrong").is_err());
        let token2 = gate.prepare_at(now).unwrap();
        assert!(gate
            .begin_at(now + CONFIRM_TTL + Duration::from_secs(1), &token2)
            .is_err());
        let token3 = gate.prepare_at(now).unwrap();
        assert!(gate.begin_at(now, &token3).is_ok());
        assert!(gate.prepare_at(now).is_err());
        assert!(gate.begin_at(now, &token3).is_err());
        gate.finish();
        assert!(gate.prepare_at(now).is_ok());
        assert_ne!(token, token2);
    }

    #[test]
    fn wipes_only_whitelist_and_trashes_user_recovery_files() {
        let f = fixture();
        let secrets = FakeSecrets::new(
            &["api_key", "api_key_32", "mcp-aaaaaaaa", "mcp-bbbbbbbb"],
            &[],
        );
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(report.complete, "{report:?}");
        assert!(report.residual.iter().any(|s| s.contains("WebView")));
        assert!(secrets.remaining().is_empty(), "{:?}", secrets.remaining());
        assert_eq!(trash.moved.lock().unwrap().len(), 2);
        assert!(f.external.join("trash").join("lost.txt").exists());
        assert!(f.external.join("trash").join("task").exists());
        assert!(!f.cfg.join("config.json").exists());
        assert!(!f.cfg.join("mcp-secrets.txt").exists());
        assert!(!f.data.join("history.db").exists());
        assert!(f.data.join("EBWebView").join("cache.bin").exists());
        assert!(!f.log.join("floatball.log").exists());
        // 不在白名单里的文件、外部文件、回收站里的原文件不能丢
        assert!(f.data.join("user-note.txt").exists());
        assert!(f.external.join("keep.txt").exists());
        assert!(!report.failures.iter().any(|s| s.contains("secret-value")));
    }

    #[test]
    fn run_wipe_drains_inflight_writes_before_reading_ledger_and_credentials() {
        let f = fixture();
        let roots = Roots {
            config_dir: f.roots.config_dir.clone(),
            data_dir: f.roots.data_dir.clone(),
            log_dir: f.roots.log_dir.clone(),
        };
        let secrets = Arc::new(FakeSecrets::new(&["mcp-aaaaaaaa", "mcp-bbbbbbbb"], &[]));
        let s2 = secrets.clone();
        let dest = f.external.join("trash");
        let held = lock_files_for_wipe();
        let (started, waiting) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _ = started.send(());
            let trash = FakeTrash::new(&dest);
            run_wipe(&roots, &["mcp-bbbbbbbb".into()], &[], s2.as_ref(), &trash)
        });
        waiting.recv().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            secrets.deleted.lock().unwrap().is_empty(),
            "run_wipe 应在读清单和删凭据前等待已有写入排空"
        );
        drop(held);
        let report = handle.join().unwrap();
        assert!(report.complete, "{report:?}");
        let deleted = secrets.deleted.lock().unwrap();
        assert!(deleted.iter().any(|u| u == "mcp-aaaaaaaa"));
        assert!(deleted.iter().any(|u| u == "mcp-bbbbbbbb"));
    }

    #[test]
    fn credential_failure_keeps_config_and_ledger_and_can_retry() {
        let f = fixture();
        let canonical_tmp = format!("config.json.{}.tmp", uuid::Uuid::new_v4());
        fs::write(f.cfg.join(&canonical_tmp), "partial").unwrap();
        let secrets = FakeSecrets::new(
            &["api_key", "mcp-aaaaaaaa", "mcp-bbbbbbbb"],
            &["mcp-aaaaaaaa"],
        );
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(!report.complete);
        assert!(f.cfg.join("config.json").exists());
        assert!(f.cfg.join("mcp-secrets.txt").exists());
        assert!(f.cfg.join(&canonical_tmp).exists());
        assert!(f.cfg.join("config.json.tmp").exists());
        assert!(f.cfg.join("config.json.bad-20260101-000000").exists());
        assert!(f.data.join("history.db").exists());
        assert!(f.data.join("回收站").join("lost.txt").exists());
        // 失败的 MCP 密钥仍在；已删掉的 API Key 重试时再次删除是无害的
        assert!(secrets.remaining().contains("mcp-aaaaaaaa"));
        assert!(!secrets.remaining().contains("mcp-bbbbbbbb"));

        let fixed = FakeSecrets::new(&[], &[]);
        for u in secrets.remaining() {
            fixed.present.lock().unwrap().insert(u);
        }
        let report = wipe_fixture(&f, &fixed, &trash);
        assert!(report.complete, "{report:?}");
        assert!(!f.cfg.join("config.json").exists());
        assert!(!f.cfg.join("mcp-secrets.txt").exists());
        assert!(!f.cfg.join(&canonical_tmp).exists());
        assert!(!f.data.join("history.db").exists());
    }

    #[test]
    fn wipes_only_canonical_uuid_config_tmp_and_keeps_lookalikes() {
        let f = fixture();
        let canonical = format!("config.json.{}.tmp", uuid::Uuid::new_v4());
        fs::write(f.cfg.join(&canonical), "partial").unwrap();
        let u = uuid::Uuid::new_v4();
        let lookalikes = [
            "config.json.not-a-uuid.tmp".to_string(),
            format!("config.json.{}.tmp", u.to_string().replace('-', "")),
            format!("config.json.{}.tmp.tmp", u),
            format!("config.json.{}.TMP", u),
            format!("config.json.{}.tmp.bak", u),
            format!("config.json.{}-extra.tmp", u),
            format!("other.json.{}.tmp", u),
            format!("user-config.json.{}.tmp", u),
            format!("config.json.{}.tmp", u.to_string().to_uppercase()),
        ];
        for name in &lookalikes {
            fs::write(f.cfg.join(name), "keep").unwrap();
        }
        let secrets = FakeSecrets::new(&["api_key"], &[]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(report.complete, "{report:?}");
        assert!(!f.cfg.join(&canonical).exists());
        assert!(!f.cfg.join("config.json.tmp").exists());
        assert!(!f.cfg.join("config.json.bad-20260101-000000").exists());
        for name in &lookalikes {
            assert!(f.cfg.join(name).exists(), "近似文件不应删除：{name}");
        }
        assert!(f.data.join("user-note.txt").exists());
        assert!(f.external.join("keep.txt").exists());
    }

    #[test]
    fn linked_uuid_config_tmp_is_not_followed() {
        #[cfg(unix)]
        {
            let f = fixture();
            let outside = f.external.join("outside.txt");
            fs::write(&outside, "keep").unwrap();
            let canonical = format!("config.json.{}.tmp", uuid::Uuid::new_v4());
            let link = f.cfg.join(&canonical);
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            let secrets = FakeSecrets::new(&["api_key"], &[]);
            let trash = FakeTrash::new(&f.external.join("trash"));
            let report = wipe_fixture(&f, &secrets, &trash);
            assert!(!report.complete, "{report:?}");
            assert!(
                report
                    .failures
                    .iter()
                    .any(|s| s.contains("设置文件临时文件") && s.contains("链接")),
                "{report:?}"
            );
            assert!(fs::symlink_metadata(&link).is_ok());
            assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
        }
    }

    #[test]
    fn corrupt_ledger_aborts_without_deleting_anything() {
        let f = fixture();
        fs::write(f.cfg.join("mcp-secrets.txt"), "not-a-secret-name\n").unwrap();
        let secrets = FakeSecrets::new(&["api_key", "mcp-aaaaaaaa"], &[]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(!report.complete);
        assert!(f.cfg.join("mcp-secrets.txt").exists());
        assert!(f.cfg.join("config.json").exists());
        assert!(f.data.join("history.db").exists());
        assert!(f.data.join("回收站").join("lost.txt").exists());
        assert!(secrets.remaining().contains("api_key"));
    }

    #[test]
    fn trash_failure_keeps_file_and_reports_retryable_failure() {
        let f = fixture();
        let secrets = FakeSecrets::new(&["api_key"], &[]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        trash.fail.lock().unwrap().insert("lost.txt".into());
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(!report.complete);
        assert!(f.data.join("回收站").join("lost.txt").exists());
        assert!(report.failures.iter().any(|s| s.contains("回收站")));

        trash.fail.lock().unwrap().clear();
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(report.complete, "{report:?}");
        assert!(!f.data.join("回收站").join("lost.txt").exists());
        assert!(f.external.join("trash").join("lost.txt").exists());
    }

    #[test]
    fn rejects_forbidden_or_linked_root() {
        let f = fixture();
        let secrets = FakeSecrets::new(&[], &[]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = run_wipe(
            &f.roots,
            &[],
            std::slice::from_ref(&f.cfg),
            &secrets,
            &trash,
        );
        assert!(!report.complete);
        assert!(f.cfg.join("config.json").exists());

        #[cfg(unix)]
        {
            let link = f.external.join("data-link");
            std::os::unix::fs::symlink(&f.data, &link).unwrap();
            let roots = Roots {
                config_dir: f.cfg.clone(),
                data_dir: link,
                log_dir: f.log.clone(),
            };
            let report = run_wipe(&roots, &[], &[], &secrets, &trash);
            assert!(!report.complete);
            assert!(f.data.join("history.db").exists());
        }
    }

    #[test]
    fn live_webview_profile_is_preserved_and_reported_as_residual() {
        let f = fixture();
        let secrets = FakeSecrets::new(&["api_key"], &[]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(report.complete, "{report:?}");
        assert!(report
            .residual
            .iter()
            .any(|s| s.contains("WebView 本地配置和界面缓存保留")));
        assert!(f.data.join("EBWebView").join("cache.bin").exists());
        assert!(!f.data.join("history.db").exists());
        assert!(f.external.join("keep.txt").exists());
    }

    #[test]
    fn linked_entry_is_not_followed() {
        #[cfg(unix)]
        {
            let f = fixture();
            let secrets = FakeSecrets::new(&["api_key"], &[]);
            let trash = FakeTrash::new(&f.external.join("trash"));
            let outside = f.external.join("outside-skills");
            fs::create_dir_all(&outside).unwrap();
            fs::write(outside.join("keep.txt"), "keep").unwrap();
            fs::remove_dir_all(f.data.join("技能文件")).unwrap();
            std::os::unix::fs::symlink(&outside, f.data.join("技能文件")).unwrap();
            let report = wipe_fixture(&f, &secrets, &trash);
            assert!(!report.complete);
            assert!(report.failures.iter().any(|s| s.contains("技能文件")));
            assert!(outside.join("keep.txt").exists());
        }
    }

    #[test]
    fn local_storage_ack_matches_token_once() {
        let token = local_ack_prepare();
        assert!(!local_ack_done(&token));
        assert!(!local_ack("wrong"));
        assert!(local_ack(&token));
        assert!(local_ack_done(&token));
        local_ack_clear();
        assert!(!local_ack_done(&token));
    }

    #[test]
    fn report_never_contains_credential_values() {
        let f = fixture();
        let secrets = FakeSecrets::new(&["api_key", "mcp-aaaaaaaa"], &["api_key"]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = wipe_fixture(&f, &secrets, &trash);
        let text = serde_json::to_string(&report).unwrap();
        assert!(!text.contains("mcp-aaaaaaaa"));
        assert!(!text.contains("api_key"));
    }
}
