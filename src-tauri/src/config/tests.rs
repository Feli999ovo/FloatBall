use super::*;

fn model(name: &str) -> Model {
    Model {
        model: name.into(),
        ..Model::default()
    }
}

#[test]
fn default_orb_matches_prototype_and_preserves_saved_sizes() {
    let fresh: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(fresh.orb_size, 96);
    assert_eq!(crate::small_side(fresh.orb_size), 120.0);
    for size in [56, 60, 72, 84, 88, 96] {
        let saved: Config = serde_json::from_value(serde_json::json!({"orb_size": size})).unwrap();
        assert_eq!(saved.orb_size, size);
    }
}

#[test]
fn hover_normalizes() {
    let h = Hover {
        on: true,
        delay: 9,
        order: vec![
            HoverItem {
                id: "hist".into(),
                show: true,
            },
            HoverItem {
                id: "zzz".into(),
                show: true,
            },
            HoverItem {
                id: "hist".into(),
                show: false,
            },
        ],
    }
    .normalized();
    assert_eq!(
        h.order.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
        ["hist", "shot", "win", "voice", "new", "skills", "cron", "tasks"]
    );
    assert_eq!(h.order.iter().filter(|o| o.show).count(), 1);
    assert_eq!(h.delay, 100);
}

#[test]
fn idle_sleep_defaults_to_one_minute_and_keeps_explicit_preferences() {
    assert_eq!(Config::default().idle_ms, 60_000);
    let old: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(old.idle_ms, 60_000);
    for ms in [0, 60_000, 600_000] {
        let cfg: Config = serde_json::from_value(serde_json::json!({ "idle_ms": ms })).unwrap();
        assert_eq!(cfg.idle_ms, ms);
    }
}

#[test]
fn hover_defaults_match_prototype_and_keep_saved_choices() {
    let defaults = parse_config(br#"{}"#).unwrap().hover;
    assert!(defaults.on);
    assert_eq!(defaults.delay, 350);
    assert_eq!(
        defaults
            .order
            .iter()
            .map(|o| (o.id.as_str(), o.show))
            .collect::<Vec<_>>(),
        [
            ("shot", true),
            ("win", true),
            ("voice", true),
            ("new", true),
            ("hist", false),
            ("skills", false),
            ("cron", false),
            ("tasks", false),
        ]
    );
    let saved = parse_config(
        br#"{"hover":{"on":false,"delay":600,"order":[{"id":"tasks","show":true},
            {"id":"new","show":false},{"id":"shot","show":true},{"id":"hist","show":true}]}}"#,
    )
    .unwrap()
    .hover;
    assert!(!saved.on);
    assert_eq!(saved.delay, 600);
    assert_eq!(
        saved
            .order
            .iter()
            .map(|o| (o.id.as_str(), o.show))
            .collect::<Vec<_>>(),
        [
            ("tasks", true),
            ("new", false),
            ("shot", true),
            ("hist", true),
            ("win", false),
            ("voice", false),
            ("skills", false),
            ("cron", false),
        ]
    );
}

#[test]
fn roundtrip_and_defaults() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(Config::load(d.path()), Config::default());
    let mut c = Config::default();
    c.upsert(model("deepseek-chat")).unwrap();
    c.position = Some((10.0, 20.0));
    c.calm = true;
    c.idle_ms = 0;
    c.hover.order.swap(0, 2);
    c.hover.order[1].show = false;
    c.save(d.path()).unwrap();
    assert_eq!(Config::load(d.path()), c);
}

#[test]
fn config_update_serializes_independent_writers() {
    use std::sync::{Barrier, Mutex};

    let d = tempfile::tempdir().unwrap();
    let legacy = d.path().join("config.json.tmp");
    fs::write(&legacy, b"untouched").unwrap();
    let cfg = Mutex::new(Config::default());
    let start = Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            start.wait();
            for i in 1..=16 {
                update_locked(&cfg, d.path(), |next| {
                    assert!(cfg.try_lock().is_err());
                    next.position = Some((i as f64, 20.0));
                    Ok(())
                })
                .unwrap();
            }
        });
        scope.spawn(|| {
            start.wait();
            for i in 1..=16 {
                let id = update_locked(&cfg, d.path(), |next| {
                    next.upsert(model(&format!("model-{i}"))).map(|(id, _)| id)
                })
                .unwrap();
                assert_eq!(id, i);
            }
        });
    });
    let saved = cfg.into_inner().unwrap();
    assert_eq!(saved.position, Some((16.0, 20.0)));
    assert_eq!(saved.models.len(), 16);
    assert_eq!(Config::load(d.path()), saved);
    assert_eq!(fs::read(legacy).unwrap(), b"untouched");
}

#[test]
fn config_update_discards_failed_validation_and_failed_replace() {
    let d = tempfile::tempdir().unwrap();
    let cfg = std::sync::Mutex::new(Config::default());
    let path = Config::path(d.path());
    let error = update_locked(&cfg, d.path(), |next| {
        next.memory_ask = true;
        next.upsert(Model::default())
    })
    .unwrap_err();
    assert!(error.contains("模型名"));
    assert!(!path.exists());
    assert_eq!(*cfg.lock().unwrap(), Config::default());

    // 目录占住目标，写临时文件能成功但改名必定失败；不能遗留临时文件或修改内存。
    fs::create_dir(&path).unwrap();
    let result = update_locked(&cfg, d.path(), |next| {
        next.position = Some((10.0, 20.0));
        Ok(())
    });
    assert!(result.is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    assert_eq!(*cfg.lock().unwrap(), Config::default());
}

#[test]
fn voice_normalizes() {
    let v = Voice {
        lang: "fr".into(),
        after: "x".into(),
        tts: true,
        model: 3,
        stt: "  ".into(),
        engine: "x".into(),
    }
    .normalized();
    assert_eq!(
        v,
        Voice {
            lang: "auto".into(),
            after: "send".into(),
            tts: true,
            model: 3,
            stt: "whisper-1".into(),
            engine: "system".into()
        }
    );
    assert_eq!(
        Voice {
            engine: "provider".into(),
            ..Voice::default()
        }
        .normalized()
        .engine,
        "provider"
    );
    // 默认用系统自带识别
    assert_eq!(Voice::default().engine, "system");
    let v = Voice {
        lang: "yue".into(),
        after: "box".into(),
        stt: " whisper-large-v3 ".into(),
        ..Voice::default()
    }
    .normalized();
    assert_eq!(
        (v.lang.as_str(), v.after.as_str(), v.stt.as_str()),
        ("yue", "box", "whisper-large-v3")
    );
    // 旧配置里没有 voice、talk_shortcut：用默认值
    let c: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(c.voice, Voice::default());
    assert_eq!(c.talk_shortcut, TALK_RALT);
}

#[test]
fn voice_deleted_target_stays_invalid_after_reload_and_slot_reuse() {
    use crate::commands::voice::transcription_model;

    let mut c = Config::default();
    let a = c.upsert(model("a")).unwrap().0;
    let b = c.upsert(model("b")).unwrap().0;
    c.voice.engine = "provider".into();
    c.voice.model = b;
    assert_eq!(transcription_model(&c).unwrap().unwrap().id, b);

    c.remove(b);
    assert_eq!(c.default_model, a);
    assert_ne!(c.voice.model, 0);
    assert!(transcription_model(&c).unwrap_err().contains("重新选择"));
    let mut c = parse_config(&serde_json::to_vec(&c).unwrap()).unwrap();
    let replacement = c.upsert(model("c")).unwrap().0;
    assert_eq!(replacement, b);
    assert_ne!(c.voice.model, replacement);
    assert!(transcription_model(&c).unwrap_err().contains("重新选择"));

    c.voice.model = 0;
    assert_eq!(transcription_model(&c).unwrap().unwrap().id, a);
    c.voice.model = replacement;
    assert_eq!(transcription_model(&c).unwrap().unwrap().model, "c");
}

#[test]
fn voice_system_ignores_deleted_target_but_provider_requires_reselection() {
    use crate::commands::voice::transcription_model;

    let mut c = Config::default();
    let id = c.upsert(model("a")).unwrap().0;
    c.voice.model = id;
    c.remove(id);
    assert_eq!(transcription_model(&c), Ok(None));
    assert_eq!(c.upsert(model("b")).unwrap().0, id);
    assert_eq!(transcription_model(&c), Ok(None));
    c.voice.engine = "provider".into();
    assert!(transcription_model(&c).unwrap_err().contains("重新选择"));
}

#[test]
fn voice_legacy_missing_target_is_not_claimed_by_new_models() {
    use crate::commands::voice::transcription_model;

    let mut c = parse_config(br#"{"voice":{"engine":"provider","model":2}}"#).unwrap();
    assert!(transcription_model(&c).unwrap_err().contains("重新选择"));
    c.upsert(model("a")).unwrap();
    assert!(transcription_model(&c).unwrap_err().contains("重新选择"));
    assert_eq!(c.upsert(model("b")).unwrap().0, 2);
    assert!(transcription_model(&c).unwrap_err().contains("重新选择"));
}

#[test]
fn voice_default_follows_default_and_other_deletions_keep_explicit_target() {
    use crate::commands::voice::{transcription_model, VOICE_NO_PROVIDER};

    let mut c = parse_config(br#"{"voice":{"engine":"provider"}}"#).unwrap();
    assert_eq!(transcription_model(&c), Err(VOICE_NO_PROVIDER));
    let a = c.upsert(model("a")).unwrap().0;
    let b = c.upsert(model("b")).unwrap().0;
    c.default_model = b;
    assert_eq!(transcription_model(&c).unwrap().unwrap().id, b);
    c.remove(b);
    assert_eq!(c.voice.model, 0);
    assert_eq!(transcription_model(&c).unwrap().unwrap().id, a);
    c.default_model = b; // 旧配置默认编号不存在时，仍用第一个模型。
    assert_eq!(transcription_model(&c).unwrap().unwrap().id, a);
    c.voice.model = a;
    c.upsert(model("c")).unwrap();
    c.remove(b);
    assert_eq!(c.voice.model, a);
    assert_eq!(transcription_model(&c).unwrap().unwrap().id, a);
}

#[test]
fn sel_normalizes_and_matches_apps() {
    let s = Sel {
        on: true,
        mode: "x".into(),
        tr: "fr".into(),
        apps: vec![
            " 1Password ".into(),
            "1password".into(),
            "".into(),
            "Windows Terminal".into(),
        ],
        order: vec![
            HoverItem {
                id: "copy".into(),
                show: true,
            },
            HoverItem {
                id: "bad".into(),
                show: true,
            },
            HoverItem {
                id: "copy".into(),
                show: false,
            },
        ],
    }
    .normalized();
    assert_eq!((s.mode.as_str(), s.tr.as_str()), ("instant", "auto"));
    assert_eq!(s.apps, vec!["1Password", "Windows Terminal"]);
    assert_eq!(s.order.len(), 10);
    assert_eq!(
        (s.order[0].id.as_str(), s.order[0].show, s.order[1].show),
        ("copy", true, false)
    );
    assert!(s.excluded("1Password 8", "1Password.exe"));
    assert!(s.excluded("Terminal", "WindowsTerminal.exe"));
    assert!(!s.excluded("Microsoft Edge", "msedge.exe"));
    let d = Sel::default();
    assert_eq!(d.order.iter().filter(|o| o.show).count(), SEL_MAX);
    // 划词默认关（会动剪贴板，由用户自己打开）；新配置也一样
    assert!(!d.on);
    assert!(!Config::default().sel.on);
}

#[test]
fn legacy_handoff_without_hint_defaults_on() {
    let old = r#"{"handoff":{"tool":"codex","term":"powershell","dirs":["C:/work"],"save":false,"custom":"my-agent {file}"}}"#;
    let c: Config = serde_json::from_str(old).unwrap();
    assert!(c.handoff.hint);
    assert_eq!(
        (
            c.handoff.tool.as_str(),
            c.handoff.term.as_str(),
            c.handoff.custom.as_str()
        ),
        ("codex", "powershell", "my-agent {file}")
    );
    assert_eq!(c.handoff.dirs, vec!["C:/work"]);
    assert!(!c.handoff.save);
    let mut h = c.handoff;
    h.hint = false;
    let roundtrip: Handoff = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
    assert_eq!(roundtrip, h);
    assert!(!roundtrip.hint);
}

#[test]
fn old_config_without_memory_ask_defaults_off() {
    let old = r#"{"agents":[{"id":"lead","name":"主控"}],"pause_away":true}"#;
    let c: Config = serde_json::from_str(old).unwrap();
    assert!(!c.memory_ask);
}

#[test]
fn old_config_uses_default_exchange_rate() {
    let c: Config = serde_json::from_str(r#"{"capture_shortcut":"Alt+S"}"#).unwrap();
    assert_eq!(c.usd_cny, 7.2);
    let c: Config = serde_json::from_str(r#"{"usd_cny":8.4}"#).unwrap();
    assert_eq!(c.usd_cny, 8.4);
}

#[test]
fn old_config_without_skills_loads_empty_lists() {
    let c: Config = serde_json::from_str(
        r#"{"agents":[{"id":"lead","name":"主控"},{"id":"research","name":"研究员"}]}"#,
    )
    .unwrap();
    assert!(c.skills.is_empty());
    assert!(c.agents.iter().all(|a| a.skills.is_empty()));
}

#[test]
fn skill_limit_assignment_and_deletion() {
    let mut c = Config::default();
    let skill = Skill {
        id: String::new(),
        name: "核对出处".into(),
        when: "查资料时".into(),
        steps: "先找原文".into(),
        ..Default::default()
    };
    for _ in 0..MAX_SKILLS {
        c.save_skill(skill.clone()).unwrap();
    }
    assert!(c.save_skill(skill).is_err());
    let id = c.skills[0].id.clone();
    let mut researcher = c.agents[1].clone();
    researcher.skills = vec![id.clone(), id.clone(), "missing".into()];
    c.upsert_agent(researcher).unwrap();
    assert_eq!(c.agents[1].skills, std::slice::from_ref(&id));
    let prompt = c.agent_prompt(&c.agents[1]);
    assert!(
        prompt.ends_with("你会的技能（需要时调用 read_skill 读完整步骤）：\n- 核对出处：查资料时")
    );
    assert!(!prompt.contains("先找原文"));
    // 新建的技能默认所有 Agent 都会
    assert!(c.lead().skills.contains(&id));
    c.agents[0].skills.clear();
    assert_eq!(c.agent_prompt(c.lead()), c.lead().prompt);
    c.remove_skill(&id);
    assert!(c.agents[1].skills.is_empty());
    assert_eq!(c.agent_prompt(&c.agents[1]), c.agents[1].prompt);
}

#[test]
fn skill_library_fields_agents_and_usage() {
    // 旧配置里的技能（只有名字、说明、步骤）读进来默认启用
    let c: Config = serde_json::from_str(
        r#"{"agents":[{"id":"lead","name":"主控"}],"skills":[{"id":"sk1","name":"a","when":"","steps":"b"}]}"#,
    )
    .unwrap();
    assert!(c.skills[0].on);
    let mut c = Config::default();
    let id = c
        .save_skill(Skill {
            name: "周报写法".into(),
            steps: "## 流程".into(),
            src: "imp".into(),
            tools: vec![
                "读文件".into(),
                "运行脚本".into(),
                "读文件".into(),
                "乱写".into(),
            ],
            files: vec![
                SkillFile {
                    key: "f1/模板.md".into(),
                    name: "模板.md".into(),
                    kind: "tpl".into(),
                    size: 3,
                },
                SkillFile {
                    key: "../x".into(),
                    name: "x".into(),
                    kind: "ex".into(),
                    size: 1,
                },
                SkillFile {
                    key: "f2/a/b".into(),
                    name: "b".into(),
                    kind: "ex".into(),
                    size: 1,
                },
            ],
            uses: 9,
            ..Default::default()
        })
        .unwrap();
    let s = c.skills.iter().find(|s| s.id == id).unwrap().clone();
    assert_eq!(s.tools, ["读文件", "运行脚本"]);
    assert_eq!(s.files.len(), 1);
    assert_eq!((s.uses, s.src.as_str()), (0, "imp"));
    assert!(c.agents.iter().all(|a| a.skills.contains(&id)));
    // 谁能用：只留研究员；一个都不留不行
    let res = c.agents[1].id.clone();
    c.set_skill_agents(&id, std::slice::from_ref(&res)).unwrap();
    assert!(!c.lead().skills.contains(&id) && c.agents[1].skills.contains(&id));
    assert!(c.set_skill_agents(&id, &[]).is_err());
    // 用过一次；保存不会把次数、来源改回界面传来的
    assert!(c.skill_used(&id, 1000));
    c.save_skill(Skill {
        uses: 0,
        src: "mine".into(),
        on: false,
        ..s.clone()
    })
    .unwrap();
    let s2 = c.skills.iter().find(|s| s.id == id).unwrap();
    assert_eq!(
        (s2.uses, s2.last, s2.src.as_str(), s2.on),
        (1, Some(1000), "imp", false)
    );
    // 停用的技能不出现在 Agent 的提示词里
    assert!(c.assigned_skills(&c.agents[1]).next().is_none());
    assert!(!skill_file_key_ok("a/.."));
    assert!(skill_file_key_ok("3f2a/周报模板.md"));
}

#[test]
fn new_capture_shortcuts_have_defaults() {
    let d = tempfile::tempdir().unwrap();
    let c = Config::load(d.path());
    assert_eq!(
        (
            c.win_shortcut.as_str(),
            c.share_shortcut.as_str(),
            c.feed_shortcut.as_str()
        ),
        ("Alt+W", "Alt+Shift+S", "Alt+C")
    );
    fs::write(Config::path(d.path()), r#"{"capture_shortcut":"Alt+S"}"#).unwrap();
    let c = Config::load(d.path());
    assert_eq!(
        (
            c.win_shortcut.as_str(),
            c.share_shortcut.as_str(),
            c.feed_shortcut.as_str()
        ),
        ("Alt+W", "Alt+Shift+S", "Alt+C")
    );
}

#[test]
fn feed_shortcut_only_clears_missing_default_on_conflict() {
    let d = tempfile::tempdir().unwrap();
    let path = Config::path(d.path());
    fs::write(&path, r#"{"win_shortcut":"Alt+C"}"#).unwrap();
    let c = Config::load(d.path());
    assert_eq!(c.win_shortcut, "Alt+C");
    assert!(c.feed_shortcut.is_empty());
    fs::write(&path, r#"{"win_shortcut":"Alt+C","feed_shortcut":"Alt+C"}"#).unwrap();
    assert_eq!(Config::load(d.path()).feed_shortcut, "Alt+C");
}

#[test]
fn capture_shortcut_upgrade_preserves_existing_bindings() {
    let d = tempfile::tempdir().unwrap();
    let path = Config::path(d.path());
    fs::write(&path, r#"{"capture_shortcut":"Alt+Shift+S"}"#).unwrap();
    let c = Config::load(d.path());
    assert_eq!(
        (
            c.capture_shortcut.as_str(),
            c.win_shortcut.as_str(),
            c.share_shortcut.as_str()
        ),
        ("Alt+Shift+S", "Alt+W", "")
    );
    let mut parsed = Vec::new();
    for (key, _) in c.shortcut_bindings() {
        if let Ok(key) = key.parse::<Shortcut>() {
            assert!(!parsed.contains(&key));
            parsed.push(key);
        }
    }
    fs::write(
        &path,
        r#"{"new_shortcut":"Alt+W","capture_shortcut":"Alt+S","share_shortcut":"Alt+S"}"#,
    )
    .unwrap();
    let c = Config::load(d.path());
    assert_eq!(
        (
            c.new_shortcut.as_str(),
            c.win_shortcut.as_str(),
            c.share_shortcut.as_str()
        ),
        ("Alt+W", "", "Alt+S")
    );
}

#[test]
fn shortcut_fallback_is_active_only_and_retries_primary_after_reload() {
    let primary: Shortcut = "Alt+Space".parse().unwrap();
    let fallback: Shortcut = "Alt+J".parse().unwrap();
    let capture: Shortcut = "Alt+S".parse().unwrap();
    let share: Shortcut = "Alt+Shift+S".parse().unwrap();
    let d = tempfile::tempdir().unwrap();
    let config = Config::load(d.path());
    let plan = config.shortcut_plan().unwrap();
    let mut attempts = vec![];
    let result = activate_shortcuts(&plan, |key| {
        attempts.push(key);
        if key == primary {
            Err("occupied".into())
        } else {
            Ok(())
        }
    });
    assert_eq!(attempts[..2], [primary, fallback]);
    assert!(result.toggle_fallback);
    assert!(result.warning.is_none());
    assert!(result.active.contains(&(fallback, "toggle")));
    assert!(!result.active.contains(&(primary, "toggle")));
    assert!(result.active.contains(&(capture, "capture")));
    assert!(result.active.contains(&(share, "share")));

    config.save(d.path()).unwrap();
    let reloaded = Config::load(d.path());
    assert_eq!(reloaded.shortcut, "Alt+Space");
    let available = activate_shortcuts(&reloaded.shortcut_plan().unwrap(), |_| Ok(()));
    assert!(available.active.contains(&(primary, "toggle")));
    assert!(!available.toggle_fallback);
}

#[test]
fn shortcut_fallback_does_not_steal_bindings_or_replace_custom_toggle() {
    let primary: Shortcut = "Alt+Space".parse().unwrap();
    let fallback: Shortcut = "Alt+J".parse().unwrap();
    let custom: Shortcut = "Control+K".parse().unwrap();
    let assigned = Config {
        new_shortcut: "Alt+J".into(),
        ..Config::default()
    };
    let mut attempts = vec![];
    let result = activate_shortcuts(&assigned.shortcut_plan().unwrap(), |key| {
        attempts.push(key);
        if key == primary {
            Err("occupied".into())
        } else {
            Ok(())
        }
    });
    assert_eq!(attempts.iter().filter(|&&key| key == fallback).count(), 1);
    assert!(!result.toggle_fallback);
    assert!(result.active.contains(&(fallback, "new_chat")));
    assert!(result.warning.unwrap().contains("Alt+J 已分给其他操作"));

    let custom_config = Config {
        shortcut: "Control+K".into(),
        ..Config::default()
    };
    let mut attempts = vec![];
    let result = activate_shortcuts(&custom_config.shortcut_plan().unwrap(), |key| {
        attempts.push(key);
        if key == custom {
            Err("occupied".into())
        } else {
            Ok(())
        }
    });
    assert!(attempts.contains(&custom));
    assert!(!attempts.contains(&fallback));
    assert!(!result.active.iter().any(|&(_, action)| action == "toggle"));
    assert!(result.warning.is_some());

    let plan = Config::default().shortcut_plan().unwrap();
    let result = activate_shortcuts(&plan, |key| {
        if [primary, fallback].contains(&key) {
            Err("occupied".into())
        } else {
            Ok(())
        }
    });
    assert!(!result.active.iter().any(|&(_, action)| action == "toggle"));
    assert!(result.active.iter().any(|&(_, action)| action == "capture"));
    assert!(result.warning.unwrap().contains("Alt+J 也被占用"));
}

#[test]
fn shortcut_notice_is_once_without_rewriting_legacy_bindings() {
    let d = tempfile::tempdir().unwrap();
    let path = Config::path(d.path());
    for legacy in [
        r#"{"shortcut":"Alt+S","share_shortcut":""}"#,
        r#"{"version":3,"shortcut":"Alt+S","share_shortcut":""}"#,
    ] {
        fs::write(&path, legacy).unwrap();
        let c = Config::load(d.path());
        assert_eq!(c.shortcut, "Alt+S");
        assert!(c.capture_shortcut.is_empty());
        assert!(c.share_shortcut.is_empty());
        assert!(c.shortcut_plan().is_ok());
        assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
    }
    let original = fs::read(&path).unwrap();
    assert!(mark_shortcut_notice(d.path()));
    assert!(!mark_shortcut_notice(d.path()));
    assert_eq!(fs::read(&path).unwrap(), original);

    let c = Config::load(d.path());
    c.save(d.path()).unwrap();
    assert_eq!(Config::load(d.path()), c);
    assert!(!mark_shortcut_notice(d.path()));
}

#[test]
fn reads_single_model_config_from_early_versions() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        Config::path(d.path()),
        r#"{"model":"x","base_url":"http://localhost:11434/v1","allow_no_key":true,"shortcut":"Alt+K","position":[3.0,4.0]}"#,
    )
    .unwrap();
    let c = Config::load(d.path());
    assert_eq!(c.shortcut, "Alt+K");
    assert_eq!(
        (
            c.capture_shortcut.as_str(),
            c.new_shortcut.as_str(),
            c.tasks_shortcut.as_str()
        ),
        ("Alt+S", "Alt+N", "Alt+T")
    );
    assert_eq!(c.position, Some((3.0, 4.0)));
    let m = c.current().unwrap();
    assert_eq!(
        (
            m.id,
            m.model.as_str(),
            m.base_url.as_str(),
            m.no_key,
            m.vision
        ),
        (1, "x", "http://localhost:11434/v1", true, true)
    );
}

#[test]
fn model_library_add_edit_remove() {
    let mut c = Config::default();
    assert!(c.current().is_none());
    assert!(c.upsert(model("  ")).is_err());
    assert_eq!(c.upsert(model("a")).unwrap(), (1, true));
    assert_eq!(c.upsert(model("b")).unwrap(), (2, true));
    assert_eq!(c.current().unwrap().model, "a"); // 第一个自动成为默认
                                                 // 修改不换编号
    assert_eq!(
        c.upsert(Model {
            id: 2,
            ..model(" b2 ")
        })
        .unwrap(),
        (2, false)
    );
    assert_eq!(c.models[1].model, "b2");
    // 删掉默认的，默认换成剩下的；空出来的编号下次再用
    c.remove(1);
    assert_eq!(c.current().unwrap().id, 2);
    assert_eq!(c.upsert(model("c")).unwrap(), (1, true));
    c.remove(1);
    c.remove(2);
    assert!(c.current().is_none());
    // 放满以后不能再加
    for i in 0..MAX_MODELS {
        c.upsert(model(&format!("m{i}"))).unwrap();
    }
    assert!(c.upsert(model("more")).is_err());
    assert_eq!(key_user(1), "api_key");
    assert_eq!(key_user(MAX_MODELS), "api_key_32");
}

#[test]
fn agents_lead_migration_and_crud() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        Config::path(d.path()),
        r#"{"system_prompt":"只用中文","models":[]}"#,
    )
    .unwrap();
    let mut c = Config::load(d.path());
    assert_eq!(
        (
            c.agents.len(),
            c.lead().id.as_str(),
            c.lead().prompt.as_str()
        ),
        (4, LEAD, "只用中文")
    );
    // 第一次用：照原型给 4 个 Agent，研究员默认不带搜索网页
    let names: Vec<&str> = c.agents.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, vec!["主控", "研究员", "整理员", "写手"]);
    assert_eq!(c.agents[1].tools, vec!["读文件".to_string()]);
    c.save(d.path()).unwrap();
    let raw = std::fs::read_to_string(Config::path(d.path())).unwrap();
    assert!(!raw.contains("system_prompt"));
    assert_eq!(Config::load(d.path()), c);
    // 新建：名字截短、工具去重去掉不认识的、emoji 只留一个字
    let id = c
        .upsert_agent(Agent {
            name: " 审查员审查员审查员审查员审查员 ".into(),
            emoji: "ab".into(),
            tools: vec!["读文件".into(), "读文件".into(), "飞".into()],
            model: 9,
            ..Agent::default()
        })
        .unwrap();
    let a = c.agents.iter().find(|a| a.id == id).unwrap();
    assert_eq!(
        (
            a.name.chars().count(),
            a.emoji.as_str(),
            a.tools.len(),
            a.model
        ),
        (12, "b", 1, 0)
    );
    // 主控不能删，也不能去掉读文件
    assert!(c.remove_agent(LEAD).is_err());
    c.upsert_agent(Agent {
        tools: vec![],
        ..c.lead().clone()
    })
    .unwrap();
    assert_eq!(c.lead().tools, vec!["读文件".to_string()]);
    // 模型删了，用它的 Agent 改回跟随默认
    let m = c.upsert(model("x")).unwrap().0;
    let mut a = c.agents[1].clone();
    a.model = m;
    c.upsert_agent(a).unwrap();
    assert_eq!(c.model_for(&c.agents[1]).unwrap().id, m);
    c.remove(m);
    assert_eq!(c.agents[1].model, 0);
    c.remove_agent(&id).unwrap();
    assert_eq!(c.agents.len(), 4);
}

#[test]
fn pre_version_full_legacy_config_matches_existing_behavior() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        Config::path(d.path()),
        r##"{
            "model":"legacy-chat",
            "base_url":"http://localhost:11434/v1",
            "allow_no_key":true,
            "vision":false,
            "shortcut":"Alt+W",
            "capture_shortcut":"Alt+Shift+S",
            "new_shortcut":"Alt+C",
            "tasks_shortcut":"Alt+T",
            "position":[3.0,4.0],
            "orb_size":80,
            "glass":12,
            "eye":"#ABCDEF",
            "idle_ms":1234,
            "follow_system":true,
            "auto_dock":false,
            "calm":true,
            "screen":"last",
            "screen_slide":false,
            "catalog_auto":true,
            "usd_cny":8.4,
            "limits":{"tokens":1200,"steps":7,"parallel":2},
            "handoff":{"tool":"codex","term":"powershell","dirs":["C:/work"],"save":false,"custom":"run {file}"},
            "always_allow":[{"kind":"写入","scope":"C:/work"}],
            "pause_away":false,
            "skills":[{"id":"s1","name":"核对","when":"查资料时","steps":"找出处"}],
            "agents":[
                {"id":"lead","name":"主控","role":"拆解","prompt":"主控指令","tint":"#111111","emoji":"A","tools":["读文件"],"skills":["s1"],"model":1,"fallback":1,"auto":true},
                {"id":"agent-old","name":"旧 Agent","role":"整理","prompt":"整理指令","tint":"#222222","emoji":"B","tools":["读文件","写文件"],"skills":["s1"],"model":1,"fallback":0,"auto":false}
            ],
            "routines":[]
        }"##,
    )
    .unwrap();

    let c = Config::load(d.path());
    assert_eq!(c.models.len(), 1);
    assert_eq!(
        (
            c.models[0].id,
            c.models[0].model.as_str(),
            c.models[0].base_url.as_str(),
            c.models[0].no_key,
            c.models[0].vision
        ),
        (1, "legacy-chat", "http://localhost:11434/v1", true, false)
    );
    assert_eq!(c.default_model, 1);
    assert_eq!(c.position, Some((3.0, 4.0)));
    assert_eq!((c.orb_size, c.glass, c.eye.as_str()), (80, 12, "#ABCDEF"));
    assert_eq!(
        (c.idle_ms, c.follow_system, c.auto_dock, c.calm),
        (1234, true, false, true)
    );
    assert_eq!(
        (c.screen.as_str(), c.screen_slide, c.catalog_auto),
        ("last", false, true)
    );
    assert_eq!(c.usd_cny, 8.4);
    assert_eq!(
        (c.limits.tokens, c.limits.steps, c.limits.parallel),
        (1200, 7, 2)
    );
    assert!(c.handoff.hint);
    assert_eq!(c.handoff.dirs, vec!["C:/work"]);
    assert_eq!(c.always_allow[0].scope, "C:/work");
    assert!(!c.pause_away);
    assert_eq!(c.skills[0].id, "s1");
    assert_eq!(
        c.agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        vec!["lead", "agent-old"]
    );
    assert_eq!(c.agents[0].skills, vec!["s1"]);
    assert_eq!((c.agents[0].model, c.agents[0].fallback), (1, 1));
    assert_eq!(c.agents[1].skills, vec!["s1"]);
    assert_eq!(c.agents[1].model, 1);
    assert_eq!(
        (
            c.win_shortcut.as_str(),
            c.share_shortcut.as_str(),
            c.feed_shortcut.as_str()
        ),
        ("", "", "")
    );
    assert_eq!(c.voice, Voice::default());
    assert_eq!(c.talk_shortcut, TALK_RALT);
}

#[test]
fn permission_mode_defaults_on_missing_or_unknown_config_and_round_trips() {
    for raw in [
        serde_json::from_str::<Value>("{}").unwrap(),
        serde_json::from_str::<Value>(r#"{"permission_mode":"future","memory_ask":true}"#).unwrap(),
        serde_json::from_str::<Value>(r#"{"permission_mode":false}"#).unwrap(),
    ] {
        let cfg: Config = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(cfg.permission_mode, PermissionMode::Ask);
        assert_eq!(cfg.memory_ask, raw["memory_ask"].as_bool().unwrap_or(false));
    }
    for (name, expected) in [
        ("read_only", PermissionMode::ReadOnly),
        ("ask", PermissionMode::Ask),
        ("auto", PermissionMode::Auto),
    ] {
        let cfg: Config =
            serde_json::from_value(serde_json::json!({ "permission_mode": name })).unwrap();
        assert_eq!(cfg.permission_mode, expected);
        assert_eq!(serde_json::to_value(cfg).unwrap()["permission_mode"], name);
    }
}

#[test]
fn save_writes_current_config_version() {
    let d = tempfile::tempdir().unwrap();
    Config::default().save(d.path()).unwrap();
    let raw: Value =
        serde_json::from_str(&std::fs::read_to_string(Config::path(d.path())).unwrap()).unwrap();
    assert_eq!(
        raw.get("version").and_then(Value::as_u64),
        Some(CONFIG_VERSION as u64)
    );
}

#[test]
fn migration_is_idempotent() {
    let raw: Value = serde_json::from_str(
        r#"{"model":"legacy-chat","system_prompt":"只用中文","agents":[{"id":"lead","name":"主控"}]}"#,
    )
    .unwrap();
    let once = migrate(raw);
    assert_eq!(
        once.get("version").and_then(Value::as_u64),
        Some(CONFIG_VERSION as u64)
    );
    assert_eq!(migrate(once.clone()), once);
}

#[test]
fn v1_config_gets_update_check_on_by_default() {
    let raw: Value = serde_json::from_str(
        r#"{"version":1,"models":[{"id":3,"model":"m","base_url":"http://x/v1"}],"default_model":3,"calm":true}"#,
    )
    .unwrap();
    let migrated = migrate(raw);
    assert_eq!(migrated["version"], CONFIG_VERSION);
    assert_eq!(migrated["update_check"], true);
    // 别的字段原样保留
    assert_eq!(migrated["calm"], true);
    assert_eq!(migrated["default_model"], 3);

    let d = tempfile::tempdir().unwrap();
    std::fs::write(Config::path(d.path()), r#"{"version":1,"calm":true}"#).unwrap();
    let c = Config::load(d.path());
    assert!(c.update_check);
    assert!(c.calm);
    assert_eq!(c.version, CONFIG_VERSION);
}

#[test]
fn v1_config_keeps_update_check_that_was_turned_off() {
    let raw: Value = serde_json::from_str(r#"{"version":1,"update_check":false}"#).unwrap();
    let migrated = migrate(raw);
    assert_eq!(migrated["update_check"], false);
    assert_eq!(migrated["version"], CONFIG_VERSION);
}

#[test]
fn unversioned_config_migrates_all_the_way_to_update_check() {
    let raw: Value = serde_json::from_str(r#"{"model":"legacy","shortcut":"Alt+K"}"#).unwrap();
    let migrated = migrate(raw);
    assert_eq!(migrated["version"], CONFIG_VERSION);
    assert_eq!(migrated["update_check"], true);
    assert_eq!(migrated["shortcut"], "Alt+K");
}

#[test]
fn update_check_survives_save_and_load() {
    let d = tempfile::tempdir().unwrap();
    let c = Config {
        update_check: false,
        ..Config::default()
    };
    c.save(d.path()).unwrap();
    let back = Config::load(d.path());
    assert!(!back.update_check);
}

#[test]
fn v2_config_gets_empty_mcp_list() {
    let raw: Value = serde_json::from_str(r#"{"version":2,"update_check":false}"#).unwrap();
    let migrated = migrate(raw);
    assert_eq!(migrated["version"], 3);
    assert_eq!(migrated["mcp"], serde_json::json!([]));
    assert_eq!(migrated["update_check"], false);
    // 手改过、已经带了 mcp 的 v2 文件：原样保留
    let raw: Value =
        serde_json::from_str(r#"{"version":2,"mcp":[{"name":"a","command":"x"}]}"#).unwrap();
    assert_eq!(migrate(raw)["mcp"][0]["name"], "a");
}

#[test]
fn mcp_servers_validate_rename_and_keep_secrets() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let mut c = Config::default();
    let s = |name: &str| McpServer {
        name: name.into(),
        command: "node".into(),
        args: vec![" server.js ".into(), "".into()],
        env: [("TOKEN".to_string(), "s3cret".to_string())].into(),
        ..McpServer::default()
    };
    c.upsert_mcp(s("notes"), None, dir).unwrap();
    assert_eq!(c.mcp[0].args, ["server.js"]);
    assert!(c
        .upsert_mcp(s("NOTES"), None, dir)
        .unwrap_err()
        .contains("已经有"));
    assert!(c
        .upsert_mcp(s("笔记"), None, dir)
        .unwrap_err()
        .contains("英文字母"));
    assert!(c.upsert_mcp(s(&"a".repeat(25)), None, dir).is_err());
    // 界面拿到的是去掉值的版本，原样发回来改名：值沿用
    let mut back = c.mcp[0].masked();
    assert_eq!(back.env["TOKEN"], "");
    back.name = "notes2".into();
    back.read_only = true;
    c.upsert_mcp(back, Some("notes"), dir).unwrap();
    assert_eq!(c.mcp.len(), 1);
    assert_eq!(c.mcp[0].name, "notes2");
    assert_eq!(c.mcp[0].unsealed().unwrap().env["TOKEN"], "s3cret");
    assert!(c.mcp[0].read_only);
    // http：地址要是 http(s)，stdio 的字段清掉
    let mut h = c.mcp[0].clone();
    h.transport = MCP_HTTP.into();
    h.url = "ftp://x".into();
    assert!(c.upsert_mcp(h.clone(), Some("notes2"), dir).is_err());
    h.url = " https://mcp.example.com/mcp ".into();
    let token = c.mcp[0].secret_entries();
    let stale = c.upsert_mcp(h, Some("notes2"), dir).unwrap();
    assert_eq!(c.mcp[0].url, "https://mcp.example.com/mcp");
    assert!(c.mcp[0].command.is_empty() && c.mcp[0].env.is_empty());
    // 换成 http 后环境变量没了：它的钥匙串条目交回去删
    assert_eq!(stale, token);
    forget_mcp_secrets(dir, &stale);
    c.remove_mcp("NOTES2");
    assert!(c.mcp.is_empty());
}

/// 环境变量和请求头的值存钥匙串（测试里是替身），config.json 里只有引用；
/// 界面发回空值沿用旧条目，改了值换新条目、旧的交回去删；删服务器交回它所有的条目
#[test]
fn mcp_secret_values_live_in_keyring_and_config_only_has_references() {
    let store = |u: &str| secret::fake::all().get(u).cloned();
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let mut c = Config::default();
    let s = McpServer {
        name: "kr".into(),
        transport: MCP_HTTP.into(),
        url: "https://mcp.example.com/mcp".into(),
        headers: [
            (
                "Authorization".to_string(),
                "Bearer sk-live-123".to_string(),
            ),
            ("X-Empty".to_string(), String::new()),
        ]
        .into(),
        ..McpServer::default()
    };
    assert!(c.upsert_mcp(s, None, dir).unwrap().is_empty());
    let saved = &c.mcp[0];
    let auth = saved.headers["Authorization"].clone();
    assert!(auth.starts_with("keyring:mcp-"), "{auth}");
    assert_eq!(saved.headers["X-Empty"], "", "空值不建条目");
    let entries = saved.secret_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(store(&entries[0]).as_deref(), Some("Bearer sk-live-123"));
    // 写进 config.json 的内容里没有明文
    let file = serde_json::to_string(&c).unwrap();
    assert!(
        !file.contains("sk-live-123") && file.contains(&auth),
        "{file}"
    );
    // 连接时换回真实的值
    let open = c.mcp[0].unsealed().unwrap();
    assert_eq!(open.headers["Authorization"], "Bearer sk-live-123");
    assert_eq!(open.headers["X-Empty"], "");

    // 界面发回空值（只改了别的）：沿用同一条，不交回任何条目
    let mut back = c.mcp[0].masked();
    back.read_only = true;
    assert!(c.upsert_mcp(back, Some("kr"), dir).unwrap().is_empty());
    assert_eq!(c.mcp[0].headers["Authorization"], auth);

    // 改了值：换新条目，旧的交回去删
    let mut back = c.mcp[0].masked();
    back.headers
        .insert("Authorization".into(), "Bearer sk-live-456".into());
    let stale = c.upsert_mcp(back, Some("kr"), dir).unwrap();
    assert_eq!(stale, entries);
    let new_ref = c.mcp[0].headers["Authorization"].clone();
    assert_ne!(new_ref, auth, "值变了引用也变，MCP 才会重连");
    assert_eq!(
        c.mcp[0].unsealed().unwrap().headers["Authorization"],
        "Bearer sk-live-456"
    );
    forget_mcp_secrets(dir, &stale);
    assert_eq!(store(&entries[0]), None);

    // 界面发来一个长得像引用、但不是这个服务器自己的值：当普通值存，不能借别人的条目
    let mut back = c.mcp[0].masked();
    back.headers
        .insert("X-Other".into(), format!("keyring:{}", entries[0]));
    c.upsert_mcp(back, Some("kr"), dir).unwrap();
    let other = c.mcp[0].headers["X-Other"].clone();
    assert_ne!(other, format!("keyring:{}", entries[0]));
    assert_eq!(
        c.mcp[0].unsealed().unwrap().headers["X-Other"],
        format!("keyring:{}", entries[0])
    );
    // 测试连接时表单里直接填引用不认（测试连接按引用取值，会借到别的条目）；存好的引用和普通值都可以
    let mut probe = c.mcp[0].masked();
    assert!(probe.reject_refs().is_ok());
    probe
        .headers
        .insert("X-Other".into(), format!("keyring:{}", entries[0]));
    let err = probe.reject_refs().unwrap_err();
    assert!(err.contains("请求头「X-Other」"), "{err}");

    // 钥匙串里的条目没了：连接时说清楚哪一项要重填
    let all = c.mcp[0].secret_entries();
    assert_eq!(all.len(), 2);
    let auth_entry = c.mcp[0].headers["Authorization"]
        .strip_prefix("keyring:")
        .unwrap()
        .to_string();
    let kept = store(&auth_entry).unwrap();
    secret::fake::all().remove(&auth_entry);
    let err = c.mcp[0].unsealed().unwrap_err();
    assert!(err.contains("请求头「Authorization」"), "{err}");
    secret::fake::all().insert(auth_entry, kept);

    // 删服务器：交回它所有的条目
    let gone = c.remove_mcp("KR");
    assert_eq!(gone, all);
    forget_mcp_secrets(dir, &gone);
    assert!(gone.iter().all(|u| store(u).is_none()));
}

#[test]
fn mcp_secret_ledger_lists_every_entry_until_it_is_deleted() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let mut c = Config::default();
    let s = McpServer {
        name: "ledger".into(),
        transport: MCP_HTTP.into(),
        url: "https://mcp.example.com/mcp".into(),
        headers: [
            ("Authorization".to_string(), "Bearer a".to_string()),
            ("X-Team".to_string(), "t1".to_string()),
        ]
        .into(),
        ..McpServer::default()
    };
    c.upsert_mcp(s, None, dir).unwrap();
    let first = c.mcp[0].secret_entries();
    assert_eq!(first.len(), 2);
    // 建过的条目都在清单里，清单是每行一个名字、只有 ASCII（卸载程序按行读）
    let mut listed = ledger_read(dir);
    listed.sort();
    let mut want = first.clone();
    want.sort();
    assert_eq!(listed, want);
    let raw = std::fs::read_to_string(dir.join(MCP_LEDGER)).unwrap();
    assert!(
        raw.is_ascii() && raw.lines().all(|l| l.starts_with("mcp-")),
        "{raw}"
    );

    // 改了一个值：新条目先进清单；旧条目删掉后才从清单划掉
    let mut back = c.mcp[0].masked();
    back.headers.insert("X-Team".into(), "t2".into());
    let stale = c.upsert_mcp(back, Some("ledger"), dir).unwrap();
    assert_eq!(stale.len(), 1);
    assert_eq!(ledger_read(dir).len(), 3, "存盘之前旧条目还留在清单里");
    forget_mcp_secrets(dir, &stale);
    let now = c.mcp[0].secret_entries();
    let mut listed = ledger_read(dir);
    listed.sort();
    let mut want = now.clone();
    want.sort();
    assert_eq!(listed, want);
    assert!(secret::fake::all().get(&stale[0]).is_none());

    // 删掉服务器：条目和清单都清空，清单文件也删掉
    let gone = c.remove_mcp("ledger");
    forget_mcp_secrets(dir, &gone);
    assert!(gone.iter().all(|u| secret::fake::all().get(u).is_none()));
    assert!(ledger_read(dir).is_empty());
    assert!(!dir.join(MCP_LEDGER).exists());
}

/// 清单只认 mcp-<字母数字> 的行：手改坏的、别的凭据名都不认（卸载程序同样只删 mcp- 开头的）
#[test]
fn mcp_secret_ledger_ignores_lines_that_are_not_entry_names() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    std::fs::write(
        dir.join(MCP_LEDGER),
        "mcp-abc123\r\n\r\napi_key\nmcp-\nmcp-abc123\n  mcp-def456  \nmcp-../x\nmcp-好\n",
    )
    .unwrap();
    assert_eq!(ledger_read(dir), ["mcp-abc123", "mcp-def456"]);
    ledger_add(dir, &["api_key".into(), "mcp-zz9".into()]).unwrap();
    assert_eq!(ledger_read(dir), ["mcp-abc123", "mcp-def456", "mcp-zz9"]);
    ledger_remove(dir, &["mcp-abc123".into()]);
    assert_eq!(
        std::fs::read_to_string(dir.join(MCP_LEDGER)).unwrap(),
        "mcp-def456\r\nmcp-zz9\r\n"
    );
}

/// 清单写不进去：一条钥匙串条目都不建，保存报错；钥匙串写失败：已经建的撤掉，清单也划掉
#[test]
fn mcp_secret_ledger_failures_leave_no_untracked_entries() {
    let d = tempfile::tempdir().unwrap();
    // 配置目录的位置被一个文件占了：清单写不进去
    let blocked = d.path().join("cfg");
    std::fs::write(&blocked, "").unwrap();
    let mut c = Config::default();
    let s = |v: &str| McpServer {
        name: "fail".into(),
        command: "node".into(),
        env: [
            ("A".to_string(), "a-value".to_string()),
            ("B".to_string(), v.to_string()),
        ]
        .into(),
        ..McpServer::default()
    };
    let err = c.upsert_mcp(s("b-value"), None, &blocked).unwrap_err();
    assert!(err.contains("密钥清单"), "{err}");
    assert!(c.mcp.is_empty());
    assert!(!secret::fake::all()
        .values()
        .any(|v| v == "a-value" || v == "b-value"));

    // 第二条写钥匙串失败（替身里以 fail: 开头的值写不进去）
    let dir = d.path().join("ok");
    let err = c.upsert_mcp(s("fail:b"), None, &dir).unwrap_err();
    assert!(err.contains("钥匙串"), "{err}");
    assert!(c.mcp.is_empty());
    assert!(!secret::fake::all().values().any(|v| v == "a-value"));
    assert!(ledger_read(&dir).is_empty());
}

#[test]
fn migration_preserves_saved_fields_and_relationships() {
    let raw: Value = serde_json::from_str(r#"{"future_setting":{"keep":true},"models":[{"id":7,"model":"saved","base_url":"http://saved/v1"}],"default_model":7,"skills":[{"id":"skill-saved","name":"保存的技能","when":"总是","steps":"照做"}],"agents":[{"id":"lead","name":"主控"},{"id":"agent-saved","name":"保存的 Agent","skills":["skill-saved"],"model":7,"fallback":7}]}"#).unwrap();
    let migrated = migrate(raw);
    assert_eq!(migrated["future_setting"]["keep"], true);
    assert_eq!(migrated["models"][0]["id"], 7);
    assert_eq!(migrated["default_model"], 7);
    assert_eq!(migrated["agents"][1]["id"], "agent-saved");
    assert_eq!(migrated["agents"][1]["skills"][0], "skill-saved");
    assert_eq!(migrated["agents"][1]["model"], 7);
    assert_eq!(migrated["agents"][1]["fallback"], 7);
}

#[test]
fn endpoint_normalizes() {
    let mut m = Model {
        base_url: "https://api.deepseek.com/v1/".into(),
        ..Default::default()
    };
    assert_eq!(m.endpoint(), "https://api.deepseek.com/v1/chat/completions");
    m.base_url = "http://localhost:11434/v1/chat/completions".into();
    assert_eq!(m.endpoint(), "http://localhost:11434/v1/chat/completions");
    assert_eq!(m.base(), "http://localhost:11434/v1");
}

/// 迁移快照：src-tauri/tests/fixtures/config/ 里每个版本的样例，按 Config::load 迁移、读入后再序列化，
/// 和旁边的 .snap.json 比对（按 JSON 值比，不受换行符影响）。
/// 改了迁移或默认值、确认新结果是对的以后，用 UPDATE_SNAPSHOTS=1 cargo test migration_snapshots 重新生成。
#[test]
fn migration_snapshots() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config");
    let mut fixtures: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.ends_with(".json") && !n.ends_with(".snap.json")
        })
        .collect();
    fixtures.sort();
    // 每个版本至少一份样例
    for v in 0..=CONFIG_VERSION {
        assert!(
            fixtures.iter().any(|p| p
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&format!("v{v}-"))),
            "缺 v{v} 的迁移样例"
        );
    }
    let update = std::env::var_os("UPDATE_SNAPSHOTS").is_some();
    let platform_apps = serde_json::to_value(Sel::default().apps).unwrap();
    for fixture in fixtures {
        let tmp = tempfile::tempdir().unwrap();
        fs::copy(&fixture, Config::path(tmp.path())).unwrap();
        let mut got = serde_json::to_value(Config::load(tmp.path())).unwrap();
        assert_eq!(got["version"], CONFIG_VERSION);
        // 划词默认排除的应用分平台，快照里写成占位
        if got["sel"]["apps"] == platform_apps {
            got["sel"]["apps"] = Value::String("<平台默认>".into());
        }
        let snap = fixture.with_extension("snap.json");
        if update {
            fs::write(&snap, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
            continue;
        }
        let want: Value = serde_json::from_str(
            &fs::read_to_string(&snap).unwrap_or_else(|_| panic!("缺快照 {}", snap.display())),
        )
        .unwrap();
        assert!(
            got == want,
            "{} 迁移结果和快照不一致：\n{}",
            fixture.display(),
            serde_json::to_string_pretty(&got).unwrap()
        );
    }
}

#[test]
fn corrupt_json_creates_byte_exact_backup_and_uses_defaults() {
    let d = tempfile::tempdir().unwrap();
    let raw: &[u8] = b"{\"orb_size\": 80,\r\n  \"broken\": [1, 2\r\n";
    fs::write(Config::path(d.path()), raw).unwrap();

    let report = Config::load_report(d.path());
    assert_eq!(report.config, Config::default());
    let issue = report.issue.expect("损坏的配置应返回异常信息");
    let notice = issue.notice();
    let ConfigLoadIssue::BackedUp { backup, .. } = &issue else {
        panic!("应备份损坏配置，实际：{issue:?}");
    };
    let name = backup.file_name().unwrap().to_string_lossy();
    assert!(name.starts_with("config.json.bad-"), "{name}");
    assert_eq!(backup.parent(), Some(d.path()));
    assert_eq!(fs::read(backup).unwrap(), raw);
    assert!(notice.contains("设置文件读不出来"), "{notice}");
    assert!(notice.contains(&backup.display().to_string()), "{notice}");
    assert!(notice.contains("默认设置"), "{notice}");

    // 备份完成后，后续保存应恢复正常，且备份文件保持原样
    report.config.save(d.path()).unwrap();
    assert_eq!(fs::read(backup).unwrap(), raw);
}

#[test]
fn invalid_utf8_and_schema_errors_create_byte_exact_backups() {
    let cases: &[&[u8]] = &[
        b"\xff\xfe\x00broken",
        br#"{"version":3,"orb_size":"big"}"#,
        br#"{"orb_size":"big"}"#,
        br#"{"version":"bad"}"#,
        b"[]",
        b"",
    ];
    for &raw in cases {
        let d = tempfile::tempdir().unwrap();
        fs::write(Config::path(d.path()), raw).unwrap();
        let report = Config::load_report(d.path());
        assert_eq!(report.config, Config::default());
        let Some(ConfigLoadIssue::BackedUp { backup, .. }) = &report.issue else {
            panic!("应备份损坏配置，实际：{:?}", report.issue);
        };
        assert_eq!(fs::read(backup).unwrap(), raw);
    }
}

#[test]
fn missing_config_does_not_create_backup() {
    let d = tempfile::tempdir().unwrap();
    let report = Config::load_report(d.path());
    assert_eq!(report.config, Config::default());
    assert!(report.issue.is_none());
    let entries: Vec<_> = fs::read_dir(d.path()).unwrap().collect();
    assert!(entries.is_empty());
}

#[test]
fn consecutive_failures_do_not_overwrite_previous_backup() {
    let d = tempfile::tempdir().unwrap();
    let first: &[u8] = b"{first-corrupt-payload\n";
    let second: &[u8] = b"{\"version\":3,\"orb_size\":\"second-bad\"}";

    fs::write(Config::path(d.path()), first).unwrap();
    let r1 = Config::load_report(d.path());
    let Some(ConfigLoadIssue::BackedUp { backup: b1, .. }) = &r1.issue else {
        panic!("第一次失败应备份，实际：{:?}", r1.issue);
    };

    fs::write(Config::path(d.path()), second).unwrap();
    let r2 = Config::load_report(d.path());
    let Some(ConfigLoadIssue::BackedUp { backup: b2, .. }) = &r2.issue else {
        panic!("第二次失败应备份，实际：{:?}", r2.issue);
    };

    assert_ne!(b1, b2);
    assert_eq!(fs::read(b1).unwrap(), first);
    assert_eq!(fs::read(b2).unwrap(), second);
}

#[test]
fn backup_failure_blocks_save_and_preserves_original() {
    let d = tempfile::tempdir().unwrap();
    let raw: &[u8] = b"{keep-me-intact";
    fs::write(Config::path(d.path()), raw).unwrap();
    // 用普通文件占住备份目录位置，稳定复现备份创建失败（Windows / macOS 通用）
    let blocked = d.path().join("blocked");
    fs::write(&blocked, b"").unwrap();

    let report = Config::load_with_backup_dir(d.path(), &blocked);
    let issue = report.issue.expect("备份失败应返回异常信息");
    assert!(matches!(issue, ConfigLoadIssue::BackupFailed { .. }));
    let notice = issue.notice();
    assert!(notice.contains("备份失败"), "{notice}");

    // 禁止保存（包含 clone 出来的副本），原文件不被覆盖
    assert!(report.config.save(d.path()).is_err());
    assert!(report.config.clone().save(d.path()).is_err());
    let cfg = std::sync::Mutex::new(report.config.clone());
    let error = update_locked(&cfg, d.path(), |next| {
        next.memory_ask = true;
        Ok(())
    })
    .unwrap_err();
    assert!(error.contains("已禁止保存"));
    assert_eq!(*cfg.lock().unwrap(), report.config);
    assert_eq!(fs::read(Config::path(d.path())).unwrap(), raw);

    // 目录占住 config.json 路径（读不了也无法硬链接备份）：同样禁止保存
    let d2 = tempfile::tempdir().unwrap();
    fs::create_dir(Config::path(d2.path())).unwrap();
    let r2 = Config::load_report(d2.path());
    assert!(matches!(
        r2.issue,
        Some(ConfigLoadIssue::BackupFailed { .. })
    ));
    assert!(r2.config.save(d2.path()).is_err());
    assert!(Config::path(d2.path()).is_dir());
}
