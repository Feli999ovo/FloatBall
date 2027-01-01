//! 回放测试：src-tauri/tests/fixtures/llm/ 里手写的 SSE 样本（来源见那里的 README.md）
use super::*;
use std::path::Path;

/// 照 pump 的做法喂一段流：按 size 切块，遇到错误就停，没错就在结尾 flush。返回 (期望格式的结果, 收到 [DONE] 没有)
fn replay(raw: &[u8], size: usize) -> Value {
    let mut p = SseParser::default();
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
        // 网络包可能在任意位置断开：逐字节、7 字节（会切到汉字中间）、整段都要得到同样的结果
        for size in [1, 7, raw.len().max(1)] {
            let got = replay(&raw, size);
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
