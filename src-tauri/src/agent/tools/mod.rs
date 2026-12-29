//! 内置工具和注册表。加一个工具：在这里的子模块实现 [`Tool`]，再在 [`REGISTRY`] 里列一次（见 docs/DEVELOPMENT.md「加一个新工具」）
use super::tool::{Access, Ctx, Outbound, Risk, Run, Tool, Undo};
use super::*;

mod browser;
mod email;
mod files;
mod mcp;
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

/// 工具结果（网页正文、MCP 工具的文字）最多给模型这么多字
pub(super) const TEXT_LIMIT: usize = 8000;

pub(super) use mcp::McpTool;

/// 交给别的 Agent：run 循环里并行调度（受「最多同时子 Agent」限制）
pub(super) const DELEGATE: &str = "delegate";

pub(super) fn registry() -> &'static [&'static dyn Tool] {
    REGISTRY
}

pub(super) fn find(name: &str) -> Option<&'static dyn Tool> {
    REGISTRY.iter().copied().find(|t| t.name() == name)
}

/// 找到的工具：内置的（静态表）或运行时登记的 MCP 工具
pub(super) enum Found {
    Builtin(&'static dyn Tool),
    Mcp(McpTool),
}

impl Found {
    pub(super) fn get(&self) -> &dyn Tool {
        match self {
            Found::Builtin(t) => *t,
            Found::Mcp(t) => t,
        }
    }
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
        let mcp: Vec<McpTool> = self
            .mcp()
            .map(|h| h.tools().into_iter().map(McpTool::new).collect())
            .unwrap_or_default();
        registry()
            .iter()
            .copied()
            .chain(mcp.iter().map(|t| t as &dyn Tool))
            .filter(|t| self.cfg.permission_mode != PermissionMode::ReadOnly || t.read_only_safe())
            .filter(|t| t.offered(self, a, lead))
            .map(|t| json!({"type": "function", "function": {"name": t.name(), "description": t.description(self), "parameters": t.parameters()}}))
            .collect()
    }

    /// 按名字找工具：先内置，再 MCP（每次调用都按当前连接找，工具列表变了也跟得上）
    pub(super) fn find_tool(&self, name: &str) -> Option<Found> {
        find(name).map(Found::Builtin).or_else(|| {
            self.mcp()
                .and_then(|h| h.find(name))
                .map(|d| Found::Mcp(McpTool::new(d)))
        })
    }
}

/// 药丸上的工具名和参数（参数最多 40 个字）
pub(super) fn label(tool: &dyn Tool, a: &Value) -> (String, String) {
    let (name, shown) = tool.label(a);
    (name, short(&shown, 40))
}
