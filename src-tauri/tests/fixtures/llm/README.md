# LLM 流式回放样本

`src/llm/protocol/tests.rs` 的回放测试逐个读这里的 `*.sse`，按不同的切块大小（1 字节、7 字节、整段）喂给 `SseParser`，
再用 `TurnBuilder` 拼成一轮，和同名的 `*.expect.json` 比对。

来源：**手写**，不是抓包。格式依据 OpenAI Chat Completions 流式返回（`data: {json}` 每行一块、`data: [DONE]` 结束），
字段只用 `src/llm/protocol.rs` 现有代码支持的：`choices[0].delta.content`、`delta.reasoning_content`（DeepSeek 等）、
`delta.reasoning`（OpenRouter 等）、`delta.tool_calls[].index/id/function.name/function.arguments` 分片、顶层 `usage`、顶层 `error`。

| 文件 | 内容 |
| --- | --- |
| `plain.sse` | 普通文本，带 `role` 块、空 content、注释行和 CRLF |
| `tool_calls.sse` | 两个工具调用，参数分好几块到达，第二个没有 id |
| `reasoning.sse` | DeepSeek 式 `reasoning_content` 和 OpenRouter 式 `reasoning`，再接正文 |
| `usage_last.sse` | 用量在最后一块（`choices` 为空），之后 `[DONE]` |
| `cut_off.sse` | 中途断流：没有 `[DONE]`，最后一行 JSON 只到一半、也没有换行 |
| `error.sse` | 流到一半服务端给 `error` |

`*.expect.json` 字段：`content` 正文、`reasoning` 思考过程（拼起来）、`calls` 工具调用、`prompt` / `completion` 用量、
`finished` 是否收到 `[DONE]`、`error` 出错时的说明（没有就是 null）。
