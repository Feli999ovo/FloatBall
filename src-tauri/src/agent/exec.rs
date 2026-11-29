use super::*;

/// 一次工具调用要不要问、怎么问
pub(super) struct Gate {
    /// 0 不问，1 每个范围问一次，2 每次问
    pub(super) rk: u8,
    pub(super) kind: String,
    pub(super) desc: String,
    pub(super) scope: String,
    /// 不给「总是允许」（敏感路径、外发、根目录 / 主文件夹）
    pub(super) no_always: bool,
    /// 读文件、看文件夹实际读的路径（canonical）
    pub(super) path: Option<PathBuf>,
}

impl Gate {
    fn plain(name: &str, a: &Value) -> Self {
        let (desc, scope, kind) = describe(name, a);
        Gate {
            rk: risk(name),
            kind,
            desc,
            scope,
            no_always: false,
            path: None,
        }
    }
}

pub(super) fn list_dir(p: &str) -> Result<String, String> {
    let mut v: Vec<String> = std::fs::read_dir(p)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| {
            let dir = e.file_type().is_ok_and(|t| t.is_dir());
            let n = e.file_name().to_string_lossy().to_string();
            if dir {
                n + "/"
            } else {
                format!("{n}（{} 字节）", e.metadata().map_or(0, |m| m.len()))
            }
        })
        .collect();
    v.sort();
    let n = v.len();
    v.truncate(200);
    Ok(if n == 0 {
        "空文件夹".into()
    } else if n > 200 {
        v.join("\n") + &format!("\n…共 {n} 项，只列了前 200 项")
    } else {
        v.join("\n")
    })
}

impl Task {
    /// 这次调用的确认档位：工具本身的风险，再按允许范围、敏感路径、污染调整
    pub(super) fn gate(&self, name: &str, a: &Value) -> Gate {
        match name {
            "read_file" | "list_dir" => self.read_gate(name, &arg(a, "path")),
            "write_file" | "delete_file" => {
                let mut g = Gate::plain(name, a);
                let p = arg(a, "path");
                if !p.is_empty() {
                    let raw = Path::new(&p);
                    let b = self.boundary.lock().unwrap();
                    let why = guard::sensitive(&guard::resolve(raw), &b.protected)
                        .or_else(|| guard::sensitive(&guard::lexical(raw), &b.protected));
                    if let Some(why) = why {
                        g.rk = 2;
                        g.no_always = true;
                        g.desc = format!("{}（敏感位置：{why}）", g.desc);
                    }
                }
                g
            }
            "fetch_page" | "open_url" | "web_search" => {
                let mut g = Gate::plain(name, a);
                let b = self.boundary.lock().unwrap();
                let (target, verb, scope) = if name == "web_search" {
                    (arg(a, "query"), "搜索", "搜索网页".to_string())
                } else {
                    let u = arg(a, "url");
                    let verb = if name == "open_url" {
                        "在浏览器打开"
                    } else {
                        "读取网页"
                    };
                    let h = host(&u);
                    (u, verb, h)
                };
                if let Some(why) = b.outbound_risk(name, &target) {
                    let desc = if why == guard::OUTBOUND_AFTER_TAINT {
                        format!("{why}。{verb}：{target}")
                    } else {
                        format!("这次读过本地内容，{why}，可能把内容带出去。{verb}：{target}")
                    };
                    g = Gate {
                        rk: 2,
                        kind: "外发".into(),
                        desc,
                        scope,
                        no_always: true,
                        path: None,
                    };
                }
                g
            }
            _ => Gate::plain(name, a),
        }
    }

    /// 读文件、看文件夹：拖进来的文件和已授权的文件夹直接读；其他每个文件夹问一次；敏感路径每次问
    fn read_gate(&self, name: &str, p: &str) -> Gate {
        let dir_tool = name == "list_dir";
        let verb = if dir_tool {
            "查看文件夹"
        } else {
            "读取文件"
        };
        let mut g = Gate {
            rk: 0,
            kind: "读文件".into(),
            desc: String::new(),
            scope: String::new(),
            no_always: false,
            path: None,
        };
        if p.is_empty() {
            return g;
        }
        let raw = guard::lexical(Path::new(p));
        let real = guard::canon(Path::new(p)).ok();
        let shown = real.clone().unwrap_or_else(|| raw.clone());
        let scope_dir = if dir_tool {
            shown.clone()
        } else {
            shown
                .parent()
                .map_or_else(|| shown.clone(), Path::to_path_buf)
        };
        g.scope = scope_dir.to_string_lossy().to_string();
        g.desc = format!("{verb} {}", shown.display());
        g.path = real.clone();
        let b = self.boundary.lock().unwrap();
        if let Some(why) =
            guard::sensitive(&shown, &b.protected).or_else(|| guard::sensitive(&raw, &b.protected))
        {
            g.rk = 2;
            g.no_always = true;
            g.desc = format!("{}（敏感位置：{why}）", g.desc);
            return g;
        }
        let Some(real) = real else {
            // canonicalize 不了：不存在就照常报错；存在（少见的盘符、网络位置）就问
            if std::fs::metadata(p).is_ok() {
                g.rk = 1;
                g.no_always = true;
            }
            return g;
        };
        if !dir_tool && b.granted.iter().any(|f| f == &real) {
            return g;
        }
        let allowed = self.cfg.always_allow.iter().any(|x| {
            x.kind == "读文件" && !x.scope.is_empty() && {
                let s = Path::new(&x.scope);
                guard::within(&real, &guard::canon(s).unwrap_or_else(|_| s.to_path_buf()))
            }
        });
        if allowed {
            return g;
        }
        g.rk = 1;
        g.no_always = guard::too_wide(&scope_dir);
        g
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn pill(
        &self,
        call: &str,
        agent: &Agent,
        name: &str,
        arg: &str,
        status: &str,
        result: &str,
        path: Option<String>,
    ) {
        (self.emit)(ChatEvent::Tool {
            call: call.into(),
            agent: agent.name.clone(),
            name: name.into(),
            arg: arg.into(),
            status: status.into(),
            result: short(result, 600),
            path,
            memory_id: None,
            agent_id: None,
        });
    }

    pub(super) fn memory_pill(
        &self,
        call: &str,
        agent: &Agent,
        text: &str,
        status: &str,
        result: &str,
        undo_id: Option<i64>,
    ) {
        let name = format!("已记住：{}", text.chars().take(30).collect::<String>());
        (self.emit)(ChatEvent::Tool {
            call: call.into(),
            agent: agent.name.clone(),
            name,
            arg: String::new(),
            status: status.into(),
            result: short(result, 600),
            path: None,
            memory_id: undo_id,
            agent_id: undo_id.map(|_| agent.id.clone()),
        });
    }

    /// 执行一个工具调用，返回给模型的结果文字
    pub(super) async fn call(
        self: &Arc<Self>,
        agent: &Agent,
        c: &llm::Call,
        stats: Option<Arc<DelegateStats>>,
    ) -> String {
        let call = format!("t{}", self.seq.fetch_add(1, Ordering::Relaxed));
        if self.plan_only && !plan_tool(&c.name) {
            return "只规划模式下不能做这一步".into();
        }
        let mut a: Value = match serde_json::from_str(if c.args.trim().is_empty() {
            "{}"
        } else {
            &c.args
        }) {
            Ok(v) => v,
            Err(_) => return "参数不是合法的 JSON".into(),
        };
        if c.name == "remember" {
            let Some(store) = self.world.memory_store() else {
                return "当前对话不能写入记忆".into();
            };
            if self.model(agent).is_some_and(|m| m.tools == Some(false)) {
                return "当前模型不能使用工具".into();
            }
            let text = arg(&a, "text")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if text.is_empty() || text.chars().count() > 500 {
                return "请提供 1 至 500 字的简短事实或偏好".into();
            }
            let text = if self.cfg.memory_ask {
                let (ans, _) = self
                    .ask(
                        &call,
                        "记住",
                        &format!("记住：{text}"),
                        &agent.name,
                        false,
                        true,
                    )
                    .await;
                if !ans.allow {
                    let why = if ans.reason.is_empty() {
                        "用户拒绝记住这条".to_string()
                    } else {
                        format!("用户拒绝记住这条，原因：{}", ans.reason)
                    };
                    self.pill(&call, agent, "记住偏好", "", "no", &why, None);
                    return why;
                }
                if !ans.edit.trim().is_empty() {
                    ans.edit.split_whitespace().collect::<Vec<_>>().join(" ")
                } else {
                    text
                }
            } else {
                text
            };
            if text.is_empty() || text.chars().count() > 500 {
                return "请提供 1 至 500 字的简短事实或偏好".into();
            }
            return match store.add(&agent.id, &text) {
                Ok(id) => {
                    let undo_id = (!self.cfg.memory_ask).then_some(id);
                    self.memory_pill(&call, agent, &text, "done", "已保存到独立记忆", undo_id);
                    "已记住".into()
                }
                Err(e) => format!("未能保存记忆：{e}"),
            };
        }
        if c.name == "read_skill" {
            if self.model(agent).is_some_and(|m| m.tools == Some(false)) {
                return "当前模型不能使用工具".into();
            }
            let name = a.get("name").and_then(Value::as_str).unwrap_or_default();
            let skills = self.cfg.assigned_skills(agent).collect::<Vec<_>>();
            let skill = skills.iter().find(|skill| skill.name == name).or_else(|| {
                let name = name.trim().to_lowercase();
                skills
                    .iter()
                    .find(|skill| skill.name.trim().to_lowercase() == name)
            });
            if let Some(skill) = skill {
                self.pill(
                    &call,
                    agent,
                    "读技能",
                    &skill.name,
                    "done",
                    "已读取完整步骤",
                    None,
                );
                return format!("技能：{}\n步骤：\n{}", skill.name, skill.steps);
            }
            let names = skills
                .iter()
                .map(|skill| skill.name.as_str())
                .collect::<Vec<_>>()
                .join("、");
            let names = if names.is_empty() {
                "（无）"
            } else {
                &names
            };
            return format!("没有这个技能。你会的技能：{names}");
        }
        let Some(def) = DEFS.iter().find(|d| d.name == c.name) else {
            return format!("没有这个工具：{}", c.name);
        };
        let (name, shown) = label(&c.name, &a);
        let file_tool = matches!(
            c.name.as_str(),
            "read_file" | "list_dir" | "write_file" | "delete_file"
        );
        if !agent.tools.iter().any(|t| t == def.group) {
            return format!("{} 没有「{}」这个工具的权限", agent.name, def.group);
        }
        // 需要确认的先问。「修改后允许」改了网址或搜索词：按改过的参数重新判断，还要确认就再问一次
        let mut shown = shown;
        let mut run_path: Option<PathBuf>;
        let mut pre_authorized = false;
        loop {
            let gate = self.gate(&c.name, &a);
            run_path = gate.path.clone();
            if gate.rk == 0 {
                break;
            }
            let rk = gate.rk;
            let Gate {
                kind,
                desc,
                scope,
                no_always,
                ..
            } = gate;
            let key = format!("{kind} · {scope}");
            let always = !no_always
                && self
                    .cfg
                    .always_allow
                    .iter()
                    .any(|x| x.kind == kind && x.scope == scope);
            let once = rk == 1 && self.allowed.lock().unwrap().contains(&key);
            if always || once {
                break;
            }
            if !self.pre_authorized(&kind) {
                self.pill(
                    &call,
                    agent,
                    &name,
                    &shown,
                    "wait",
                    "",
                    file_tool.then(|| arg(&a, "path")),
                );
            }
            let (ans, pre) = self
                .ask(&call, &kind, &desc, &scope, rk == 2, no_always)
                .await;
            pre_authorized = pre;
            if !ans.allow {
                let why = if ans.reason.is_empty() {
                    "用户拒绝了这个操作".to_string()
                } else {
                    format!("用户拒绝了这个操作，原因：{}", ans.reason)
                };
                self.pill(
                    &call,
                    agent,
                    &name,
                    &shown,
                    "no",
                    &why,
                    file_tool.then(|| arg(&a, "path")),
                );
                return why;
            }
            let mut recheck = false;
            if !ans.edit.trim().is_empty() {
                let k = match c.name.as_str() {
                    "write_file" => "content",
                    "send_email" => "body",
                    "open_url" | "fetch_page" => "url",
                    "web_search" => "query",
                    _ => "path",
                };
                let edited = ans.edit.trim();
                // 外发的网址、搜索词改了：改过的也要过同样的规则
                recheck = matches!(c.name.as_str(), "open_url" | "fetch_page" | "web_search")
                    && arg(&a, k) != edited;
                a[k] = json!(edited);
                shown = label(&c.name, &a).1;
                // 用户改了路径：按用户写的去读
                if k == "path" {
                    run_path = None;
                }
            }
            if ans.always && !no_always {
                self.world.remember(Allow {
                    kind: kind.clone(),
                    scope: scope.clone(),
                });
            }
            if !pre_authorized && rk == 1 {
                self.allowed.lock().unwrap().insert(key);
            }
            if !recheck {
                break;
            }
        }
        let path = file_tool.then(|| arg(&a, "path"));
        self.pill(
            &call,
            agent,
            &name,
            &shown,
            "run",
            if pre_authorized { "已预授权" } else { "" },
            path.clone(),
        );
        // 读文件、看文件夹按 canonicalize 后的真实路径去读（判断和读取是同一个文件）
        let run_a = match run_path {
            Some(p) => {
                let mut x = a.clone();
                x["path"] = json!(p.to_string_lossy());
                x
            }
            None => a.clone(),
        };
        let r = self.exec(&c.name, &run_a, &call, &agent.id).await;
        if let (Ok(out), "read_file" | "list_dir") = (&r, c.name.as_str()) {
            self.boundary.lock().unwrap().taint(out);
        }
        // 抓取到的网页、搜索结果里原样出现的网址：之后打开它们不算把本地内容带出去
        if let (Ok(out), "fetch_page" | "web_search") = (&r, c.name.as_str()) {
            self.boundary.lock().unwrap().trust_urls(out);
        }
        if c.name == "write_file" && r.is_ok() {
            if let Some(stats) = stats {
                stats.writes.fetch_add(1, Ordering::Relaxed);
            }
        }
        let (status, result) = match &r {
            Ok(out) => ("done", out),
            Err(e) => ("err", e),
        };
        let shown_result = if pre_authorized {
            format!("已预授权 · {result}")
        } else {
            result.clone()
        };
        self.pill(&call, agent, &name, &shown, status, &shown_result, path);
        r.unwrap_or_else(|e| format!("出错了：{e}"))
    }

    pub(super) async fn exec(
        &self,
        name: &str,
        a: &Value,
        call: &str,
        agent_id: &str,
    ) -> Result<String, String> {
        match name {
            "web_search" => self.world.search(&arg(a, "query")).await,
            "fetch_page" => {
                let u = arg(a, "url");
                http_url(&u)?;
                self.world.fetch(&u).await
            }
            "read_file" => crate::capture::read_text_file(&arg(a, "path"))
                .map(|(_, t)| t)
                .map_err(|e| e.message),
            "list_dir" => list_dir(&arg(a, "path")),
            "write_file" => {
                let p = arg(a, "path");
                if p.is_empty() {
                    return Err("没有给文件路径".into());
                }
                let content = a.get("content").and_then(Value::as_str).unwrap_or("");
                let change = self
                    .changes
                    .write(Path::new(&p), content, &self.backup, call, agent_id)
                    .map_err(|e| e.to_string())?;
                (self.emit)(ChatEvent::Change { change });
                Ok(format!("已写入 {p}（{} 字）", content.chars().count()))
            }
            "delete_file" => {
                let p = PathBuf::from(arg(a, "path"));
                let change = self
                    .changes
                    .delete(&p, &self.trash, agent_id)
                    .map_err(|e| e.to_string())?;
                let result = format!(
                    "已删除 {}，移到了悬浮球回收站：{}",
                    p.display(),
                    change.backup.as_deref().unwrap().display()
                );
                (self.emit)(ChatEvent::Change { change });
                Ok(result)
            }
            "send_email" => {
                let enc = |s: &str| {
                    s.bytes()
                        .map(|b| {
                            if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) {
                                (b as char).to_string()
                            } else {
                                format!("%{b:02X}")
                            }
                        })
                        .collect::<String>()
                };
                let url = format!(
                    "mailto:{}?subject={}&body={}",
                    enc(&arg(a, "to")),
                    enc(&arg(a, "subject")),
                    enc(a.get("body").and_then(Value::as_str).unwrap_or(""))
                );
                self.world.open(&url)?;
                Ok("已在邮件程序里打开这封邮件，等用户点发送".into())
            }
            "open_url" => {
                let u = arg(a, "url");
                http_url(&u)?;
                self.world.open(&u)?;
                Ok(format!("已在浏览器打开 {u}"))
            }
            _ => Err("没有这个工具".into()),
        }
    }
}
