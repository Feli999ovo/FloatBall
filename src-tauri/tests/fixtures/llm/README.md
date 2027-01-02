# LLM 流式回放样本

`src/llm/protocol/tests.rs` 的回放测试逐个读这里的 `*.sse`，按不同的切块大小（1 字节、7 字节、整段）喂给 `SseParser`，
再用 `TurnBuilder` 拼成一轮，和同名的 `*.expect.json` 比对。

来源：**手写**，不是抓包。格式依据 OpenAI Chat Completions 流式返回（`data: {json}` 每行一块、`data: [DONE]` 结束），
字段只用 `src/llm/protocol.rs` 现有代码支持的：`choices[0].delta.content`、`delta.reasoning_content`（DeepSeek 等）、
`delta.reasoning`（OpenRouter 等）、`delta.tool_calls[].index/id/function.name/function.arguments` 分片、顶层 `usage`、
Kimi 单选结束块里的 `choices[0].usage`、顶层 `error`。

Kimi 样本依据官方公开静态文档手写脱敏，只用于离线回放，不调用接口、不使用真实凭据：
- <https://platform.kimi.com/docs/guide/migrating-from-openai-to-kimi>（stream 模式下的 usage 值）
- <https://platform.kimi.com/docs/guide/utilize-the-streaming-output-feature-of-kimi-api>（SSE 示例里 `choices[0].usage` 与顶层 `usage` 统计块）
- <https://platform.kimi.com/docs/api/chat>（Chat Completions 响应格式）

| 文件 | 内容 |
| --- | --- |
| `plain.sse` | 普通文本，带 `role` 块、空 content、注释行和 CRLF |
| `tool_calls.sse` | 两个工具调用，参数分好几块到达，第二个没有 id |
| `reasoning.sse` | DeepSeek 式 `reasoning_content` 和 OpenRouter 式 `reasoning`，再接正文 |
| `usage_last.sse` | 用量在最后一块（`choices` 为空），之后 `[DONE]` |
| `kimi_usage.sse` | Kimi 官方示例脱敏手写版：单选结束块 `choices[0].usage` 与顶层 `usage` 同时出现，只记一次 |
| `kimi_choice_usage.sse` | 只有 Kimi 单选结束块 `choices[0].usage`、没有顶层统计块时的兜底 |
| `cut_off.sse` | 中途断流：没有 `[DONE]`，最后一行 JSON 只到一半、也没有换行 |
| `error.sse` | 流到一半服务端给 `error` |

`*.expect.json` 字段：`content` 正文、`reasoning` 思考过程（拼起来）、`calls` 工具调用、`prompt` / `completion` 用量、
`finished` 是否收到 `[DONE]`、`error` 出错时的说明（没有就是 null）。
