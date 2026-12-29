//! 执行一个工具调用：找到工具 → 检查 → 审批（approval.rs）→ 运行 → 药丸
use super::tool::{Ctx, Undo};
use super::*;

impl Task {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pill(
        &self,
        call: &str,
        agent: &Agent,
        name: &str,
        arg: &str,
        status: &str,
        result: &str,
        path: Option<String>,
    ) {
        (self.emit)(ChatEvent::Tool {
            call: call.into(),
            agent: agent.name.clone(),
            name: name.into(),
            arg: arg.into(),
            status: status.into(),
            result: short(result, 600),
            path,
            memory_id: None,
            agent_id: None,
        });
    }

    pub(super) fn memory_pill(
        &self,
        call: &str,
        agent: &Agent,
        text: &str,
        status: &str,
        result: &str,
        undo_id: Option<i64>,
    ) {
        let name = format!("已记住：{}", text.chars().take(30).collect::<String>());
        (self.emit)(ChatEvent::Tool {
            call: call.into(),
            agent: agent.name.clone(),
            name,
            arg: String::new(),
            status: status.into(),
            result: short(result, 600),
            path: None,
            memory_id: undo_id,
            agent_id: undo_id.map(|_| agent.id.clone()),
        });
    }

    /// 执行一个工具调用，返回给模型的结果文字
    pub(super) async fn call(
        self: &Arc<Self>,
        agent: &Agent,
        c: &llm::Call,
        stats: Option<Arc<DelegateStats>>,
    ) -> String {
        let call = format!("t{}", self.seq.fetch_add(1, Ordering::Relaxed));
        let found = self.find_tool(&c.name);
        if self.plan_only && !found.as_ref().is_some_and(|t| t.get().plan_safe()) {
            return "只规划模式下不能做这一步".into();
        }
        if self.cfg.permission_mode == PermissionMode::ReadOnly
            && !found.as_ref().is_some_and(|t| t.get().read_only_safe())
        {
            return "只读模式下不能做这一步".into();
        }
        let a: Value = match serde_json::from_str(if c.args.trim().is_empty() {
            "{}"
        } else {
            &c.args
        }) {
            Ok(v) => v,
            Err(_) => return "参数不是合法的 JSON".into(),
        };
        let Some(found) = found else {
            return format!("没有这个工具：{}", c.name);
        };
        let tool = found.get();
        let cx = Ctx {
            task: self,
            agent,
            call: &call,
            stats: stats.as_deref(),
        };
        if let Err(e) = tool.check(&a, &cx) {
            return e;
        }
        let (name, shown) = tools::label(tool, &a);
        let ok = match self.authorize(tool, a, &cx).await {
            Ok(ok) => ok,
            Err(why) => return why,
        };
        if tool.reports_itself() {
            return tool.run(&ok.run, &cx).await.unwrap_or_else(|e| e);
        }
        let path = tool.pill_path(&ok.shown);
        let pre_authorized = ok.pre_authorized;
        self.pill(
            &call,
            agent,
            &name,
            &shown,
            "run",
            if pre_authorized { "已预授权" } else { "" },
            path.clone(),
        );
        let r = tool.run(&ok.run, &cx).await;
        // 交接卡上的「几份文件」：子 Agent 成功做出的、可整文件撤回的改动
        if r.is_ok() && tool.undo() == Some(Undo::Revert) {
            if let Some(stats) = cx.stats {
                stats.writes.fetch_add(1, Ordering::Relaxed);
            }
        }
        let (status, result) = match &r {
            Ok(out) => ("done", out),
            Err(e) => ("err", e),
        };
        let shown_result = if pre_authorized {
            format!("已预授权 · {result}")
        } else {
            result.clone()
        };
        self.pill(&call, agent, &name, &shown, status, &shown_result, path);
        r.unwrap_or_else(|e| format!("出错了：{e}"))
    }
}
