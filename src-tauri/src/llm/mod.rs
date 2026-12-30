//! OpenAI 兼容的 /chat/completions 流式调用（SSE）。
//! 适用于 OpenAI、DeepSeek、通义千问兼容模式、Kimi、智谱、OpenRouter、Ollama、LM Studio 等。
//! 只有一套解析（protocol.rs）；服务商之间的差异（基址、额外请求头、思考字段名、usage 位置）写在那里的表里。

use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

mod protocol;

pub use protocol::SseParser;
use protocol::{provider_for, push_tool_calls, response_error, usage_event, Dialect, TurnBuilder};

fn is_false(value: &bool) -> bool {
    !value
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChatEvent {
    /// 正文增量
    Delta {
        text: String,
    },
    /// 推理模型的思考过程增量（DeepSeek-R1 等的 reasoning_content）
    Reasoning {
        text: String,
    },
    /// 用量（部分服务在最后一个包里给）
    Usage {
        prompt: u64,
        completion: u64,
    },
    Done,
    Error {
        message: String,
    },
    /// 模型要调用工具（流里分段到达，按 index 拼起来）。只在 Rust 里用，不发给界面
    #[serde(skip)]
    ToolCall {
        index: usize,
        id: String,
        name: String,
        args: String,
    },
    /// Agent 用了一个工具：界面上显示成一行「工具药丸」。status：run / done / no（被拒绝）/ err
    Tool {
        call: String,
        agent: String,
        name: String,
        arg: String,
        status: String,
        result: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        memory_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
    },
    /// 主控把一步交给别的 Agent：界面上是「多 Agent 计划卡」的一行。status：wait（排队）/ run / done / err；tokens 是这一步（子 Agent）用掉的
    Team {
        call: String,
        agent_id: String,
        agent: String,
        task: String,
        model: String,
        model_id: u32,
        status: String,
        tokens: u64,
        prompt: u64,
        completion: u64,
        cost: Option<f64>,
    },
    Handoff {
        from_call: String,
        to_call: String,
        from: String,
        to: String,
        count: u64,
        unit: String,
        cost: Option<f64>,
    },
    Cost {
        amount: Option<f64>,
    },
    Change {
        change: crate::changes::Change,
    },
    /// 走了一步（请求一次模型，主控和子 Agent 共用一个计数）：used 是已走步数，limit 是当前步数上限（含「再给」加上的）。小球进度环用
    Step {
        used: u64,
        limit: u64,
    },
    /// 预算用满（kind：tokens / steps），任务暂停，等用户选「再给一些」或「停止」，答案也走 answer_ask（allow = 再给）
    Budget {
        ask: u64,
        kind: String,
        used: u64,
        limit: u64,
        more: u64,
    },
    /// 需要用户确认（发送、删除、写文件等）。界面显示确认卡片，用户的选择通过 answer_ask 传回
    Ask {
        ask: u64,
        call: String,
        kind: String,
        desc: String,
        scope: String,
        hi: bool,
        #[serde(skip_serializing_if = "is_false")]
        no_always: bool,
    },
    // 任务预算达到 80% 的一次性预警（kind：tokens / steps / parallel），不暂停任务。
    BudgetWarning {
        kind: String,
        used: u64,
        limit: u64,
    },
}

/// 本机地址（Ollama、LM Studio）不走系统代理，否则开着代理软件时会连不上本地模型
fn is_local(endpoint: &str) -> bool {
    let rest = endpoint.split("://").nth(1).unwrap_or(endpoint);
    if rest.starts_with("[::1]") {
        return true;
    }
    let host = rest.split(['/', ':']).next().unwrap_or("");
    host == "localhost" || host.starts_with("127.")
}

pub fn client(endpoint: &str) -> reqwest::Client {
    let mut b = reqwest::Client::builder().connect_timeout(Duration::from_secs(15));
    if is_local(endpoint) {
        b = b.no_proxy();
    }
    b.build().expect("http client")
}

/// 语音识别：OpenAI 兼容的 /audio/transcriptions（multipart 上传录音）。
/// lang：auto 不传、zh / en 直接传；粤语（yue）不是 ISO-639-1，不传 language，改用提示词说明是粤语
pub fn transcription_form(
    model: &str,
    lang: &str,
    audio: &[u8],
    mime: &str,
    boundary: &str,
) -> Vec<u8> {
    let ext = match mime.split(';').next().unwrap_or("").trim() {
        "audio/mp4" | "audio/x-m4a" | "audio/aac" => "m4a",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/mpeg" => "mp3",
        _ => "webm",
    };
    let mut fields: Vec<(&str, &str)> = vec![("model", model), ("response_format", "json")];
    match lang {
        "zh" | "en" => fields.push(("language", lang)),
        "yue" => fields.push(("prompt", "以下是粤语。")),
        _ => {}
    }
    let mut b = Vec::with_capacity(audio.len() + 512);
    for (k, v) in fields {
        b.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    let ct = mime.split(';').next().unwrap_or("audio/webm").trim();
    b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.{ext}\"\r\nContent-Type: {ct}\r\n\r\n").as_bytes());
    b.extend_from_slice(audio);
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    b
}

pub async fn transcribe(
    base: &str,
    api_key: Option<&str>,
    model: &str,
    lang: &str,
    audio: Vec<u8>,
    mime: &str,
) -> Result<String, String> {
    let url = format!("{base}/audio/transcriptions");
    let boundary = format!(
        "fbvoice{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let body = transcription_form(model, lang, &audio, mime, &boundary);
    let mut req = client(&url)
        .post(&url)
        .timeout(Duration::from_secs(60))
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body);
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }
    let resp = req.send().await.map_err(|e| {
        if e.is_connect() {
            format!("连不上接口地址：{e}")
        } else if e.is_timeout() {
            "识别超时".into()
        } else {
            e.to_string()
        }
    })?;
    let code = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if !(200..300).contains(&code) {
        return Err(if code == 404 {
            format!(
                "这个服务商没有语音识别接口，或识别模型名不对（404）：{}",
                text.chars().take(160).collect::<String>()
            )
        } else {
            friendly_status(code, &text)
        });
    }
    let v: Value = serde_json::from_str(&text).map_err(|_| {
        format!(
            "识别结果看不懂：{}",
            text.chars().take(160).collect::<String>()
        )
    })?;
    Ok(v.get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string())
}

fn friendly_status(code: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(200).collect());
    let hint = match code {
        401 | 403 => "API Key 不对或没有权限",
        404 => "接口地址或模型名不对",
        429 => "请求太频繁或额度用完了",
        500..=599 => "模型服务那边出错了",
        _ => "请求失败",
    };
    format!("{hint}（{code}）：{detail}")
}

/// 发起流式请求，把事件逐个交给 `emit`。返回前一定会发出 Done 或 Error。
#[cfg(test)]
pub async fn stream_chat(
    endpoint: &str,
    api_key: Option<&str>,
    model: &str,
    messages: &[Value],
    emit: impl FnMut(ChatEvent),
) {
    stream_chat_with(endpoint, api_key, model, messages, &json!({}), emit).await
}

/// 同上，extra 里的字段（tools、max_tokens 等）合并进请求
pub async fn stream_chat_with(
    endpoint: &str,
    api_key: Option<&str>,
    model: &str,
    messages: &[Value],
    extra: &Value,
    mut emit: impl FnMut(ChatEvent),
) {
    let provider = provider_for(endpoint);
    let dialect = provider.dialect;
    let mut body = json!({
        "model": model,
        "messages": messages,
        "stream": true,
    });
    if dialect.stream_usage {
        body["stream_options"] = json!({"include_usage": true});
    }
    for (k, v) in extra.as_object().into_iter().flatten() {
        body[k] = v.clone();
    }
    let request = |body: &Value| {
        let mut req = client(endpoint).post(endpoint).json(body);
        for (k, v) in provider.headers {
            req = req.header(*k, *v);
        }
        if let Some(k) = api_key {
            req = req.bearer_auth(k);
        }
        req
    };
    let req = request(&body);
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            let msg = if e.is_connect() {
                format!("连不上接口地址：{e}")
            } else if e.is_timeout() {
                "连接超时".to_string()
            } else {
                e.to_string()
            };
            emit(ChatEvent::Error { message: msg });
            return;
        }
    };
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        // 有的服务不认 stream_options，去掉后重试一次
        if dialect.stream_usage && status.as_u16() == 400 && text.contains("stream_options") {
            let mut b2 = body.clone();
            b2.as_object_mut().unwrap().remove("stream_options");
            return match request(&b2).send().await {
                Ok(r) if r.status().is_success() => pump(r, dialect, emit).await,
                Ok(r) => {
                    let c = r.status().as_u16();
                    let t = r.text().await.unwrap_or_default();
                    emit(ChatEvent::Error {
                        message: friendly_status(c, &t),
                    })
                }
                Err(e) => emit(ChatEvent::Error {
                    message: e.to_string(),
                }),
            };
        }
        emit(ChatEvent::Error {
            message: friendly_status(status.as_u16(), &text),
        });
        return;
    }
    pump(resp, dialect, emit).await
}

fn emit_json_reply(v: &Value, dialect: &Dialect, mut emit: impl FnMut(ChatEvent)) {
    if let Some(message) = response_error(v, dialect) {
        emit(ChatEvent::Error { message });
        return;
    }
    let msg = v.pointer(dialect.message);
    if let Some(t) = msg.and_then(|m| m.get("content")).and_then(Value::as_str) {
        emit(ChatEvent::Delta {
            text: t.to_string(),
        });
    }
    let mut calls = vec![];
    if let Some(m) = msg {
        push_tool_calls(m, &mut calls);
    }
    calls.into_iter().for_each(&mut emit);
    if let Some(u) = usage_event(v, dialect) {
        emit(u);
    }
    emit(ChatEvent::Done);
}

async fn pump(resp: reqwest::Response, dialect: &'static Dialect, mut emit: impl FnMut(ChatEvent)) {
    // 不是 SSE（服务忽略了 stream:true）就按普通 JSON 读
    let is_sse = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.contains("event-stream"))
        .unwrap_or(true);
    if !is_sse {
        match resp.json::<Value>().await {
            Ok(v) => emit_json_reply(&v, dialect, emit),
            Err(e) => emit(ChatEvent::Error {
                message: format!("读不懂返回内容：{e}"),
            }),
        }
        return;
    }
    let mut parser = SseParser::new(dialect);
    let mut stream = resp.bytes_stream();
    let idle = Duration::from_secs(90);
    loop {
        match tokio::time::timeout(idle, stream.next()).await {
            Err(_) => {
                emit(ChatEvent::Error {
                    message: "模型 90 秒没有回应，已停止".into(),
                });
                return;
            }
            Ok(None) => break,
            Ok(Some(Err(e))) => {
                emit(ChatEvent::Error {
                    message: format!("连接中断：{e}"),
                });
                return;
            }
            Ok(Some(Ok(bytes))) => {
                for ev in parser.feed(&bytes) {
                    let is_err = matches!(ev, ChatEvent::Error { .. });
                    emit(ev);
                    if is_err {
                        return;
                    }
                }
                if parser.finished {
                    break;
                }
            }
        }
    }
    finish_sse(&mut parser, emit);
}

fn finish_sse(parser: &mut SseParser, mut emit: impl FnMut(ChatEvent)) {
    // 最后一行可能没有换行，flush 也可能读到错误。
    for ev in parser.flush() {
        let is_err = matches!(ev, ChatEvent::Error { .. });
        emit(ev);
        if is_err {
            return;
        }
    }
    emit(ChatEvent::Done);
}

/// 一轮回复：正文、要调用的工具、用了多少 token
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Turn {
    pub content: String,
    pub calls: Vec<Call>,
    pub tokens: u64,
    pub prompt: u64,
    pub completion: u64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub args: String,
}

pub(crate) fn record_usage(turn: &mut Turn, prompt: u64, completion: u64) {
    turn.prompt = prompt;
    turn.completion = completion;
    turn.tokens = prompt.saturating_add(completion);
}

/// 请求一轮（可带工具）。正文和思考过程照常通过 emit 流给界面；工具调用拼好后放在返回值里
pub async fn turn(
    endpoint: &str,
    api_key: Option<&str>,
    model: &str,
    messages: &[Value],
    extra: &Value,
    mut emit: impl FnMut(ChatEvent),
) -> Result<Turn, String> {
    let mut b = TurnBuilder::default();
    stream_chat_with(endpoint, api_key, model, messages, extra, |ev| {
        b.push(ev, &mut emit)
    })
    .await;
    b.finish()
}

/// 设置页「获取模型列表」：GET {接口地址}/models
pub async fn list_models(
    base: &str,
    api_key: Option<&str>,
) -> Result<Vec<String>, crate::error::AppError> {
    let url = format!("{base}/models");
    let mut req = client(&url).get(&url).timeout(Duration::from_secs(20));
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }
    let r = req.send().await.map_err(|e| {
        crate::error::AppError::new(crate::error::ErrorKind::Network, format!("连不上：{e}"))
    })?;
    let code = r.status().as_u16();
    let text = r.text().await.unwrap_or_default();
    if !(200..300).contains(&code) {
        return Err(crate::error::AppError::new(
            crate::error::ErrorKind::Network,
            friendly_status(code, &text),
        ));
    }
    Ok(parse_model_list(&text)?)
}

/// OpenAI 兼容接口返回 {"data":[{"id":…}]}；个别服务用 {"models":[{"name":…}]}
fn parse_model_list(text: &str) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_str(text).map_err(|_| "读不懂接口返回的内容".to_string())?;
    let list = v
        .get("data")
        .or_else(|| v.get("models"))
        .and_then(Value::as_array)
        .ok_or("接口返回的内容里没有模型列表")?;
    let mut ids: Vec<String> = list
        .iter()
        .filter_map(|m| {
            m.get("id")
                .or_else(|| m.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// 设置页「测试连接」：发一句极短的非流式请求
pub async fn test_connection(
    endpoint: &str,
    api_key: Option<&str>,
    model: &str,
) -> Result<String, crate::error::AppError> {
    let body = json!({"model": model, "messages": [{"role":"user","content":"ping"}], "max_tokens": 5, "stream": false});
    let mut req = client(endpoint)
        .post(endpoint)
        .json(&body)
        .timeout(Duration::from_secs(30));
    if let Some(k) = api_key {
        req = req.bearer_auth(k);
    }
    let t0 = std::time::Instant::now();
    let r = req.send().await.map_err(|e| {
        crate::error::AppError::new(crate::error::ErrorKind::Network, format!("连不上：{e}"))
    })?;
    let code = r.status().as_u16();
    let text = r.text().await.unwrap_or_default();
    check_connection_response(code, &text, provider_for(endpoint).dialect)?;
    Ok(format!("连接成功，用时 {} 毫秒", t0.elapsed().as_millis()))
}

fn check_connection_response(
    code: u16,
    text: &str,
    dialect: &Dialect,
) -> Result<(), crate::error::AppError> {
    use crate::error::{AppError, ErrorKind};
    if !(200..300).contains(&code) {
        return Err(AppError::new(
            ErrorKind::Network,
            friendly_status(code, text),
        ));
    }
    let v = serde_json::from_str::<Value>(text)
        .map_err(|_| AppError::new(ErrorKind::Network, "读不懂返回内容"))?;
    if let Some(message) = response_error(&v, dialect) {
        return Err(AppError::new(ErrorKind::Network, message));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_model_lists() {
        let ids = parse_model_list(r#"{"object":"list","data":[{"id":"gpt-4o"},{"id":"deepseek-chat"},{"id":"gpt-4o"},{"object":"x"}]}"#).unwrap();
        assert_eq!(ids, vec!["deepseek-chat", "gpt-4o"]);
        assert_eq!(
            parse_model_list(r#"{"models":[{"name":"qwen2.5:7b"}]}"#).unwrap(),
            vec!["qwen2.5:7b"]
        );
        assert!(parse_model_list("<html>").is_err());
        assert!(parse_model_list(r#"{"error":"x"}"#).is_err());
    }

    #[test]
    fn parses_split_chunks_and_utf8() {
        let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"reasoning_content\":\"想\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";
        let bytes = raw.as_bytes();
        // 每 3 个字节切一刀，会切到汉字中间
        let mut p = SseParser::default();
        let mut evs = vec![];
        for c in bytes.chunks(3) {
            evs.extend(p.feed(c));
        }
        assert_eq!(
            evs,
            vec![
                ChatEvent::Delta {
                    text: "你好".into()
                },
                ChatEvent::Reasoning { text: "想".into() },
                ChatEvent::Usage {
                    prompt: 3,
                    completion: 2
                },
            ]
        );
        assert!(p.finished);
    }

    #[test]
    fn usage_tracks_prompt_and_completion_separately() {
        let mut turn = Turn::default();
        record_usage(&mut turn, 125, 37);
        assert_eq!((turn.prompt, turn.completion, turn.tokens), (125, 37, 162));
    }

    #[test]
    fn response_error_overrides_content_tools_and_usage() {
        let d = &protocol::OPENAI_COMPAT;
        let v = json!({
            "error": {"message": "denied", "extra": "ignored"},
            "choices": [{"message": {"content": "unused", "tool_calls": [{"id": "x"}]}}],
            "usage": {"prompt_tokens": 3, "completion_tokens": 2}
        });
        let mut events = vec![];
        emit_json_reply(&v, d, |e| events.push(e));
        assert_eq!(
            events,
            vec![ChatEvent::Error {
                message: "denied".into()
            }]
        );
        let err = check_connection_response(200, &v.to_string(), d).unwrap_err();
        assert_eq!(err.kind, crate::error::ErrorKind::Network);
        assert_eq!(err.message, "denied");
    }

    #[test]
    fn response_error_without_message_is_not_dumped() {
        let d = &protocol::OPENAI_COMPAT;
        let v = json!({"error": {"code": 42, "detail": "ignored"}});
        let mut events = vec![];
        emit_json_reply(&v, d, |e| events.push(e));
        assert_eq!(
            events,
            vec![ChatEvent::Error {
                message: "模型服务返回错误".into()
            }]
        );
        let err = check_connection_response(200, &v.to_string(), d).unwrap_err();
        assert_eq!(err.message, "模型服务返回错误");
        assert!(check_connection_response(200, r#"{"error":"failed"}"#, d).is_err());
        assert!(check_connection_response(200, "not json", d).is_err());
    }

    #[test]
    fn response_error_empty_values_allow_tool_only_reply() {
        let d = &protocol::OPENAI_COMPAT;
        for error in [
            json!(null),
            json!(false),
            json!(0),
            json!("  "),
            json!({}),
            json!([]),
        ] {
            let v = json!({
                "error": error,
                "choices": [{"message": {"content": null, "tool_calls": [{
                    "id": "x", "function": {"name": "lookup", "arguments": "{}"}
                }]}}],
                "usage": {"prompt_tokens": 3, "completion_tokens": 2}
            });
            let mut events = vec![];
            emit_json_reply(&v, d, |e| events.push(e));
            assert_eq!(
                events,
                vec![
                    ChatEvent::ToolCall {
                        index: 0,
                        id: "x".into(),
                        name: "lookup".into(),
                        args: "{}".into(),
                    },
                    ChatEvent::Usage {
                        prompt: 3,
                        completion: 2,
                    },
                    ChatEvent::Done,
                ]
            );
            assert!(check_connection_response(200, &v.to_string(), d).is_ok());
        }
    }

    #[test]
    fn response_error_sse_unterminated_line_is_terminal() {
        let mut parser = SseParser::default();
        let tail = br#"data: {"error":{"message":"denied"}}"#;
        assert!(parser.feed(tail).is_empty());
        let mut events = vec![];
        finish_sse(&mut parser, |e| events.push(e));
        assert_eq!(
            events,
            vec![ChatEvent::Error {
                message: "denied".into()
            }]
        );
    }

    #[test]
    fn error_payload_and_crlf() {
        let mut p = SseParser::default();
        let evs = p.feed(b"data: {\"error\":{\"message\":\"bad key\"}}\r\n");
        assert_eq!(
            evs,
            vec![ChatEvent::Error {
                message: "bad key".into()
            }]
        );
    }

    #[test]
    fn last_line_without_newline() {
        let mut p = SseParser::default();
        assert!(p
            .feed(b"data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}")
            .is_empty());
        assert_eq!(p.flush(), vec![ChatEvent::Delta { text: "x".into() }]);
    }

    #[test]
    fn local_detection() {
        assert!(is_local("http://localhost:11434/v1/chat/completions"));
        assert!(is_local("http://127.0.0.1:1234/v1"));
        assert!(is_local("http://[::1]:8080/v1"));
        assert!(!is_local("https://api.openai.com/v1"));
        assert!(!is_local("https://localhost.evil.com/v1"));
    }

    #[test]
    fn transcription_form_fields() {
        let f = String::from_utf8_lossy(&transcription_form("m", "yue", b"A", "audio/mp4", "B"))
            .to_string();
        assert!(
            f.contains("name=\"prompt\"\r\n\r\n以下是粤语。") && !f.contains("name=\"language\"")
        );
        assert!(
            f.contains("filename=\"voice.m4a\"\r\nContent-Type: audio/mp4\r\n\r\nA\r\n--B--\r\n")
        );
        let f = String::from_utf8_lossy(&transcription_form(
            "m",
            "auto",
            b"A",
            "audio/ogg;codecs=opus",
            "B",
        ))
        .to_string();
        assert!(!f.contains("language") && !f.contains("prompt") && f.contains("voice.ogg"));
    }

    #[test]
    fn friendly_errors() {
        let m = friendly_status(401, r#"{"error":{"message":"Incorrect API key"}}"#);
        assert!(m.contains("API Key") && m.contains("Incorrect API key"));
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// 起一个只回一次的本地 HTTP 服务，返回地址和收到的请求
    fn serve(
        status: &str,
        ctype: &str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", l.local_addr().unwrap());
        let status = status.to_string();
        let ctype = ctype.to_string();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = vec![0u8; 65536];
            let mut req = Vec::new();
            loop {
                let n = s.read(&mut buf).unwrap();
                req.extend_from_slice(&buf[..n]);
                let txt = String::from_utf8_lossy(&req).to_string();
                if let Some(i) = txt.find("\r\n\r\n") {
                    let len = txt
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if req.len() >= i + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            // 分几段写出去，模拟网络分包
            let head =
                format!("HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\nconnection: close\r\n\r\n");
            s.write_all(head.as_bytes()).unwrap();
            for c in body.as_bytes().chunks(7) {
                s.write_all(c).unwrap();
                s.flush().unwrap();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            String::from_utf8_lossy(&req).to_string()
        });
        (addr, h)
    }

    #[tokio::test]
    async fn streams_from_server() {
        let (addr, h) = serve(
            "200 OK",
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"你\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\ndata: [DONE]\n\n",
        );
        let mut evs = vec![];
        stream_chat(
            &format!("{addr}/v1/chat/completions"),
            Some("sk-x"),
            "m",
            &[json!({"role":"user","content":"hi"})],
            |e| evs.push(e),
        )
        .await;
        let req = h.join().unwrap();
        assert!(
            req.contains("authorization: Bearer sk-x")
                || req.contains("Authorization: Bearer sk-x")
        );
        assert!(req.contains("\"stream\":true"));
        assert_eq!(
            evs,
            vec![
                ChatEvent::Delta { text: "你".into() },
                ChatEvent::Delta { text: "好".into() },
                ChatEvent::Done
            ]
        );
    }

    #[tokio::test]
    async fn transcribes_audio() {
        let (addr, h) = serve(
            "200 OK",
            "application/json",
            "{\"text\":\" 帮我整理周报 \"}",
        );
        let audio = b"\x1aE\xdf\xa3fake-webm".to_vec();
        let t = transcribe(
            &format!("{addr}/v1"),
            Some("sk-v"),
            "whisper-1",
            "zh",
            audio,
            "audio/webm;codecs=opus",
        )
        .await;
        let req = h.join().unwrap();
        assert_eq!(t.unwrap(), "帮我整理周报");
        assert!(req.starts_with("POST /v1/audio/transcriptions "));
        assert!(req.to_lowercase().contains("authorization: bearer sk-v"));
        assert!(req.contains("multipart/form-data; boundary=fbvoice"));
        assert!(
            req.contains("name=\"model\"\r\n\r\nwhisper-1\r\n")
                && req.contains("name=\"language\"\r\n\r\nzh\r\n")
        );
        assert!(req.contains("filename=\"voice.webm\"\r\nContent-Type: audio/webm\r\n\r\n\u{1a}E"));
    }

    #[tokio::test]
    async fn transcribe_404_explains() {
        let (addr, h) = serve(
            "404 Not Found",
            "application/json",
            "{\"error\":{\"message\":\"not found\"}}",
        );
        let e = transcribe(
            &format!("{addr}/v1"),
            None,
            "x",
            "auto",
            vec![1, 2],
            "audio/mp4",
        )
        .await
        .unwrap_err();
        h.join().unwrap();
        assert!(e.contains("没有语音识别接口") && e.contains("404"), "{e}");
    }

    #[tokio::test]
    async fn reports_http_errors() {
        let (addr, h) = serve(
            "401 Unauthorized",
            "application/json",
            "{\"error\":{\"message\":\"Incorrect API key\"}}",
        );
        let mut evs = vec![];
        stream_chat(
            &format!("{addr}/v1/chat/completions"),
            Some("bad"),
            "m",
            &[],
            |e| evs.push(e),
        )
        .await;
        h.join().unwrap();
        match &evs[..] {
            [ChatEvent::Error { message }] => {
                assert!(message.contains("API Key") && message.contains("401"))
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn non_streaming_fallback() {
        let (addr, h) = serve(
            "200 OK",
            "application/json",
            "{\"choices\":[{\"message\":{\"content\":\"整段\"}}]}",
        );
        let mut evs = vec![];
        stream_chat(
            &format!("{addr}/v1/chat/completions"),
            None,
            "m",
            &[],
            |e| evs.push(e),
        )
        .await;
        let req = h.join().unwrap();
        assert!(!req.to_ascii_lowercase().contains("authorization"));
        assert_eq!(
            evs,
            vec![
                ChatEvent::Delta {
                    text: "整段".into()
                },
                ChatEvent::Done
            ]
        );
    }

    #[tokio::test]
    async fn connection_refused() {
        let mut evs = vec![];
        stream_chat(
            "http://127.0.0.1:9/v1/chat/completions",
            None,
            "m",
            &[],
            |e| evs.push(e),
        )
        .await;
        assert!(matches!(&evs[..], [ChatEvent::Error { message }] if message.contains("连不上")));
    }

    #[tokio::test]
    async fn test_connection_ok() {
        let (addr, h) = serve(
            "200 OK",
            "application/json",
            "{\"choices\":[{\"message\":{\"content\":\"pong\"}}]}",
        );
        let r = test_connection(&format!("{addr}/v1/chat/completions"), Some("k"), "m").await;
        h.join().unwrap();
        assert!(r.unwrap().contains("连接成功"));
    }
}
