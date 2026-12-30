//! MCP 工具：每个 MCP 服务器上的工具包成一个 [`Tool`]，名字 mcp_<服务器>_<工具>，和内置工具走同一套审批。
//!
//! 风险：默认 1 档（每个服务器问一次）；服务器标了只读是 0 档；annotations.destructiveHint=true 的一律 2 档。
//! 不管哪一档，都按 `Access::Send(Outbound::Args)` 报：这次读过本地内容后调用一律确认，卡上显示参数（approval.rs）。
//! stdio 服务器是本机进程，可能读本机文件，它的结果算读到的本地内容。
use super::*;
use crate::mcp::ToolDef;

/// 确认卡上「修改后允许」写回的字段：用户改过的整份参数（JSON）
const EDITED: &str = "__edited_args";

pub(in crate::agent) struct McpTool {
    def: ToolDef,
}

impl McpTool {
    pub(in crate::agent) fn new(def: ToolDef) -> Self {
        Self { def }
    }
}

/// 参数的样子（确认卡上看）：紧凑 JSON，最多 600 字
fn shown_args(a: &Value) -> String {
    short(&serde_json::to_string(a).unwrap_or_default(), 600)
}

impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.def.name
    }
    fn description(&self, _: &Task) -> String {
        let d = &self.def;
        if d.description.is_empty() {
            format!("MCP 服务器「{}」的工具 {}", d.server, d.remote)
        } else {
            format!("（MCP 服务器「{}」）{}", d.server, d.description)
        }
    }
    fn parameters(&self) -> Value {
        self.def.schema.clone()
    }
    fn plan_safe(&self) -> bool {
        self.def.read_only && !self.def.destructive
    }
    fn read_only_safe(&self) -> bool {
        false
    }
    /// 不按「能用的工具」授权：连上的 MCP 工具列给每个 Agent，调用时照样过审批
    fn offered(&self, task: &Task, _: &Agent, _: bool) -> bool {
        !task.plan_only || self.plan_safe()
    }
    fn check(&self, _: &Value, _: &Ctx) -> Result<(), String> {
        Ok(())
    }
    fn risk(&self, a: &Value, _: &Ctx) -> Risk {
        let d = &self.def;
        let level = if d.destructive {
            2
        } else if d.read_only {
            0
        } else {
            1
        };
        let mut r = Risk::new(
            level,
            "MCP",
            format!(
                "调用 MCP 工具「{}」的 {}，参数：{}",
                d.server,
                d.remote,
                shown_args(a)
            ),
        )
        .access(Access::Send(Outbound::Args));
        // 会删改东西的工具按工具记「总是允许」，其他的按服务器
        if d.destructive {
            r.scope = Some(format!("{} · {}", d.server, d.remote));
        }
        r
    }
    fn scope(&self, _: &Value) -> String {
        self.def.server.clone()
    }
    fn label(&self, _: &Value) -> (String, String) {
        (
            format!("MCP · {}", self.def.server),
            self.def.remote.clone(),
        )
    }
    fn edit_field(&self) -> &'static str {
        EDITED
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let args = match a.get(EDITED).and_then(Value::as_str) {
                Some(s) => match serde_json::from_str::<Value>(s) {
                    Ok(v @ Value::Object(_)) => v,
                    _ => return Err("改过的参数要是一个 JSON 对象，没有调用".into()),
                },
                None => a.clone(),
            };
            let hub = cx.task.mcp().ok_or("MCP 没有启用")?;
            let out = hub.call(&self.def.server, &self.def.remote, args).await?;
            // 本机进程给的内容可能来自本机文件：之后外发要比对
            if self.def.local {
                cx.task.boundary.lock().unwrap().taint(&out.text);
            }
            let mut text = short(&out.text, TEXT_LIMIT);
            if !out.dropped.is_empty() {
                let mut kinds: Vec<String> = vec![];
                for k in &out.dropped {
                    let n = out.dropped.iter().filter(|x| *x == k).count();
                    let s = format!("{k} {n} 个");
                    if !kinds.contains(&s) {
                        kinds.push(s);
                    }
                }
                text.push_str(&format!(
                    "\n（结果里还有{}，目前只支持文字，已丢弃）",
                    kinds.join("、")
                ));
            }
            if out.is_error {
                Err(text)
            } else {
                Ok(text)
            }
        })
    }
}
