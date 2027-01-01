//! MCP 客户端的测试。假服务器就是这个测试程序自己：用 current_exe 带参数只跑被忽略的 [`fake_server`]，
//! 它在 stdin / stdout 上说 JSON-RPC（每行一条）。libtest 开头打印的「running 1 test」等几行不是 JSON，rmcp 会跳过。
use super::*;
use serde_json::json;
use std::io::{BufRead, Write};

const ENV: &str = "FLOATBALL_FAKE_MCP";
const PID: &str = "FLOATBALL_FAKE_MCP_PID";
const SLOW_INIT: &str = "FLOATBALL_FAKE_MCP_SLOW_INIT";

/// 起一个假服务器的设置。pid：写进程号的文件（测退出时结束子进程）
pub(crate) fn fake(name: &str, pid: Option<&std::path::Path>) -> McpServer {
    let mut env: std::collections::BTreeMap<String, String> = [(ENV.into(), "1".into())].into();
    if let Some(p) = pid {
        env.insert(PID.into(), p.to_string_lossy().into());
    }
    McpServer {
        name: name.into(),
        command: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        args: [
            "mcp::tests::fake_server",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ]
        .map(String::from)
        .to_vec(),
        env,
        ..McpServer::default()
    }
}

fn tools(grown: bool) -> Value {
    let obj = |props: Value| json!({"type": "object", "properties": props});
    let mut t = vec![
        json!({"name": "echo", "description": "原样返回 text", "inputSchema": obj(json!({"text": {"type": "string"}}))}),
        json!({"name": "slow", "description": "很久才回", "inputSchema": obj(json!({}))}),
        json!({"name": "crash", "description": "进程直接退出", "inputSchema": obj(json!({}))}),
        json!({"name": "wipe", "description": "删东西", "inputSchema": obj(json!({})), "annotations": {"destructiveHint": true}}),
        json!({"name": "grow", "description": "多出一个工具", "inputSchema": obj(json!({}))}),
        json!({"name": "fail", "description": "返回 isError", "inputSchema": obj(json!({}))}),
        json!({"name": "has space.dot", "inputSchema": obj(json!({}))}),
        // 不合法：顶层不是 object
        json!({"name": "bad", "inputSchema": {"type": "string"}}),
        // 过大
        json!({"name": "huge", "inputSchema": obj(json!({"x": {"type": "string", "description": "长".repeat(MAX_SCHEMA_BYTES)}}))}),
    ];
    if grown {
        t.push(json!({"name": "added", "inputSchema": obj(json!({}))}));
    }
    json!({ "tools": t })
}

/// 假 MCP 服务器（只在 FLOATBALL_FAKE_MCP 设了时干活）
#[test]
#[ignore]
fn fake_server() {
    if std::env::var_os(ENV).is_none() {
        return;
    }
    if let Some(p) = std::env::var_os(PID) {
        std::fs::write(p, std::process::id().to_string()).unwrap();
    }
    let out = Arc::new(Mutex::new(std::io::stdout()));
    // libtest 已经打印了「test mcp::tests::fake_server ... 」没换行：先换行，后面每行都是干净的 JSON
    writeln!(out.lock().unwrap()).unwrap();
    let send = {
        let out = out.clone();
        move |v: Value| {
            let mut o = out.lock().unwrap();
            writeln!(o, "{v}").unwrap();
            o.flush().unwrap();
        }
    };
    let mut grown = false;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(m) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = m.get("id").cloned();
        let method = m["method"].as_str().unwrap_or("");
        let ok = |r: Value| json!({"jsonrpc": "2.0", "id": id, "result": r});
        let text = |t: &str| json!({"content": [{"type": "text", "text": t}]});
        match method {
            "initialize" => {
                if std::env::var_os(SLOW_INIT).is_some() {
                    std::thread::sleep(Duration::from_secs(10));
                }
                send(ok(json!({
                    "protocolVersion": m["params"]["protocolVersion"],
                    "capabilities": {"tools": {"listChanged": true}},
                    "serverInfo": {"name": "fake", "version": "1"}
                })))
            }
            "tools/list" => send(ok(tools(grown))),
            "ping" => send(ok(json!({}))),
            "tools/call" => match m["params"]["name"].as_str().unwrap_or("") {
                "echo" => send(ok(json!({"content": [
                    {"type": "text", "text": format!("echo:{}", m["params"]["arguments"]["text"].as_str().unwrap_or(""))},
                    {"type": "image", "data": "aGk=", "mimeType": "image/png"}
                ]}))),
                "slow" => {
                    let send = send.clone();
                    let r = ok(text("终于好了"));
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(10));
                        send(r);
                    });
                }
                "crash" => std::process::exit(3),
                "wipe" => send(ok(text("删好了"))),
                "fail" => send(ok(
                    json!({"content": [{"type": "text", "text": "坏了"}], "isError": true}),
                )),
                "grow" => {
                    grown = true;
                    send(ok(text("加好了")));
                    send(json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
                }
                _ => send(ok(text("?"))),
            },
            _ if id.is_some() => send(
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "没有这个方法"}}),
            ),
            _ => {}
        }
    }
    std::process::exit(0);
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn fast() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(20),
        call: Duration::from_millis(800),
    }
}

async fn up(m: &Arc<Manager>, s: &McpServer) {
    m.sync(std::slice::from_ref(s));
    let st = m
        .wait_settled(&s.name, Duration::from_secs(20))
        .await
        .unwrap();
    assert_eq!(st.state, "ok", "{st:?}");
}

#[test]
fn lists_tools_skips_bad_schemas_and_calls() {
    rt().block_on(async {
        let m = Manager::new(fast());
        let s = fake("t", None);
        up(&m, &s).await;
        let names: Vec<String> = m.tools().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "mcp_t_echo",
                "mcp_t_slow",
                "mcp_t_crash",
                "mcp_t_wipe",
                "mcp_t_grow",
                "mcp_t_fail",
                "mcp_t_has_space_dot"
            ]
        );
        let st = m.status_of("t").unwrap();
        assert_eq!((st.state.as_str(), st.tools), ("ok", 7));
        let echo = m.find("mcp_t_echo").unwrap();
        assert_eq!(echo.remote, "echo");
        assert!(echo.local && !echo.destructive && !echo.read_only);
        assert_eq!(echo.schema["properties"]["text"]["type"], "string");
        assert!(m.find("mcp_t_wipe").unwrap().destructive);
        assert_eq!(
            m.find("mcp_t_has_space_dot").unwrap().remote,
            "has space.dot"
        );

        let out = m.call("t", "echo", json!({"text": "你好"})).await.unwrap();
        assert_eq!(out.text, "echo:你好");
        assert_eq!(out.dropped, ["图片"]);
        assert!(!out.is_error);
        let out = m.call("t", "fail", json!({})).await.unwrap();
        assert!(out.is_error);
        assert_eq!(out.text, "坏了");
        assert!(m.call("nope", "echo", json!({})).await.is_err());
        m.shutdown(Duration::from_secs(5)).await;
    });
}

#[test]
fn call_times_out_and_server_keeps_working() {
    rt().block_on(async {
        let m = Manager::new(fast());
        let s = fake("t", None);
        up(&m, &s).await;
        let e = m.call("t", "slow", json!({})).await.unwrap_err();
        assert!(e.contains("没有回应"), "{e}");
        let out = m.call("t", "echo", json!({"text": "还在"})).await.unwrap();
        assert_eq!(out.text, "echo:还在");
        m.shutdown(Duration::from_secs(5)).await;
    });
}

#[test]
fn crash_restarts_up_to_the_limit() {
    rt().block_on(async {
        let m = Manager::new(fast());
        let s = fake("t", None);
        up(&m, &s).await;
        for i in 1..=MAX_RESTARTS {
            assert!(m.call("t", "crash", json!({})).await.is_err());
            // 正在重连时调用会等它连上
            let out = m.call("t", "echo", json!({"text": i.to_string()})).await;
            assert_eq!(out.unwrap().text, format!("echo:{i}"), "第 {i} 次崩溃后");
            assert_eq!(m.status_of("t").unwrap().state, "ok");
        }
        assert!(m.call("t", "crash", json!({})).await.is_err());
        let st = m.wait_settled("t", Duration::from_secs(5)).await.unwrap();
        // 关掉的连接要等 waiting() 返回才算断开
        let mut st = st;
        for _ in 0..100 {
            if st.state == "error" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            st = m.status_of("t").unwrap();
        }
        assert_eq!(st.state, "error", "{st:?}");
        assert!(st.error.contains("不再重连"), "{st:?}");
        assert!(m.tools().is_empty());
        assert!(m.call("t", "echo", json!({})).await.is_err());
        // 手动重连：计数清零，又能用了
        m.reconnect("t");
        let st = m.wait_settled("t", Duration::from_secs(20)).await.unwrap();
        assert_eq!(st.state, "ok");
        m.shutdown(Duration::from_secs(5)).await;
    });
}

#[test]
fn tool_list_changed_is_picked_up() {
    rt().block_on(async {
        let m = Manager::new(fast());
        let s = fake("t", None);
        up(&m, &s).await;
        assert!(m.find("mcp_t_added").is_none());
        m.call("t", "grow", json!({})).await.unwrap();
        for _ in 0..200 {
            if m.find("mcp_t_added").is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(m.find("mcp_t_added").is_some());
        assert_eq!(m.status_of("t").unwrap().tools, 8);
        m.shutdown(Duration::from_secs(5)).await;
    });
}

#[test]
fn sync_disables_and_test_connection_counts_tools() {
    rt().block_on(async {
        let m = Manager::new(fast());
        let s = fake("t", None);
        assert_eq!(m.test(&s).await.unwrap(), 7);
        up(&m, &s).await;
        let off = McpServer {
            enabled: false,
            ..s.clone()
        };
        m.sync(std::slice::from_ref(&off));
        assert_eq!(m.status_of("t").unwrap().state, "off");
        assert!(m.tools().is_empty());
        assert!(m
            .call("t", "echo", json!({}))
            .await
            .unwrap_err()
            .contains("已停用"));
        // 命令不存在：出错原因交给界面
        let bad = McpServer {
            command: "floatball-no-such-command-xyz".into(),
            ..s.clone()
        };
        let e = m.test(&bad).await.unwrap_err();
        assert!(e.contains("启动不了"), "{e}");
        m.sync(&[]);
        assert!(m.status().is_empty());
        m.shutdown(Duration::from_secs(5)).await;
    });
}

fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
    }
}

#[test]
fn shutdown_ends_the_child_process() {
    let d = tempfile::tempdir().unwrap();
    let pid_file = d.path().join("pid");
    rt().block_on(async {
        let m = Manager::new(fast());
        let s = fake("t", Some(&pid_file));
        up(&m, &s).await;
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().parse().unwrap();
        assert!(alive(pid));
        m.shutdown(Duration::from_secs(5)).await;
        let mut gone = false;
        for _ in 0..100 {
            if !alive(pid) {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(gone, "退出后子进程 {pid} 还在");
        // 退出后不再连
        m.sync(std::slice::from_ref(&s));
        assert!(m.status().iter().all(|s| s.state == "off"));
        assert!(m.tools().is_empty());
    });
}

#[test]
fn shutdown_aborts_in_progress_test_connection() {
    let d = tempfile::tempdir().unwrap();
    let pid_file = d.path().join("pid");
    let mut s = fake("t", Some(&pid_file));
    s.env.insert(SLOW_INIT.into(), "1".into());
    rt().block_on(async {
        let m = Manager::new(fast());
        let m2 = m.clone();
        let s2 = s.clone();
        let pending = tokio::spawn(async move { m2.test(&s2).await });
        let mut pid = None;
        for _ in 0..100 {
            if let Ok(text) = std::fs::read_to_string(&pid_file) {
                if let Ok(p) = text.trim().parse::<u32>() {
                    if alive(p) {
                        pid = Some(p);
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let pid = pid.expect("测试连接的假 MCP 子进程没有启动");
        assert!(
            m.shutdown(Duration::from_secs(5)).await,
            "shutdown 应等测试连接结束"
        );
        let r = pending.await.unwrap();
        assert!(r.is_err(), "清除期间测试连接应失败");
        let mut gone = false;
        for _ in 0..100 {
            if !alive(pid) {
                gone = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(gone, "shutdown 后测试连接子进程 {pid} 还在");
    });
}

#[test]
fn shutdown_immediately_after_sync_does_not_leave_child() {
    let d = tempfile::tempdir().unwrap();
    rt().block_on(async {
        for i in 0..5 {
            let pid_file = d.path().join(format!("pid-{i}"));
            let s = fake("t", Some(&pid_file));
            let m = Manager::new(fast());
            m.sync(std::slice::from_ref(&s));
            assert!(m.shutdown(Duration::from_secs(5)).await);
            // 若连接任务在 shutdown 后才偷偷启动子进程，会在这段时间内留下仍在运行的进程
            let mut pid = None;
            for _ in 0..20 {
                if let Ok(text) = std::fs::read_to_string(&pid_file) {
                    if let Ok(p) = text.trim().parse::<u32>() {
                        if alive(p) {
                            pid = Some(p);
                            break;
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            if let Some(pid) = pid {
                let mut gone = false;
                for _ in 0..100 {
                    if !alive(pid) {
                        gone = true;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                assert!(gone, "立即 shutdown 后子进程 {pid} 还在");
            }
            assert!(m.status().iter().all(|s| s.state == "off"));
        }
    });
}

#[test]
fn shutdown_rejects_new_connections_and_tests() {
    rt().block_on(async {
        let m = Manager::new(fast());
        let s = fake("t", None);
        assert!(m.shutdown(Duration::from_secs(1)).await);
        let e = m.test(&s).await.unwrap_err();
        assert!(e.contains("正在清除"), "{e}");
        m.sync(std::slice::from_ref(&s));
        assert!(m.status().iter().all(|s| s.state == "off"));
    });
}

#[test]
fn shutdown_times_out_and_stays_failed_when_task_will_not_stop() {
    rt().block_on(async {
        let m = Manager::new(fast());
        let (started, running) = tokio::sync::oneshot::channel();
        let blocker = tokio::task::spawn_blocking(move || {
            let _ = started.send(());
            std::thread::sleep(Duration::from_millis(200));
        });
        running.await.unwrap();
        m.inner.lock().unwrap().tests.push(blocker);
        assert!(!m.shutdown(Duration::from_millis(20)).await);
        assert!(!m.shutdown(Duration::from_secs(1)).await);
    });
}

#[test]
fn schema_checks() {
    assert!(check_schema(&json!({"type": "object"})).is_ok());
    assert!(check_schema(&json!({"type": "object", "properties": {}})).is_ok());
    assert!(check_schema(&json!({"properties": {}})).is_err());
    assert!(check_schema(&json!({"type": "object", "properties": []})).is_err());
    assert!(check_schema(&json!({"type": "array"})).is_err());
}
