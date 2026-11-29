//! 内置工具和注册表。加一个工具：在这里的子模块实现 [`Tool`]，再在 [`REGISTRY`] 里列一次（见 docs/DEVELOPMENT.md「加一个新工具」）
use super::tool::{Access, Ctx, Outbound, Risk, Run, Tool, Undo};
use super::*;

mod browser;
mod email;
mod files;
mod memory;
mod skill;
mod team;
mod web;

/// 所有内置工具，按列给模型的顺序。只在这里列一次
static REGISTRY: &[&dyn Tool] = &[
    &web::WebSearch,
    &web::FetchPage,
    &files::ReadFile,
    &files::ListDir,
    &files::WriteFile,
    &files::DeleteFile,
    &email::SendEmail,
    &browser::OpenUrl,
    &memory::Remember,
    &skill::ReadSkill,
    &team::Delegate,
];

/// 交给别的 Agent：run 循环里并行调度（受「最多同时子 Agent」限制）
pub(super) const DELEGATE: &str = "delegate";

pub(super) fn registry() -> &'static [&'static dyn Tool] {
    REGISTRY
}

pub(super) fn find(name: &str) -> Option<&'static dyn Tool> {
    REGISTRY.iter().copied().find(|t| t.name() == name)
}

/// 只规划模式下能用的工具
pub(super) fn plan_tool(name: &str) -> bool {
    find(name).is_some_and(|t| t.plan_safe())
}

pub(super) fn obj(props: &[(&str, &str)]) -> Value {
    let mut p = serde_json::Map::new();
    for (k, d) in props {
        p.insert(k.to_string(), json!({"type": "string", "description": d}));
    }
    json!({"type": "object", "properties": p, "required": props.iter().map(|x| x.0).collect::<Vec<_>>()})
}

pub(super) fn arg(a: &Value, k: &str) -> String {
    a.get(k)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

pub(super) fn short(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    if c.len() > n {
        c[..n].iter().collect::<String>() + "…"
    } else {
        s.to_string()
    }
}

/// 文件所在文件夹的名字（「总是允许」按它记范围）
pub(super) fn folder(p: &str) -> String {
    Path::new(p)
        .parent()
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "根目录".into())
}

pub(super) fn host(u: &str) -> String {
    u.split("://")
        .nth(1)
        .unwrap_or(u)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_string()
}

pub(super) fn http_url(u: &str) -> Result<(), String> {
    if u.starts_with("http://") || u.starts_with("https://") {
        Ok(())
    } else {
        Err("网址要以 http:// 或 https:// 开头".into())
    }
}

pub(super) fn file_name(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| p.to_string())
}

impl Task {
    pub(super) fn tools_for(&self, a: &Agent, m: &Model, lead: bool) -> Vec<Value> {
        if m.tools == Some(false) {
            return vec![];
        }
        registry()
            .iter()
            .filter(|t| t.offered(self, a, lead))
            .map(|t| json!({"type": "function", "function": {"name": t.name(), "description": t.description(self), "parameters": t.parameters()}}))
            .collect()
    }
}

/// 药丸上的工具名和参数（参数最多 40 个字）
pub(super) fn label(tool: &dyn Tool, a: &Value) -> (String, String) {
    let (name, shown) = tool.label(a);
    (name, short(&shown, 40))
}
