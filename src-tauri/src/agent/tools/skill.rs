//! 读技能：读取分配给当前 Agent 的一个技能的完整步骤
use super::*;

pub(super) struct ReadSkill;

impl Tool for ReadSkill {
    fn name(&self) -> &'static str {
        "read_skill"
    }
    fn description(&self, _: &Task) -> String {
        "读取一个你会的技能的完整步骤".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("name", "技能名字")])
    }
    fn plan_safe(&self) -> bool {
        true
    }
    fn offered(&self, task: &Task, agent: &Agent, _: bool) -> bool {
        task.cfg.assigned_skills(agent).next().is_some()
    }
    fn check(&self, _: &Value, cx: &Ctx) -> Result<(), String> {
        if cx
            .task
            .model(cx.agent)
            .is_some_and(|m| m.tools == Some(false))
        {
            return Err("当前模型不能使用工具".into());
        }
        Ok(())
    }
    fn risk(&self, _: &Value, _: &Ctx) -> Risk {
        Risk::read_only(self.name())
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("读技能".into(), arg(a, "name"))
    }
    fn reports_itself(&self) -> bool {
        true
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let name = a.get("name").and_then(Value::as_str).unwrap_or_default();
            let skills = cx.task.cfg.assigned_skills(cx.agent).collect::<Vec<_>>();
            let skill = skills.iter().find(|skill| skill.name == name).or_else(|| {
                let name = name.trim().to_lowercase();
                skills
                    .iter()
                    .find(|skill| skill.name.trim().to_lowercase() == name)
            });
            if let Some(skill) = skill {
                cx.task.pill(
                    cx.call,
                    cx.agent,
                    "读技能",
                    &skill.name,
                    "done",
                    "已读取完整步骤",
                    None,
                );
                return Ok(format!("技能：{}\n步骤：\n{}", skill.name, skill.steps));
            }
            let names = skills
                .iter()
                .map(|skill| skill.name.as_str())
                .collect::<Vec<_>>()
                .join("、");
            let names = if names.is_empty() {
                "（无）"
            } else {
                &names
            };
            Ok(format!("没有这个技能。你会的技能：{names}"))
        })
    }
}
