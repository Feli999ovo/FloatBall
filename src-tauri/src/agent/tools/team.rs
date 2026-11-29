//! 交给别的 Agent。只列给主控；run 循环把一轮里的几个 delegate 并行调度（见 agent/mod.rs、agent/delegate.rs）
use super::*;

pub(super) struct Delegate;

impl Tool for Delegate {
    fn name(&self) -> &'static str {
        DELEGATE
    }
    fn description(&self, task: &Task) -> String {
        let list = task
            .cfg
            .agents
            .iter()
            .skip(1)
            .map(|o| {
                format!(
                    "{}（{}）",
                    o.name,
                    if o.role.is_empty() {
                        "没写职责"
                    } else {
                        &o.role
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("；");
        format!(
            "把一个步骤交给别的 Agent 去做，返回它的结果。可以在一轮里同时交给几个。可选：{list}"
        )
    }
    fn parameters(&self) -> Value {
        obj(&[
            ("agent", "Agent 的名字"),
            ("task", "交给它的具体任务，写清楚要什么结果"),
        ])
    }
    fn plan_safe(&self) -> bool {
        true
    }
    fn offered(&self, task: &Task, _: &Agent, lead: bool) -> bool {
        lead && task.cfg.agents.len() > 1
    }
    fn risk(&self, _: &Value, _: &Ctx) -> Risk {
        Risk::read_only(self.name())
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("交给别的 Agent".into(), arg(a, "agent"))
    }
    fn reports_itself(&self) -> bool {
        true
    }
    fn run<'a>(&'a self, _: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        // 平时不走这里：run 循环直接调 Task::delegate 以便并行和交接
        Box::pin(async move { Ok(cx.task.delegate(cx.raw, None).await.0) })
    }
}
