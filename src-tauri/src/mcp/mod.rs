//! MCP 客户端（docs/decisions/mcp-client.md）：按设置里的服务器列表连 MCP 服务器，列出工具、调用工具。
//!
//! - 传输：stdio（启动本地命令，子进程）和 Streamable HTTP，用官方 Rust SDK `rmcp`。
//! - 生命周期：initialize → tools/list；收到 notifications/tools/list_changed 重新列；
//!   连接断了（进程崩溃、HTTP 会话没了）自动重连，最多 [`MAX_RESTARTS`] 次；程序退出时 [`Manager::shutdown`] 结束所有子进程。
//! - 子进程：退出时结束（kill on drop）；Unix 上单独一个进程组，Windows 上不弹黑窗（CREATE_NO_WINDOW）
//!   并放进 Job Object，悬浮球自己崩了子进程也跟着结束。
//! - 工具：每个 MCP 工具变成 [`ToolDef`]，名字是 `mcp_<服务器>_<工具>`；schema 原样透传，过大或不合法的跳过并记日志。
//!   怎么问用户在 agent/tools/mcp.rs + approval.rs，这里不管。
use crate::config::McpServer;
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, ContentBlock, Implementation,
    ProtocolVersion, ResourceContents,
};
use rmcp::service::{NotificationContext, RoleClient, RunningService};
use rmcp::{ClientHandler, Peer, ServiceExt};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

#[cfg(test)]
pub(crate) mod tests;

/// 连接断了以后最多自动重连几次（改设置、开关、点「测试连接」后重新计数）
pub const MAX_RESTARTS: u32 = 3;
/// schema 序列化后超过这么大就不给模型（太占上下文）
pub const MAX_SCHEMA_BYTES: usize = 16 * 1024;
/// 模型接口对工具名的限制：^[a-zA-Z0-9_-]{1,64}$
pub const MAX_TOOL_NAME: usize = 64;
/// 一个服务器最多列给模型多少个工具
pub const MAX_TOOLS: usize = 64;
/// 工具说明最多多少字
const MAX_DESC: usize = 1000;

#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// 启动进程 + initialize + tools/list
    pub connect: Duration,
    /// 一次 tools/call
    pub call: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(30),
            call: Duration::from_secs(60),
        }
    }
}

/// 一个 MCP 工具，给 Agent 用
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDef {
    pub server: String,
    /// 给模型的名字：mcp_<服务器>_<工具>
    pub name: String,
    /// 服务器上的原名
    pub remote: String,
    pub description: String,
    /// inputSchema，原样
    pub schema: Value,
    /// annotations.destructiveHint == true
    pub destructive: bool,
    /// 服务器在设置里标了只读
    pub read_only: bool,
    /// stdio（本机进程，可能读本机文件）
    pub local: bool,
}

/// 设置页显示的状态
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct McpStatus {
    pub name: String,
    /// off 停用 / connecting 正在连接 / ok 已连接 / error 出错
    pub state: String,
    pub tools: u32,
    /// 出错原因，或者重连时的说明
    pub error: String,
}

/// 一次调用的结果：文字，丢掉的非文本内容
#[derive(Debug, Default, PartialEq)]
pub struct CallOut {
    pub text: String,
    /// 丢掉了哪些（图片、音频、二进制资源）
    pub dropped: Vec<&'static str>,
    pub is_error: bool,
}

struct Live {
    peer: Peer<RoleClient>,
    ct: CancellationToken,
    watcher: JoinHandle<()>,
}

struct Slot {
    cfg: McpServer,
    /// 每次重连 / 改设置加一：旧连接的回调看到对不上就不管
    gen: u64,
    live: Option<Live>,
    tools: Vec<ToolDef>,
    state: &'static str,
    error: String,
    restarts: u32,
}

impl Slot {
    /// 准备重连一次：计数加一、换成新的代号。返回等多久再连
    fn restart(&mut self, gen: u64) -> Duration {
        self.restarts += 1;
        self.gen = gen;
        self.state = "connecting";
        self.error = format!("连接断开，正在第 {} 次重连", self.restarts);
        Duration::from_millis(300 << self.restarts.min(5))
    }

    fn status(&self) -> McpStatus {
        McpStatus {
            name: self.cfg.name.clone(),
            state: self.state.into(),
            tools: self.tools.len() as u32,
            error: self.error.clone(),
        }
    }
}

#[derive(Default)]
struct Inner {
    slots: Vec<Slot>,
    next_gen: u64,
    closing: bool,
    connects: Vec<JoinHandle<()>>,
    tests: Vec<JoinHandle<()>>,
    shutdown_failed: bool,
}

pub struct Manager {
    inner: Mutex<Inner>,
    timeouts: Timeouts,
    on_change: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// rmcp 的客户端回调：工具列表变了就重新列
struct Hook {
    mgr: Weak<Manager>,
    name: String,
    gen: u64,
}

impl ClientHandler for Hook {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("floatball", env!("CARGO_PKG_VERSION")),
        )
        // 走 initialize 握手（2026-07-28 起没有 initialize，老服务器不认）
        .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE)
    }

    fn on_tool_list_changed(
        &self,
        _: NotificationContext<RoleClient>,
    ) -> impl std::future::Future<Output = ()> + Send + '_ {
        if let Some(m) = self.mgr.upgrade() {
            let (name, gen) = (self.name.clone(), self.gen);
            tokio::spawn(async move { m.refresh_tools(&name, gen).await });
        }
        std::future::ready(())
    }
}

impl Manager {
    pub fn new(timeouts: Timeouts) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner::default()),
            timeouts,
            on_change: Mutex::new(None),
        })
    }

    /// 状态变了（连上、断开、工具列表变了）时调用，设置页据此刷新
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.on_change.lock().unwrap() = Some(Box::new(f));
    }

    fn changed(&self) {
        if let Some(f) = &*self.on_change.lock().unwrap() {
            f();
        }
    }

    pub fn status(&self) -> Vec<McpStatus> {
        self.inner
            .lock()
            .unwrap()
            .slots
            .iter()
            .map(Slot::status)
            .collect()
    }

    pub fn status_of(&self, name: &str) -> Option<McpStatus> {
        let g = self.inner.lock().unwrap();
        g.slots
            .iter()
            .find(|s| s.cfg.name == name)
            .map(Slot::status)
    }

    /// 已连上的服务器的工具，按设置里的顺序
    pub fn tools(&self) -> Vec<ToolDef> {
        let g = self.inner.lock().unwrap();
        g.slots
            .iter()
            .filter(|s| s.cfg.enabled && s.live.is_some())
            .flat_map(|s| s.tools.iter().cloned())
            .collect()
    }

    pub fn find(&self, name: &str) -> Option<ToolDef> {
        let g = self.inner.lock().unwrap();
        g.slots
            .iter()
            .filter(|s| s.cfg.enabled)
            .flat_map(|s| s.tools.iter())
            .find(|t| t.name == name)
            .cloned()
    }

    /// 按设置对齐：新加 / 改过的重连，删掉 / 停用的断开，没变的不动
    pub fn sync(self: &Arc<Self>, servers: &[McpServer]) {
        let mut connect = vec![];
        let mut stop = vec![];
        {
            let mut g = self.inner.lock().unwrap();
            if g.closing {
                return;
            }
            let old = std::mem::take(&mut g.slots);
            let mut old: Vec<Option<Slot>> = old.into_iter().map(Some).collect();
            for cfg in servers {
                let same = old
                    .iter_mut()
                    .find(|s| s.as_ref().is_some_and(|s| s.cfg == *cfg))
                    .and_then(Option::take);
                if let Some(s) = same {
                    g.slots.push(s);
                    continue;
                }
                g.next_gen += 1;
                let gen = g.next_gen;
                if cfg.enabled {
                    connect.push((cfg.name.clone(), gen));
                }
                g.slots.push(Slot {
                    cfg: cfg.clone(),
                    gen,
                    live: None,
                    tools: vec![],
                    state: if cfg.enabled { "connecting" } else { "off" },
                    error: String::new(),
                    restarts: 0,
                });
            }
            stop.extend(old.into_iter().flatten().filter_map(|s| s.live));
        }
        for live in stop {
            live.ct.cancel();
        }
        for (name, gen) in connect {
            self.spawn_connect_now(&name, gen);
        }
        self.changed();
    }

    fn spawn_connect_now(self: &Arc<Self>, name: &str, gen: u64) {
        let m = self.clone();
        let name = name.to_string();
        let mut g = self.inner.lock().unwrap();
        if g.closing {
            return;
        }
        g.connects.retain(|h| !h.is_finished());
        let handle = tokio::spawn(async move { m.connect(&name, gen).await });
        g.connects.push(handle);
    }

    /// 重新连一个服务器，重连次数清零（点了「测试连接」且成功后）
    pub fn reconnect(self: &Arc<Self>, name: &str) {
        let gen = {
            let mut g = self.inner.lock().unwrap();
            if g.closing {
                return;
            }
            g.next_gen += 1;
            let gen = g.next_gen;
            let Some(s) = g
                .slots
                .iter_mut()
                .find(|s| s.cfg.name == name && s.cfg.enabled)
            else {
                return;
            };
            s.gen = gen;
            s.restarts = 0;
            s.tools.clear();
            s.state = "connecting";
            s.error.clear();
            if let Some(l) = s.live.take() {
                l.ct.cancel();
            }
            gen
        };
        self.spawn_connect_now(name, gen);
        self.changed();
    }

    /// 等一个服务器连上或出错（最多 within）
    #[cfg(test)]
    pub async fn wait_settled(&self, name: &str, within: Duration) -> Option<McpStatus> {
        let end = tokio::time::Instant::now() + within;
        loop {
            let s = self.status_of(name);
            if s.as_ref().is_none_or(|s| s.state != "connecting")
                || tokio::time::Instant::now() >= end
            {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn connect(self: &Arc<Self>, name: &str, gen: u64) {
        let Some(cfg) = self.slot_cfg(name, gen) else {
            return;
        };
        let hook = Hook {
            mgr: Arc::downgrade(self),
            name: name.to_string(),
            gen,
        };
        let ct = CancellationToken::new();
        let r = match tokio::time::timeout(self.timeouts.connect, open(&cfg, hook, ct.clone()))
            .await
        {
            Ok(Ok(svc)) => {
                match tokio::time::timeout(self.timeouts.connect, list(&cfg, svc.peer())).await {
                    Ok(Ok(tools)) => Ok((svc, tools)),
                    Ok(Err(e)) => Err(e),
                    Err(_) => Err("列出工具超时".into()),
                }
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(format!(
                "{} 秒内没有连上",
                self.timeouts.connect.as_secs().max(1)
            )),
        };
        let mut retry = None;
        {
            let mut g = self.inner.lock().unwrap();
            let closing = g.closing;
            g.next_gen += 1;
            let next = g.next_gen;
            let slot = g.slots.iter_mut().find(|s| s.cfg.name == name);
            match (slot, r) {
                (Some(s), Ok((svc, tools))) if s.gen == gen && !closing => {
                    log::info!("[MCP {name}] 已连接，{} 个工具", tools.len());
                    let peer = svc.peer().clone();
                    let m = Arc::downgrade(self);
                    let n = name.to_string();
                    let watcher = tokio::spawn(async move {
                        let _ = svc.waiting().await;
                        if let Some(m) = m.upgrade() {
                            m.closed(&n, gen);
                        }
                    });
                    s.live = Some(Live { peer, ct, watcher });
                    s.tools = tools;
                    s.state = "ok";
                    s.error.clear();
                }
                (Some(s), Err(e)) if s.gen == gen && !closing => {
                    log::warn!("[MCP {name}] 连接失败：{}", crate::diag::scrub_text(&e));
                    ct.cancel();
                    s.tools.clear();
                    if s.restarts > 0 && s.restarts < MAX_RESTARTS {
                        retry = Some((next, s.restart(next)));
                    } else {
                        s.state = "error";
                        s.error = e;
                    }
                }
                // 设置改了 / 程序在退出：这条连接不要了
                (_, Ok((svc, _))) => {
                    drop(svc);
                    ct.cancel();
                }
                (_, Err(_)) => ct.cancel(),
            }
        }
        if let Some((gen, wait)) = retry {
            self.spawn_connect(name, gen, wait);
        }
        self.changed();
    }

    fn spawn_connect(self: &Arc<Self>, name: &str, gen: u64, wait: Duration) {
        let m = self.clone();
        let name = name.to_string();
        let mut g = self.inner.lock().unwrap();
        if g.closing {
            return;
        }
        g.connects.retain(|h| !h.is_finished());
        let handle = tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            m.connect(&name, gen).await
        });
        g.connects.push(handle);
    }

    fn slot_cfg(&self, name: &str, gen: u64) -> Option<McpServer> {
        let g = self.inner.lock().unwrap();
        if g.closing {
            return None;
        }
        g.slots
            .iter()
            .find(|s| s.cfg.name == name && s.gen == gen)
            .map(|s| s.cfg.clone())
    }

    /// 连接结束了（进程退出、会话断开）。不是我们主动断的就重连，有上限
    fn closed(self: &Arc<Self>, name: &str, gen: u64) {
        let retry = {
            let mut g = self.inner.lock().unwrap();
            if g.closing {
                return;
            }
            g.next_gen += 1;
            let next = g.next_gen;
            let Some(s) = g.slots.iter_mut().find(|s| s.cfg.name == name) else {
                return;
            };
            if s.gen != gen {
                return;
            }
            s.live = None;
            s.tools.clear();
            log::warn!("[MCP {name}] 连接断开了（已重连 {} 次）", s.restarts);
            if s.restarts < MAX_RESTARTS {
                Some((next, s.restart(next)))
            } else {
                s.state = "error";
                s.error = format!("连接断开了，已经自动重连 {MAX_RESTARTS} 次，不再重连。点「测试连接」或改设置后会再连");
                None
            }
        };
        if let Some((gen, wait)) = retry {
            self.spawn_connect(name, gen, wait);
        }
        self.changed();
    }

    async fn refresh_tools(self: &Arc<Self>, name: &str, gen: u64) {
        let (peer, cfg) = {
            let g = self.inner.lock().unwrap();
            let Some(s) = g.slots.iter().find(|s| s.cfg.name == name && s.gen == gen) else {
                return;
            };
            let Some(l) = &s.live else { return };
            (l.peer.clone(), s.cfg.clone())
        };
        let r = tokio::time::timeout(self.timeouts.connect, list(&cfg, &peer)).await;
        let mut g = self.inner.lock().unwrap();
        let Some(s) = g
            .slots
            .iter_mut()
            .find(|s| s.cfg.name == name && s.gen == gen)
        else {
            return;
        };
        match r {
            Ok(Ok(tools)) => {
                log::info!("[MCP {name}] 工具列表变了，现在 {} 个", tools.len());
                s.tools = tools;
            }
            Ok(Err(e)) => log::warn!("[MCP {name}] 重新列工具失败：{e}"),
            Err(_) => log::warn!("[MCP {name}] 重新列工具超时"),
        }
        drop(g);
        self.changed();
    }

    /// 调一个工具。服务器正在重连时最多等一个连接超时
    pub async fn call(&self, server: &str, tool: &str, args: Value) -> Result<CallOut, String> {
        let end = tokio::time::Instant::now() + self.timeouts.connect;
        let peer = loop {
            {
                let g = self.inner.lock().unwrap();
                let s = g
                    .slots
                    .iter()
                    .find(|s| s.cfg.name == server)
                    .ok_or_else(|| format!("没有叫「{server}」的 MCP 服务器"))?;
                if !s.cfg.enabled {
                    return Err(format!("MCP 服务器「{server}」已停用"));
                }
                // 连接还在登记着但已经断了（进程刚崩）：等它发现、重连
                let dead = match &s.live {
                    Some(l) if !l.peer.is_transport_closed() => break l.peer.clone(),
                    Some(_) => true,
                    None => false,
                };
                if (!dead && s.state != "connecting") || tokio::time::Instant::now() >= end {
                    return Err(format!(
                        "MCP 服务器「{server}」没有连上{}",
                        if s.error.is_empty() {
                            String::new()
                        } else {
                            format!("：{}", s.error)
                        }
                    ));
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let mut p = CallToolRequestParams::new(tool.to_string());
        if let Value::Object(m) = args {
            p = p.with_arguments(m);
        }
        let secs = self.timeouts.call.as_secs_f32();
        match tokio::time::timeout(self.timeouts.call, peer.call_tool(p)).await {
            Err(_) => Err(format!(
                "「{server}」的 {tool} 超过 {secs:.0} 秒没有回应，已取消"
            )),
            Ok(Err(e)) => Err(format!("调用「{server}」的 {tool} 出错：{e}")),
            Ok(Ok(r)) => {
                let mut out = CallOut {
                    is_error: r.is_error == Some(true),
                    ..CallOut::default()
                };
                let mut parts = vec![];
                for c in r.content {
                    match c {
                        ContentBlock::Text(t) => parts.push(t.text),
                        ContentBlock::Image(_) => out.dropped.push("图片"),
                        ContentBlock::Audio(_) => out.dropped.push("音频"),
                        ContentBlock::Resource(e) => match e.resource {
                            ResourceContents::TextResourceContents { text, .. } => parts.push(text),
                            _ => out.dropped.push("二进制资源"),
                        },
                        ContentBlock::ResourceLink(l) => parts.push(format!("资源：{}", l.uri)),
                        _ => out.dropped.push("其他内容"),
                    }
                }
                if parts.is_empty() {
                    if let Some(v) = r.structured_content {
                        parts.push(v.to_string());
                    }
                }
                out.text = parts.join("\n");
                Ok(out)
            }
        }
    }

    /// 测试连接：临时连一次，列出工具后断开。返回能用的工具数。
    /// 放到受追踪的任务里，清除数据时 abort 并等待，不能在子进程还在时声称已停。
    pub async fn test(&self, cfg: &McpServer) -> Result<usize, String> {
        let hook = Hook {
            mgr: Weak::new(),
            name: cfg.name.clone(),
            gen: 0,
        };
        let cfg = cfg.clone();
        let timeouts = self.timeouts;
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let mut g = self.inner.lock().unwrap();
            if g.closing {
                return Err("正在清除全部数据和密钥".into());
            }
            g.tests.retain(|h| !h.is_finished());
            let handle = tokio::spawn(async move {
                let ct = CancellationToken::new();
                let r = tokio::time::timeout(timeouts.connect, async {
                    let svc = open(&cfg, hook, ct.clone()).await?;
                    let tools = list(&cfg, svc.peer()).await;
                    let _ = svc.cancel().await;
                    tools
                })
                .await;
                ct.cancel();
                let _ = tx.send(r);
            });
            g.tests.push(handle);
        }
        let r = rx.await.map_err(|_| "正在清除全部数据和密钥".to_string())?;
        self.inner
            .lock()
            .unwrap()
            .tests
            .retain(|h| !h.is_finished());
        match r {
            Ok(r) => r.map(|t| t.len()),
            Err(_) => Err(format!(
                "{} 秒内没有连上",
                timeouts.connect.as_secs().max(1)
            )),
        }
    }

    /// 程序退出或清除数据：断开所有连接，取消正在握手/测试的连接，结束子进程（最多等 within）。
    /// 返回是否全部收尾完成；超时后标记失败，后续调用也返回 false，避免没停干净就删数据。
    pub async fn shutdown(&self, within: Duration) -> bool {
        let (lives, connects, tests): (Vec<Live>, Vec<JoinHandle<()>>, Vec<JoinHandle<()>>) = {
            let mut g = self.inner.lock().unwrap();
            if g.shutdown_failed {
                return false;
            }
            g.closing = true;
            for s in g.slots.iter_mut() {
                s.tools.clear();
                s.state = "off";
            }
            let lives = g.slots.iter_mut().filter_map(|s| s.live.take()).collect();
            let connects = std::mem::take(&mut g.connects);
            let tests = std::mem::take(&mut g.tests);
            (lives, connects, tests)
        };
        for l in &lives {
            l.ct.cancel();
            l.watcher.abort();
        }
        for handle in &connects {
            handle.abort();
        }
        for handle in &tests {
            handle.abort();
        }
        let watchers = futures_util::future::join_all(lives.into_iter().map(|l| l.watcher));
        let tasks = futures_util::future::join_all(connects);
        let test_tasks = futures_util::future::join_all(tests);
        let all = async {
            let _ = futures_util::future::join(watchers, tasks).await;
            let _ = test_tasks.await;
        };
        let ok = tokio::time::timeout(within, all).await.is_ok();
        if !ok {
            self.inner.lock().unwrap().shutdown_failed = true;
        }
        ok
    }
}

/// 建连接（initialize 握手）
async fn open(
    cfg: &McpServer,
    hook: Hook,
    ct: CancellationToken,
) -> Result<RunningService<RoleClient, Hook>, String> {
    // 环境变量和请求头的值在钥匙串里：连的时候才取出来，不留在 Manager 里
    let cfg = &cfg.unsealed()?;
    if cfg.is_stdio() {
        use process_wrap::tokio::{CommandWrap, KillOnDrop};
        use rmcp::transport::TokioChildProcess;
        let mut cmd = tokio::process::Command::new(resolve_command(&cfg.command));
        cmd.args(&cfg.args).envs(&cfg.env).kill_on_drop(true);
        let mut w = CommandWrap::from(cmd);
        w.wrap(KillOnDrop);
        #[cfg(unix)]
        w.wrap(process_wrap::tokio::ProcessGroup::leader());
        #[cfg(windows)]
        {
            // 不弹黑窗；放进 Job Object，悬浮球退出（包括崩溃）时连同子孙进程一起结束
            w.wrap(process_wrap::tokio::CreationFlags(
                windows62::Win32::System::Threading::CREATE_NO_WINDOW,
            ));
            w.wrap(process_wrap::tokio::JobObject);
        }
        let (proc, stderr) = TokioChildProcess::builder(w)
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("启动不了「{}」：{e}", cfg.command))?;
        if let Some(err) = stderr {
            tokio::spawn(log_stderr(cfg.name.clone(), err));
        }
        hook.serve_with_ct(proc, ct)
            .await
            .map_err(|e| format!("握手失败：{e}"))
    } else {
        use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
        use rmcp::transport::StreamableHttpClientTransport;
        install_tls();
        let mut headers = HashMap::new();
        for (k, v) in &cfg.headers {
            let k = http::HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| format!("请求头名字「{k}」不合法"))?;
            let v =
                http::HeaderValue::from_str(v).map_err(|_| format!("请求头「{k}」的值不合法"))?;
            headers.insert(k, v);
        }
        let mut c = StreamableHttpClientTransportConfig::with_uri(cfg.url.as_str());
        c.custom_headers = headers;
        let t = StreamableHttpClientTransport::from_config(c);
        hook.serve_with_ct(t, ct)
            .await
            .map_err(|e| format!("连接失败：{e}"))
    }
}

/// reqwest 0.13（rmcp 用）不自带加密库，用 rustls 已有的 ring（和 tauri-plugin-updater 一样）
fn install_tls() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

/// Windows 上 `npx` 这类命令其实是 npx.cmd：按 PATHEXT 找到带扩展名的完整路径
fn resolve_command(cmd: &str) -> std::path::PathBuf {
    #[cfg(windows)]
    {
        let p = std::path::Path::new(cmd);
        if p.extension().is_none() && p.components().count() == 1 {
            let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
            for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
                for ext in exts.split(';').filter(|e| !e.is_empty()) {
                    let f = dir.join(format!("{cmd}{}", ext.to_ascii_lowercase()));
                    if f.is_file() {
                        return f;
                    }
                }
            }
        }
    }
    std::path::PathBuf::from(cmd)
}

/// 子进程的 stderr 记进日志（去敏，每个进程最多 200 行）
async fn log_stderr(name: String, err: tokio::process::ChildStderr) {
    use tokio::io::AsyncBufReadExt;
    let mut lines = tokio::io::BufReader::new(err).lines();
    let mut n = 0;
    while let Ok(Some(l)) = lines.next_line().await {
        n += 1;
        if n <= 200 {
            log::info!("[MCP {name}] {}", crate::diag::scrub_text(&l));
        }
    }
}

async fn list(cfg: &McpServer, peer: &Peer<RoleClient>) -> Result<Vec<ToolDef>, String> {
    let tools = peer
        .list_all_tools()
        .await
        .map_err(|e| format!("列出工具失败：{e}"))?;
    Ok(adapt(cfg, tools))
}

/// MCP 工具 → ToolDef。名字加前缀、去掉模型接口不认的字符；schema 过大或不合法的跳过并记日志
pub fn adapt(cfg: &McpServer, tools: Vec<rmcp::model::Tool>) -> Vec<ToolDef> {
    let mut out: Vec<ToolDef> = vec![];
    for t in tools {
        let remote = t.name.to_string();
        let clean: String = remote
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = format!("mcp_{}_{clean}", cfg.name);
        let skip = |why: &str| log::warn!("[MCP {}] 跳过工具 {remote}：{why}", cfg.name);
        if remote.is_empty() || name.len() > MAX_TOOL_NAME {
            skip("名字为空或加上前缀后超过 64 个字符");
            continue;
        }
        if out.iter().any(|x| x.name == name) {
            skip("和别的工具重名");
            continue;
        }
        if out.len() >= MAX_TOOLS {
            skip(&format!("一个服务器最多 {MAX_TOOLS} 个工具"));
            continue;
        }
        let schema = Value::Object((*t.input_schema).clone());
        if let Err(why) = check_schema(&schema) {
            skip(&why);
            continue;
        }
        let description: String = t
            .description
            .as_deref()
            .or(t.title.as_deref())
            .unwrap_or("")
            .chars()
            .take(MAX_DESC)
            .collect();
        out.push(ToolDef {
            server: cfg.name.clone(),
            name,
            remote,
            description,
            schema,
            destructive: t
                .annotations
                .as_ref()
                .and_then(|a| a.destructive_hint)
                .unwrap_or(false),
            read_only: cfg.read_only,
            local: cfg.is_stdio(),
        });
    }
    out
}

/// 参数 schema：顶层必须是 type=object，properties（有的话）必须是对象，序列化后不超过 MAX_SCHEMA_BYTES
pub fn check_schema(s: &Value) -> Result<(), String> {
    let size = s.to_string().len();
    if size > MAX_SCHEMA_BYTES {
        return Err(format!(
            "参数 schema 有 {size} 字节，超过 {MAX_SCHEMA_BYTES}"
        ));
    }
    if s.get("type").and_then(Value::as_str) != Some("object") {
        return Err("参数 schema 顶层不是 type: object".into());
    }
    if s.get("properties").is_some_and(|p| !p.is_object()) {
        return Err("参数 schema 的 properties 不是对象".into());
    }
    Ok(())
}
