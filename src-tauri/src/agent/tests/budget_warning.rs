use super::*;

fn warnings(e: &Env) -> Vec<Value> {
    e.events
        .lock()
        .unwrap()
        .iter()
        .filter(|ev| matches!(ev, ChatEvent::BudgetWarning { .. }))
        .map(|ev| serde_json::to_value(ev).unwrap())
        .collect()
}

fn warning(kind: &str, used: u64, limit: u64) -> Value {
    json!({"type":"budgetWarning","kind":kind,"used":used,"limit":limit})
}

#[test]
fn thresholds_round_up_and_reset_per_task() {
    for (kind, limit, threshold) in [
        ("tokens", 50_000, 40_000),
        ("steps", 50, 40),
        ("parallel", 3, 3),
        ("steps", 6, 5),
    ] {
        let e = env(vec![], |_| {});
        e.task.warn_budget("tokens", 99_999, 0);
        e.task.warn_budget(kind, threshold - 1, limit);
        assert!(warnings(&e).is_empty());
        e.task.warn_budget(kind, threshold, limit);
        e.task.warn_budget(kind, threshold + 1, limit);
        e.task.warn_budget("steps", 90, 100);
        assert_eq!(warnings(&e), vec![warning(kind, threshold, limit)]);
    }
}

fn add_worker(c: &mut Config) {
    c.upsert_agent(Agent {
        name: "研究员".into(),
        ..Agent::default()
    })
    .unwrap();
}

#[test]
fn tokens_and_steps_are_shared_by_lead_and_worker() {
    // 主控 25 + 子 Agent 15 恰好 40；主控第 3 步又过步数阈值，不再提醒。
    // 关闭 token 上限时，仍在第 3 步提醒；两者都没到时，结束不冒充预警。
    for (tokens, steps, expected) in [
        (50, 3, vec![warning("tokens", 40, 50)]),
        (0, 3, vec![warning("steps", 3, 3)]),
        (0, 4, vec![]),
    ] {
        let e = env(
            vec![
                tool("delegate", json!({"agent":"研究员","task":"找资料"})),
                text("资料"),
                text("汇总"),
            ],
            |c| {
                add_worker(c);
                c.limits.tokens = tokens;
                c.limits.steps = steps;
            },
        );
        let out = rt().block_on(e.task.run(e.task.cfg.lead(), vec![], true));
        assert_eq!(out.unwrap(), "汇总");
        assert_eq!(warnings(&e), expected);
        assert!(!e
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|ev| matches!(ev, ChatEvent::Budget { .. })));
    }
}

#[test]
fn parallel_counts_running_workers_not_sequential_calls() {
    let call = || tool("delegate", json!({"agent":"研究员","task":"找资料"}));
    let e = env(
        vec![call(), text("甲"), call(), text("乙"), text("汇总")],
        |c| {
            add_worker(c);
            c.limits.parallel = 2;
        },
    );
    let out = rt().block_on(e.task.run(e.task.cfg.lead(), vec![], true));
    assert_eq!(out.unwrap(), "汇总");
    assert!(warnings(&e).is_empty());

    let calls: Vec<_> = (0..3)
        .map(|index| json!({
            "index":index,"id":format!("c{index}"),"type":"function",
            "function":{"name":"delegate","arguments":json!({"agent":"研究员","task":"找资料"}).to_string()}
        }))
        .collect();
    let batch = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices":[{"delta":{"tool_calls":calls}}]})
    );
    let e = env(
        vec![batch, text("甲"), text("乙"), text("丙"), text("汇总")],
        add_worker,
    );
    let out = rt().block_on(e.task.run(e.task.cfg.lead(), vec![], true));
    assert_eq!(out.unwrap(), "汇总");
    assert_eq!(warnings(&e), vec![warning("parallel", 3, 3)]);
}
