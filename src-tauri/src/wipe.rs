//! 清除本机数据和密钥（设置 → 通用）。只清悬浮球自己创建、白名单里的文件和系统凭据；
//! 不碰用户原文件、项目里的 `.floatball/handoff.md`、下载目录里的诊断包、自动启动和系统权限。
//!
//! 停写和确认由 commands/wipe.rs 管：先由设置窗口拿一次性确认口令，再凭口令执行；
//! 执行前把写入挡住、关掉数据库和日志句柄。成功（缓存可能留有残留）后应用退出，不立即重启。
//! 回收站和改动备份里是用户文件，尽量移到系统回收站；移不走就保留并报失败，不静默永久删除。

use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// 应用自己的 bundle id（macOS 缓存和 WebKit 目录名）
pub const APP_ID: &str = "com.floatball.desktop";
/// 二次确认口令的有效期
pub const CONFIRM_TTL: Duration = Duration::from_secs(120);

static WIPING: AtomicBool = AtomicBool::new(false);
/// 所有会写应用数据目录的路径先拿这把锁；清除时在文件阶段独占它，防止删完又被写回
static WRITE_LOCK: Mutex<()> = Mutex::new(());
/// 等主 WebView 清完 localStorage 的确认
static LOCAL_CLEAR: Mutex<Option<(String, bool)>> = Mutex::new(None);

/// 是否已经进入清除流程（停写保护，成功后进程退出；失败后保持停写，允许重试）
pub(crate) fn is_wiping() -> bool {
    WIPING.load(Ordering::SeqCst)
}

pub(crate) fn block_writes() {
    WIPING.store(true, Ordering::SeqCst);
}

/// 写应用数据前先拿锁，再检查停写；清除进入文件阶段后不会再有任何写回
pub(crate) fn lock_writes() -> Result<MutexGuard<'static, ()>, String> {
    let guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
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
    pub cache_dirs: Vec<PathBuf>,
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
        let home = PathBuf::from(
            std::env::var_os("HOME").ok_or_else(|| "找不到用户目录".to_string())?,
        );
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
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn canonical_existing(p: &Path) -> PathBuf {
    crate::agent::guard::canon(p).unwrap_or_else(|_| p.to_path_buf())
}

fn same_path(a: &Path, b: &Path) -> bool {
    crate::agent::guard::within(a, b) && crate::agent::guard::within(b, a)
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
    let real = crate::agent::guard::canon(root)
        .map_err(|_| "无法解析应用目录".to_string())?;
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

fn validate_cache_root(
    cache: &Path,
    mandatory: &[&Path],
    forbidden: &[PathBuf],
) -> Result<Option<PathBuf>, String> {
    let Some(real) = validate_root(cache, forbidden)? else {
        return Ok(None);
    };
    if real.file_name().and_then(|n| n.to_str()) != Some(APP_ID) {
        return Err("身份不确定".into());
    }
    if mandatory.iter().copied().any(|root| {
        same_path(root, &real)
            || crate::agent::guard::within(root, &real)
            || crate::agent::guard::within(&real, root)
    }) {
        return Err("与应用数据目录重叠".into());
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
                report.failures.push(format!("{label} 不是普通文件，未删除"));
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

fn remove_tree_cache(path: &Path, label: &str, report: &mut WipeReport) {
    match delete_tree_safe(path) {
        Ok(n) => report.deleted += n,
        Err(TreeErr::Link) => report
            .residual
            .push(format!("{label} 含链接或重解析点，未清理")),
        Err(TreeErr::Io) => report.residual.push(format!("{label} 未完全清理")),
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
        report.failures.push(format!("{label} 不是普通文件夹，未处理"));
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
            report.failures.push(format!("{label} 中有链接或重解析点，未处理"));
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
                report.failures.push(format!("{label} 中有文件未能移到系统回收站"));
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
        }
    }
}

fn clean_cache_root(root: &Path, report: &mut WipeReport) {
    let rd = match fs::read_dir(root) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            report.residual.push("界面缓存未清理".into());
            return;
        }
    };
    let mut failed = false;
    for entry in rd {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                failed = true;
                continue;
            }
        };
        match delete_tree_safe(&entry.path()) {
            Ok(n) => report.deleted += n,
            Err(TreeErr::Link | TreeErr::Io) => failed = true,
        }
    }
    if failed {
        report.residual.push("界面缓存未完全清理".into());
    } else if fs::read_dir(root).is_ok_and(|mut rd| rd.next().is_none()) {
        let _ = fs::remove_dir(root);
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
    let mandatory = [
        config_root.as_deref(),
        data_root.as_deref(),
        log_root.as_deref(),
    ];
    let mandatory: Vec<&Path> = mandatory.into_iter().flatten().collect();
    let mut cache_roots: Vec<PathBuf> = vec![];
    for cache in &roots.cache_dirs {
        match validate_cache_root(cache, &mandatory, &forbidden) {
            Ok(Some(real)) => cache_roots.push(real),
            Ok(None) => {}
            Err(e) => report.residual.push(format!("界面缓存未清理：{e}")),
        }
    }

    // 清单先严格校验；损坏或读不了时保持原样，不做任何删除
    let ledger_names = match config_root.as_ref() {
        Some(root) => match read_ledger(root) {
            Ok(v) => v,
            Err(_) => {
                report.failures.push(
                    "MCP 密钥清单读取失败或格式异常，已保留且未删除其他数据".into(),
                );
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

    // 凭据已清完，再删文件。拿到写锁后其他写入都不能再落盘；清单在配置前删；任何一项失败都会保留其余项供重试。
    let _files = lock_files_for_wipe();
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
        remove_file_at(&root.join("config.json.tmp"), "设置文件临时文件", &mut report);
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
        remove_tree_cache(&root.join("EBWebView"), "界面缓存", &mut report);
    }
    if let Some(root) = &log_root {
        remove_file_at(&root.join("floatball.log"), "日志", &mut report);
    }
    for root in &cache_roots {
        clean_cache_root(root, &mut report);
    }

    report.complete = report.failures.is_empty();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Mutex;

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
        cache: PathBuf,
        external: PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        let cfg = base.join("cfg");
        let data = base.join("data");
        let log = base.join("log");
        let cache = base.join(APP_ID);
        let external = base.join("external");
        for d in [&cfg, &data, &log, &cache, &external] {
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
        fs::write(cache.join("web.bin"), "cache").unwrap();
        fs::write(external.join("keep.txt"), "keep").unwrap();
        Fixture {
            _tmp: tmp,
            roots: Roots {
                config_dir: cfg.clone(),
                data_dir: data.clone(),
                log_dir: log.clone(),
                cache_dirs: vec![cache.clone()],
            },
            cfg,
            data,
            log,
            cache,
            external,
        }
    }

    fn wipe_fixture(f: &Fixture, secrets: &FakeSecrets, trash: &FakeTrash) -> WipeReport {
        run_wipe(&f.roots, &["keyring:mcp-bbbbbbbb".into()], &[], secrets, trash)
    }

    #[test]
    fn gate_requires_two_steps_and_rejects_expiry_and_reuse() {
        let mut gate = Gate::default();
        let now = Instant::now();
        let token = gate.prepare_at(now).unwrap();
        assert!(gate.begin_at(now, "wrong").is_err());
        let token2 = gate.prepare_at(now).unwrap();
        assert!(gate.begin_at(now + CONFIRM_TTL + Duration::from_secs(1), &token2).is_err());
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
        assert!(report.residual.is_empty(), "{report:?}");
        assert!(secrets.remaining().is_empty(), "{:?}", secrets.remaining());
        assert_eq!(trash.moved.lock().unwrap().len(), 2);
        assert!(f.external.join("trash").join("lost.txt").exists());
        assert!(f.external.join("trash").join("task").exists());
        assert!(!f.cfg.join("config.json").exists());
        assert!(!f.cfg.join("mcp-secrets.txt").exists());
        assert!(!f.data.join("history.db").exists());
        assert!(!f.data.join("EBWebView").exists());
        assert!(!f.log.join("floatball.log").exists());
        assert!(!f.cache.join("web.bin").exists());
        // 不在白名单里的文件、外部文件、回收站里的原文件不能丢
        assert!(f.data.join("user-note.txt").exists());
        assert!(f.external.join("keep.txt").exists());
        assert!(!report.failures.iter().any(|s| s.contains("secret-value")));
    }

    #[test]
    fn credential_failure_keeps_config_and_ledger_and_can_retry() {
        let f = fixture();
        let secrets = FakeSecrets::new(
            &["api_key", "mcp-aaaaaaaa", "mcp-bbbbbbbb"],
            &["mcp-aaaaaaaa"],
        );
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = wipe_fixture(&f, &secrets, &trash);
        assert!(!report.complete);
        assert!(f.cfg.join("config.json").exists());
        assert!(f.cfg.join("mcp-secrets.txt").exists());
        assert!(f.data.join("history.db").exists());
        assert!(f.data.join("回收站").join("lost.txt").exists());
        // 失败的 MCP 密钥仍在；已删掉的 API Key 重试时再次删除是无害的
        assert!(secrets.remaining().contains("mcp-aaaaaaaa"));
        assert!(!secrets.remaining().contains("mcp-bbbbbbbb"));

        let mut fixed = FakeSecrets::new(&[], &[]);
        for u in secrets.remaining() {
            fixed.present.lock().unwrap().insert(u);
        }
        let report = wipe_fixture(&f, &fixed, &trash);
        assert!(report.complete, "{report:?}");
        assert!(!f.cfg.join("config.json").exists());
        assert!(!f.cfg.join("mcp-secrets.txt").exists());
        assert!(!f.data.join("history.db").exists());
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
        let report = run_wipe(&f.roots, &[], &[f.cfg.clone()], &secrets, &trash);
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
                cache_dirs: vec![],
            };
            let report = run_wipe(&roots, &[], &[], &secrets, &trash);
            assert!(!report.complete);
            assert!(f.data.join("history.db").exists());
        }
    }

    #[test]
    fn cache_failure_is_reported_as_residual_not_blocking() {
        #[cfg(not(unix))]
        {
            return;
        }
        #[cfg(unix)]
        {
            let f = fixture();
            let secrets = FakeSecrets::new(&["api_key"], &[]);
            let trash = FakeTrash::new(&f.external.join("trash"));
            // 把界面缓存目录变成链接，模拟无法安全清理
            fs::remove_dir_all(&f.cache).unwrap();
            std::os::unix::fs::symlink(&f.external, &f.cache).unwrap();
            let report = wipe_fixture(&f, &secrets, &trash);
            assert!(report.complete, "{report:?}");
            assert!(report.residual.iter().any(|s| s.contains("缓存")));
            assert!(f.external.join("keep.txt").exists());
        }
    }

    #[test]
    fn linked_entry_is_not_followed() {
        #[cfg(not(unix))]
        {
            return;
        }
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
    fn cache_root_must_be_app_exclusive_and_not_overlap() {
        // 身份不确定的缓存目录不扫，里面的文件保留
        let f = fixture();
        let wrong = f.external.join("not-app-cache");
        fs::create_dir_all(&wrong).unwrap();
        fs::write(wrong.join("keep.txt"), "keep").unwrap();
        let roots = Roots {
            config_dir: f.cfg.clone(),
            data_dir: f.data.clone(),
            log_dir: f.log.clone(),
            cache_dirs: vec![wrong.clone()],
        };
        let secrets = FakeSecrets::new(&["api_key"], &[]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = run_wipe(&roots, &[], &[], &secrets, &trash);
        assert!(report.complete);
        assert!(report.residual.iter().any(|s| s.contains("身份不确定")));
        assert!(wrong.join("keep.txt").exists());

        // 与应用数据目录重叠的缓存目录不扫
        let f = fixture();
        let inside = f.data.join(APP_ID);
        fs::create_dir_all(&inside).unwrap();
        fs::write(inside.join("keep.txt"), "keep").unwrap();
        let roots = Roots {
            config_dir: f.cfg.clone(),
            data_dir: f.data.clone(),
            log_dir: f.log.clone(),
            cache_dirs: vec![inside.clone()],
        };
        let secrets = FakeSecrets::new(&["api_key"], &[]);
        let trash = FakeTrash::new(&f.external.join("trash"));
        let report = run_wipe(&roots, &[], &[], &secrets, &trash);
        assert!(report.complete);
        assert!(report.residual.iter().any(|s| s.contains("重叠")));
        assert!(inside.join("keep.txt").exists());

        // 缓存目录是数据目录的祖先也不扫
        let tmp = tempfile::tempdir().unwrap();
        let ancestor = tmp.path().join(APP_ID);
        let data = ancestor.join("data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("keep.txt"), "keep").unwrap();
        let real_ancestor = crate::agent::guard::canon(&ancestor).unwrap();
        let real_data = crate::agent::guard::canon(&data).unwrap();
        assert!(validate_cache_root(&ancestor, &[real_data.as_path()], &[]).is_err());
        assert!(real_ancestor.join("data").join("keep.txt").exists());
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
