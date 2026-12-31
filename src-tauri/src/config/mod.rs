//! 设置：普通项存在应用配置目录的 config.json；API Key 和 MCP 的环境变量 / 请求头值存系统钥匙串
//! （macOS 钥匙串 / Windows 凭据管理器，见 secret.rs），从不写进文件。
//!
//! 按领域分文件：model（模型库和 Key）、agent（Agents、技能、权限、预算）、shortcuts（快捷键）、
//! routines（定时任务）、appearance（外观）、selection（划词）、voice（语音）、handoff（交给终端）、
//! update（联网更新的开关）、mcp（MCP 服务器，v3）、migrate（版本迁移）。config.json 仍是一个平铺的对象，字段名不变。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri_plugin_global_shortcut::Shortcut;

mod agent;
mod appearance;
mod handoff;
mod mcp;
mod migrate;
mod model;
pub mod routines;
mod secret;
mod selection;
mod shortcuts;
mod update;
mod voice;

pub use agent::*;
pub use appearance::*;
pub use handoff::*;
pub use mcp::*;
use migrate::migrate;
pub use migrate::CONFIG_VERSION;
pub use model::*;
pub use routines::Routine;
pub use selection::*;
pub use shortcuts::*;
use update::{CATALOG_AUTO_DEFAULT, UPDATE_CHECK_DEFAULT};
pub use voice::*;

/// 清除数据时删除一条系统凭据；普通写入走 secret::set，受停写保护
pub(crate) fn delete_secret(user: &str) -> Result<(), String> {
    secret::delete(user)
}

/// 模型库里所有可能的 API Key 条目名（1..=MAX_MODELS）
pub(crate) fn api_key_users() -> Vec<String> {
    model::key_users()
}

/// MCP 密钥清单文件的位置
pub(crate) fn mcp_ledger_path(dir: &Path) -> PathBuf {
    dir.join(mcp::MCP_LEDGER)
}

/// 清单里认的条目名规则（和卸载程序一致）
pub(crate) fn mcp_secret_name_ok(user: &str) -> bool {
    mcp::ledger_name_ok(user)
}

pub const DEFAULT_USD_CNY: f64 = 7.2;
fn default_usd_cny() -> f64 {
    DEFAULT_USD_CNY
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// 配置文件格式版本；没有这个字段的文件按 v0 迁移。
    pub version: u32,
    /// 模型库
    pub models: Vec<Model>,
    /// 提问时用哪个模型（模型的编号）
    pub default_model: u32,
    /// 早期版本的系统提示词。现在是主控的指令（agents[0].prompt），这里只用来迁移
    #[serde(skip_serializing)]
    pub system_prompt: String,
    /// Agents，第一个永远是主控
    pub agents: Vec<Agent>,
    pub skills: Vec<Skill>,
    #[serde(default = "default_usd_cny")]
    pub usd_cny: f64,
    /// 预算
    pub limits: Limits,
    /// 定时任务（B5）
    pub routines: Vec<Routine>,
    /// 交给终端（B4）：上次的选择
    pub handoff: Handoff,
    /// Agent 工具的权限上限：旧设置和未知值按「先问我」处理
    #[serde(deserialize_with = "PermissionMode::deserialize_compat")]
    pub permission_mode: PermissionMode,
    /// 自动执行模式的可写范围；只有设置窗口的系统文件夹选择器可以设置
    pub auto_write_dir: Option<PathBuf>,
    /// 权限：总是允许的操作
    pub always_allow: Vec<Allow>,
    /// 离开电脑时暂停敏感操作：确认卡片一直等；关掉则 5 分钟没确认就跳过
    pub pause_away: bool,
    /// 记住偏好前询问用户；默认关闭，保持现有自动记忆行为
    #[serde(default)]
    pub memory_ask: bool,
    /// 呼出 / 收起悬浮球
    pub shortcut: String,
    /// 截屏提问
    pub capture_shortcut: String,
    pub win_shortcut: String,
    pub share_shortcut: String,
    pub feed_shortcut: String,
    /// 新对话
    pub new_shortcut: String,
    /// 打开任务
    pub tasks_shortcut: String,
    /// 小球位置（逻辑像素），首次启动为空
    pub position: Option<(f64, f64)>,
    /// 小球直径（逻辑像素）
    pub orb_size: u32,
    /// 卡片的透明度，0 不透，最大 60
    pub glass: u8,
    /// 眼睛颜色（#RRGGBB）
    pub eye: String,
    /// 空闲多久后睡觉（毫秒），0 = 从不
    pub idle_ms: u64,
    /// 跟随系统深浅色：系统为深色时卡片玻璃更深
    pub follow_system: bool,
    /// 拖到屏幕边缘时贴住并压平
    pub auto_dock: bool,
    /// 减少动态效果
    pub calm: bool,
    /// 悬停快捷入口：指针停在球上时旁边弹出的小泡
    pub hover: Hover,
    /// 划词工具栏
    pub sel: Sel,
    /// 语音
    pub voice: Voice,
    /// 按住说话：RightAlt（默认）或组合键，空 = 关闭
    pub talk_shortcut: String,
    /// 多显示器：小球出现在哪块屏幕。mouse 鼠标所在 / main 固定主屏 / last 上次所在
    pub screen: String,
    /// 跟着鼠标换屏时滑过去而不是闪现
    pub screen_slide: bool,
    /// 每天联网从 models.dev 更新模型资料。默认关：只用安装包自带的那份，不连别的服务器
    pub catalog_auto: bool,
    /// 自动检查更新：启动 30 秒后一次，之后每 24 小时一次。只检查不下载，默认开（v2 加的）
    pub update_check: bool,
    /// MCP 服务器（v3 加的）。环境变量和请求头的值是密钥，不给界面、诊断包里去掉
    pub mcp: Vec<McpServer>,
    /// 读取损坏配置且备份失败时置位，防止后续保存覆盖原文件
    #[serde(skip)]
    save_blocked: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            models: vec![],
            default_model: 0,
            system_prompt: String::new(),
            agents: default_agents(),
            skills: vec![],
            usd_cny: DEFAULT_USD_CNY,
            limits: Limits::default(),
            routines: vec![],
            handoff: Handoff::default(),
            permission_mode: PermissionMode::default(),
            auto_write_dir: None,
            always_allow: vec![],
            pause_away: true,
            memory_ask: false,
            shortcut: TOGGLE_DEFAULT.into(),
            capture_shortcut: CAPTURE_DEFAULT.into(),
            win_shortcut: "Alt+W".into(),
            share_shortcut: SHARE_DEFAULT.into(),
            feed_shortcut: "Alt+C".into(),
            new_shortcut: "Alt+N".into(),
            tasks_shortcut: "Alt+T".into(),
            position: None,
            orb_size: 96,
            glass: 0,
            eye: "#FFF1DC".into(),
            idle_ms: 60 * 1000,
            follow_system: false,
            auto_dock: true,
            calm: false,
            hover: Hover::default(),
            sel: Sel::default(),
            voice: Voice::default(),
            talk_shortcut: TALK_RALT.into(),
            screen: "mouse".into(),
            screen_slide: true,
            catalog_auto: CATALOG_AUTO_DEFAULT,
            update_check: UPDATE_CHECK_DEFAULT,
            mcp: vec![],
            save_blocked: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigLoadIssue {
    BackedUp {
        backup: PathBuf,
        reason: String,
    },
    BackupFailed {
        reason: String,
        backup_error: String,
    },
}

impl ConfigLoadIssue {
    pub fn log_error(&self) {
        match self {
            Self::BackedUp { backup, reason } => {
                let path = backup.display();
                let msg = format!("读取设置文件失败（{reason}），已备份到 {path}");
                log::error!("{msg}，改用默认设置");
            }
            Self::BackupFailed {
                reason,
                backup_error,
            } => {
                let msg = format!("读取设置文件失败（{reason}），且备份失败（{backup_error}）");
                log::error!("{msg}，改用默认设置并禁止保存");
            }
        }
    }

    pub fn notice(&self) -> String {
        match self {
            Self::BackedUp { backup, .. } => {
                let path = backup.display();
                format!("设置文件读不出来，已备份到 {path}，现在用的是默认设置")
            }
            Self::BackupFailed { backup_error, .. } => {
                let prefix = "设置文件读不出来，备份失败";
                let suffix = "现在用的是默认设置，已暂停自动保存以免覆盖原文件";
                format!("{prefix}（{backup_error}），{suffix}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadReport {
    pub config: Config,
    pub issue: Option<ConfigLoadIssue>,
}

fn parse_config(bytes: &[u8]) -> Result<Config, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let raw: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !raw.is_object() {
        return Err("设置文件顶层不是 JSON 对象".into());
    }
    let v = migrate(raw);
    let mut config = Config::deserialize(&v).map_err(|e| e.to_string())?;
    config.clear_conflicting_shortcut_defaults(&v);
    // Versioned files can still be edited by hand. Keep the lead Agent invariant on every load.
    config.fix_agents(None);
    for r in &mut config.routines {
        if !r.is_approved() {
            r.approval.clear();
        }
    }
    // 旧设置只列出当时可选的入口：补齐新选项，但不替用户勾选或改序。
    config.hover = config.hover.normalized();
    Ok(config)
}

fn backup_candidate(backup_dir: &Path, stamp: &str, index: u32) -> PathBuf {
    let name = if index == 0 {
        format!("config.json.bad-{stamp}")
    } else {
        format!("config.json.bad-{stamp}-{index}")
    };
    backup_dir.join(name)
}

fn backup_corrupt_bytes(backup_dir: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    for index in 0u32..1000 {
        let candidate = backup_candidate(backup_dir, &stamp, index);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                let written = file.write_all(bytes).and_then(|_| file.sync_all());
                drop(file);
                if let Err(e) = written {
                    let _ = fs::remove_file(&candidate);
                    return Err(e.to_string());
                }
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("同名备份文件太多，无法创建新备份".into())
}

fn backup_unreadable_file(path: &Path, backup_dir: &Path) -> Result<PathBuf, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    for index in 0u32..1000 {
        let candidate = backup_candidate(backup_dir, &stamp, index);
        match fs::hard_link(path, &candidate) {
            Ok(()) => {
                if let Err(e) = fs::remove_file(path) {
                    let _ = fs::remove_file(&candidate);
                    return Err(e.to_string());
                }
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("同名备份文件太多，无法创建新备份".into())
}

/// 只在锁内修改、校验并保存最新配置。失败时丢弃副本，通知和其他副作用由调用方在返回后执行。
pub(crate) fn update_locked<T>(
    shared: &std::sync::Mutex<Config>,
    dir: &Path,
    edit: impl FnOnce(&mut Config) -> Result<T, String>,
) -> Result<T, String> {
    let mut cfg = shared.lock().unwrap();
    let mut next = cfg.clone();
    let out = edit(&mut next)?;
    next.save(dir)?;
    *cfg = next;
    Ok(out)
}

impl Config {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    #[cfg(test)]
    pub fn load(dir: &Path) -> Config {
        Self::load_report(dir).config
    }

    pub fn load_report(dir: &Path) -> LoadReport {
        Self::load_with_backup_dir(dir, dir)
    }

    fn load_with_backup_dir(dir: &Path, backup_dir: &Path) -> LoadReport {
        let path = Self::path(dir);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return LoadReport {
                    config: Config::default(),
                    issue: None,
                };
            }
            Err(e) => {
                let reason = e.to_string();
                return match backup_unreadable_file(&path, backup_dir) {
                    Ok(backup) => LoadReport {
                        config: Config::default(),
                        issue: Some(ConfigLoadIssue::BackedUp { backup, reason }),
                    },
                    Err(backup_error) => LoadReport {
                        config: Config {
                            save_blocked: Some(backup_error.clone()),
                            ..Config::default()
                        },
                        issue: Some(ConfigLoadIssue::BackupFailed {
                            reason,
                            backup_error,
                        }),
                    },
                };
            }
        };

        match parse_config(&bytes) {
            Ok(config) => LoadReport {
                config,
                issue: None,
            },
            Err(reason) => match backup_corrupt_bytes(backup_dir, &bytes) {
                Ok(backup) => {
                    let _ = fs::remove_file(&path);
                    LoadReport {
                        config: Config::default(),
                        issue: Some(ConfigLoadIssue::BackedUp { backup, reason }),
                    }
                }
                Err(backup_error) => LoadReport {
                    config: Config {
                        save_blocked: Some(backup_error.clone()),
                        ..Config::default()
                    },
                    issue: Some(ConfigLoadIssue::BackupFailed {
                        reason,
                        backup_error,
                    }),
                },
            },
        }
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let _guard = crate::wipe::lock_writes()?;
        if let Some(reason) = &self.save_blocked {
            let prefix = "原设置文件读不出来且备份失败";
            let suffix = "已禁止保存以免覆盖原文件";
            return Err(format!("{prefix}（{reason}），{suffix}"));
        }
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut saved = self.clone();
        saved.version = CONFIG_VERSION;
        let bytes = serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?;
        let tmp = dir.join(format!("config.json.{}.tmp", uuid::Uuid::new_v4()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        let written = file.write_all(&bytes);
        drop(file);
        if let Err(e) = written.and_then(|()| fs::rename(&tmp, Self::path(dir))) {
            let _ = fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
