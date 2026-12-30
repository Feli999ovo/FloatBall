//! 读技能：读取分配给当前 Agent 的一个技能的完整做法；带 file 时读它的一个附带文件
use super::*;

pub(super) struct ReadSkill;

impl Tool for ReadSkill {
    fn name(&self) -> &'static str {
        "read_skill"
    }
    fn description(&self, _: &Task) -> String {
        "读取一个你会的技能的完整步骤；做法里提到附带文件时，再带上 file 读那个文件".into()
    }
    fn parameters(&self) -> Value {
        let mut p = obj(&[("name", "技能名字"), ("file", "可选：附带文件的文件名")]);
        p["required"] = json!(["name"]);
        p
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
    fn risk(&self, a: &Value, _: &Ctx) -> Risk {
        let file = arg(a, "file");
        if file.is_empty() {
            Risk::read_only(self.name())
        } else {
            Risk::new(
                0,
                "读文件",
                format!("读取技能「{}」的附带文件：{file}", arg(a, "name")),
            )
            .access(Access::AttachedFile)
        }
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
                let file = arg(a, "file");
                if !file.is_empty() {
                    let Some(f) = skill.files.iter().find(|f| f.name == file) else {
                        let names = skill
                            .files
                            .iter()
                            .map(|f| f.name.as_str())
                            .collect::<Vec<_>>();
                        return Ok(if names.is_empty() {
                            format!("技能「{}」没有附带文件", skill.name)
                        } else {
                            format!(
                                "没有这个附带文件。技能「{}」的附带文件：{}",
                                skill.name,
                                names.join("、")
                            )
                        });
                    };
                    let body = cx.task.world.skill_file(&f.key)?;
                    cx.task.pill(
                        cx.call,
                        cx.agent,
                        "读技能",
                        &format!("{} · {}", skill.name, f.name),
                        "done",
                        "已读取附带文件",
                        None,
                    );
                    return Ok(format!(
                        "技能「{}」的附带文件 {}：\n{}",
                        skill.name, f.name, body
                    ));
                }
                if cx.task.cfg.permission_mode != PermissionMode::ReadOnly {
                    cx.task.world.skill_used(&skill.id);
                }
                cx.task.pill(
                    cx.call,
                    cx.agent,
                    "读技能",
                    &skill.name,
                    "done",
                    "已读取完整步骤",
                    None,
                );
                let mut out = format!("技能：{}\n步骤：\n{}", skill.name, skill.steps);
                if !skill.tools.is_empty() {
                    out.push_str(&format!("\n需要的工具：{}", skill.tools.join("、")));
                }
                if !skill.files.is_empty() {
                    let kind = |k: &str| match k {
                        "tpl" => "模板",
                        "script" => "脚本",
                        _ => "示例",
                    };
                    let list = skill
                        .files
                        .iter()
                        .map(|f| format!("{}（{}）", f.name, kind(&f.kind)))
                        .collect::<Vec<_>>()
                        .join("、");
                    out.push_str(&format!(
                        "\n附带文件（用到时调用 read_skill 带上 file 读取）：{list}"
                    ));
                }
                return Ok(out);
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
