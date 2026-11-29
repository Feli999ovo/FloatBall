//! 记住：把一句事实或偏好存进当前 Agent 的独立记忆。
//! 「写入前询问」打开时由 approval.rs 弹可编辑的确认卡（不给总是允许、每次都问）
use super::*;

pub(super) struct Remember;

/// 去掉多余空白
fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

const BAD_TEXT: &str = "请提供 1 至 500 字的简短事实或偏好";

fn bad(text: &str) -> bool {
    text.is_empty() || text.chars().count() > 500
}

impl Tool for Remember {
    fn name(&self) -> &'static str {
        "remember"
    }
    fn description(&self, _: &Task) -> String {
        "记住以后对用户有用的事实或偏好。只存一句话，别存密码、密钥或敏感信息。".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("text", "简短的事实或偏好")])
    }
    fn offered(&self, task: &Task, _: &Agent, _: bool) -> bool {
        !task.plan_only && task.world.memory_store().is_some()
    }
    fn check(&self, a: &Value, cx: &Ctx) -> Result<(), String> {
        if cx.task.world.memory_store().is_none() {
            return Err("当前对话不能写入记忆".into());
        }
        if cx
            .task
            .model(cx.agent)
            .is_some_and(|m| m.tools == Some(false))
        {
            return Err("当前模型不能使用工具".into());
        }
        if bad(&tidy(&arg(a, "text"))) {
            return Err(BAD_TEXT.into());
        }
        Ok(())
    }
    fn risk(&self, a: &Value, cx: &Ctx) -> Risk {
        if !cx.task.cfg.memory_ask {
            return Risk::read_only(self.name());
        }
        Risk {
            no_always: true,
            once: false,
            scope: Some(cx.agent.name.clone()),
            ..Risk::new(1, "记住", format!("记住：{}", tidy(&arg(a, "text"))))
        }
    }
    fn label(&self, _: &Value) -> (String, String) {
        ("记住偏好".into(), String::new())
    }
    fn edit_field(&self) -> &'static str {
        "text"
    }
    fn refusal(&self) -> &'static str {
        "用户拒绝记住这条"
    }
    fn reports_itself(&self) -> bool {
        true
    }
    fn undo(&self) -> Option<Undo> {
        Some(Undo::Forget)
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let t = cx.task;
            let Some(store) = t.world.memory_store() else {
                return Ok("当前对话不能写入记忆".into());
            };
            // 用户可能在确认卡上改过
            let text = tidy(&arg(a, "text"));
            if bad(&text) {
                return Ok(BAD_TEXT.into());
            }
            Ok(match store.add(&cx.agent.id, &text) {
                Ok(id) => {
                    // 没问过就存的，药丸上给「撤销」
                    let undo_id = (!t.cfg.memory_ask).then_some(id);
                    t.memory_pill(
                        cx.call,
                        cx.agent,
                        &text,
                        "done",
                        "已保存到独立记忆",
                        undo_id,
                    );
                    "已记住".into()
                }
                Err(e) => format!("未能保存记忆：{e}"),
            })
        })
    }
}
