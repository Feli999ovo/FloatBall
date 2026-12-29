//! 工具内核：每个内置工具实现 [`Tool`]，在 tools/mod.rs 的注册表里列一次。
//!
//! 工具只说「自己是什么」：名字、说明、参数、本身的风险和范围、怎么运行。
//! 要不要问用户（允许范围、敏感路径、外发污染、总是允许、定时任务预授权）
//! 只在 approval.rs 的 [`Task::authorize`] 里判断，工具不自己弹确认卡。
use super::*;

/// 一次工具调用的上下文
pub(super) struct Ctx<'a> {
    pub(super) task: &'a Arc<Task>,
    pub(super) agent: &'a Agent,
    /// 界面上这次调用的编号（t0、t1…），药丸和确认卡按它对应
    pub(super) call: &'a str,
    /// 子 Agent 的用量统计（主控为 None）
    pub(super) stats: Option<&'a DelegateStats>,
}

/// 联网工具外发前比对的是什么
#[derive(Clone, Copy)]
pub(super) enum Outbound {
    /// 搜索词（参数 query）
    Query,
    /// 网址（参数 url）；verb 是确认卡上的动作
    Url { verb: &'static str },
    /// 整个参数（MCP 工具）：读过本地内容后一律确认，卡上显示参数（风险说明里已经带了）
    Args,
}

/// 工具碰的是什么，审批按它再调整档位
#[derive(Clone, Copy)]
pub(super) enum Access {
    /// 不碰本机路径、不外发
    None,
    /// 读本机路径（参数 path）：允许范围、敏感路径。dir 为 true 是看文件夹
    Read { dir: bool },
    /// 写 / 删本机路径（参数 path）：敏感路径每次问
    Write,
    /// 联网：这次读过本地内容时，按网址 / 搜索词判断会不会把内容带出去
    Send(Outbound),
    /// 交给外部应用（邮件草稿）；普通对话沿用工具风险，定时任务逐次确认。
    External,
    /// 技能附带文件，不属于定时任务自己批准的目录。
    AttachedFile,
}

/// 工具本身的风险
pub(super) struct Risk {
    /// 0 不问，1 每个范围问一次，2 每次问
    pub(super) level: u8,
    /// 确认卡和「总是允许」记的种类（写入 / 打开网页 / 删除 / 发送…）
    pub(super) kind: String,
    /// 确认卡上的说明
    pub(super) desc: String,
    pub(super) access: Access,
    /// 不给「总是允许」
    pub(super) no_always: bool,
    /// 允许过一次后，这次任务里同一范围不再问（只对 level 1 有效）
    pub(super) once: bool,
    /// 覆盖 [`Tool::scope`]（范围要看上下文时用）
    pub(super) scope: Option<String>,
}

impl Risk {
    pub(super) fn new(level: u8, kind: &str, desc: String) -> Self {
        Risk {
            level,
            kind: kind.into(),
            desc,
            access: Access::None,
            no_always: false,
            once: true,
            scope: None,
        }
    }

    /// 只读、不问（说明和种类就是工具名，只在审批把它升档时才显示）
    pub(super) fn read_only(name: &str) -> Self {
        Self::new(0, name, name.into())
    }

    pub(super) fn access(mut self, access: Access) -> Self {
        self.access = access;
        self
    }
}

/// 工具做的事能不能撤回、怎么撤回
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Undo {
    /// 改动清单里整文件撤回（写文件）
    Revert,
    /// 从悬浮球回收站找回（删除）
    Restore,
    /// 记忆卡上撤销（记住）
    Forget,
}

pub(super) type Run<'a> = futures_util::future::BoxFuture<'a, Result<String, String>>;

pub(super) trait Tool: Send + Sync {
    /// 给模型的名字。内置工具是固定的字；MCP 工具是 mcp_<服务器>_<工具>
    fn name(&self) -> &str;

    /// 给模型看的说明
    fn description(&self, task: &Task) -> String;

    /// 参数的 JSON schema
    fn parameters(&self) -> Value;

    /// 设置里「能用的工具」的哪一项；None 表示不按这一项授权（记忆、技能、交给别的 Agent）
    fn group(&self) -> Option<&'static str> {
        None
    }

    /// 只规划模式下能不能用
    fn plan_safe(&self) -> bool {
        false
    }

    /// 全局只读模式；MCP 的「只读」标签不构成可验证的副作用保证。
    fn read_only_safe(&self) -> bool {
        self.plan_safe()
    }

    /// 是否为可撤回的普通文件写入，且可以在用户选定的范围内自动执行。
    fn auto_write_safe(&self) -> bool {
        false
    }

    /// 这次请求要不要把它列给模型
    fn offered(&self, task: &Task, agent: &Agent, _lead: bool) -> bool {
        (!task.plan_only || self.plan_safe())
            && self
                .group()
                .is_some_and(|g| agent.tools.iter().any(|t| t == g))
    }

    /// 运行前的检查（权限、参数），不通过时返回给模型的话
    fn check(&self, _a: &Value, cx: &Ctx) -> Result<(), String> {
        match self.group() {
            Some(g) if !cx.agent.tools.iter().any(|t| t == g) => {
                Err(format!("{} 没有「{g}」这个工具的权限", cx.agent.name))
            }
            _ => Ok(()),
        }
    }

    /// 工具本身的风险；允许范围、敏感路径、外发污染由 approval.rs 再调整
    fn risk(&self, a: &Value, cx: &Ctx) -> Risk;

    /// 「总是允许」和「这次不再问」按什么记范围
    fn scope(&self, _a: &Value) -> String {
        String::new()
    }

    /// 药丸上显示的工具名和参数（参数由 tools::label 截到 40 字）
    fn label(&self, a: &Value) -> (String, String);

    /// 药丸上带的完整路径（文件类工具）
    fn pill_path(&self, _a: &Value) -> Option<String> {
        None
    }

    /// 确认卡上「修改后允许」改的是哪个参数
    fn edit_field(&self) -> &'static str {
        "path"
    }

    /// 用户拒绝时告诉模型的话
    fn refusal(&self) -> &'static str {
        "用户拒绝了这个操作"
    }

    /// 自己发药丸、结果原样交给模型（记忆、技能、交给别的 Agent）
    fn reports_itself(&self) -> bool {
        false
    }

    /// 能不能撤回
    fn undo(&self) -> Option<Undo> {
        None
    }

    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a>;
}
