# MCP 客户端

让用户把第三方工具（MCP 服务器）接给 Agent，和内置工具一样登记、过同一套审批。接在「工具内核」（[tool-kernel-and-config-migration.md](tool-kernel-and-config-migration.md)）之上。

## 决定

### 用官方 Rust SDK `rmcp`

- 依赖 `rmcp` 3.12，只开 `client`、`transport-child-process`、`transport-streamable-http-client-reqwest`、`reqwest-tls-no-provider`，不要服务端、宏和 schemars。
- 它用的 reqwest 0.13 已经由 `tauri-plugin-updater` 带进来；TLS 不另带加密库，连 HTTP 服务器前和 updater 一样装上 rustls 已有的 ring。Cargo.lock 多了十几个小包（rmcp、process-wrap、sse-stream、sha2 等），没有第二套 TLS。
- 握手走老的 `initialize`：rmcp 的最新协议版本 2026-07-28 没有 initialize，现有服务器大多不认，所以 `ClientConfig` 写 `LATEST_WITH_INITIALIZE`（2025-11-25），服务器回更老的版本照样能用。
- 没有自己写 JSON-RPC：rmcp 已经处理了分页、`notifications/tools/list_changed` 时清缓存、调用超时时发 `notifications/cancelled`、Streamable HTTP 的会话和 SSE。自己写最小实现省一个依赖，但这些都要重做一遍。

### 连接管理：`src-tauri/src/mcp/`

- `Manager` 按设置里的服务器列表 `sync`：新加和改过的重连，删掉和停用的断开，没变的不动。设置每次保存（`commit`）时如果 MCP 列表变了就 sync。
- 连接（启动进程 + initialize + tools/list）30 秒超时，一次 tools/call 60 秒超时，超时取消这次请求、连接保留。
- 连接断了（进程崩溃、HTTP 会话没了）自动重连，最多 3 次，间隔 0.6 / 1.2 / 2.4 秒；用完后状态是「出错」，改设置、开关或在设置页点「测试连接」成功后重新计数。正在重连时来的调用最多等一个连接超时。调用不会自动重发（tools/call 不一定能重复做）。
- 每次连接有一个代号（gen），旧连接的回调（断开、工具列表变了）对不上代号就不管，避免改设置和崩溃重连互相踩。
- 子进程：tokio `kill_on_drop` + process-wrap 的 `KillOnDrop`；Unix 上自己一个进程组（结束时整组结束）；Windows 上 `CREATE_NO_WINDOW` 不弹黑窗，放进 Job Object，悬浮球崩溃时系统也会结束它们。程序正常退出时（`RunEvent::Exit`）`shutdown` 取消所有连接，最多等 3 秒。Windows 上 `npx` 这类 `.cmd` 按 PATH 和 PATHEXT 找到完整路径再启动。
- stderr 记进日志，去敏（`diag::scrub_text`），每个进程最多 200 行。

### 工具适配：`agent/tools/mcp.rs`

- 每个 MCP 工具包成一个 `McpTool: Tool`，名字 `mcp_<服务器>_<工具>`（模型接口只认 `[A-Za-z0-9_-]{1,64}`：工具名里别的字符换成 `_`，加前缀后超长或重名的跳过）。服务器名称限英文字母、数字、`-`、`_`，最多 24 个字符。
- schema 原样透传；顶层不是 `type: object`、`properties` 不是对象，或序列化后超过 16 KB 的工具跳过并记日志。一个服务器最多列 64 个工具，说明最多 1000 字。
- 注册表变成「内置表 + 运行时登记」：`REGISTRY` 仍是静态的内置工具；`Task::find_tool` 先找内置，再按名字问 `Manager`。Agent 每走一步都重新列工具，工具列表变了下一步就跟上。为此 `Tool::name` 从 `&'static str` 改成 `&str`。
- MCP 工具不按「能用的工具」分组授权，连上的就列给每个 Agent；只规划模式下只列只读服务器上没有 `destructiveHint` 的工具。

### 风险和审批

- 档位：默认 1（每个服务器问一次，可以「总是允许」，按服务器记）；服务器在设置里标「只读」降到 0；`annotations.destructiveHint == true` 的一律 2（每次问，「总是允许」按「服务器 · 工具」记）。
- 一律报 `Access::Send(Outbound::Args)`：`approval.rs` 在这次读过本地内容后把它升成 2 档、种类「外发」、不能总是允许，说明里带服务器、工具和完整参数（最多 600 字），参数里有读到的本地内容片段时注明。没读过本地内容时按工具自己的档位。
  - 这和搜索、读取网页、打开浏览器是同一套外发规则（`guard.rs` 的污染状态，见 [read-boundary.md](read-boundary.md)）：读过本地内容后，只读服务器、已经「总是允许」的服务器也照样每次问，卡上不给「总是允许」，用户点了也不记。MCP 工具没有「原样出现过的网址」这种例外。
- stdio 服务器是本机进程，可能读本机文件：它的结果算读到的本地内容（`taint`）；HTTP 服务器的结果和网页一样不算。
- 定时任务的预授权不覆盖 MCP；每次调用都要确认，包括 MCP 声明为只读的工具，也不继承普通对话的「总是允许」。
- 「修改后允许」：用户在卡上填的是整份参数的 JSON；不是 JSON 对象就不调用并告诉模型。

### 结果

- 只取文字：`text` 内容、文本资源的正文、资源链接写成「资源：uri」；都没有时用 `structuredContent`。图片、音频、二进制资源丢弃，结果末尾注明丢了几个什么。截断上限和读网页一样（`tools::TEXT_LIMIT`，8000 字）。`isError` 的结果按出错返回。

### 配置：v2 → v3

- `config/mcp.rs`：`McpServer { name, transport: "stdio" | "http", command, args, env, url, headers, enabled, read_only }`，平铺在 `Config.mcp`。`migrate_v2_to_v3` 只补一个空列表，快照样例 `v3-mcp.json`。
- 环境变量和请求头的值当密钥：`get_config` 只给界面名字（值是空字符串），保存时空值沿用原来存的；诊断包 `redact_config` 里 `env` / `headers` 的值整段去掉，有单测。
- 值存系统钥匙串，和模型的 API Key 同一个服务名 `com.floatball.desktop`、同一套读写（`config/secret.rs`，模型 Key 也改走它）。每个值一条，条目名 `mcp-<随机串>`；`config.json` 里这个值的位置只存引用 `keyring:mcp-<随机串>`。
  - 每个值单独一条而不是每个服务器一条：单条不会碰到 Windows 凭据管理器约 2.5 KB 的上限；条目名是随机串、不带服务器名，改名不用搬。
  - 保存（`McpServer::seal`）：新填的值存进钥匙串换成引用；界面发回空值时沿用旧引用；只有这个服务器原来就有的引用才原样保留，界面发来长得像引用的字符串当普通值存，借不到别的条目。值改了就换新条目，所以 `config.mcp` 跟着变，`Manager::sync` 会重连。
  - 不再用的条目（值改了、键删了、换了传输方式、删掉服务器）在 config 存盘成功之后才删；存盘失败时撤掉这次新建的条目，旧条目还被原来的 config 引用着不动。
  - 「测试连接」用表单内容临时连一次，也按引用取值；所以表单里直接填 `keyring:mcp-…` 的值在测试连接时被拒（`McpServer::reject_refs`），借不到别的条目。
  - 连接时（`mcp::open`）才用 `McpServer::unsealed` 取出真实的值，`Manager` 里只有引用；条目找不到时连接出错，提示重填哪一项。不带前缀的值按字面用（测试里的假服务器就是这样）。
  - v2 → v3 迁移没有旧值要搬（v2 没有 MCP），`migrate_*` 仍是纯函数。
  - 单元测试里钥匙串换成进程内的一张表（`secret::fake`），不碰真钥匙串。
  - 条目名是随机的，卸载程序猜不到，所以配置目录里维护一份清单 `mcp-secrets.txt`（`MCP_LEDGER`）：每行一个条目名，只有 ASCII，CRLF。
    - 保存时先把新条目名记进清单，再写钥匙串；清单写不进去就一条都不建、保存报错，所以钥匙串里不会有清单里没有的条目。钥匙串写到一半失败时，已建的条目撤掉，清单也划掉。
    - 条目删掉（值改了、键删了、删除服务器、存盘失败撤回）之后才从清单划掉；删不掉的留在清单里。清单空了就删掉文件。存盘前崩溃留下的、config 已经不引用的条目也还在清单里。
    - 读清单只认 `mcp-` 加字母、数字、`-` 的行，别的行跳过（手改坏了也不会删到别的凭据）。
  - Windows 卸载勾选「删除应用程序数据」（或 `/CLEAN`）时，`hooks.nsh` 在删 `data` 之前按行读 `安装目录\data\mcp-secrets.txt`，对每个 `mcp-` 开头的名字调 `CredDeleteW("<名字>.com.floatball.desktop")`（和模型 Key 一样，是 keyring 库在 Windows 上的目标名）。不勾选、升级（`/UPDATE`）时不动。
    - 没选「卸载器调程序的清理命令（比如 `floatball.exe --purge-data`）」：卸载器跑到这一步时程序文件已经删了，调程序还要先起 Tauri 运行时；NSIS 直接读文本文件、调系统接口最简单，也和模型 Key 的清法一致。
    - `tools/check-windows-install.ps1` 每次云端构建都真装一遍：放两条假的 MCP 凭据并写进清单，检查普通卸载保留、`/CLEAN` 卸载后删光。
  - macOS 没有卸载程序；应用内「设置 → 通用 → 清除所有数据和密钥」按同一份清单和固定模型 Key 条目名删除系统凭据，再删配置目录里的清单和配置。清单读不了或格式异常时保留原清单和配置并报失败，不做任何删除；凭据删除失败时也不删文件，便于重试。把应用直接拖进废纸篓时，钥匙串条目和配置目录仍会留着，所以卸载前先在应用内清除。

## 没做的、以后可能要改的

- 不按 Agent 分配 MCP 服务器；要的话在 `TOOLS` 之外加一组「MCP 服务器」勾选，`McpTool::offered` 按它过滤。
- 只支持 tools：resources、prompts、sampling、elicitation、OAuth 登录都没接。需要 OAuth 的远程服务器目前只能手填 `Authorization` 请求头。
- 不支持旧的 HTTP+SSE 传输（2024-11-05），只有 Streamable HTTP。
- 图片结果先丢弃；等模型那边的多模态工具结果统一后再接。
- 重连计数不随时间清零：一个服务器长时间稳定后又崩，用的还是同一份 3 次额度，用完要手动「测试连接」。
