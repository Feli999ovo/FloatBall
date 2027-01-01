//! Agent：模型 + 工具的循环。主控回答提问，需要时调用工具，或把一步交给别的 Agent（delegate）。
//!
//! 权限模式由后端按任务读取：「只读」禁止副作用，「先问我」沿用风险审批，
//! 「自动执行」仅放行用户选定文件夹内可撤回的写入。工具的风险规则：
//! - 只读（搜索网页、打开网页读内容；读文件、看文件夹限于拖进来的文件和已授权的文件夹）：自动允许
//! - 写入（写文件）、打开浏览器、读允许范围外的文件或文件夹：每个范围第一次问，允许后这次任务里不再问
//! - 发送（发邮件）、删除：每次都问；可以「总是允许」，记在设置里，可撤销
//! - 敏感路径（密钥、浏览器配置、钥匙串、悬浮球自己的数据）和读过本地内容后可能外发的网址 / 搜索词：
//!   每次都问，不能「总是允许」。规则集中在 guard.rs
//!
//! 每个工具实现 tool.rs 的 `Tool`，在 tools/mod.rs 的注册表里列一次；
//! 要不要问用户只在 approval.rs 的 `Task::authorize` 里判断。
//!
//! 预算（设置 → Agents）：单个任务的 token 上限、最多步数（每次请求模型算一步）、最多同时几个子 Agent。

mod ask;

pub use ask::{Answer, Asks};
#[cfg(test)]
use ask::{MORE_STEPS, MORE_TOKENS};

mod cost;

pub(crate) mod share_budget;

mod tool;

mod tools;

mod approval;

pub mod guard;

#[cfg(test)]
use tools::folder;
#[cfg(test)]
use tools::registry;
use tools::{arg, host, short};

mod exec;

mod skill_choice;

mod delegate;

#[cfg(test)]
use delegate::handoff_summary;
use delegate::{DelegateStats, DelegateSummary};

mod world;

pub use world::RealWorld;
#[cfg(test)]
use world::{html_text, parse_ddg};

use crate::config::{Agent, Allow, Config, Model, PermissionMode};
use crate::llm::{self, ChatEvent};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{oneshot, Semaphore};

/// 外部世界：真实程序里打开浏览器 / 邮件、联网搜索；测试里换成假的
pub trait World: Send + Sync {
    fn open(&self, url: &str) -> Result<(), String>;
    fn search<'a>(
        &'a self,
        q: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<String, String>>;
    fn fetch<'a>(
        &'a self,
        url: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<String, String>>;
    /// 把总是允许存进设置
    fn remember(&self, a: Allow);
    fn memory_store(&self) -> Option<&dyn MemoryStore>;
    /// Agent 读了一次这个技能（技能库里的「用过 N 次 · 上次」）
    fn skill_used(&self, _id: &str) {}
    /// 技能附带文件的内容（文字；太长截断）
    fn skill_file(&self, _key: &str) -> Result<String, String> {
        Err("读不到附带文件".into())
    }
}

pub trait MemoryStore: Send + Sync {
    fn recent(&self, agent: &str) -> Vec<String>;
    fn add(&self, agent: &str, text: &str) -> Result<i64, String>;
}

#[derive(Clone)]
pub(crate) struct RoutineAccess {
    pub folder: Option<PathBuf>,
    pub kinds: Vec<String>,
    pub current: Arc<dyn Fn() -> bool + Send + Sync>,
}

pub struct Task {
    pub cfg: Config,
    plan_only: bool,
    routine: Option<RoutineAccess>,
    changes: Arc<crate::changes::Changes>,
    backup: PathBuf,
    /// 这一轮对话的 id（前端发起 chat 时的 id），改动记录按它归组，重启后靠它找回
    pub task_id: std::sync::OnceLock<String>,
    pub world: Arc<dyn World>,
    pub asks: Arc<Asks>,
    /// 删除的文件移到这里（悬浮球回收站），可以找回
    pub trash: PathBuf,
    pub emit: Arc<dyn Fn(ChatEvent) + Send + Sync>,
    tokens: AtomicU64,
    pub prompt: AtomicU64,
    pub completion: AtomicU64,
    cost: Mutex<Option<f64>>,
    has_usage: std::sync::atomic::AtomicBool,
    steps: AtomicU64,
    /// 共享自动提问的强制输出上限（0 = 普通请求）；同时禁用工具、重试和备用模型。
    auto_max_tokens: AtomicU64,
    /// 这次任务里已经允许过的「工具 · 范围」（写文件、打开浏览器只问一次）
    allowed: Mutex<HashSet<String>>,
    par: Semaphore,
    active_delegates: std::sync::atomic::AtomicUsize,
    seq: AtomicU64,
    /// 预算用满后用户「再给」加上的 token / 步数
    more_tokens: AtomicU64,
    more_steps: AtomicU64,
    /// 几个子 Agent 同时撞上预算时只问一次
    budget_ask: tokio::sync::Mutex<()>,
    /// 令牌、步数、并行数共用一次预警，和用满后的审批无关
    budget_warned: std::sync::atomic::AtomicBool,
    /// 用户在预算卡上选了「停止」：之后谁再撞上预算都直接停，不再问
    budget_stop: std::sync::atomic::AtomicBool,
    pub(crate) catalog: Mutex<Option<crate::catalog::Catalog>>,
    last_delegate: Mutex<Option<DelegateSummary>>,
    /// 这次提问的本地内容边界：允许读的文件、自己的数据目录、读过本地内容没有（主控和子 Agent 共用）
    pub boundary: Mutex<guard::Boundary>,
    /// MCP 服务器（工具在每次请求模型前按当前连接列出）
    mcp: Mutex<Option<Arc<crate::mcp::Manager>>>,
    /// 这一轮用户显式选择的技能 id（只接受主控已分配且启用的技能）
    forced_skill: Mutex<Option<String>>,
}

impl Task {
    /// 仅共享自动提问：设置强制输出上限，并据此在 run 里禁用工具/重试。
    pub fn set_auto_max_tokens(&self, max: u64) {
        self.auto_max_tokens.store(max, Ordering::Relaxed);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        cfg: Config,
        world: Arc<dyn World>,
        asks: Arc<Asks>,
        trash: PathBuf,
        emit: Arc<dyn Fn(ChatEvent) + Send + Sync>,
        plan_only: bool,
        routine: Option<RoutineAccess>,
        changes: Arc<crate::changes::Changes>,
        backup: PathBuf,
    ) -> Arc<Self> {
        let par = cfg.limits.parallel.max(1) as usize;
        Arc::new(Self {
            cfg,
            plan_only,
            routine,
            changes,
            backup,
            task_id: std::sync::OnceLock::new(),
            world,
            asks,
            trash,
            emit,
            tokens: AtomicU64::new(0),
            prompt: AtomicU64::new(0),
            completion: AtomicU64::new(0),
            cost: Mutex::new(Some(0.0)),
            has_usage: Default::default(),
            steps: AtomicU64::new(0),
            auto_max_tokens: AtomicU64::new(0),
            allowed: Mutex::new(HashSet::new()),
            par: Semaphore::new(par),
            active_delegates: Default::default(),
            seq: AtomicU64::new(0),
            more_tokens: AtomicU64::new(0),
            more_steps: AtomicU64::new(0),
            budget_ask: tokio::sync::Mutex::new(()),
            budget_warned: Default::default(),
            budget_stop: Default::default(),
            catalog: Mutex::new(None),
            last_delegate: Mutex::new(None),
            boundary: Mutex::new(guard::Boundary::default()),
            mcp: Mutex::new(None),
            forced_skill: Mutex::new(None),
        })
    }

    /// 记录这一轮用户显式选择的技能 id；是否有效、是否主控在运行时按当前配置校验。
    pub(crate) fn set_forced_skill(&self, skill: Option<String>) {
        *self.forced_skill.lock().unwrap() = skill.filter(|id| !id.trim().is_empty());
    }

    /// 接上 MCP 服务器：它们的工具和内置工具一起列给模型，走同一套审批
    pub fn use_mcp(&self, m: Arc<crate::mcp::Manager>) {
        *self.mcp.lock().unwrap() = Some(m);
    }

    pub(crate) fn mcp(&self) -> Option<Arc<crate::mcp::Manager>> {
        self.mcp.lock().unwrap().clone()
    }

    /// 这个 Agent 用哪个模型：自动省钱时优先用本地免费的，其次自己选的，再次默认
    fn model(&self, a: &Agent) -> Option<Model> {
        self.cfg.effective_model_for(a).cloned()
    }

    /// 让一个 Agent 跑完：请求模型 → 执行工具 → 再请求，直到它不再调用工具。
    /// lead：主控的正文流给界面；子 Agent 的正文只作为 delegate 的结果。
    pub fn run<'a>(
        self: &'a Arc<Self>,
        agent: &'a Agent,
        msgs: Vec<Value>,
        lead: bool,
    ) -> futures_util::future::BoxFuture<'a, Result<String, String>> {
        self.run_acc(agent, msgs, lead, None)
    }

    /// 同 run；acc 另外记下这个 Agent 自己用掉的 token（多 Agent 计划卡每一步显示）
    fn run_acc<'a>(
        self: &'a Arc<Self>,
        agent: &'a Agent,
        mut msgs: Vec<Value>,
        lead: bool,
        stats: Option<Arc<DelegateStats>>,
    ) -> futures_util::future::BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            if crate::wipe::is_wiping() {
                return Err("正在清除全部数据和密钥".into());
            }
            let m = self
                .model(agent)
                .ok_or("还没有设置模型。右键小球 → 设置，添加一个模型。")?;
            let key = crate::config::get_api_key(m.id);
            if key.is_none() && !m.no_key {
                return Err(format!(
                    "模型「{}」还没有填 API Key。右键小球 → 设置 → 模型。",
                    if m.name.is_empty() { &m.model } else { &m.name }
                ));
            }
            let auto_max = self.auto_max_tokens.load(Ordering::Relaxed);
            // 不认 tools 的服务 / 模型：去掉工具再问
            let mut no_tools = false;
            let mut prompt = self.cfg.agent_prompt(agent);
            if lead && self.routine.is_none() {
                let chosen = self.forced_skill.lock().unwrap().clone();
                if let Some(extra) =
                    skill_choice::forced_skill_prompt(&self.cfg, agent, chosen.as_deref())
                {
                    prompt.push_str(&extra);
                }
            }
            if let Some(store) = self.world.memory_store() {
                let facts = store.recent(&agent.id);
                if !facts.is_empty() {
                    prompt.push_str("\n\n独立记忆（用户事实与偏好）：\n");
                    for fact in facts {
                        prompt.push_str(&format!("- {fact}\n"));
                    }
                }
            }
            if self.plan_only {
                prompt.push_str(
                    "\n\n现在是只规划模式：只分析、读资料、给出方案和步骤，不要修改任何东西。",
                );
            }
            if self.cfg.permission_mode == PermissionMode::ReadOnly {
                prompt.push_str(
                    "\n\n现在是只读模式：可以查阅资料，不要修改、删除、写入记忆或执行外部操作。",
                );
            }
            // 附件、划词内容也算读过本地内容（之后外发要确认）
            {
                let mut b = self.boundary.lock().unwrap();
                b.scan(&msgs);
                // 用户亲手写的网址可以直接打开；子 Agent 的任务是模型写的，不算
                if lead {
                    b.scan_user_urls(&msgs);
                }
            }
            msgs = crate::prepare_messages(&prompt, m.vision, msgs);
            loop {
                if crate::wipe::is_wiping() {
                    return Err("正在清除全部数据和密钥".into());
                }
                self.budget().await?;
                if !self.routine_current() {
                    return Err("定时任务的批准已失效".into());
                }
                let used = self.steps.fetch_add(1, Ordering::Relaxed) + 1;
                let limit = self.cfg.limits.steps as u64 + self.more_steps.load(Ordering::Relaxed);
                (self.emit)(ChatEvent::Step { used, limit });
                self.warn_budget("steps", used, limit);
                // 每一步重新列：MCP 服务器的工具列表可能变了（notifications/tools/list_changed）
                // 共享自动提问固定单轮：不列工具、不重试、不换备用模型。
                let tools = if no_tools || auto_max > 0 {
                    vec![]
                } else {
                    self.tools_for(agent, &m, lead)
                };
                let mut extra = json!({});
                if !tools.is_empty() {
                    extra["tools"] = json!(tools);
                }
                if auto_max > 0 {
                    extra["max_tokens"] = json!(auto_max);
                }
                let emit = self.emit.clone();
                let r = llm::turn(
                    &m.endpoint(),
                    key.as_deref(),
                    &m.model,
                    &msgs,
                    &extra,
                    auto_max == 0,
                    |ev| {
                        if lead {
                            emit(ev)
                        }
                    },
                )
                .await;
                if crate::wipe::is_wiping() {
                    return Err("正在清除全部数据和密钥".into());
                }
                let t = match r {
                    // 有的服务 / 模型不认 tools：去掉工具再问一次
                    Err(e)
                        if !tools.is_empty() && (e.contains("tool") || e.contains("function")) =>
                    {
                        no_tools = true;
                        continue;
                    }
                    r => r?,
                };
                if auto_max > 0 && !t.calls.is_empty() {
                    return Err("自动提问不能使用工具".into());
                }
                let prev_tokens = self.tokens.fetch_add(t.tokens, Ordering::Relaxed);
                if t.tokens > 0 {
                    self.has_usage.store(true, Ordering::Relaxed);
                    let limit = self.cfg.limits.tokens;
                    if limit > 0 {
                        self.warn_budget(
                            "tokens",
                            prev_tokens.saturating_add(t.tokens),
                            limit + self.more_tokens.load(Ordering::Relaxed),
                        );
                    }
                }
                self.prompt.fetch_add(t.prompt, Ordering::Relaxed);
                self.completion.fetch_add(t.completion, Ordering::Relaxed);
                let local = crate::catalog::is_local_host(
                    &crate::catalog::host_of(&m.base_url).unwrap_or_default(),
                );
                let cost = if !local && t.tokens > 0 && !t.usage_incomplete {
                    self.price_for(&m.base_url, &m.model, &m.provider, t.prompt, t.completion)
                } else {
                    None
                };
                self.add_estimate(cost);
                if let Some(stats) = &stats {
                    stats.tokens.fetch_add(t.tokens, Ordering::Relaxed);
                    if t.tokens > 0 {
                        stats.has_usage.store(true, Ordering::Relaxed);
                    }
                    stats.prompt.fetch_add(t.prompt, Ordering::Relaxed);
                    stats.completion.fetch_add(t.completion, Ordering::Relaxed);
                    let mut total = stats.cost.lock().unwrap();
                    *total = match (*total, cost) {
                        (Some(a), Some(b)) => Some(a + b),
                        _ => None,
                    };
                }
                if t.calls.is_empty() {
                    return Ok(t.content);
                }
                msgs.push(json!({
                    "role": "assistant",
                    "content": if t.content.is_empty() { Value::Null } else { json!(t.content) },
                    "tool_calls": t.calls.iter().map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args}})).collect::<Vec<_>>()
                }));
                // 交给别的 Agent 的几步同时做（受「最多同时子 Agent」限制）；其余工具按顺序做
                let previous = self.last_delegate.lock().unwrap().clone();
                let jobs = t
                    .calls
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.name == tools::DELEGATE)
                    .enumerate()
                    .map(|(step, (i, c))| {
                        let from = if step == 0 { previous.as_ref() } else { None };
                        async move {
                            let result = if lead && !no_tools && m.tools != Some(false) {
                                self.delegate(c, from).await
                            } else {
                                ("只有主控可以交给别的 Agent".into(), None)
                            };
                            (i, result)
                        }
                    });
                let mut results: Vec<Option<String>> = vec![None; t.calls.len()];
                let mut delegated = Vec::new();
                for (i, (result, summary)) in futures_util::future::join_all(jobs).await {
                    results[i] = Some(result);
                    delegated.push(summary);
                }
                for pair in delegated.windows(2) {
                    if let [Some(from), Some(to)] = pair {
                        self.emit_handoff(from, &to.agent_id, &to.agent, &to.call);
                    }
                }
                if let Some(last) = delegated.pop() {
                    *self.last_delegate.lock().unwrap() = last;
                }
                for (i, c) in t.calls.iter().enumerate() {
                    if results[i].is_none() {
                        results[i] =
                            Some(self.call(agent, c, stats.as_ref().map(Arc::clone)).await);
                    }
                }
                for (c, r) in t.calls.iter().zip(results) {
                    msgs.push(json!({"role": "tool", "tool_call_id": c.id, "content": r.unwrap_or_default()}));
                }
            }
        })
    }
}

#[cfg(test)]
mod tests;
