//! OpenAI 兼容流式协议（/chat/completions + SSE）的唯一一套解析。
//!
//! 服务商之间的差异只写在两张表里：[`Dialect`]（字段在哪、叫什么）和 [`PROVIDERS`]
//! （接口地址、额外请求头、用哪套字段）。解析代码不按服务商分支。
//! 大多数服务商用 [`OPENAI_COMPAT`]：思考字段两种名字都读、usage 在顶层。
//! Kimi 用 [`KIMI`]：除了顶层 usage，单选结束块里还会带 `choices[0].usage`，只作为兜底。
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
    /// 流式：有些服务（Kimi）在每个 choice 的结束块里也放 usage（JSON pointer，相对 choice）。
    /// 只有 choices 恰有一项时才作为整轮用量的兜底；顶层 usage 优先，整轮只发一次 Usage
    pub choice_usage: Option<&'static str>,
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
    choice_usage: None,
};

/// Kimi：顶层 usage 之外，单选结束块里还有 `choices[0].usage`
pub const KIMI: Dialect = Dialect {
    choice_usage: Some("/usage"),
    ..OPENAI_COMPAT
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
        dialect: &KIMI,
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

/// 顶层的 usage → Usage 事件。
/// 输入/输出都明确时发 Usage；单边缺失或只有 total_tokens 时发内部 UsagePartial，
/// 保留现有单边统计但标记费用不完整（不能按 0 计费）。
pub fn usage_event(v: &Value, d: &Dialect) -> Option<ChatEvent> {
    let u = v.pointer(d.usage).filter(|u| u.is_object())?;
    let prompt = u.get(d.prompt_tokens).and_then(Value::as_u64);
    let completion = u.get(d.completion_tokens).and_then(Value::as_u64);
    Some(match (prompt, completion) {
        (Some(prompt), Some(completion)) => ChatEvent::Usage { prompt, completion },
        _ => ChatEvent::UsagePartial {
            prompt: prompt.unwrap_or(0),
            completion: completion.unwrap_or(0),
        },
    })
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
    /// 带 choice_usage 的方言（Kimi）先攒着整轮用量，流结束时只发一次
    stream_usage: Option<(u64, u64)>,
    /// 已经见过完整的顶层 usage；之后不再用 choices[0].usage 覆盖或补充
    top_usage_seen: bool,
    /// 流里第一个 choice 的 index；用来识别分块到达的多选
    choice_index: Option<u64>,
    /// 同一流里见过多个 choice（同一块多个或不同 index），不能用单项用量当整轮
    multi_choice: bool,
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
            stream_usage: None,
            top_usage_seen: false,
            choice_index: None,
            multi_choice: false,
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

    /// 流结束时处理残留的最后一行（有的服务最后一行没有换行），并补发攒着的用量
    pub fn flush(&mut self) -> Vec<ChatEvent> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).to_string();
            self.handle_line(line.trim_end(), &mut out);
        }
        self.flush_stream_usage(&mut out);
        out
    }

    /// 带 choice_usage 的方言只发一次 Usage；其他方言没有攒用量，什么都不做
    fn flush_stream_usage(&mut self, out: &mut Vec<ChatEvent>) {
        if let Some((prompt, completion)) = self.stream_usage.take() {
            out.push(ChatEvent::Usage { prompt, completion });
        }
    }

    /// 顶层 usage 优先；只有还没见过顶层 usage 时，才用单选的 choices[0].usage 兜底
    fn record_stream_usage(&mut self, v: &Value, d: &Dialect) {
        if let Some(usage) = Self::strict_top_usage(v, d) {
            self.stream_usage = Some(usage);
            self.top_usage_seen = true;
            return;
        }
        if self.top_usage_seen || self.multi_choice {
            return;
        }
        if let Some(usage) = Self::choice_usage(v, d) {
            self.stream_usage = Some(usage);
        }
    }

    /// 完整 usage（两个 token 字段都是数字）才有效；Kimi 的顶层和 choice 都不拿 0 补缺字段
    fn complete_usage(u: &Value, d: &Dialect) -> Option<(u64, u64)> {
        let u = u.as_object()?;
        let prompt = u.get(d.prompt_tokens).and_then(Value::as_u64)?;
        let completion = u.get(d.completion_tokens).and_then(Value::as_u64)?;
        Some((prompt, completion))
    }

    /// Kimi 顶层 usage 完整才优先；{} / 缺字段的顶层块不覆盖已拿到的单选用量
    fn strict_top_usage(v: &Value, d: &Dialect) -> Option<(u64, u64)> {
        Self::complete_usage(v.pointer(d.usage)?, d)
    }

    /// choices[0].usage（仅 choices 恰有一项）→ 用量；字段不全忽略
    fn choice_usage(v: &Value, d: &Dialect) -> Option<(u64, u64)> {
        let ptr = d.choice_usage?;
        let choices = v.get("choices").and_then(Value::as_array)?;
        if choices.len() != 1 {
            return None;
        }
        Self::complete_usage(choices[0].pointer(ptr)?, d)
    }

    /// 记下流里出现过的 choice index；分块到达的不同 index 也算多选
    fn observe_choices(&mut self, v: &Value) {
        let Some(choices) = v.get("choices").and_then(Value::as_array) else {
            return;
        };
        if choices.len() > 1 {
            self.multi_choice = true;
        }
        for c in choices {
            let idx = c.get("index").and_then(Value::as_u64).unwrap_or(0);
            match self.choice_index {
                Some(seen) if seen != idx => self.multi_choice = true,
                None => self.choice_index = Some(idx),
                _ => {}
            }
        }
        if self.multi_choice && !self.top_usage_seen {
            self.stream_usage = None;
        }
    }

    fn handle_line(&mut self, line: &str, out: &mut Vec<ChatEvent>) {
        let d = self.dialect;
        if self.finished && d.choice_usage.is_some() {
            return;
        }
        let Some(data) = line.strip_prefix("data:") else {
            return;
        };
        let data = data.trim();
        if data.is_empty() {
            return;
        }
        if data == "[DONE]" {
            self.finished = true;
            self.flush_stream_usage(out);
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(err) = v.pointer(d.error) {
            let msg = err
                .get(d.error_message)
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| err.to_string());
            out.push(ChatEvent::Error { message: msg });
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
        if d.choice_usage.is_some() {
            self.observe_choices(&v);
            self.record_stream_usage(&v, d);
        } else if let Some(u) = usage_event(&v, d) {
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
            ChatEvent::UsagePartial { prompt, completion } => {
                super::record_partial_usage(t, prompt, completion)
            }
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
