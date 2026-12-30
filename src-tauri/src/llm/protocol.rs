//! OpenAI 兼容流式协议（/chat/completions + SSE）的唯一一套解析。
//!
//! 服务商之间的差异只写在两张表里：[`Dialect`]（字段在哪、叫什么）和 [`PROVIDERS`]
//! （接口地址、额外请求头、用哪套字段）。解析代码不按服务商分支。
//! 目前所有服务商用同一套 [`OPENAI_COMPAT`]：思考字段两种名字都读、usage 在顶层，
//! 和拆表前的行为一样。哪家以后要不同的字段，给它一套 Dialect 并在 PROVIDERS 里指过去。
use super::{record_usage, Call, ChatEvent, Turn};
use serde_json::Value;

/// 协议细节：字段在哪、叫什么
#[derive(Debug)]
pub struct Dialect {
    /// 思考过程的字段名，按顺序都读。DeepSeek、通义千问、Kimi 用 reasoning_content；OpenRouter、Ollama 用 reasoning
    pub reasoning: &'static [&'static str],
    /// 流式：一块里的增量（JSON pointer）
    pub delta: &'static str,
    /// 非流式：整条回复（JSON pointer）
    pub message: &'static str,
    /// usage 对象（JSON pointer）。流式时通常在最后一块，那块的 choices 是空的
    pub usage: &'static str,
    pub prompt_tokens: &'static str,
    pub completion_tokens: &'static str,
    /// 出错时的错误对象（JSON pointer）和里面的说明字段
    pub error: &'static str,
    pub error_message: &'static str,
    /// 请求里带 stream_options.include_usage，让服务在最后一块给用量；
    /// 服务回 400 且报错提到 stream_options 时去掉它重试一次
    pub stream_usage: bool,
}

pub const OPENAI_COMPAT: Dialect = Dialect {
    reasoning: &["reasoning_content", "reasoning"],
    delta: "/choices/0/delta",
    message: "/choices/0/message",
    usage: "/usage",
    prompt_tokens: "prompt_tokens",
    completion_tokens: "completion_tokens",
    error: "/error",
    error_message: "message",
    stream_usage: true,
};

/// 一家服务商
#[derive(Debug)]
pub struct Provider {
    /// 设置窗口里的名字（src/settings/providers.js 的 PROV）。只给人看和测试用
    #[cfg_attr(not(test), allow(dead_code))]
    pub name: &'static str,
    /// 设置窗口预填的接口地址；按它的主机认出接口地址是哪家
    pub base: &'static str,
    /// 每个请求额外带的请求头
    pub headers: &'static [(&'static str, &'static str)],
    pub dialect: &'static Dialect,
}

/// 认得的服务商。不在表里的（自定义、LM Studio、智谱等）按 [`FALLBACK`]
pub const PROVIDERS: &[Provider] = &[
    Provider {
        name: "OpenAI",
        base: "https://api.openai.com/v1",
        headers: &[],
        dialect: &OPENAI_COMPAT,
    },
    Provider {
        name: "DeepSeek",
        base: "https://api.deepseek.com/v1",
        headers: &[],
        dialect: &OPENAI_COMPAT,
    },
    Provider {
        name: "通义千问",
        base: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        headers: &[],
        dialect: &OPENAI_COMPAT,
    },
    Provider {
        name: "Kimi",
        base: "https://api.moonshot.cn/v1",
        headers: &[],
        dialect: &OPENAI_COMPAT,
    },
    Provider {
        name: "OpenRouter",
        base: "https://openrouter.ai/api/v1",
        headers: &[],
        dialect: &OPENAI_COMPAT,
    },
    Provider {
        name: "Ollama（本地）",
        base: "http://localhost:11434/v1",
        headers: &[],
        dialect: &OPENAI_COMPAT,
    },
];

pub const FALLBACK: Provider = Provider {
    name: "自定义",
    base: "",
    headers: &[],
    dialect: &OPENAI_COMPAT,
};

/// 接口地址里的主机和端口（小写）
fn authority(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// 按接口地址找服务商；认不出就是 [`FALLBACK`]
pub fn provider_for(endpoint: &str) -> &'static Provider {
    let host = authority(endpoint);
    PROVIDERS
        .iter()
        .find(|p| !host.is_empty() && authority(p.base) == host)
        .unwrap_or(&FALLBACK)
}

/// 顶层的 usage → Usage 事件
pub fn usage_event(v: &Value, d: &Dialect) -> Option<ChatEvent> {
    let u = v.pointer(d.usage).filter(|u| u.is_object())?;
    Some(ChatEvent::Usage {
        prompt: u.get(d.prompt_tokens).and_then(Value::as_u64).unwrap_or(0),
        completion: u
            .get(d.completion_tokens)
            .and_then(Value::as_u64)
            .unwrap_or(0),
    })
}

/// 仅检查协议指定的顶层错误；部分兼容服务在成功时也保留空 error。
pub(super) fn response_error(v: &Value, d: &Dialect) -> Option<String> {
    let err = v.pointer(d.error)?;
    match err {
        Value::Null | Value::Bool(false) => return None,
        Value::Number(n) if n.as_f64() == Some(0.0) => return None,
        Value::String(s) if s.trim().is_empty() => return None,
        Value::Array(a) if a.is_empty() => return None,
        Value::Object(o) if o.is_empty() => return None,
        _ => {}
    }
    // 不把未知错误对象（可能含请求上下文）整段传给界面。
    let message = err
        .get(d.error_message)
        .and_then(Value::as_str)
        .or_else(|| err.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("模型服务返回错误");
    Some(message.chars().take(200).collect())
}

/// delta.tool_calls / message.tool_calls → ToolCall 事件
pub fn push_tool_calls(v: &Value, out: &mut Vec<ChatEvent>) {
    for (i, c) in v
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let s = |p: &str| {
            c.pointer(p)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        out.push(ChatEvent::ToolCall {
            index: c
                .get("index")
                .and_then(Value::as_u64)
                .map_or(i, |x| x as usize),
            id: s("/id"),
            name: s("/function/name"),
            args: s("/function/arguments"),
        });
    }
}

/// 把字节流切成 SSE 事件。网络包可能在任意位置断开（包括 UTF-8 字符中间），所以按字节缓冲。
pub struct SseParser {
    buf: Vec<u8>,
    pub finished: bool,
    dialect: &'static Dialect,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new(&OPENAI_COMPAT)
    }
}

impl SseParser {
    pub fn new(dialect: &'static Dialect) -> Self {
        Self {
            buf: Vec::new(),
            finished: false,
            dialect,
        }
    }

    pub fn feed(&mut self, chunk: &[u8]) -> Vec<ChatEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            self.handle_line(line, &mut out);
        }
        out
    }

    /// 流结束时处理残留的最后一行（有的服务最后一行没有换行）
    pub fn flush(&mut self) -> Vec<ChatEvent> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).to_string();
            self.handle_line(line.trim_end(), &mut out);
        }
        out
    }

    fn handle_line(&mut self, line: &str, out: &mut Vec<ChatEvent>) {
        let d = self.dialect;
        let Some(data) = line.strip_prefix("data:") else {
            return;
        };
        let data = data.trim();
        if data.is_empty() {
            return;
        }
        if data == "[DONE]" {
            self.finished = true;
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(message) = response_error(&v, d) {
            out.push(ChatEvent::Error { message });
            return;
        }
        if let Some(delta) = v.pointer(d.delta) {
            for key in d.reasoning {
                if let Some(t) = delta.get(*key).and_then(Value::as_str) {
                    if !t.is_empty() {
                        out.push(ChatEvent::Reasoning {
                            text: t.to_string(),
                        });
                    }
                }
            }
            if let Some(t) = delta.get("content").and_then(Value::as_str) {
                if !t.is_empty() {
                    out.push(ChatEvent::Delta {
                        text: t.to_string(),
                    });
                }
            }
            push_tool_calls(delta, out);
        }
        if let Some(u) = usage_event(&v, d) {
            out.push(u);
        }
    }
}

/// 把一轮的事件拼成 [`Turn`]：正文接起来，工具调用按 index 拼参数分片，记下用量和错误
#[derive(Default)]
pub struct TurnBuilder {
    turn: Turn,
    err: Option<String>,
}

impl TurnBuilder {
    /// 并进一个事件；正文和思考过程照常交给 emit 流给界面
    pub fn push(&mut self, ev: ChatEvent, emit: &mut impl FnMut(ChatEvent)) {
        let t = &mut self.turn;
        match ev {
            ChatEvent::Delta { ref text } => {
                t.content.push_str(text);
                emit(ev);
            }
            ChatEvent::Reasoning { .. } => emit(ev),
            ChatEvent::Usage { prompt, completion } => record_usage(t, prompt, completion),
            ChatEvent::ToolCall {
                index,
                id,
                name,
                args,
            } => {
                while t.calls.len() <= index {
                    t.calls.push(Call::default());
                }
                let c = &mut t.calls[index];
                if !id.is_empty() {
                    c.id = id;
                }
                c.name.push_str(&name);
                c.args.push_str(&args);
            }
            ChatEvent::Error { message } => self.err = Some(message),
            _ => {}
        }
    }

    /// 这一轮结束：出过错就返回错误；去掉没有名字的调用，补上缺的 id
    pub fn finish(self) -> Result<Turn, String> {
        if let Some(e) = self.err {
            return Err(e);
        }
        let mut t = self.turn;
        t.calls.retain(|c| !c.name.is_empty());
        for (i, c) in t.calls.iter_mut().enumerate() {
            if c.id.is_empty() {
                c.id = format!("call_{i}");
            }
        }
        Ok(t)
    }
}

#[cfg(test)]
mod tests;
