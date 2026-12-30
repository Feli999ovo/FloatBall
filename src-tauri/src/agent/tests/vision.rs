use super::*;
use futures_util::FutureExt;

type Events = Arc<Mutex<Vec<ChatEvent>>>;

// 不用 env() 的 TCP 假服务。零步预算作为离线断点：确认后应到预算卡，绝不能到网络。
fn offline(routine: bool) -> (Arc<Task>, Events, Arc<Fake>) {
    let model = |id, name: &str| Model {
        id,
        name: name.into(),
        model: format!("model-{id}"),
        base_url: format!("offline://host-{id}/private?hidden"),
        no_key: id != 1,
        vision_known: id == 1,
        ..Model::default()
    };
    let mut cfg = Config::default();
    cfg.agents[0].auto = true;
    cfg.models = vec![model(1, "指定"), model(2, "免 Key"), model(3, "备用")];
    cfg.default_model = 1;
    cfg.permission_mode = PermissionMode::Auto;
    cfg.always_allow.push(Allow {
        kind: "发送图片".into(),
        scope: String::new(),
    });
    cfg.agents[0].fallback = 3;
    cfg.limits.steps = 0;
    let fake = Arc::new(Fake {
        opened: Mutex::default(),
        fetched: Mutex::default(),
        searched: Mutex::default(),
        remembered: Mutex::default(),
        memory: None,
    });
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let task = Task::new(
        cfg,
        fake.clone(),
        Arc::new(Asks::default()),
        PathBuf::new(),
        Arc::new(move |ev| log.lock().unwrap().push(ev)),
        false,
        routine.then(|| RoutineAccess {
            folder: None,
            kinds: vec!["发送图片".into()],
            current: Arc::new(|| true),
        }),
        Arc::new(crate::changes::Changes::default()),
        PathBuf::new(),
    );
    (task, events, fake)
}

fn history() -> Vec<Value> {
    vec![
        json!({"role":"user","content":[
            {"type":"text","text":"private"},
            {"type":"image_url","image_url":{"url":"data:image/png;base64,hidden"}}
        ]}),
        json!({"role":"assistant","content":"ok"}),
        json!({"role":"user","content":"继续"}),
    ]
}

fn once() -> Answer {
    Answer {
        allow: true,
        ..Answer::default()
    }
}

#[test]
fn history_requires_one_explicit_answer_for_the_actual_model_before_budget() {
    rt().block_on(async {
        for backup in [false, true] {
            let (task, events, fake) = offline(false);
            let lead = task.cfg.lead();
            let fallback = task.fallback_agent(lead).unwrap();
            assert!(!fallback.auto);
            let agent = if backup { &fallback } else { lead };
            let mut run = task.run(agent, history(), !backup);
            assert!(futures_util::poll!(&mut run).is_pending());
            let card = {
                let events = events.lock().unwrap();
                assert_eq!(events.len(), 1);
                serde_json::to_value(&events[0]).unwrap()
            };
            assert_eq!(card["type"], "ask");
            assert_eq!(card["ask"], 1);
            assert_eq!(card["kind"], "发送图片");
            assert_eq!(card["hi"], true);
            assert_eq!(card["no_always"], true);
            let desc = card["desc"].as_str().unwrap();
            let model = if backup {
                "备用 / model-3」（#3 · host-3）"
            } else {
                "免 Key / model-2」（#2 · host-2）"
            };
            for part in [model, "尚不确定", "本轮允许", "含历史图片", "收费"] {
                assert!(desc.contains(part), "缺少 {part}");
            }
            for private in ["private", "hidden", "data:image", "继续"] {
                assert!(!card.to_string().contains(private));
            }
            assert!(task.asks.answer(1, once()));
            assert!(!task.asks.answer(1, once()));
            assert!(futures_util::poll!(&mut run).is_pending());
            assert!(matches!(
                events.lock().unwrap().as_slice(),
                [ChatEvent::Ask { .. }, ChatEvent::Budget { ask: 2, .. }]
            ));
            assert!(task.asks.answer(2, Answer::default()));
            let error = run.now_or_never().unwrap().unwrap_err();
            assert!(error.contains("最多步数"));
            assert!(task.fallback_agent(lead).is_none());
            assert!(fake.remembered.lock().unwrap().is_empty());
            assert!(task.allowed.lock().unwrap().is_empty());
        }
    });
}

#[test]
fn allow_once_keeps_images_disables_retries_and_is_not_cached() {
    rt().block_on(async {
        let (task, events, _) = offline(false);
        let model = task.model(task.cfg.lead()).unwrap();
        let msgs = crate::prepare_messages("system", model.vision, history());
        assert_eq!(&msgs[1..], history().as_slice());
        for ask in 1..=2 {
            let mut gate = Box::pin(task.confirm_images(&model, &msgs));
            assert!(futures_util::poll!(&mut gate).is_pending());
            assert!(task.asks.answer(ask, once()));
            assert_eq!(gate.now_or_never(), Some(Ok(true)));
        }
        assert_eq!(events.lock().unwrap().len(), 2);
        assert!(task.asks.wait.lock().unwrap().is_empty());
    });
}

#[test]
fn denial_closed_channel_and_forged_answers_cannot_reach_budget_or_fallback() {
    rt().block_on(async {
        for answer in [
            None,
            Some(Answer::default()),
            Some(Answer {
                always: true,
                ..once()
            }),
            Some(Answer {
                edit: "去图".into(),
                ..once()
            }),
        ] {
            let (task, events, fake) = offline(false);
            let lead = task.cfg.lead();
            let mut run = task.run(lead, vec![history().remove(0)], true);
            assert!(futures_util::poll!(&mut run).is_pending());
            if let Some(a) = answer {
                assert!(task.asks.answer(1, a));
            } else {
                assert!(task.asks.wait.lock().unwrap().remove(&1).is_some());
            }
            let error = run.now_or_never().unwrap().unwrap_err();
            assert_eq!(error, "未确认发送图片，本轮已停止，未发送给该模型");
            assert!(matches!(
                events.lock().unwrap().as_slice(),
                [ChatEvent::Ask { ask: 1, .. }]
            ));
            assert!(task.fallback_agent(lead).is_none());
            assert!(fake.remembered.lock().unwrap().is_empty());
        }
    });
}

#[test]
fn cancellation_timeout_and_unattended_runs_fail_closed() {
    rt().block_on(async {
        let (task, events, _) = offline(false);
        let lead = task.cfg.lead();
        let mut run = task.run(lead, history(), true);
        assert!(futures_util::poll!(&mut run).is_pending());
        drop(run);
        assert!(task.asks.wait.lock().unwrap().is_empty());
        assert!(!task.asks.answer(1, once()));
        assert!(task.fallback_agent(lead).is_none());
        assert_eq!(events.lock().unwrap().len(), 1);

        let (tx, rx) = oneshot::channel();
        assert_eq!(Asks::receive(rx, Some(Duration::ZERO)).await, None);
        assert!(tx.send(once()).is_err());

        let (task, events, _) = offline(true);
        let lead = task.cfg.lead();
        let run = task.run(lead, history(), true);
        let error = run.now_or_never().unwrap().unwrap_err();
        assert!(error.contains("定时任务不能确认"));
        assert!(events.lock().unwrap().is_empty());
        assert!(task.fallback_agent(lead).is_none());
    });
}

#[test]
fn known_legacy_and_plain_text_skip_the_image_card() {
    let (task, events, _) = offline(false);
    let legacy: Model = serde_json::from_value(json!({"model":"old"})).unwrap();
    assert!(legacy.vision && legacy.vision_known);
    let unknown = task.model(task.cfg.lead()).unwrap();
    let mut disabled = unknown.clone();
    disabled.vision = false;
    let text = vec![json!({"role":"user","content":[{"type":"text","text":"image_url"}]})];
    let images = history();
    for (m, msgs) in [
        (&legacy, &images),
        (&task.cfg.models[0], &images),
        (&disabled, &images),
        (&unknown, &text),
    ] {
        let result = task.confirm_images(m, msgs).now_or_never();
        assert_eq!(result, Some(Ok(false)));
    }
    assert!(events.lock().unwrap().is_empty());
    assert!(task.fallback_agent(task.cfg.lead()).is_some());
}
