//! 定时任务（B5）存在 config.json 的 routines 里。这里是存下来的样子；什么时候到点、补跑见 crate::routine
use super::*;

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Routine {
    pub id: String,
    pub name: String,
    /// 每次运行时交给 Agent 的指令
    pub prompt: String,
    /// day / week / hour / workday / month / once
    pub every: String,
    /// 每周几：0 = 周日 … 6 = 周六（只有 every = "week" 用）
    pub weekday: u8,
    pub monthday: u8,
    pub date: String,
    pub allow: Vec<String>,
    /// 定时任务独有的本地文件夹范围
    pub scope: String,
    /// 后端授予的批准：编号和批准时的配置快照；旧配置留空
    pub approval: String,
    /// "HH:MM"（每小时时只用分钟）
    pub time: String,
    pub on: bool,
    /// 上次到点的时间（秒）。补跑、去重都靠它
    pub last: i64,
    /// 最近几次运行记录，新的在前（最多 5 条）
    pub runs: Vec<Run>,
}

impl Default for Routine {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            prompt: String::new(),
            every: "day".into(),
            weekday: 1,
            monthday: 1,
            date: String::new(),
            allow: vec![],
            scope: String::new(),
            approval: String::new(),
            time: "09:00".into(),
            on: true,
            last: 0,
            runs: vec![],
        }
    }
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Run {
    pub at: i64,
    pub ok: bool,
    pub note: String,
}

pub const MAX_ROUTINES: usize = 32;
