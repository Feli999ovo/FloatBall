//! 回放测试：src-tauri/tests/fixtures/llm/ 里手写的 SSE 样本（来源见那里的 README.md）
use super::*;
use std::path::Path;

/// 照 pump 的做法喂一段流：按 size 切块，遇到错误就停，没错就在结尾 flush。返回 (期望格式的结果, 收到 [DONE] 没有)
fn replay_with(raw: &[u8], size: usize, dialect: &'static Dialect) -> Value {
    let mut p = SseParser::new(dialect);
    let mut b = TurnBuilder::default();
    let (mut content, mut reasoning) = (String::new(), String::new());
    let mut emit = |ev: ChatEvent| match ev {
        ChatEvent::Delta { text } => content.push_str(&text),
        ChatEvent::Reasoning { text } => reasoning.push_str(&text),
        _ => {}
    };
    let mut stopped = false;
    'feed: for chunk in raw.chunks(size) {
        for ev in p.feed(chunk) {
            let is_err = matches!(ev, ChatEvent::Error { .. });
            b.push(ev, &mut emit);
            if is_err {
                stopped = true;
                break 'feed;
            }
        }
        if p.finished {
            break;
        }
    }
    if !stopped {
        for ev in p.flush() {
            b.push(ev, &mut emit);
        }
    }
    let finished = p.finished;
    let r = b.finish();
    drop(emit);
    let (calls, prompt, completion, error) = match r {
        Ok(t) => (
            t.calls
                .iter()
                .map(|c| serde_json::json!({"id": c.id, "name": c.name, "args": c.args}))
                .collect::<Vec<_>>(),
            t.prompt,
            t.completion,
            Value::Null,
        ),
        Err(e) => (vec![], 0, 0, Value::String(e)),
    };
    serde_json::json!({
        "content": content,
        "reasoning": reasoning,
        "calls": calls,
        "prompt": prompt,
        "completion": completion,
        "finished": finished,
        "error": error,
    })
}

fn replay(raw: &[u8], size: usize) -> Value {
    replay_with(raw, size, &OPENAI_COMPAT)
}

#[test]
fn replays_recorded_streams() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/llm");
    let mut n = 0;
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sse"))
        .collect();
    names.sort();
    for sse in names {
        let raw = std::fs::read(&sse).unwrap();
        let want: Value = serde_json::from_str(
            &std::fs::read_to_string(sse.with_extension("expect.json")).unwrap(),
        )
        .unwrap();
        let is_kimi = sse
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("kimi_"));
        // 网络包可能在任意位置断开：逐字节、7 字节（会切到汉字中间）、整段都要得到同样的结果
        for size in [1, 7, raw.len().max(1)] {
            let got = if is_kimi {
                replay_with(&raw, size, &KIMI)
            } else {
                replay(&raw, size)
            };
            assert_eq!(got, want, "{}（每块 {size} 字节）", sse.display());
        }
        n += 1;
    }
    assert!(n >= 6, "回放样本少了：{n}");
}

#[test]
fn every_provider_in_the_settings_window_is_in_the_table() {
    let js = include_str!("../../../../src/settings/providers.js");
    for p in PROVIDERS {
        assert!(
            js.contains(&format!("\"{}\"", p.base)),
            "{} 的接口地址 {} 和 providers.js 不一致",
            p.name,
            p.base
        );
    }
    assert_eq!(
        provider_for("https://API.deepseek.com/v1/chat/completions").name,
        "DeepSeek"
    );
    assert_eq!(
        provider_for("http://localhost:11434/v1/chat/completions").name,
        "Ollama（本地）"
    );
    assert_eq!(
        provider_for("http://127.0.0.1:1234/v1/chat/completions").name,
        "自定义"
    );
}

#[test]
fn incomplete_usage_keeps_partial_stats_but_marks_cost_incomplete() {
    for (v, want_prompt, want_completion) in [
        (serde_json::json!({"usage": {"total_tokens": 9}}), 0, 0),
        (serde_json::json!({"usage": {"prompt_tokens": 3}}), 3, 0),
        (serde_json::json!({"usage": {"completion_tokens": 4}}), 0, 4),
        (
            serde_json::json!({"usage": {"prompt_tokens": 3, "completion_tokens": null}}),
            3,
            0,
        ),
        (serde_json::json!({"usage": {}}), 0, 0),
    ] {
        assert_eq!(
            usage_event(&v, &OPENAI_COMPAT),
            Some(ChatEvent::UsagePartial {
                prompt: want_prompt,
                completion: want_completion
            }),
            "{v}"
        );
    }
    let mut b = TurnBuilder::default();
    let mut emitted = Vec::new();
    b.push(
        ChatEvent::UsagePartial {
            prompt: 3,
            completion: 0,
        },
        &mut |ev| emitted.push(ev),
    );
    let t = b.finish().unwrap();
    assert_eq!((t.prompt, t.completion, t.tokens), (3, 0, 3));
    assert!(t.usage_incomplete);
    assert!(emitted.is_empty());
}

#[test]
fn non_streaming_usage_uses_the_same_table() {
    let v = serde_json::json!({"usage": {"prompt_tokens": 3, "completion_tokens": 4}});
    assert_eq!(
        usage_event(&v, &OPENAI_COMPAT),
        Some(ChatEvent::Usage {
            prompt: 3,
            completion: 4
        })
    );
    assert_eq!(
        usage_event(&serde_json::json!({"usage": null}), &OPENAI_COMPAT),
        None
    );
}

fn kimi_events(raw: &str) -> Vec<ChatEvent> {
    let mut p = SseParser::new(&KIMI);
    let mut out = p.feed(raw.as_bytes());
    out.extend(p.flush());
    out
}

fn usage_count(events: &[ChatEvent]) -> usize {
    let mut n = 0;
    for ev in events {
        if let ChatEvent::Usage { .. } = ev {
            n += 1;
        }
    }
    n
}

#[test]
fn kimi_choice_usage_is_the_single_choice_fallback() {
    let raw = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"好\"},\"finish_reason\":\"stop\",\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n",
        "data: [DONE]\n"
    );
    assert_eq!(
        kimi_events(raw),
        vec![
            ChatEvent::Delta { text: "好".into() },
            ChatEvent::Usage {
                prompt: 19,
                completion: 13
            },
        ]
    );
}

#[test]
fn kimi_top_level_usage_wins_before_or_after_choice_usage() {
    let choice = "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\",\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n";
    let top = "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":20,\"completion_tokens\":14}}\n";
    for raw in [
        format!("{choice}{top}data: [DONE]\n"),
        format!("{top}{choice}data: [DONE]\n"),
    ] {
        assert_eq!(
            kimi_events(&raw),
            vec![ChatEvent::Usage {
                prompt: 20,
                completion: 14
            }],
            "{raw}"
        );
    }
}

#[test]
fn kimi_null_and_incomplete_usage_are_ignored() {
    let cases = [
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"usage\":null}],\"usage\":null}\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n",
        "data: {\"choices\":[{\"index\":0,\"usage\":{\"prompt_tokens\":19}}]}\n",
        "data: {\"choices\":[{\"index\":0,\"usage\":{}}]}\n",
    ];
    for raw in cases {
        let got = kimi_events(&format!("{raw}data: [DONE]\n"));
        assert!(got.is_empty(), "{raw}");
    }
    let null_top = concat!(
        "data: {\"choices\":[{\"index\":0,\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}],\"usage\":null}\n",
        "data: [DONE]\n"
    );
    assert_eq!(
        kimi_events(null_top),
        vec![ChatEvent::Usage {
            prompt: 19,
            completion: 13
        }]
    );
}

#[test]
fn kimi_multiple_choices_do_not_use_first_choice_usage() {
    let choices = "data: {\"choices\":[{\"index\":0,\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}},{\"index\":1,\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":7}}]}\n";
    assert!(kimi_events(&format!("{choices}data: [DONE]\n")).is_empty());
    let with_top = format!(
        "{choices}data: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":19,\"completion_tokens\":20}}}}\ndata: [DONE]\n"
    );
    assert_eq!(
        kimi_events(&with_top),
        vec![ChatEvent::Usage {
            prompt: 19,
            completion: 20
        }]
    );
}

#[test]
fn kimi_duplicate_usage_and_same_tokens_are_recorded_once() {
    let raw = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"x\"},\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}\n",
        "data: [DONE]\n"
    );
    let mut p = SseParser::new(&KIMI);
    let mut events = p.feed(raw.as_bytes());
    events.extend(p.flush());
    assert_eq!(usage_count(&events), 1);
    let mut b = TurnBuilder::default();
    let mut emitted = Vec::new();
    for ev in events {
        b.push(ev, &mut |e| emitted.push(e));
    }
    let turn = b.finish().unwrap();
    assert_eq!((turn.prompt, turn.completion, turn.tokens), (19, 13, 32));
    assert_eq!(usage_count(&emitted), 0);
}

#[test]
fn kimi_incomplete_top_level_usage_does_not_override_choice() {
    let choice = "data: {\"choices\":[{\"index\":0,\"delta\":{},\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n";
    let tops = [
        "data: {\"choices\":[],\"usage\":{}}\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":99}}\n",
        "data: {\"choices\":[],\"usage\":{\"completion_tokens\":99}}\n",
        "data: {\"choices\":[],\"usage\":null}\n",
    ];
    for top in tops {
        for raw in [
            format!("{choice}{top}data: [DONE]\n"),
            format!("{top}{choice}data: [DONE]\n"),
        ] {
            assert_eq!(
                kimi_events(&raw),
                vec![ChatEvent::Usage {
                    prompt: 19,
                    completion: 13
                }],
                "{raw}"
            );
        }
        let alone = format!("{top}data: [DONE]\n");
        assert!(kimi_events(&alone).is_empty(), "{alone}");
    }
}

#[test]
fn kimi_split_chunks_with_different_choice_indices_are_not_single_choice() {
    let chunks = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"甲\"},\"finish_reason\":\"stop\",\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n",
        "data: {\"choices\":[{\"index\":1,\"delta\":{\"content\":\"乙\"},\"finish_reason\":\"stop\",\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":7}}]}\n"
    );
    let events = kimi_events(&format!("{chunks}data: [DONE]\n"));
    assert_eq!(usage_count(&events), 0);
    let with_top = format!(
        "{chunks}data: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":19,\"completion_tokens\":20}}}}\ndata: [DONE]\n"
    );
    assert_eq!(
        kimi_events(&with_top),
        vec![
            ChatEvent::Delta { text: "甲".into() },
            ChatEvent::Delta { text: "乙".into() },
            ChatEvent::Usage {
                prompt: 19,
                completion: 20
            },
        ]
    );
}

#[test]
fn kimi_usage_after_done_is_ignored() {
    let raw = concat!(
        "data: {\"choices\":[{\"index\":0,\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n",
        "data: [DONE]\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":99,\"completion_tokens\":99}}\n",
        "data: {\"choices\":[{\"index\":0,\"usage\":{\"prompt_tokens\":88,\"completion_tokens\":88}}]}\n"
    );
    let mut p = SseParser::new(&KIMI);
    let mut events = p.feed(raw.as_bytes());
    events.extend(p.flush());
    let trailing =
        b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":77,\"completion_tokens\":77}}\n";
    events.extend(p.feed(trailing));
    events.extend(p.flush());
    assert_eq!(usage_count(&events), 1);
    let mut got = None;
    for ev in &events {
        if let ChatEvent::Usage { prompt, completion } = ev {
            got = Some((*prompt, *completion));
        }
    }
    assert_eq!(got, Some((19, 13)));
}

#[test]
fn kimi_flushes_choice_usage_once_without_done() {
    let raw = "data: {\"choices\":[{\"index\":0,\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}]}\n";
    let mut p = SseParser::new(&KIMI);
    assert!(p.feed(raw.as_bytes()).is_empty());
    assert_eq!(
        p.flush(),
        vec![ChatEvent::Usage {
            prompt: 3,
            completion: 2
        }]
    );
    assert!(p.flush().is_empty());
}

#[test]
fn only_kimi_streaming_reads_choice_usage() {
    let kimi = provider_for("https://api.moonshot.cn/v1/chat/completions");
    assert!(kimi.dialect.choice_usage.is_some());
    let openai = provider_for("https://api.openai.com/v1/chat/completions");
    assert!(openai.dialect.choice_usage.is_none());
    let raw = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"usage\":{\"prompt_tokens\":19,\"completion_tokens\":13}}]}\n",
        "data: [DONE]\n"
    );
    let mut p = SseParser::default();
    let mut evs = p.feed(raw.as_bytes());
    evs.extend(p.flush());
    assert!(evs.is_empty());
    // 非流式还是只看顶层 usage，不因 Kimi 的流式兜底改变
    let choice_only: Value = serde_json::from_str(
        r#"{"choices":[{"index":0,"usage":{"prompt_tokens":19,"completion_tokens":13}}]}"#,
    )
    .unwrap();
    assert_eq!(usage_event(&choice_only, &KIMI), None);
    let top = serde_json::json!({"usage": {"prompt_tokens": 19, "completion_tokens": 13}});
    assert_eq!(
        usage_event(&top, &KIMI),
        Some(ChatEvent::Usage {
            prompt: 19,
            completion: 13
        })
    );
}
