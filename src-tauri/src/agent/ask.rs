use super::*;

/// 用户对确认卡片的回答
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Default, serde::Deserialize, PartialEq)]
#[serde(default)]
pub struct Answer {
    pub allow: bool,
    pub always: bool,
    /// 拒绝时的原因，会告诉 Agent
    pub reason: String,
    /// 「修改后允许」：改过的内容（邮件正文、文件内容等），空着就照原样
    pub edit: String,
}

/// 等待中的确认，按编号找回调
#[derive(Default)]
pub struct Asks {
    pub(super) next: AtomicU64,
    pub(super) wait: Mutex<HashMap<u64, oneshot::Sender<Answer>>>,
}

impl Asks {
    pub(super) async fn receive(
        rx: oneshot::Receiver<Answer>,
        limit: Option<Duration>,
    ) -> Option<Answer> {
        match limit {
            Some(d) => tokio::time::timeout(d, rx).await.ok()?.ok(),
            None => rx.await.ok(),
        }
    }

    pub fn answer(&self, id: u64, a: Answer) -> bool {
        self.wait
            .lock()
            .unwrap()
            .remove(&id)
            .is_some_and(|tx| tx.send(a).is_ok())
    }
}

// 任务取消会直接丢弃等待中的 future，也要撤销编号，不能留下可答复的卡片。
struct PendingAsk<'a>(&'a Asks, u64);

impl Drop for PendingAsk<'_> {
    fn drop(&mut self) {
        self.0.wait.lock().unwrap().remove(&self.1);
    }
}

const IMAGE_KIND: &str = "发送图片";

fn has_image(m: &Value) -> bool {
    let image = |part: &Value| {
        part.get("image_url").is_some()
            || matches!(
                part.get("type").and_then(Value::as_str),
                Some("image_url" | "image" | "input_image")
            )
    };
    m.get("images")
        .and_then(Value::as_array)
        .is_some_and(|v| !v.is_empty())
        || match &m["content"] {
            Value::Array(parts) => parts.iter().any(image),
            part => image(part),
        }
}

/// 预算用满时每次「再给」加多少（照原型「再给 2万」）
pub const MORE_TOKENS: u64 = 20_000;

pub const MORE_STEPS: u64 = 20;

impl Task {
    pub(super) fn warn_budget(&self, kind: &str, used: u64, limit: u64) {
        // ceil(limit × 0.8) = limit − floor(limit / 5)，只用整数且不乘出溢出。
        if limit == 0 || used < limit - limit / 5 {
            return;
        }
        if !self.budget_warned.swap(true, Ordering::Relaxed) {
            (self.emit)(ChatEvent::BudgetWarning {
                kind: kind.into(),
                used,
                limit,
            });
        }
    }

    /// 用满了哪一项：(种类, 已用, 上限)
    pub(super) fn over(&self) -> Option<(&'static str, u64, u64)> {
        let l = &self.cfg.limits;
        let tl = l.tokens + self.more_tokens.load(Ordering::Relaxed);
        if l.tokens > 0 && self.tokens() >= tl {
            return Some(("tokens", self.tokens(), tl));
        }
        let sl = l.steps as u64 + self.more_steps.load(Ordering::Relaxed);
        let st = self.steps.load(Ordering::Relaxed);
        if st >= sl {
            return Some(("steps", st, sl));
        }
        None
    }

    /// 预算用满：暂停，问用户「再给一些 / 停止」（照原型的预算卡）。再给就加上继续，停止或没人回答就结束
    pub(super) async fn budget(&self) -> Result<(), String> {
        if self.over().is_none() {
            return Ok(());
        }
        let _one = self.budget_ask.lock().await;
        // 排队时别人可能已经问过、用户已经加了
        let Some((kind, used, limit)) = self.over() else {
            return Ok(());
        };
        let stopped = self.budget_stop.load(Ordering::Relaxed);
        let more = if kind == "tokens" {
            MORE_TOKENS
        } else {
            MORE_STEPS
        };
        let r = if stopped {
            None
        } else {
            self.budget_wait(kind, used, limit, more).await
        };
        if r.is_some_and(|a| a.allow) {
            let add = if kind == "tokens" {
                &self.more_tokens
            } else {
                &self.more_steps
            };
            // 加到「已用 + 再给」，一步超了很多时也真能再走
            add.fetch_add(used.saturating_sub(limit) + more, Ordering::Relaxed);
            return Ok(());
        }
        self.budget_stop.store(true, Ordering::Relaxed);
        Err(if kind == "tokens" {
            format!("已用 {used} tokens，到了单个任务的上限（设置 → Agents → 预算），已停止")
        } else {
            format!("已经走了 {used} 步，到了最多步数（设置 → Agents → 预算），已停止")
        })
    }

    pub(super) async fn budget_wait(
        &self,
        kind: &str,
        used: u64,
        limit: u64,
        more: u64,
    ) -> Option<Answer> {
        let id = self.asks.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        self.asks.wait.lock().unwrap().insert(id, tx);
        let _pending = PendingAsk(&self.asks, id);
        (self.emit)(ChatEvent::Budget {
            ask: id,
            kind: kind.into(),
            used,
            limit,
            more,
        });
        let limit = (!self.cfg.pause_away).then_some(Duration::from_secs(300));
        Asks::receive(rx, limit).await
    }

    /// 返回 true 表示本轮带图请求经过一次明确确认，不能自动重试。
    pub(super) async fn confirm_images(&self, m: &Model, msgs: &[Value]) -> Result<bool, String> {
        if !m.vision || m.vision_known || !msgs.iter().any(has_image) {
            return Ok(false);
        }
        self.image_check_started.store(true, Ordering::Relaxed);
        if self.routine.is_some() {
            return Err("定时任务不能确认模型的图片能力，本轮未发送".into());
        }
        // 只展示配置的模型标识和主机，不把图片、消息、接口路径或查询参数放进确认卡。
        let host = crate::catalog::host_of(&m.base_url).unwrap_or_default();
        let name = if m.name.is_empty() || m.name == m.model {
            m.model.clone()
        } else {
            format!("{} / {}", m.name, m.model)
        };
        let desc = format!(
            "模型「{name}」（#{id} · {host}）是否支持图片尚不确定。本轮允许将上下文中的图片（含历史图片）发送给该模型吗？请求可能收费，拒绝将停止本轮。",
            id = m.id
        );
        let a = self.ask("vision", IMAGE_KIND, &desc, "", true, true).await;
        if a.allow && !a.always && a.edit.is_empty() && a.reason.is_empty() {
            Ok(true)
        } else {
            Err("未确认发送图片，本轮已停止，未发送给该模型".into())
        }
    }

    pub(super) async fn ask(
        &self,
        call: &str,
        kind: &str,
        desc: &str,
        scope: &str,
        hi: bool,
        no_always: bool,
    ) -> Answer {
        let id = self.asks.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        self.asks.wait.lock().unwrap().insert(id, tx);
        let _pending = PendingAsk(&self.asks, id);
        (self.emit)(ChatEvent::Ask {
            ask: id,
            call: call.into(),
            kind: kind.into(),
            desc: desc.into(),
            scope: scope.into(),
            hi,
            no_always,
        });
        // 工具按离开设置等待；图片（含后台自动共享）最多等 5 分钟，超时即停止。
        let bounded = !self.cfg.pause_away || kind == IMAGE_KIND;
        let limit = bounded.then_some(Duration::from_secs(300));
        Asks::receive(rx, limit).await.unwrap_or(Answer {
            reason: "5 分钟没有确认，已跳过".into(),
            ..Answer::default()
        })
    }
}
