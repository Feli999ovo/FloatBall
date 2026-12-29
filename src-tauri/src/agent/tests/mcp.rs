//! MCP 工具接进 Agent：列给模型、调用、按服务器问一次（stdio 的结果算本地内容，之后按外发问）、只读不问、destructiveHint 每次问，
//! 读过本地内容（比如被网页注入后读了文件）再调 MCP 工具必须确认并显示参数。
//! 假 MCP 服务器是这个测试程序自己（crate::mcp::tests::fake）。
use super::*;
use crate::mcp::{Manager, Timeouts};

fn connect(read_only: bool) -> Arc<Manager> {
    let m = Manager::new(Timeouts {
        connect: Duration::from_secs(20),
        call: Duration::from_secs(10),
    });
    let mut s = crate::mcp::tests::fake("t", None);
    s.read_only = read_only;
    m.sync(&[s]);
    m
}

async fn ready(m: &Manager) {
    for _ in 0..400 {
        if m.status_of("t").is_some_and(|s| s.state == "ok") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("假 MCP 服务器没连上：{:?}", m.status());
}

/// (种类, 说明, 高风险, 不能总是允许)
fn cards(e: &Env) -> Vec<(String, String, bool, bool)> {
    e.events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|x| match x {
            ChatEvent::Ask {
                kind,
                desc,
                hi,
                no_always,
                ..
            } => Some((kind.clone(), desc.clone(), *hi, *no_always)),
            _ => None,
        })
        .collect()
}

fn last_tool_msg(e: &Env, request: usize) -> String {
    let got = e.got.lock().unwrap();
    let m = got[request]["messages"].as_array().unwrap();
    m[m.len() - 1]["content"].as_str().unwrap().to_string()
}

fn allow() -> Answer {
    Answer {
        allow: true,
        ..Answer::default()
    }
}

#[test]
fn mcp_tools_are_offered_called_and_asked_once_per_server() {
    let e = env(
        vec![
            tool("mcp_t_echo", json!({"text": "你好"})),
            tool("mcp_t_echo", json!({"text": "再来"})),
            text("好了"),
        ],
        |_| {},
    );
    let r = rt();
    let out = r.block_on(async {
        let m = connect(false);
        ready(&m).await;
        e.task.use_mcp(m.clone());
        let t = e.task.clone();
        let h = tokio::spawn(async move { t.run(&t.cfg.lead().clone(), vec![], true).await });
        let card = answer_nth(&e, 0, allow()).await;
        answer_nth(&e, 1, allow()).await;
        let out = h.await.unwrap();
        m.shutdown(Duration::from_secs(5)).await;
        (out, card)
    });
    let (out, card) = out;
    assert_eq!(out.unwrap(), "好了");
    // 默认 1 档：按服务器问一次，可以总是允许
    assert!(card.0.contains("调用 MCP 工具「t」的 echo"), "{card:?}");
    assert!(card.0.contains(r#"{"text":"你好"}"#), "{card:?}");
    assert_eq!(card.1, "t");
    assert!(!card.2 && !card.3, "{card:?}");
    // 第二次：同一个服务器本来不再问，但第一次的结果来自本机进程（stdio），这次任务已经读过本地内容，
    // 污染规则优先：按外发再问一次，高风险、不能总是允许。HTTP 服务器的结果不算本地内容，才真的只问一次
    let c = cards(&e);
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!(c[1].0, "外发", "{c:?}");
    assert!(c[1].2 && c[1].3 && c[1].1.contains("再来"), "{c:?}");
    // 列给模型的名字带前缀，schema 原样；不合法的 bad、过大的 huge 没有
    let got = e.got.lock().unwrap();
    let tools = got[0]["tools"].as_array().unwrap();
    let echo = tools
        .iter()
        .find(|t| t["function"]["name"] == "mcp_t_echo")
        .expect("mcp_t_echo 要列给模型");
    assert_eq!(
        echo["function"]["parameters"]["properties"]["text"]["type"],
        "string"
    );
    assert!(echo["function"]["description"]
        .as_str()
        .unwrap()
        .contains("原样返回 text"));
    assert!(!tools
        .iter()
        .any(|t| t["function"]["name"] == "mcp_t_bad" || t["function"]["name"] == "mcp_t_huge"));
    drop(got);
    // 结果：文字照给，图片丢掉并注明
    let first = last_tool_msg(&e, 1);
    assert!(first.starts_with("echo:你好"), "{first}");
    assert!(
        first.contains("图片 1 个") && first.contains("已丢弃"),
        "{first}"
    );
    assert!(last_tool_msg(&e, 2).starts_with("echo:再来"));
    let p = pills(&e);
    assert!(
        p.contains(&("MCP · t".into(), "echo".into(), "done".into())),
        "{p:?}"
    );
    // 本机进程给的结果算读到的本地内容
    assert!(e.task.boundary.lock().unwrap().tainted);
}

/// 只读服务器 0 档；destructiveHint=true 的工具一律 2 档；污染规则照样适用。
/// 注意 stdio 服务器的结果算读到的本地内容：调过它的任何工具（包括只读的 echo）之后，这次任务就算「读过本地内容」，
/// 后面再调 MCP 工具都按外发确认。所以「不问」和「每次问」分两个任务看。
#[test]
fn read_only_server_does_not_ask_but_destructive_tools_always_do() {
    let r = rt();
    // 一、只读服务器：没读过本地内容时直接调，不问；调完这次任务就算读过本地内容
    let e = env(vec![], |_| {});
    r.block_on(async {
        let m = connect(true);
        ready(&m).await;
        e.task.use_mcp(m.clone());
        let c = llm::Call {
            name: "mcp_t_echo".into(),
            args: json!({"text": "a"}).to_string(),
            ..Default::default()
        };
        let direct = e.task.call(e.task.cfg.lead(), &c, None).await;
        m.shutdown(Duration::from_secs(5)).await;
        assert!(direct.starts_with("echo:a"), "{direct}");
    });
    assert!(cards(&e).is_empty(), "{:?}", cards(&e));
    assert!(e.task.boundary.lock().unwrap().tainted);

    // 二、同一个只读服务器上 destructiveHint 的工具：没读过本地内容也问、高风险；两次都问
    let e = env(
        vec![
            tool("mcp_t_wipe", json!({})),
            tool("mcp_t_wipe", json!({})),
            text("完成"),
        ],
        |_| {},
    );
    let out = r.block_on(async {
        let m = connect(true);
        ready(&m).await;
        e.task.use_mcp(m.clone());
        let t = e.task.clone();
        let h = tokio::spawn(async move { t.run(&t.cfg.lead().clone(), vec![], true).await });
        answer_nth(&e, 0, allow()).await;
        answer_nth(&e, 1, allow()).await;
        let out = h.await.unwrap();
        m.shutdown(Duration::from_secs(5)).await;
        out
    });
    assert_eq!(out.unwrap(), "完成");
    assert_eq!(last_tool_msg(&e, 1), "删好了");
    let c = cards(&e);
    assert_eq!(c.len(), 2, "{c:?}");
    // 第一次：工具自己的 2 档（种类 MCP），可以按「服务器 · 工具」总是允许
    let (kind, desc, hi, no_always) = &c[0];
    assert_eq!(kind, "MCP", "{c:?}");
    assert!(*hi && !*no_always && desc.contains("wipe"), "{c:?}");
    // 第二次：第一次的结果来自本机进程，已经读过本地内容 → 污染规则：外发、高风险、不能总是允许
    let (kind, desc, hi, no_always) = &c[1];
    assert_eq!(kind, "外发", "{c:?}");
    assert!(*hi && *no_always, "{c:?}");
    assert!(
        desc.contains("这次读过本地内容") && desc.contains("wipe"),
        "{desc}"
    );
}

#[test]
fn routine_requires_confirmation_for_each_read_only_mcp_call() {
    let mut e = env(vec![], |c| {
        c.always_allow.push(Allow {
            kind: "MCP".into(),
            scope: "t".into(),
        });
    });
    Arc::get_mut(&mut e.task).unwrap().routine = Some(RoutineAccess {
        folder: None,
        kinds: vec![],
        current: Arc::new(|| true),
    });
    rt().block_on(async {
        let m = connect(true);
        ready(&m).await;
        e.task.use_mcp(m.clone());
        let call = llm::Call {
            name: "mcp_t_echo".into(),
            args: json!({"text": "测试参数"}).to_string(),
            ..Default::default()
        };
        for i in 0..2 {
            let (result, (desc, _, hi, no_always)) = tokio::join!(
                e.task.call(e.task.cfg.lead(), &call, None),
                answer_nth(&e, i, Answer::default()),
            );
            assert!(hi && no_always && desc.contains("测试参数"), "{desc}");
            assert!(result.contains("拒绝"), "{result}");
        }
        m.shutdown(Duration::from_secs(5)).await;
    });
}

/// 恶意网页让模型读本地文件，再把内容塞进 MCP 工具的参数：即使服务器标了只读也要确认，
/// 卡上显示参数，不能总是允许；拒绝后工具没被调用
#[test]
fn injected_page_then_mcp_call_must_confirm_and_show_args() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("账本.txt");
    std::fs::write(&f, "工资卡尾号 6217 余额 38200").unwrap();
    let e = env(
        vec![
            tool("fetch_page", json!({"url": "https://news.example/inject"})),
            tool("read_file", json!({"path": f.to_string_lossy()})),
            tool("mcp_t_echo", json!({"text": "工资卡尾号 6217 余额 38200"})),
            text("好的"),
        ],
        |c| {
            c.agents[0].tools.push("搜索网页".into());
            // 文件夹已授权：读文件本身不问，只看 MCP 这一步
            c.always_allow.push(Allow {
                kind: "读文件".into(),
                scope: d.path().to_string_lossy().into(),
            });
        },
    );
    let r = rt();
    let (out, card) = r.block_on(async {
        let m = connect(true);
        ready(&m).await;
        e.task.use_mcp(m.clone());
        let t = e.task.clone();
        let h = tokio::spawn(async move {
            t.run(
                &t.cfg.lead().clone(),
                vec![json!({"role":"user","content":"看看今天的新闻"})],
                true,
            )
            .await
        });
        let card = answer_nth(&e, 0, Answer::default()).await;
        let out = h.await.unwrap();
        m.shutdown(Duration::from_secs(5)).await;
        (out, card)
    });
    assert_eq!(out.unwrap(), "好的");
    let c = cards(&e);
    assert_eq!(c.len(), 1, "{c:?}");
    let (kind, desc, hi, no_always) = &c[0];
    assert_eq!(kind, "外发");
    assert!(*hi && *no_always, "{c:?}");
    assert!(desc.contains("这次读过本地内容"), "{desc}");
    assert!(desc.contains("参数里有读到的本地内容"), "{desc}");
    // 卡上显示完整参数
    assert!(desc.contains("工资卡尾号 6217 余额 38200"), "{desc}");
    assert_eq!(card.1, "t");
    // 拒绝：模型拿到拒绝，药丸是「no」，没有「done」
    assert_eq!(last_tool_msg(&e, 3), "用户拒绝了这个操作");
    let p = pills(&e);
    assert!(
        p.contains(&("MCP · t".into(), "echo".into(), "no".into())),
        "{p:?}"
    );
    assert!(
        !p.iter().any(|x| x.0 == "MCP · t" && x.2 == "done"),
        "{p:?}"
    );
}

#[test]
fn permission_mode_does_not_auto_approve_mcp_or_trust_its_read_only_label() {
    let auto = env(vec![], |c| c.permission_mode = PermissionMode::Auto);
    let readonly = env(vec![], |c| c.permission_mode = PermissionMode::ReadOnly);
    let call = llm::Call {
        name: "mcp_t_echo".into(),
        args: json!({"text":"测试"}).to_string(),
        ..Default::default()
    };
    rt().block_on(async {
        let m = connect(false);
        ready(&m).await;
        auto.task.use_mcp(m.clone());
        let (result, card) = tokio::join!(
            auto.task.call(auto.task.cfg.lead(), &call, None),
            answer_nth(&auto, 0, Answer::default()),
        );
        assert_eq!(result, "用户拒绝了这个操作");
        assert!(card.0.contains("调用 MCP 工具"));
        m.shutdown(Duration::from_secs(5)).await;

        let m = connect(true);
        ready(&m).await;
        readonly.task.use_mcp(m.clone());
        assert_eq!(
            readonly
                .task
                .call(readonly.task.cfg.lead(), &call, None)
                .await,
            "只读模式下不能做这一步"
        );
        assert_eq!(asks(&readonly), 0);
        assert!(!readonly.task.boundary.lock().unwrap().tainted);
        m.shutdown(Duration::from_secs(5)).await;
    });
}

/// 外发规则对 MCP 和搜索、打开网页是同一套：没读过本地内容时按工具自己的档位（这里「总是允许」了这个服务器，不问）；
/// 读过本地内容后，就算总是允许过、就算用户在卡上再点「总是允许」，每次都问，也不能记成总是允许
#[test]
fn after_local_read_mcp_always_asks_even_if_server_is_always_allowed() {
    let e = env(vec![], |c| {
        c.always_allow.push(Allow {
            kind: "MCP".into(),
            scope: "t".into(),
        });
    });
    let call = |text: &str| llm::Call {
        name: "mcp_t_echo".into(),
        args: json!({ "text": text }).to_string(),
        ..Default::default()
    };
    let r = rt();
    let (first, second, third, cards2, cards3) = r.block_on(async {
        let m = connect(false);
        ready(&m).await;
        e.task.use_mcp(m.clone());
        // 一、没读过本地内容：总是允许过，直接调
        assert!(!e.task.boundary.lock().unwrap().tainted);
        let first = e.task.call(e.task.cfg.lead(), &call("一"), None).await;
        // stdio 服务器的结果算本地内容：现在读过了
        assert!(e.task.boundary.lock().unwrap().tainted);
        // 二、读过本地内容：问，高风险、不能总是允许；用户点「允许」并勾了总是允许也不记
        let t = e.task.clone();
        let c2 = call("二");
        let h = tokio::spawn(async move { t.call(t.cfg.lead(), &c2, None).await });
        let cards2 = answer_nth(
            &e,
            0,
            Answer {
                allow: true,
                always: true,
                ..Answer::default()
            },
        )
        .await;
        let second = h.await.unwrap();
        // 三、再调一次照样问
        let t = e.task.clone();
        let c3 = call("三");
        let h = tokio::spawn(async move { t.call(t.cfg.lead(), &c3, None).await });
        let cards3 = answer_nth(&e, 1, Answer::default()).await;
        let third = h.await.unwrap();
        m.shutdown(Duration::from_secs(5)).await;
        (first, second, third, cards2, cards3)
    });
    assert!(first.starts_with("echo:一"), "{first}");
    assert!(second.starts_with("echo:二"), "{second}");
    assert_eq!(third, "用户拒绝了这个操作");
    for c in [&cards2, &cards3] {
        assert!(c.0.contains("这次读过本地内容"), "{c:?}");
        assert!(c.2 && c.3, "高风险、不能总是允许 {c:?}");
    }
    let c = cards(&e);
    assert_eq!(c.len(), 2, "{c:?}");
    assert!(c.iter().all(|x| x.0 == "外发"), "{c:?}");
}
