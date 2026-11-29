# 工具内核与配置迁移

第三步「稳定内核」：工具、配置和模型协议三块各自只留一个入口，行为不变。下一步要接 MCP 客户端，外来工具得能像内置工具一样登记、过同一套审批；配置要再加字段时，迁移和快照要能直接看出改了什么。

## 决定

### 工具：一个 trait，一张注册表，一个审批函数

- 每个工具实现 `agent/tool.rs` 的 `Tool`：名字、说明、参数 JSON schema、`risk(&args, &ctx)`、`scope(&args)`、`run`，可选 `undo`。内置工具在 `agent/tools/` 下各一个实现，注册表只在 `agent/tools/mod.rs` 的 `REGISTRY` 列一次；列给模型的顺序、只规划模式能不能用、按设置里哪一项授权，都从 trait 上读。
- 工具只报**自己**的风险：档位（0 不问 / 1 每个范围问一次 / 2 每次问）、种类、说明，以及它碰的是什么（`Access`：读路径、写路径、联网外发、都不碰）。允许范围、敏感路径、污染后外发、总是允许、这次任务里允许过、定时任务预授权，全部在 `agent/approval.rs` 的 `Task::authorize` 里按 `Access` 判断，不再按工具名 `match`。新工具只要如实报 `Access`，就自动套上 #62 的读边界和外发拦截。
- 「记住」的写入前询问也走 `authorize`（档位 1、不给总是允许、不记「这次不再问」），确认卡可以改文字。
- `exec.rs` 只剩：找工具 → `check`（权限、参数）→ `authorize` → `run` → 药丸。记忆、技能、交给别的 Agent 自己发药丸（`reports_itself`），结果原样交给模型。
- `delegate` 也登记在表里（说明里列出可选的 Agent），但仍由 run 循环直接并行调度，以便受「最多同时子 Agent」限制、发交接卡。
- 用 `BoxFuture` 而不是 async-trait：不加依赖，`dyn Tool` 能放进静态表。

### 配置：按领域拆文件，一个版本一个迁移函数，快照兜底

- `config.rs` 拆成 `config/`：model（模型库、钥匙串）、agent（Agents、技能、权限、预算）、shortcuts、routines（定时任务存下来的样子，调度仍在 `routine.rs`）、appearance、selection、voice、handoff、update（两个联网更新开关的默认值）、migrate。`Config` 本身仍是一个平铺的结构体，config.json 的字段名、默认值、`crate::config::X` 的路径都不变。
- `config/migrate.rs`：`migrate` 按 `version` 一步步调 `migrate_v0_to_v1`、`migrate_v1_to_v2`。新版本 = 新函数 + match 里接一行 + `CONFIG_VERSION` 加一。
- 快照测试：`src-tauri/tests/fixtures/config/` 放每个版本的样例 json，`migration_snapshots` 按 `Config::load` 读入后序列化，和 `.snap.json` 按 JSON 值比对；每个版本至少一份样例，缺了测试会报。划词默认排除的应用分平台，快照里写成占位。改迁移或默认值后用 `UPDATE_SNAPSHOTS=1` 重新生成，在 PR 里看快照的 diff。

### 模型协议：一套解析，差异是数据

- `llm/protocol.rs` 是唯一的 OpenAI 兼容流式解析（`SseParser`、非流式回退、`TurnBuilder` 拼工具调用分片）。字段位置和名字放在 `Dialect` 表里（思考字段名、增量 / 整条消息 / usage / error 的 JSON pointer、要不要带 `stream_options`），服务商放在 `PROVIDERS` 表里（设置窗口预填的基址、额外请求头、用哪套 Dialect）。
- 目前所有服务商都指向同一套 `OPENAI_COMPAT`，和拆表前一样：两种思考字段都读、usage 只看顶层、请求头不加。表里的基址有测试对照 `src/settings/providers.js`。
- 回放测试：`src-tauri/tests/fixtures/llm/` 放手写的 SSE 样本（普通文本、工具调用分片、思考字段、usage 在最后一块、中途断流、流中报错），逐字节 / 7 字节 / 整段喂进去结果都要一样。

### 前端 mock 跟着接口生成

- `tools/check-ipc.mjs` 以 gen_ipc 生成的 `src/ipc.d.ts` 为准，双向核对 `tools/mock-tauri.js`：少实现、多实现、重复实现都报错。没有引入 specta 之外的生成器。

## 什么时候该改

- 接 MCP（下一个 PR）：每个外部工具包成一个 `Tool`，动态登记时不要绕过 `authorize`；外部工具一律按 `Access::Send` 或更高的档位报风险，除非能证明它不外发。到那时静态 `REGISTRY` 要变成「内置表 + 运行时登记」。
- 发现某家服务商的字段不一样（比如 usage 放在 `choices[0].usage`、思考字段换名、需要固定请求头）：给它一套 `Dialect` 或在 `PROVIDERS` 里填 headers，再加一份回放样本；不要在解析代码里按服务商写分支。注意这会改变那家的计费和显示，要在 CHANGELOG 写。
- 迁移里需要读钥匙串、网络或时间：不要放进 `migrate_*`，迁移必须是纯函数，否则快照不稳定。
- 某个工具的审批逻辑和 `Access` 四类都对不上：先想能不能加一类 `Access`，而不是在工具的 `run` 里自己弹卡。
