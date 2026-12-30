//! 工具调用的风险判定和审批，全部在这里。
//!
//! [`Task::authorize`] 是唯一入口：先由 [`Task::gate`] 定档位（工具本身的风险，再按
//! 允许范围、敏感路径、外发污染调整，见 guard.rs），再看「总是允许」、这次任务里允许过的
//! 范围和定时任务预授权，都不满足才弹确认卡。exec.rs 只调 authorize。
use super::tool::{Access, Ctx, Outbound, Risk, Tool};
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
    /// 允许过一次后同一范围不再问
    pub(super) once: bool,
    /// 读文件、看文件夹实际读的路径（canonical）
    pub(super) path: Option<PathBuf>,
}

/// 审批通过：界面上显示用的参数（用户可能改过），和真正运行用的参数（读文件换成 canonical 路径）
pub(super) struct Approved {
    pub(super) shown: Value,
    pub(super) run: Value,
    pub(super) pre_authorized: bool,
}

impl Task {
    pub(super) fn routine_current(&self) -> bool {
        self.routine.as_ref().is_none_or(|r| (r.current)())
    }

    /// 这次调用的确认档位：工具本身的风险，再按允许范围、敏感路径、污染调整
    fn base_gate(&self, tool: &dyn Tool, a: &Value, r: Risk) -> Gate {
        let mut g = Gate {
            rk: r.level,
            kind: r.kind,
            desc: r.desc,
            scope: r.scope.unwrap_or_else(|| tool.scope(a)),
            no_always: r.no_always,
            once: r.once,
            path: None,
        };
        match r.access {
            Access::None | Access::External | Access::AttachedFile => g,
            Access::Read { dir } => self.read_gate(dir, &arg(a, "path")),
            Access::Write => {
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
                    } else if tool.auto_write_safe()
                        && self.cfg.permission_mode == PermissionMode::Auto
                        && g.rk == 1
                        && !g.no_always
                    {
                        self.apply_auto_write(&mut g, raw, &b.protected);
                    }
                }
                g
            }
            Access::Send(out) => {
                let b = self.boundary.lock().unwrap();
                if let Outbound::Args = out {
                    if !b.tainted {
                        return g;
                    }
                    // MCP 工具视同外发：读过本地内容后每次都问，不能总是允许，卡上显示参数
                    let why = if b.leaks(&a.to_string()) {
                        "参数里有读到的本地内容"
                    } else {
                        "MCP 工具会把参数交给别的程序"
                    };
                    g.rk = 2;
                    g.kind = "外发".into();
                    g.desc = format!("这次读过本地内容，{why}。{}", g.desc);
                    g.no_always = true;
                    g.once = true;
                    return g;
                }
                // 读过本地内容后一律确认；用户消息或抓到的网页里原样出现过的网址除外（guard.rs）
                let (target, verb, scope, key) = match out {
                    Outbound::Query => (
                        arg(a, "query"),
                        "搜索",
                        "搜索网页".to_string(),
                        "web_search",
                    ),
                    Outbound::Url { verb } => {
                        let u = arg(a, "url");
                        let h = host(&u);
                        (u, verb, h, "url")
                    }
                    Outbound::Args => unreachable!(),
                };
                if let Some(why) = b.outbound_risk(key, &target) {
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
                        once: true,
                        path: None,
                    };
                }
                g
            }
        }
    }

    fn apply_auto_write(&self, gate: &mut Gate, raw: &Path, protected: &[PathBuf]) {
        let Some(target) = guard::auto_write_target(raw, protected) else {
            // 无法验证真实范围时只能确认这一次，不能用同名文件夹的旧授权。
            gate.no_always = true;
            gate.once = false;
            return;
        };
        let parent = target.parent().expect("写入路径有父目录");
        // 自动模式即使在范围外手动同意，也只按真实、完整的父目录记授权。
        gate.scope = parent.to_string_lossy().into_owned();
        if self.cfg.auto_write_dir.as_deref().is_some_and(|dir| {
            parent.starts_with(dir) && guard::auto_write_dir(dir, protected).as_deref() == Some(dir)
        }) {
            gate.rk = 0;
        }
        gate.path = Some(target);
    }

    /// 读文件、看文件夹：拖进来的文件和已授权的文件夹直接读；其他每个文件夹问一次；敏感路径每次问
    fn read_gate(&self, dir_tool: bool, p: &str) -> Gate {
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
            once: true,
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

    /// 定时任务不继承普通会话的「总是允许」或本次缓存。批准只覆盖指定目录内、
    /// 已选种类的文件访问；敏感位置、外发、MCP 和其他文件始终单独确认。
    fn routine_gate(&self, access: Access, a: &Value, g: &mut Gate) -> bool {
        let Some(r) = &self.routine else { return false };
        match access {
            Access::Read { .. } | Access::Write => {
                let path = arg(a, "path");
                let raw = Path::new(&path);
                let real = match access {
                    Access::Read { .. } if raw.is_absolute() => g.path.clone(),
                    Access::Write if raw.is_absolute() => scheduled_write_path(raw),
                    _ => None,
                };
                let in_scope =
                    real.filter(|p| r.folder.as_ref().is_some_and(|root| p.starts_with(root)));
                if !g.no_always && r.kinds.contains(&g.kind) && in_scope.is_some() {
                    g.rk = 0;
                    g.path = in_scope;
                    return true;
                }
                if g.desc.is_empty() {
                    g.desc = format!("{}：{path}", g.kind);
                }
            }
            Access::Send(Outbound::Query) if g.rk == 0 => {
                g.kind = "外发".into();
                g.desc = format!("搜索：{}", arg(a, "query"));
            }
            Access::Send(Outbound::Url { verb }) if g.rk == 0 => {
                g.kind = "外发".into();
                g.desc = format!("{verb}：{}", arg(a, "url"));
            }
            Access::Send(_) | Access::External | Access::AttachedFile => {}
            Access::None => return false,
        }
        g.rk = 2;
        g.no_always = true;
        g.once = false;
        false
    }

    /// 定档位，需要时问用户。拒绝时返回告诉模型的话（已经发了拒绝的药丸）
    pub(super) async fn authorize(
        &self,
        tool: &dyn Tool,
        mut a: Value,
        cx: &Ctx<'_>,
    ) -> Result<Approved, String> {
        // 「修改后允许」改了网址或搜索词：按改过的参数重新判断，还要确认就再问一次
        let mut run_path: Option<PathBuf>;
        let mut pre_authorized;
        loop {
            if !self.routine_current() {
                return Err("定时任务的批准已失效".into());
            }
            let risk = tool.risk(&a, cx);
            let access = risk.access;
            let mut gate = self.base_gate(tool, &a, risk);
            pre_authorized = self.routine_gate(access, &a, &mut gate);
            run_path = gate.path.clone();
            if gate.rk == 0 {
                break;
            }
            let Gate {
                rk,
                kind,
                desc,
                scope,
                no_always,
                once,
                ..
            } = gate;
            let key = format!("{kind} · {scope}");
            let always = !no_always
                && self
                    .cfg
                    .always_allow
                    .iter()
                    .any(|x| x.kind == kind && x.scope == scope);
            let asked_once = once && rk == 1 && self.allowed.lock().unwrap().contains(&key);
            if always || asked_once {
                break;
            }
            let (name, shown) = tools::label(tool, &a);
            if !tool.reports_itself() {
                self.pill(
                    cx.call,
                    cx.agent,
                    &name,
                    &shown,
                    "wait",
                    "",
                    tool.pill_path(&a),
                );
            }
            let ans = self
                .ask(cx.call, &kind, &desc, &scope, rk == 2, no_always)
                .await;
            if !self.routine_current() {
                return Err("定时任务的批准已失效".into());
            }
            if !ans.allow {
                let why = if ans.reason.is_empty() {
                    tool.refusal().to_string()
                } else {
                    format!("{}，原因：{}", tool.refusal(), ans.reason)
                };
                self.pill(
                    cx.call,
                    cx.agent,
                    &name,
                    &shown,
                    "no",
                    &why,
                    tool.pill_path(&a),
                );
                return Err(why);
            }
            let mut recheck = false;
            if !ans.edit.trim().is_empty() {
                let k = tool.edit_field();
                let edited = ans.edit.trim();
                // 外发的网址、搜索词改了：改过的也要过同样的规则
                recheck = matches!(k, "url" | "query") && arg(&a, k) != edited;
                a[k] = json!(edited);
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
            if rk == 1 && once {
                self.allowed.lock().unwrap().insert(key);
            }
            if !recheck {
                break;
            }
        }
        // 按校验过的真实路径执行，不能回退到模型传来的路径。
        let run = match run_path {
            Some(p) => {
                let mut x = a.clone();
                x["path"] = json!(p.to_string_lossy());
                x
            }
            None => a.clone(),
        };
        Ok(Approved {
            shown: a,
            run,
            pre_authorized,
        })
    }
}

/// 写入新文件时至少要能解析已存在的父目录；有歧义、绕行或悬空链接就交给逐次确认。
fn scheduled_write_path(raw: &Path) -> Option<PathBuf> {
    let real = if let Ok(p) = guard::canon(raw) {
        p
    } else if std::fs::symlink_metadata(raw)
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        guard::canon(raw.parent()?).ok()?.join(raw.file_name()?)
    } else {
        return None;
    };
    (real == guard::lexical(raw)).then_some(real)
}
