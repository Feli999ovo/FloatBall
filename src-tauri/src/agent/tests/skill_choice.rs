use super::*;

fn add_skills(c: &mut Config) {
    c.permission_mode = PermissionMode::Ask;
    let mut ids = Vec::new();
    for (name, on) in [("周报写法", true), ("停用技能", false), ("仅研究员", true)] {
        ids.push(
            c.save_skill(crate::config::Skill {
                id: String::new(),
                name: name.into(),
                when: "写周报时".into(),
                steps: "先列要点".into(),
                on,
                ..Default::default()
            })
            .unwrap(),
        );
    }
    c.agents[0].skills = vec![ids[0].clone(), ids[1].clone()];
    c.agents.push(Agent {
        id: "research".into(),
        name: "研究员".into(),
        skills: vec![ids[2].clone()],
        ..Default::default()
    });
}

#[test]
fn forced_skill_prompt_only_decorates_valid_lead_turn() {
    let e = env(
        vec![
            text("ok1"),
            text("ok2"),
            text("ok3"),
            text("ok4"),
            text("ok5"),
            text("ok6"),
        ],
        add_skills,
    );
    let lead = e.task.cfg.lead().clone();
    let other = e
        .task
        .cfg
        .agents
        .iter()
        .find(|a| a.id == "research")
        .unwrap()
        .clone();
    let base_lead = e.task.cfg.agent_prompt(&lead);
    let base_other = e.task.cfg.agent_prompt(&other);
    let id = |name: &str| {
        e.task
            .cfg
            .skills
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .id
            .clone()
    };
    let weekly = id("周报写法");
    let disabled = id("停用技能");
    let research = id("仅研究员");
    let user = || vec![json!({"role":"user","content":"问题"})];

    e.task.set_forced_skill(Some(weekly.clone()));
    assert_eq!(
        rt().block_on(e.task.run(&lead, user(), true)).unwrap(),
        "ok1"
    );
    e.task.set_forced_skill(Some(disabled));
    assert_eq!(
        rt().block_on(e.task.run(&lead, user(), true)).unwrap(),
        "ok2"
    );
    e.task.set_forced_skill(Some(research));
    assert_eq!(
        rt().block_on(e.task.run(&lead, user(), true)).unwrap(),
        "ok3"
    );
    e.task.set_forced_skill(Some("unknown".into()));
    assert_eq!(
        rt().block_on(e.task.run(&lead, user(), true)).unwrap(),
        "ok4"
    );
    e.task.set_forced_skill(Some(weekly));
    assert_eq!(
        rt().block_on(e.task.run(&other, user(), false)).unwrap(),
        "ok5"
    );
    e.task.set_forced_skill(None);
    assert_eq!(
        rt().block_on(e.task.run(&lead, user(), true)).unwrap(),
        "ok6"
    );

    let got = e.got.lock().unwrap();
    let prompts: Vec<&str> = got
        .iter()
        .map(|r| r["messages"][0]["content"].as_str().unwrap())
        .collect();
    assert!(prompts[0].starts_with(&base_lead));
    assert!(prompts[0].contains("周报写法"));
    assert!(prompts[0].contains("read_skill"));
    assert_eq!(got[0]["messages"][1]["content"], "问题");
    assert_eq!(prompts[1], base_lead);
    assert_eq!(prompts[2], base_lead);
    assert_eq!(prompts[3], base_lead);
    assert_eq!(prompts[4], base_other);
    assert_eq!(prompts[5], base_lead);
    assert_eq!(e.task.cfg.lead().prompt, lead.prompt);
}
