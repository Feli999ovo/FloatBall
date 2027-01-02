//! Agent 改过的文件，供界面撤回。原位置与备份只由后端记录。
//! 改动记录存在 history.db 的 file_changes 表（见 store::migrate），程序重启后仍能撤回；
//! 超过 7 天的记录连同备份一起清理（只留一条「已过期」的说明给历史对话看）。
use rusqlite::{params, Connection};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

use crate::error::{AppError, ErrorKind};

/// 能撤回
pub const ACTIVE: &str = "active";
/// 已经撤回过
pub const UNDONE: &str = "undone";
/// 超过 7 天，备份已清理，不能撤回
pub const EXPIRED: &str = "expired";

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub id: String,
    pub path: PathBuf,
    /// 修改 / 新建 / 删除
    pub kind: &'static str,
    pub backup: Option<PathBuf>,
    pub agent_id: String,
    /// 所属的一轮对话（前端发起 chat 时的 id）
    pub task_id: String,
    /// 改动时间（毫秒）
    pub created: i64,
    /// active（能撤回）/ undone（已撤回）/ expired（超过 7 天，备份已清理）
    pub status: &'static str,
    /// 改动后文件的指纹（长度、内容哈希）；之后又被改过时撤回要再确认一次
    #[serde(skip)]
    after: Option<Fingerprint>,
    /// 已经归到哪个历史对话（回复存进历史时才知道）
    #[serde(skip)]
    conv_id: Option<i64>,
    #[serde(skip)]
    order: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fingerprint {
    len: u64,
    hash: u64,
}

struct Inner {
    entries: HashMap<String, Change>,
    next: u64,
    /// None：只在内存里（测试，或数据库打不开时照常能用，只是重启后找不回）
    db: Option<Connection>,
    /// 数据目录：在它里面的备份路径按相对路径存，便携版整个搬走后照样找得到
    data_dir: PathBuf,
}

pub struct Changes(Mutex<Inner>);

impl Default for Changes {
    fn default() -> Self {
        Changes(Mutex::new(Inner {
            entries: HashMap::new(),
            next: 0,
            db: None,
            data_dir: PathBuf::new(),
        }))
    }
}

fn now_ms(now: SystemTime) -> i64 {
    match now.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

/// FNV-1a 64 位：简单、各平台各版本结果一样，只用来判断文件之后有没有被改过（不是安全用途）
#[derive(Clone, Copy)]
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn update(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = Fnv::new();
    h.update(bytes);
    h.0
}

/// 文件现在的指纹；文件不在返回 None。长度和记下的不一样就不用再读内容。
fn fingerprint(path: &Path, expect: Option<Fingerprint>) -> io::Result<Option<Fingerprint>> {
    let len = match stamp(path)? {
        Some((_, len)) => len,
        None => return Ok(None),
    };
    if expect.is_none_or(|e| e.len != len) {
        return Ok(Some(Fingerprint { len, hash: 0 }));
    }
    let mut file = fs::File::open(path)?;
    let (mut h, mut buf) = (Fnv::new(), vec![0u8; 64 * 1024]);
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(Some(Fingerprint { len, hash: h.0 }))
}

fn kind_of(s: &str) -> Option<&'static str> {
    ["修改", "新建", "删除"].into_iter().find(|k| *k == s)
}

fn status_of(s: &str) -> Option<&'static str> {
    [ACTIVE, UNDONE, EXPIRED].into_iter().find(|k| *k == s)
}

fn stamp(path: &Path) -> io::Result<Option<(SystemTime, u64)>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some((meta.modified()?, meta.len()))),
        Ok(_) => Err(io::Error::other("目标不是普通文件")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn filename(path: &Path) -> &std::ffi::OsStr {
    path.file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("文件"))
}

/// 把写好的 `from` 放到 `to`：**`to` 已经存在就报 AlreadyExists，绝不覆盖**（别的程序刚好在这一刻建了同名文件也不会被冲掉）。
/// 用系统自带的「不覆盖改名」，比硬链接通用：FAT32 / exFAT 的 U 盘、一部分网络盘不支持硬链接。
/// 改名成功后 `from` 已经不存在。
fn place_new(from: &Path, to: &Path) -> io::Result<()> {
    match rename_no_replace(from, to) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => place_new_fallback(from, to),
        r => r,
    }
}

#[cfg(windows)]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (f, t) = (wide(from), wide(to));
    // 标志 0 = 不带 MOVEFILE_REPLACE_EXISTING：目标已存在就失败
    if unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), 0) } != 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    // ERROR_ALREADY_EXISTS(183) / ERROR_FILE_EXISTS(80)
    Err(if matches!(e.raw_os_error(), Some(183) | Some(80)) {
        io::Error::from(io::ErrorKind::AlreadyExists)
    } else {
        e
    })
}

#[cfg(target_os = "macos")]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| {
        std::ffi::CString::new(p.as_os_str().as_bytes())
            .map_err(|_| io::Error::other("路径里有空字符"))
    };
    let (f, t) = (c(from)?, c(to)?);
    if unsafe { libc::renamex_np(f.as_ptr(), t.as_ptr(), libc::RENAME_EXCL) } == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    // 这个文件系统不支持 RENAME_EXCL（ENOTSUP / EINVAL）→ 走后备办法
    Err(
        if matches!(e.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::EINVAL)) {
            io::Error::from(io::ErrorKind::Unsupported)
        } else {
            e
        },
    )
}

#[cfg(not(any(windows, target_os = "macos")))]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    // 没有统一的不覆盖改名（Linux 上用硬链接；不支持就走后备办法）
    match fs::hard_link(from, to) {
        Ok(()) => {
            let _ = fs::remove_file(from);
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => Err(io::Error::from(io::ErrorKind::Unsupported)),
    }
}

/// 后备办法（文件系统连不覆盖改名都不支持）：`create_new` 保证目标已存在就报错、绝不覆盖；
/// 代价是写到一半出错时目标位置会留下不完整的文件——所以出错就把它删掉。
fn place_new_fallback(from: &Path, to: &Path) -> io::Result<()> {
    let mut src = fs::File::open(from)?;
    let mut dst = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let copied = io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all());
    drop(dst);
    if let Err(e) = copied {
        let _ = fs::remove_file(to);
        return Err(e);
    }
    let _ = fs::remove_file(from);
    Ok(())
}

fn staged_copy(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let parent = to
        .parent()
        .ok_or_else(|| io::Error::other("文件没有上级目录"))?;
    let staging = parent.join(format!(".floatball-{}", uuid::Uuid::new_v4()));
    if let Err(e) = fs::copy(from, &staging) {
        let _ = fs::remove_file(&staging);
        return Err(e);
    }
    let result = if replace {
        fs::rename(&staging, to)
    } else {
        place_new(&staging, to)
    };
    let _ = fs::remove_file(staging);
    result
}

fn to_trash(path: &Path, trash: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(trash)?;
    let mut name = std::ffi::OsString::from(format!("{}-", uuid::Uuid::new_v4()));
    name.push(filename(path));
    let dest = trash.join(name);
    if fs::rename(path, &dest).is_err() {
        staged_copy(path, &dest, false)?;
        if let Err(e) = fs::remove_file(path) {
            let _ = fs::remove_file(&dest);
            return Err(e);
        }
    }
    Ok(dest)
}

impl Inner {
    fn store_path(&self, p: &Path) -> Option<String> {
        let rel = if self.data_dir.as_os_str().is_empty() {
            p
        } else {
            p.strip_prefix(&self.data_dir).unwrap_or(p)
        };
        rel.to_str().map(str::to_owned)
    }

    fn load_path(&self, s: &str) -> PathBuf {
        let p = PathBuf::from(s);
        if p.is_relative() && !self.data_dir.as_os_str().is_empty() {
            self.data_dir.join(p)
        } else {
            p
        }
    }

    fn insert(&mut self, mut change: Change) {
        change.order = self.next;
        self.next += 1;
        if let Some(db) = &self.db {
            let backup = change.backup.as_deref().map(|b| self.store_path(b));
            let (Some(path), Some(backup)) = (
                change.path.to_str().map(str::to_owned),
                backup.unwrap_or(Some(String::new())),
            ) else {
                log::warn!("改动路径不是有效文字，只记在内存里");
                self.entries.insert(change.id.clone(), change);
                return;
            };
            let r = db.execute(
                "INSERT INTO file_changes(id,task_id,conv_id,agent_id,path,kind,backup,after_len,after_hash,created,status)
                 VALUES(?1,?2,NULL,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    change.id,
                    change.task_id,
                    change.agent_id,
                    path,
                    change.kind,
                    (!backup.is_empty()).then_some(backup),
                    change.after.map(|f| f.len as i64),
                    change.after.map(|f| format!("{:016x}", f.hash)),
                    change.created,
                    change.status
                ],
            );
            if let Err(e) = r {
                log::error!("保存改动记录失败：{e}");
            }
        }
        self.entries.insert(change.id.clone(), change);
    }

    fn save_status(&self, change: &Change) {
        if let Some(db) = &self.db {
            let backup = change.backup.as_deref().and_then(|b| self.store_path(b));
            if let Err(e) = db.execute(
                "UPDATE file_changes SET status=?2, backup=?3 WHERE id=?1",
                params![change.id, change.status, backup],
            ) {
                log::error!("更新改动记录失败：{e}");
            }
        }
    }

    /// 超过 7 天的改动：删掉修改前的备份（在「改动备份」里，原本也只留 7 天），记录一起清掉。
    /// 已经归到历史对话的留一条不带备份的说明（界面显示「不可撤回」并说明原因），
    /// 对话删掉时数据库按外键一起删掉；没归到对话的（临时对话、出错没存的）直接删掉。
    /// 删除的文件在悬浮球回收站里，那是用户自己的文件，不自动永久删除，只是不再能一键撤回。
    fn prune(&mut self, now: SystemTime) {
        let limit = now_ms(now) - RETENTION.as_millis() as i64;
        let old: Vec<String> = self
            .entries
            .values()
            .filter(|c| {
                c.created < limit
                    && (c.conv_id.is_none() || c.status == ACTIVE || c.backup.is_some())
            })
            .map(|c| c.id.clone())
            .collect();
        for id in old {
            let Some(mut change) = self.entries.remove(&id) else {
                continue;
            };
            if change.kind == "修改" {
                if let Some(backup) = &change.backup {
                    match fs::remove_file(backup) {
                        Ok(()) => {
                            if let Some(dir) = backup.parent() {
                                let _ = fs::remove_dir(dir); // 空了才删得掉
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => log::warn!("清理改动备份失败：{e}"),
                    }
                }
            }
            if change.conv_id.is_none() {
                if let Some(db) = &self.db {
                    if let Err(e) = db.execute("DELETE FROM file_changes WHERE id=?1", [&id]) {
                        log::error!("删除过期改动记录失败：{e}");
                    }
                }
                continue;
            }
            if change.status == ACTIVE {
                change.status = EXPIRED;
            }
            change.backup = None;
            change.after = None;
            self.save_status(&change);
            self.entries.insert(id, change);
        }
    }
}

impl Changes {
    /// 打开 history.db 里的改动表并读出所有记录。数据库打不开、表坏了都不影响启动：
    /// 记一条日志，退回只在内存里记（这次运行内照常能撤回）。读不懂的单条记录跳过。
    pub fn open(db: &Path, data_dir: &Path) -> Changes {
        let changes = Changes::default();
        {
            let mut inner = changes.0.lock().unwrap();
            inner.data_dir = data_dir.to_path_buf();
            let conn = Connection::open(db).and_then(|c| {
                crate::store::migrate(&c)?;
                Ok(c)
            });
            match conn {
                Ok(conn) => {
                    inner.db = Some(conn);
                    if let Err(e) = load(&mut inner) {
                        log::error!("读取改动记录失败，这次只在内存里记：{e}");
                        inner.entries.clear();
                        inner.db = None;
                    }
                }
                Err(e) => log::error!("打开改动记录失败，这次只在内存里记：{e}"),
            }
        }
        changes
    }

    /// 清除数据前关掉数据库连接并清空内存，之后不再回写 history.db
    pub fn close_for_wipe(&self) {
        let mut inner = self.0.lock().unwrap();
        inner.db = None;
        inner.entries.clear();
    }

    /// 清理超过 7 天的改动记录和备份（启动时调用；列出、撤回前也会顺手清一次）
    pub fn prune(&self, now: SystemTime) {
        if crate::wipe::is_wiping() {
            return;
        }
        self.0.lock().unwrap().prune(now);
    }

    /// 这一轮的回复存进历史对话后，把它的改动归到这个对话
    pub fn link(&self, task_id: &str, conv_id: i64) {
        if crate::wipe::is_wiping() {
            return;
        }
        let mut inner = self.0.lock().unwrap();
        let mut any = false;
        for c in inner.entries.values_mut() {
            if c.task_id == task_id {
                c.conv_id = Some(conv_id);
                any = true;
            }
        }
        if !any {
            return;
        }
        if let Some(db) = &inner.db {
            if let Err(e) = db.execute(
                "UPDATE file_changes SET conv_id=?2 WHERE task_id=?1",
                params![task_id, conv_id],
            ) {
                log::error!("改动记录归到对话失败：{e}");
            }
        }
    }

    /// 某一轮的改动，按发生先后排
    pub fn list(&self, task_id: &str) -> Vec<Change> {
        let mut inner = self.0.lock().unwrap();
        inner.prune(SystemTime::now());
        let mut list: Vec<Change> = inner
            .entries
            .values()
            .filter(|c| c.task_id == task_id)
            .cloned()
            .collect();
        list.sort_by_key(|c| c.order);
        list
    }

    pub fn write(
        &self,
        path: &Path,
        content: &str,
        directory: &Path,
        sequence: &str,
        agent_id: &str,
        task_id: &str,
    ) -> io::Result<Change> {
        if crate::wipe::is_wiping() {
            return Err(io::Error::other("正在清除全部数据和密钥"));
        }
        let mut inner = self.0.lock().unwrap();
        if crate::wipe::is_wiping() {
            return Err(io::Error::other("正在清除全部数据和密钥"));
        }
        let path = std::path::absolute(path)?;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("文件没有上级目录"))?;
        let id = uuid::Uuid::new_v4().to_string();
        let before = stamp(&path)?;
        let backup = if before.is_some() {
            fs::create_dir_all(directory)?;
            let mut name = std::ffi::OsString::from(format!("{sequence}-"));
            name.push(filename(&path));
            let backup = directory.join(name);
            fs::copy(&path, &backup)?;
            Some(backup)
        } else {
            None
        };
        fs::create_dir_all(parent)?;
        let staging = parent.join(format!(".floatball-{id}"));
        let result: io::Result<()> = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&staging)?;
            file.write_all(content.as_bytes())?;
            if let Some(backup) = &backup {
                file.set_permissions(fs::metadata(backup)?.permissions())?;
            }
            drop(file);
            if stamp(&path)? != before {
                return Err(io::Error::other("文件已经变化，请重新尝试"));
            }
            if before.is_some() {
                fs::rename(&staging, &path)?;
            } else {
                place_new(&staging, &path)?;
            }
            Ok(())
        })();
        let _ = fs::remove_file(staging);
        result?;
        let change = Change {
            id,
            path: path.clone(),
            kind: if before.is_some() { "修改" } else { "新建" },
            backup,
            agent_id: agent_id.into(),
            task_id: task_id.into(),
            created: now_ms(SystemTime::now()),
            status: ACTIVE,
            after: Some(Fingerprint {
                len: content.len() as u64,
                hash: hash_bytes(content.as_bytes()),
            }),
            conv_id: None,
            order: 0,
        };
        inner.insert(change.clone());
        Ok(change)
    }

    pub fn delete(
        &self,
        path: &Path,
        trash: &Path,
        agent_id: &str,
        task_id: &str,
    ) -> io::Result<Change> {
        if crate::wipe::is_wiping() {
            return Err(io::Error::other("正在清除全部数据和密钥"));
        }
        let mut inner = self.0.lock().unwrap();
        if crate::wipe::is_wiping() {
            return Err(io::Error::other("正在清除全部数据和密钥"));
        }
        let path = std::path::absolute(path)?;
        if stamp(&path)?.is_none() {
            return Err(io::Error::other("找不到这个文件（文件夹不能删）"));
        }
        let backup = to_trash(&path, trash)?;
        let change = Change {
            id: uuid::Uuid::new_v4().to_string(),
            path,
            kind: "删除",
            backup: Some(backup),
            agent_id: agent_id.into(),
            task_id: task_id.into(),
            created: now_ms(SystemTime::now()),
            status: ACTIVE,
            after: None,
            conv_id: None,
            order: 0,
        };
        inner.insert(change.clone());
        Ok(change)
    }

    pub fn undo(&self, id: &str, confirm_changed: bool, trash: &Path) -> Result<bool, AppError> {
        if crate::wipe::is_wiping() {
            return Err(AppError::new(ErrorKind::Conflict, "正在清除全部数据和密钥"));
        }
        let mut inner = self.0.lock().unwrap();
        if crate::wipe::is_wiping() {
            return Err(AppError::new(ErrorKind::Conflict, "正在清除全部数据和密钥"));
        }
        inner.prune(SystemTime::now());
        let change = inner
            .entries
            .get(id)
            .ok_or_else(|| AppError::new(ErrorKind::Conflict, "找不到这条改动，可能已经撤回"))?;
        match change.status {
            UNDONE => {
                return Err(AppError::new(ErrorKind::Conflict, "这条改动已经撤回"));
            }
            EXPIRED => {
                return Err(AppError::new(
                    ErrorKind::Conflict,
                    "超过 7 天，备份已清理，不能撤回",
                ));
            }
            _ => {}
        }
        let path = &change.path;
        let current = fingerprint(path, change.after)?;
        if change.kind == "删除" && current.is_some() {
            return Err(AppError::new(
                ErrorKind::Conflict,
                "原位置已经有同名文件，没有撤回",
            ));
        }
        if change.after != current && !confirm_changed {
            return Ok(false);
        }
        match change.kind {
            "新建" if current.is_some() => {
                to_trash(path, trash)?;
            }
            "新建" => {}
            "修改" | "删除" => {
                let backup = change
                    .backup
                    .as_deref()
                    .ok_or_else(|| AppError::new(ErrorKind::Internal, "找不到备份"))?;
                if !backup.exists() {
                    return Err(AppError::new(
                        ErrorKind::Conflict,
                        "备份已经不在了，不能撤回",
                    ));
                }
                staged_copy(backup, path, change.kind == "修改" && current.is_some()).map_err(
                    |e| {
                        if change.kind == "删除" && e.kind() == io::ErrorKind::AlreadyExists {
                            AppError::new(ErrorKind::Conflict, "原位置已经有同名文件，没有撤回")
                        } else {
                            e.into()
                        }
                    },
                )?;
                if change.kind == "删除" {
                    let _ = fs::remove_file(backup);
                }
            }
            _ => return Err(AppError::new(ErrorKind::Invalid, "未知改动")),
        }
        let mut change = change.clone();
        change.status = UNDONE;
        if change.kind == "删除" {
            change.backup = None; // 已经移回原位置
        }
        inner.save_status(&change);
        inner.entries.insert(change.id.clone(), change);
        Ok(true)
    }
}

fn load(inner: &mut Inner) -> rusqlite::Result<()> {
    type Row = (
        String,
        String,
        Option<i64>,
        String,
        String,
        String,
        Option<String>,
        Option<i64>,
        Option<String>,
        i64,
        String,
    );
    let rows: Vec<rusqlite::Result<Row>> = {
        let db = inner.db.as_ref().expect("db");
        let mut st = db.prepare(
            "SELECT id,task_id,conv_id,agent_id,path,kind,backup,after_len,after_hash,created,status
             FROM file_changes ORDER BY rowid",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
            ))
        })?;
        rows.collect()
    };
    for row in rows {
        // 单条读不懂（类型不对、未知的种类或状态）就跳过，不影响其他记录和启动
        let Ok((id, task_id, conv_id, agent_id, path, kind, backup, len, hash, created, status)) =
            row
        else {
            log::warn!("跳过一条读不懂的改动记录");
            continue;
        };
        let (Some(kind), Some(status)) = (kind_of(&kind), status_of(&status)) else {
            log::warn!("跳过一条读不懂的改动记录 {id}");
            continue;
        };
        let after = match (len, hash.as_deref().map(|h| u64::from_str_radix(h, 16))) {
            (Some(len), Some(Ok(hash))) if len >= 0 => Some(Fingerprint {
                len: len as u64,
                hash,
            }),
            (None, None) => None,
            _ => {
                log::warn!("跳过一条指纹读不懂的改动记录 {id}");
                continue;
            }
        };
        let change = Change {
            id: id.clone(),
            path: PathBuf::from(path),
            kind,
            backup: backup.as_deref().map(|b| inner.load_path(b)),
            agent_id,
            task_id,
            created,
            status,
            after,
            conv_id,
            order: inner.next,
        };
        inner.next += 1;
        inner.entries.insert(id, change);
    }
    Ok(())
}

/// 清理「改动备份」下超过 7 天的目录：老版本留下的、没有记录对应的备份也一起清掉
pub fn prune_dirs(root: &Path, now: SystemTime) {
    if crate::wipe::is_wiping() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > RETENTION))
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// 悬浮球回收站里有多少文件、一共多大（设置「通用」页显示）
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct TrashInfo {
    pub files: u64,
    pub bytes: u64,
}

/// 递归统计回收站里的文件数和总大小。目录不存在或读不了的部分按 0 算，不报错；
/// 不跟随符号链接（链接本身算一个文件）
pub fn trash_info(dir: &Path) -> TrashInfo {
    let mut info = TrashInfo::default();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                info.files += 1;
                info.bytes += meta.len();
            }
        }
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_and_undo_modified_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.txt");
        let trash = dir.path().join("trash");
        let changes = Changes::default();
        fs::write(&path, "旧的").unwrap();
        let change = changes
            .write(&path, "新的", &dir.path().join("backup"), "1", "lead", "t1")
            .unwrap();
        assert_eq!(change.kind, "修改");
        assert_eq!(fs::read_to_string(change.backup.unwrap()).unwrap(), "旧的");
        fs::write(&path, "外部又改过了").unwrap();
        assert_eq!(changes.undo(&change.id, false, &trash), Ok(false));
        assert_eq!(fs::read_to_string(&path).unwrap(), "外部又改过了");
        assert_eq!(changes.undo(&change.id, true, &trash), Ok(true));
        assert_eq!(fs::read_to_string(&path).unwrap(), "旧的");
        assert!(changes.undo(&change.id, true, &trash).is_err());
    }

    #[test]
    fn undo_creation_and_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.txt");
        let trash = dir.path().join("trash");
        let changes = Changes::default();
        let created = changes
            .write(&path, "初稿", &dir.path().join("backup"), "1", "lead", "t1")
            .unwrap();
        assert_eq!(created.kind, "新建");
        assert_eq!(changes.undo(&created.id, false, &trash), Ok(true));
        assert!(!path.exists());
        let moved = fs::read_dir(&trash)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read_to_string(moved).unwrap(), "初稿");
        fs::write(&path, "待删除").unwrap();
        let deleted = changes.delete(&path, &trash, "lead", "t1").unwrap();
        assert_eq!(deleted.kind, "删除");
        fs::write(&path, "同名新文件").unwrap();
        assert_eq!(
            changes.undo(&deleted.id, false, &trash),
            Err(AppError::new(
                ErrorKind::Conflict,
                "原位置已经有同名文件，没有撤回"
            ))
        );
        fs::remove_file(&path).unwrap();
        assert_eq!(changes.undo(&deleted.id, false, &trash), Ok(true));
        assert_eq!(fs::read_to_string(path).unwrap(), "待删除");
        assert!(!deleted.backup.unwrap().exists());
    }

    #[test]
    fn place_new_never_overwrites_and_moves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("from"), dir.path().join("to"));
        fs::write(&from, "新内容").unwrap();
        place_new(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "新内容");
        assert!(!from.exists(), "放过去后源文件不再存在");
        // 目标已经有文件：报 AlreadyExists，目标原样、源文件还在
        fs::write(&from, "另一份").unwrap();
        let err = place_new(&from, &to).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&to).unwrap(), "新内容");
        assert_eq!(fs::read_to_string(&from).unwrap(), "另一份");
    }

    #[test]
    fn fallback_for_filesystems_without_rename_excl_never_overwrites() {
        // 硬链接和 RENAME_EXCL 都不支持的盘（FAT32 / exFAT / 部分网络盘）走这条路
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("from"), dir.path().join("to"));
        fs::write(&from, "完整内容").unwrap();
        place_new_fallback(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "完整内容");
        assert!(!from.exists());
        fs::write(&from, "另一份").unwrap();
        let err = place_new_fallback(&from, &to).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read_to_string(&to).unwrap(),
            "完整内容",
            "后备办法也不覆盖已有文件"
        );
        // 源文件打不开：不留下目标
        let missing = dir.path().join("nope");
        let to2 = dir.path().join("to2");
        assert!(place_new_fallback(&missing, &to2).is_err());
        assert!(!to2.exists());
    }

    #[test]
    fn new_file_write_leaves_no_staging_files() {
        let dir = tempfile::tempdir().unwrap();
        let (target, backups) = (dir.path().join("新.txt"), dir.path().join("b"));
        let changes = Changes::default();
        let change = changes
            .write(&target, "你好", &backups, "1", "lead", "t1")
            .unwrap();
        assert_eq!(change.kind, "新建");
        assert_eq!(fs::read_to_string(&target).unwrap(), "你好");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|n| !n.starts_with(".floatball-")),
            "临时文件已清理 {names:?}"
        );
        // 同一位置刚好被别的程序建了文件：写入失败，对方的文件原样
        let other = dir.path().join("别人的.txt");
        let staged = other.parent().unwrap().join(".floatball-x");
        fs::write(&other, "别人的").unwrap();
        fs::write(&staged, "我的").unwrap();
        assert_eq!(
            place_new(&staged, &other).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&other).unwrap(), "别人的");
    }

    #[test]
    fn prune_only_expired_directories() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("task");
        let file = dir.path().join("keep");
        fs::create_dir(&old).unwrap();
        fs::write(&file, "keep").unwrap();
        let modified = fs::metadata(&old).unwrap().modified().unwrap();
        prune_dirs(dir.path(), modified + RETENTION);
        assert!(old.exists());
        prune_dirs(dir.path(), modified + RETENTION + Duration::from_secs(1));
        assert!(!old.exists());
        assert!(file.exists());
    }

    #[test]
    fn trash_info_counts_nested_files_and_missing_dir_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let trash = dir.path().join("回收站");
        assert_eq!(trash_info(&trash), TrashInfo { files: 0, bytes: 0 });
        fs::create_dir_all(trash.join("子目录").join("更深")).unwrap();
        assert_eq!(trash_info(&trash), TrashInfo { files: 0, bytes: 0 });
        fs::write(trash.join("a.txt"), "12345").unwrap();
        fs::write(trash.join("子目录").join("b.txt"), "中文").unwrap();
        fs::write(trash.join("子目录").join("更深").join("c"), [0u8; 1000]).unwrap();
        assert_eq!(
            trash_info(&trash),
            TrashInfo {
                files: 3,
                bytes: 5 + "中文".len() as u64 + 1000
            }
        );
    }

    /// 一个数据目录：history.db 用 Store 建好（和真实启动顺序一样），改动备份、回收站都在里面
    struct Data {
        _tmp: tempfile::TempDir,
        dir: PathBuf,
        files: PathBuf,
    }

    impl Data {
        fn new() -> Data {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("data");
            let files = tmp.path().join("files");
            fs::create_dir_all(&files).unwrap();
            crate::store::Store::open(&dir).unwrap();
            Data {
                _tmp: tmp,
                dir,
                files,
            }
        }
        fn open(&self) -> Changes {
            Changes::open(&self.dir.join("history.db"), &self.dir)
        }
        fn backup(&self) -> PathBuf {
            self.dir.join("改动备份").join("task-dir")
        }
        fn trash(&self) -> PathBuf {
            self.dir.join("回收站")
        }
        fn conversation(&self) -> i64 {
            crate::store::Store::open(&self.dir)
                .unwrap()
                .append(None, "user", "改一下文件", None)
                .unwrap()
        }
    }

    #[test]
    fn persisted_change_can_be_undone_after_restart() {
        let d = Data::new();
        let path = d.files.join("报告.txt");
        fs::write(&path, "旧的").unwrap();
        let changes = d.open();
        let modified = changes
            .write(&path, "新的", &d.backup(), "1", "lead", "c1")
            .unwrap();
        let created = changes
            .write(
                &d.files.join("新.txt"),
                "初稿",
                &d.backup(),
                "2",
                "lead",
                "c1",
            )
            .unwrap();
        changes.link("c1", d.conversation());
        drop(changes);

        let reopened = d.open();
        let list = reopened.list("c1");
        assert_eq!(
            list.iter()
                .map(|c| (c.id.as_str(), c.kind, c.status))
                .collect::<Vec<_>>(),
            [
                (modified.id.as_str(), "修改", ACTIVE),
                (created.id.as_str(), "新建", ACTIVE)
            ],
            "新实例按先后读出同一轮的改动"
        );
        assert_eq!(list[0].backup, modified.backup);
        assert!(reopened.list("别的任务").is_empty());
        assert_eq!(reopened.undo(&modified.id, false, &d.trash()), Ok(true));
        assert_eq!(fs::read_to_string(&path).unwrap(), "旧的");
        assert_eq!(reopened.undo(&created.id, false, &d.trash()), Ok(true));
        assert!(!d.files.join("新.txt").exists());
    }

    #[test]
    fn undone_status_survives_restart() {
        let d = Data::new();
        let path = d.files.join("待删.txt");
        fs::write(&path, "内容").unwrap();
        let changes = d.open();
        let deleted = changes.delete(&path, &d.trash(), "lead", "c2").unwrap();
        assert_eq!(changes.undo(&deleted.id, false, &d.trash()), Ok(true));
        assert_eq!(fs::read_to_string(&path).unwrap(), "内容");
        drop(changes);

        let reopened = d.open();
        let list = reopened.list("c2");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, UNDONE);
        assert_eq!(list[0].backup, None, "删除撤回后文件已经回到原位置");
        assert_eq!(
            reopened.undo(&deleted.id, true, &d.trash()),
            Err(AppError::new(ErrorKind::Conflict, "这条改动已经撤回"))
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "内容");
    }

    #[test]
    fn expired_records_are_pruned_with_their_backups() {
        let d = Data::new();
        let (kept, loose) = (d.files.join("对话里的.txt"), d.files.join("临时的.txt"));
        fs::write(&kept, "旧一").unwrap();
        fs::write(&loose, "旧二").unwrap();
        let changes = d.open();
        let linked = changes
            .write(&kept, "新一", &d.backup(), "1", "lead", "c3")
            .unwrap();
        let unlinked = changes
            .write(&loose, "新二", &d.backup(), "2", "lead", "tmp")
            .unwrap();
        changes.link("c3", d.conversation());
        let (b1, b2) = (
            linked.backup.clone().unwrap(),
            unlinked.backup.clone().unwrap(),
        );
        assert!(b1.exists() && b2.exists());

        let later = SystemTime::now() + RETENTION + Duration::from_secs(60);
        changes.prune(SystemTime::now());
        assert!(b1.exists(), "没到 7 天不清理");
        changes.prune(later);
        assert!(!b1.exists() && !b2.exists(), "备份和记录一起清掉");
        assert!(!d.backup().exists(), "空了的备份目录也删掉");
        drop(changes);

        let reopened = d.open();
        let list = reopened.list("c3");
        assert_eq!(list.len(), 1, "归到对话的留一条说明");
        assert_eq!((list[0].status, list[0].backup.as_ref()), (EXPIRED, None));
        assert!(reopened.list("tmp").is_empty(), "没归到对话的整条删掉");
        assert_eq!(
            reopened.undo(&linked.id, true, &d.trash()),
            Err(AppError::new(
                ErrorKind::Conflict,
                "超过 7 天，备份已清理，不能撤回"
            ))
        );
        assert_eq!(fs::read_to_string(&kept).unwrap(), "新一");
        // 对话删掉后它的说明也跟着删掉
        crate::store::Store::open(&d.dir).unwrap().clear().unwrap();
        assert!(d.open().list("c3").is_empty());
    }

    #[test]
    fn file_changed_after_restart_still_needs_confirmation() {
        let d = Data::new();
        let path = d.files.join("笔记.txt");
        fs::write(&path, "旧的内容").unwrap();
        let changes = d.open();
        let change = changes
            .write(&path, "新的内容", &d.backup(), "1", "lead", "c4")
            .unwrap();
        drop(changes);
        // 长度一样、内容不同：只比长度和时间会漏掉
        fs::write(&path, "别的内容").unwrap();
        let reopened = d.open();
        assert_eq!(reopened.undo(&change.id, false, &d.trash()), Ok(false));
        assert_eq!(fs::read_to_string(&path).unwrap(), "别的内容");
        assert_eq!(reopened.list("c4")[0].status, ACTIVE);
        assert_eq!(reopened.undo(&change.id, true, &d.trash()), Ok(true));
        assert_eq!(fs::read_to_string(&path).unwrap(), "旧的内容");
    }

    #[test]
    fn unchanged_content_needs_no_confirmation_even_if_touched() {
        let d = Data::new();
        let path = d.files.join("a.txt");
        fs::write(&path, "旧").unwrap();
        let changes = d.open();
        let change = changes
            .write(&path, "新", &d.backup(), "1", "lead", "c5")
            .unwrap();
        drop(changes);
        // 内容原样重新写一遍（时间变了）：不算之后又被改过
        fs::write(&path, "新").unwrap();
        assert_eq!(d.open().undo(&change.id, false, &d.trash()), Ok(true));
        assert_eq!(fs::read_to_string(&path).unwrap(), "旧");
    }

    #[test]
    fn moved_portable_data_directory_keeps_backups() {
        let d = Data::new();
        let path = d.files.join("b.txt");
        fs::write(&path, "旧").unwrap();
        let changes = d.open();
        let change = changes
            .write(&path, "新", &d.backup(), "1", "lead", "c6")
            .unwrap();
        drop(changes);
        // 便携版：整个 data 目录跟着程序搬走（换了盘符或文件夹）
        let moved = d.dir.with_file_name("搬走后的data");
        fs::rename(&d.dir, &moved).unwrap();
        let reopened = Changes::open(&moved.join("history.db"), &moved);
        let list = reopened.list("c6");
        assert!(list[0].backup.as_ref().unwrap().starts_with(&moved));
        assert_eq!(reopened.undo(&change.id, false, &d.trash()), Ok(true));
        assert_eq!(fs::read_to_string(&path).unwrap(), "旧");
    }

    #[test]
    fn broken_or_old_data_does_not_stop_startup() {
        // 1. history.db 根本不是数据库：退回只记在内存里，照常能改、能撤回
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("history.db");
        fs::write(&db, "这不是数据库".repeat(200)).unwrap();
        let changes = Changes::open(&db, tmp.path());
        let path = tmp.path().join("c.txt");
        let change = changes
            .write(&path, "x", &tmp.path().join("b"), "1", "lead", "c7")
            .unwrap();
        assert_eq!(changes.list("c7").len(), 1);
        assert_eq!(
            changes.undo(&change.id, false, &tmp.path().join("t")),
            Ok(true)
        );

        // 2. 老版本的库（没有改动表、没有版本号）：打开时补上表
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("history.db");
        Connection::open(&db)
            .unwrap()
            .execute_batch(
                "CREATE TABLE conversations(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL,
                   created INTEGER NOT NULL, updated INTEGER NOT NULL);
                 CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT, conv_id INTEGER NOT NULL,
                   role TEXT NOT NULL, content TEXT NOT NULL, created INTEGER NOT NULL);",
            )
            .unwrap();
        let changes = Changes::open(&db, tmp.path());
        let path = tmp.path().join("d.txt");
        changes
            .write(&path, "y", &tmp.path().join("b"), "1", "lead", "c8")
            .unwrap();
        drop(changes);
        assert_eq!(Changes::open(&db, tmp.path()).list("c8").len(), 1);

        // 3. 读不懂的单条记录跳过，其他照常读出
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "INSERT INTO file_changes(id,task_id,agent_id,path,kind,created,status)
               VALUES('bad-kind','c8','lead','/x','改名',1,'active');
             INSERT INTO file_changes(id,task_id,agent_id,path,kind,created,status)
               VALUES('bad-status','c8','lead','/x','新建',1,'奇怪');
             INSERT INTO file_changes(id,task_id,agent_id,path,kind,after_len,after_hash,created,status)
               VALUES('bad-hash','c8','lead','/x','新建',1,'不是十六进制',1,'active');
             INSERT INTO file_changes(id,task_id,agent_id,path,kind,created,status)
               VALUES('bad-type','c8','lead','/x','新建','不是数字','active');",
        )
        .unwrap();
        drop(conn);
        let list = Changes::open(&db, tmp.path()).list("c8");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, "新建");
    }
}
