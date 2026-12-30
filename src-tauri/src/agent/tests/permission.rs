use super::*;

fn call(name: &str, args: Value) -> llm::Call {
    llm::Call {
        name: name.into(),
        args: args.to_string(),
        ..Default::default()
    }
}

#[test]
fn read_only_allows_reads_and_blocks_unoffered_writes_in_both_agents() {
    let d = tempfile::tempdir().unwrap();
    let dir = guard::canon(d.path()).unwrap();
    let path = dir.join("report.txt");
    std::fs::write(&path, "原文").unwrap();
    let write = tool("write_file", json!({"path":path,"content":"改写"}));
    let e = env(
        vec![
            tool("read_file", json!({"path":path})),
            write.clone(),
            tool("delegate", json!({"agent":"审查员","task":"看报告"})),
            write,
            text("子任务完成"),
            text("完成"),
        ],
        |c| {
            c.permission_mode = PermissionMode::ReadOnly;
            c.auto_write_dir = Some(dir.clone());
            c.always_allow.extend([
                Allow {
                    kind: "读文件".into(),
                    scope: dir.to_string_lossy().into_owned(),
                },
                Allow {
                    kind: "写入".into(),
                    scope: folder(path.to_str().unwrap()),
                },
            ]);
            c.upsert_agent(Agent {
                name: "审查员".into(),
                tools: vec!["读文件".into(), "写文件".into()],
                ..Agent::default()
            })
            .unwrap();
        },
    );
    let out = rt().block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            e.task.run(e.task.cfg.lead(), vec![], true),
        )
        .await
        .expect("只读任务不应等待写入确认")
    });
    assert_eq!(out.unwrap(), "完成");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "原文");
    assert_eq!(asks(&e), 0);
    let got = e.got.lock().unwrap();
    for (i, expected) in [
        (1, "原文"),
        (2, "只读模式下不能做这一步"),
        (4, "只读模式下不能做这一步"),
    ] {
        let last = got[i]["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(last["content"], expected);
    }
    for request in [&got[0], &got[3]] {
        let tools = request["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["function"]["name"] == "read_file"));
        assert!(!tools.iter().any(|t| t["function"]["name"] == "write_file"));
    }
}

#[test]
fn automatic_mode_only_waives_approval_for_scoped_ordinary_writes() {
    let d = tempfile::tempdir().unwrap();
    let dir = guard::canon(d.path()).unwrap();
    let project = dir.join("project");
    let outside = dir.join("project-other");
    for folder in [&project, &outside] {
        std::fs::create_dir(folder).unwrap();
    }
    let file = project.join("report.txt");
    let sensitive = project.join(".env.sample");
    let outside = outside.join("report.txt");
    std::fs::write(&file, "原文").unwrap();
    std::fs::write(&outside, "保留").unwrap();
    let e = env(vec![], |c| {
        c.permission_mode = PermissionMode::Auto;
        c.auto_write_dir = guard::auto_write_dir(&project, &[]);
        assert!(c.auto_write_dir.is_some());
        c.agents[0].tools.extend(["删除".into(), "浏览器".into()]);
    });
    let write = |path: &Path| call("write_file", json!({"path":path,"content":"周报"}));
    rt().block_on(async {
        let lead = e.task.cfg.lead();
        let out = tokio::time::timeout(
            Duration::from_secs(1),
            e.task.call(lead, &write(&file), None),
        )
        .await
        .expect("范围内的普通写入不应等待确认");
        assert!(out.starts_with("已写入"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "周报");
        assert_eq!(asks(&e), 0);
        assert!(e.fake.remembered.lock().unwrap().is_empty());
        assert!(e.events.lock().unwrap().iter().any(|ev| matches!(
            ev,
            ChatEvent::Change { change } if change.backup.is_some()
        )));

        let calls = [
            (write(&outside), "写入", false, false),
            (write(&sensitive), "写入", true, true),
            (
                call("delete_file", json!({"path":file})),
                "删除",
                true,
                false,
            ),
            (
                call("read_file", json!({"path":outside})),
                "读取文件",
                false,
                false,
            ),
        ];
        for (i, (call, kind, high, no_always)) in calls.into_iter().enumerate() {
            let (out, card) = tokio::join!(
                e.task.call(lead, &call, None),
                answer_nth(&e, i, Answer::default()),
            );
            assert_eq!(out, "用户拒绝了这个操作");
            assert!(card.0.contains(kind));
            assert_eq!((card.2, card.3), (high, no_always));
        }
        e.task.boundary.lock().unwrap().taint("仅本机内容");
        let open = call("open_url", json!({"url":"https://example.invalid/report"}));
        let (_, card) = tokio::join!(
            e.task.call(lead, &open, None),
            answer_nth(&e, 4, Answer::default()),
        );
        assert!(card.2 && card.3);
        assert!(e.fake.opened.lock().unwrap().is_empty());
    });
    assert!(!sensitive.exists());
    assert_eq!(std::fs::read_to_string(outside).unwrap(), "保留");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "周报");
}
