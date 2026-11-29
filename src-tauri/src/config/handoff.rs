//! 交给终端（B4）：上次的选择
use super::*;

/// 预算：单个任务最多用多少 token（0 不限）、最多多少步、最多同时几个子 Agent
/// 交给终端：上次用的工具、终端、项目文件夹（最近 5 个）、要不要存进项目、自定义命令
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Handoff {
    pub tool: String,
    pub term: String,
    pub dirs: Vec<String>,
    /// 同时存到 项目/.floatball/handoff.md（旁边的 .gitignore 让 Git 看不到它）
    pub save: bool,
    /// 自定义命令，{file} = 交接说明文件
    pub custom: String,
    /// 对话像在写代码时，提示交给终端
    pub hint: bool,
}

impl Default for Handoff {
    fn default() -> Self {
        Self {
            tool: String::new(),
            term: String::new(),
            dirs: vec![],
            save: true,
            custom: String::new(),
            hint: true,
        }
    }
}
