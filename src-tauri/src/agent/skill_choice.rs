//! 用户显式选择的技能：只接受当前 Agent 已分配且启用的技能，生成追加到 system prompt 的说明。

use crate::config::{Agent, Config};

/// 这一轮显式选择的技能 id 有效时，返回追加到 system prompt 的说明；无效、停用或未分配时返回 None。
/// 调用方只应把它用于主控的普通提问（审查、定时任务、子 Agent 不附带）。
pub(crate) fn forced_skill_prompt(
    cfg: &Config,
    agent: &Agent,
    skill_id: Option<&str>,
) -> Option<String> {
    let id = skill_id?.trim();
    if id.is_empty() {
        return None;
    }
    let skill = cfg.assigned_skills(agent).find(|s| s.id == id)?;
    Some(format!(
        "\n\n用户这一轮明确选择了技能「{}」。请先调用 read_skill 读取「{}」的完整步骤，再按它的步骤和输出格式回答。",
        skill.name,
        skill.name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Skill;

    fn skill(id: &str, name: &str, on: bool) -> Skill {
        Skill {
            id: id.into(),
            name: name.into(),
            when: "写周报时".into(),
            steps: "先列要点".into(),
            on,
            ..Default::default()
        }
    }

    fn config() -> Config {
        let lead = Agent {
            id: "lead".into(),
            skills: vec!["s1".into(), "s2".into()],
            ..Agent::default()
        };
        let other = Agent {
            id: "research".into(),
            name: "研究员".into(),
            skills: vec!["s3".into()],
            ..Agent::default()
        };
        let mut cfg = Config::default();
        cfg.agents.clear();
        cfg.agents.extend([lead, other]);
        cfg.skills = vec![
            skill("s1", "周报写法", true),
            skill("s2", "停用技能", false),
            skill("s3", "仅研究员", true),
        ];
        cfg
    }

    #[test]
    fn forced_skill_only_accepts_enabled_skill_assigned_to_agent() {
        let cfg = config();
        let lead = &cfg.agents[0];
        let valid = forced_skill_prompt(&cfg, lead, Some("s1")).unwrap();
        assert!(valid.contains("周报写法"));
        assert!(valid.contains("read_skill"));
        assert!(forced_skill_prompt(&cfg, lead, Some(" s1 ")).is_some());
        assert!(forced_skill_prompt(&cfg, lead, Some("s2")).is_none());
        assert!(forced_skill_prompt(&cfg, lead, Some("s3")).is_none());
        assert!(forced_skill_prompt(&cfg, lead, Some("unknown")).is_none());
        assert!(forced_skill_prompt(&cfg, lead, Some("  ")).is_none());
        assert!(forced_skill_prompt(&cfg, lead, None).is_none());
        let other = &cfg.agents[1];
        assert!(forced_skill_prompt(&cfg, other, Some("s1")).is_none());
    }
}
