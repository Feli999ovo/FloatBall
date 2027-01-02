//! 划词改写「替换原文 / 撤销」的安全核心。
//!
//! 只处理能完整核验的结构化纯文本控件（目前是 Windows 经典 Edit；RichEdit 因可能丢格式而拒绝）。
//! 不碰剪贴板、不模拟快捷键、不整值重写；原文只保存在 Rust 内部，不通过返回值暴露。
//! 一次选区证据只绑定一次替换请求；撤销只允许栈顶，且写入前必须复核目标、正文版本和范围。

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::ops::Range;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::win_edit::WinEditBackend;

/// 原型的最多 10 步撤销栈。
pub(crate) const MAX_UNDO: usize = 10;
/// 一次划词选区的证据最多保留这么久（等待模型返回改写结果）。
pub(crate) const SELECTION_TTL_MS: u64 = 5 * 60 * 1000;
/// 替换后的撤销窗口，对应原型的 6 秒倒计时。
pub(crate) const UNDO_TTL_MS: u64 = 6_000;
/// 控件正文上限，和旧版 Edit 读取的上限一致。
pub(crate) const MAX_BODY_UNITS: usize = 2_000_000;
/// 选区与候选文本上限（UTF-16 码元，约 2 万字）。
pub(crate) const MAX_SELECTION_UNITS: usize = 40_000;
pub(crate) const MAX_CANDIDATE_UNITS: usize = 40_000;
const MAX_REQUESTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) enum ControlKind {
    Edit,
    #[cfg(any(windows, test))]
    RichEdit,
}

/// 一次选区/替换绑定的目标身份；不信任前端传来的任何目标或路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetIdentity {
    pub(crate) pid: u32,
    pub(crate) window: usize,
    pub(crate) control: usize,
    pub(crate) class: String,
    pub(crate) kind: ControlKind,
}

/// 捕获到的结构化选区（内部使用，原文不会出现在 IPC 返回值里）。
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CapturedSelection {
    pub(crate) identity: TargetIdentity,
    pub(crate) full_text: Vec<u16>,
    pub(crate) selection: Range<usize>,
    pub(crate) password: bool,
    pub(crate) read_only: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ControlSnapshot {
    pub(crate) identity: TargetIdentity,
    pub(crate) full_text: Vec<u16>,
    pub(crate) selection: Range<usize>,
    pub(crate) password: bool,
    pub(crate) read_only: bool,
}

impl ControlSnapshot {
    pub(crate) fn body_hash(&self) -> u64 {
        hash_utf16(&self.full_text)
    }
}

/// 写入前要求当前控件满足的状态。
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ExpectedState {
    pub(crate) identity: TargetIdentity,
    pub(crate) body_hash: u64,
    pub(crate) selection: Range<usize>,
    pub(crate) selected: Vec<u16>,
    /// 替换原文要求选区没变；撤销时只要求正文版本和替换范围内容没变，不要求当前光标还选中它。
    pub(crate) check_selection: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplaceError {
    Unsupported,
    Internal,
    NoSelection,
    #[cfg(test)]
    SelectionMismatch,
    Expired,
    NotStaged,
    InvalidCandidate,
    InvalidRange,
    TargetMismatch,
    TargetUnavailable,
    PasswordProtected,
    ReadOnly,
    #[cfg(any(windows, test))]
    FocusElsewhere,
    #[cfg(any(windows, test))]
    FocusMoved,
    SelectionChanged,
    BodyChanged,
    #[cfg(any(windows, test))]
    WriteFailed,
    PostVerifyFailed,
    NothingToUndo,
    NotTop,
    TooLong,
}

impl ReplaceError {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "这个系统或控件暂不支持安全替换原文",
            Self::Internal => "替换状态暂时不可用",
            Self::NoSelection => "没有可替换的选区",
            #[cfg(test)]
            Self::SelectionMismatch => "选区已变化，没法替换",
            Self::Expired => "操作已过期",
            Self::NotStaged => "还没有确认替换内容",
            Self::InvalidCandidate => "替换内容无效",
            Self::InvalidRange => "选区范围无效",
            Self::TargetMismatch => "目标已经变化，没法操作",
            Self::TargetUnavailable => "目标窗口或输入框已不可用",
            Self::PasswordProtected => "不能在密码框里替换原文",
            Self::ReadOnly => "目标是只读的，没法替换",
            #[cfg(any(windows, test))]
            Self::FocusElsewhere => "焦点已经离开目标应用",
            #[cfg(any(windows, test))]
            Self::FocusMoved => "焦点已经离开原来的输入框",
            Self::SelectionChanged => "原文已变化，没法替换",
            Self::BodyChanged => "原文已变化，没法操作",
            #[cfg(any(windows, test))]
            Self::WriteFailed => "写入目标输入框超时或失败，请核对原文",
            Self::PostVerifyFailed => "写入后核对不一致，请核对原文",
            Self::NothingToUndo => "没有可撤销的替换",
            Self::NotTop => "只能撤销最近一次替换",
            Self::TooLong => "替换内容太长，目标输入框放不下",
        }
    }
}

impl fmt::Display for ReplaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ReplaceError {}

/// 返回给界面的选区令牌：只有编号和有效期，不含原文。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct SelectionToken {
    pub(crate) id: u64,
    pub(crate) expires_in_ms: u64,
}

/// 替换成功后返回给界面的撤销令牌：只有编号和有效期，不含原文或替换后的文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReplaceReceipt {
    pub(crate) undo_id: u64,
    pub(crate) expires_in_ms: u64,
}

/// 一次改写请求绑定到的选区句柄：只有编号和有效期，不含原文。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RewriteHandle {
    pub(crate) id: u64,
    pub(crate) expires_in_ms: u64,
}

pub(crate) trait Clock {
    fn now_ms(&self) -> u64;
}

pub(crate) struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub(crate) fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        let ms = self.start.elapsed().as_millis();
        u64::try_from(ms).unwrap_or(u64::MAX)
    }
}

pub(crate) trait ControlBackend {
    fn capture_current(&mut self, expected: &[u16]) -> Result<CapturedSelection, ReplaceError>;
    fn read(
        &mut self,
        target: &TargetIdentity,
        own_pid: u32,
    ) -> Result<ControlSnapshot, ReplaceError>;
    fn replace_verified(
        &mut self,
        expect: &ExpectedState,
        replacement: &[u16],
        own_pid: u32,
    ) -> Result<(), ReplaceError>;
}

pub(crate) fn hash_utf16(text: &[u16]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &unit in text {
        h ^= u64::from(unit);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub(crate) fn encode_utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub(crate) fn verify_expected(
    expect: &ExpectedState,
    snap: &ControlSnapshot,
) -> Result<(), ReplaceError> {
    if snap.identity != expect.identity {
        return Err(ReplaceError::TargetMismatch);
    }
    if snap.password {
        return Err(ReplaceError::PasswordProtected);
    }
    if snap.read_only {
        return Err(ReplaceError::ReadOnly);
    }
    if snap.full_text.len() > MAX_BODY_UNITS {
        return Err(ReplaceError::TargetUnavailable);
    }
    if snap.body_hash() != expect.body_hash {
        return Err(ReplaceError::BodyChanged);
    }
    if expect.check_selection && snap.selection != expect.selection {
        return Err(ReplaceError::SelectionChanged);
    }
    let selected = snap
        .full_text
        .get(expect.selection.clone())
        .ok_or(ReplaceError::InvalidRange)?;
    if selected != expect.selected.as_slice() {
        return Err(ReplaceError::SelectionChanged);
    }
    Ok(())
}

fn validate_candidate_units(candidate: &[u16]) -> Result<(), ReplaceError> {
    if candidate.is_empty()
        || candidate.len() > MAX_CANDIDATE_UNITS
        || candidate.iter().any(|&u| u < 0x0020 || u == 0x007F)
    {
        return Err(ReplaceError::InvalidCandidate);
    }
    Ok(())
}

fn validate_selected_units(selected: &[u16]) -> Result<(), ReplaceError> {
    if selected.is_empty()
        || selected.len() > MAX_SELECTION_UNITS
        || selected.iter().any(|&u| u < 0x0020 || u == 0x007F)
    {
        return Err(ReplaceError::SelectionChanged);
    }
    Ok(())
}

fn splice(full: &[u16], range: &Range<usize>, replacement: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(full.len() - range.len() + replacement.len());
    out.extend_from_slice(&full[..range.start]);
    out.extend_from_slice(replacement);
    out.extend_from_slice(&full[range.end..]);
    out
}

struct PendingSelection {
    #[cfg(test)]
    token_id: u64,
    identity: TargetIdentity,
    body_hash: u64,
    range: Range<usize>,
    original: Vec<u16>,
    expires_at_ms: u64,
    staged: Option<Vec<u16>>,
}

struct UndoEntry {
    id: u64,
    target: TargetIdentity,
    body_hash_after: u64,
    range: Range<usize>,
    replaced: Vec<u16>,
    original: Vec<u16>,
    expires_at_ms: u64,
}

pub(crate) struct ReplaceManager<B, C> {
    backend: B,
    clock: C,
    own_pid: u32,
    next_id: u64,
    pending: Option<PendingSelection>,
    requests: HashMap<u64, PendingSelection>,
    undo: VecDeque<UndoEntry>,
}

impl<B: ControlBackend, C: Clock> ReplaceManager<B, C> {
    pub(crate) fn new(backend: B, clock: C, own_pid: u32) -> Self {
        Self {
            backend,
            clock,
            own_pid,
            next_id: 1,
            pending: None,
            requests: HashMap::new(),
            undo: VecDeque::new(),
        }
    }

    fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    fn prune(&mut self, now_ms: u64) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.expires_at_ms <= now_ms)
        {
            self.pending = None;
        }
        self.requests.retain(|_, r| r.expires_at_ms > now_ms);
        self.undo.retain(|e| e.expires_at_ms > now_ms);
    }

    pub(crate) fn clear_pending(&mut self) {
        self.pending = None;
    }

    /// 捕获当前前台应用的结构化选区；失败时也会清掉旧选区，避免旧令牌被复用。
    pub(crate) fn capture_current(&mut self, expected_text: &str) -> Option<SelectionToken> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        self.pending = None;
        let expected = encode_utf16(expected_text);
        let cap = self.backend.capture_current(&expected).ok()?;
        self.register_captured(cap, &expected, now_ms)
    }

    /// 合成桩测试也走这里：把捕获结果登记成一次选区证据。
    pub(crate) fn register_captured(
        &mut self,
        cap: CapturedSelection,
        expected: &[u16],
        now_ms: u64,
    ) -> Option<SelectionToken> {
        if cap.identity.pid == self.own_pid || cap.password || cap.read_only {
            return None;
        }
        if cap.full_text.len() > MAX_BODY_UNITS {
            return None;
        }
        let selected = cap.full_text.get(cap.selection.clone())?;
        if selected != expected || validate_selected_units(selected).is_err() {
            return None;
        }
        let token_id = self.next_id();
        let expires_at_ms = now_ms.saturating_add(SELECTION_TTL_MS);
        self.pending = Some(PendingSelection {
            #[cfg(test)]
            token_id,
            identity: cap.identity,
            body_hash: hash_utf16(&cap.full_text),
            range: cap.selection,
            original: selected.to_vec(),
            expires_at_ms,
            staged: None,
        });
        Some(SelectionToken {
            id: token_id,
            expires_in_ms: SELECTION_TTL_MS,
        })
    }

    #[cfg(test)]
    pub(crate) fn current_selection(&mut self) -> Option<SelectionToken> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        self.pending.as_ref().map(|p| SelectionToken {
            id: p.token_id,
            expires_in_ms: p.expires_at_ms.saturating_sub(now_ms),
        })
    }

    /// 把当前未绑定的选区证据绑定到一次改写请求；之后新选区/点聊天清 pending 都不会影响它。
    pub(crate) fn begin_rewrite(
        &mut self,
        expected_text: &str,
    ) -> Result<RewriteHandle, ReplaceError> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        let Some(pending) = self.pending.take() else {
            return Err(ReplaceError::Unsupported);
        };
        if pending.expires_at_ms <= now_ms {
            return Err(ReplaceError::Expired);
        }
        if pending.original != encode_utf16(expected_text) {
            return Err(ReplaceError::SelectionChanged);
        }
        let id = self.next_id();
        let expires_at_ms = now_ms.saturating_add(SELECTION_TTL_MS);
        let request = PendingSelection {
            #[cfg(test)]
            token_id: id,
            identity: pending.identity,
            body_hash: pending.body_hash,
            range: pending.range,
            original: pending.original,
            expires_at_ms,
            staged: None,
        };
        while self.requests.len() >= MAX_REQUESTS {
            let Some((&oldest, _)) = self.requests.iter().min_by_key(|(_, r)| r.expires_at_ms)
            else {
                break;
            };
            self.requests.remove(&oldest);
        }
        self.requests.insert(id, request);
        Ok(RewriteHandle {
            id,
            expires_in_ms: SELECTION_TTL_MS,
        })
    }

    /// 只登记某次改写请求的候选文本；不写目标，也不碰别的请求或新选区。
    pub(crate) fn stage_request(
        &mut self,
        request_id: u64,
        candidate: &str,
    ) -> Result<(), ReplaceError> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        let units = encode_utf16(candidate);
        validate_candidate_units(&units)?;
        let Some(request) = self.requests.get_mut(&request_id) else {
            return Err(ReplaceError::NoSelection);
        };
        if request.expires_at_ms <= now_ms {
            return Err(ReplaceError::Expired);
        }
        request.staged = Some(units);
        Ok(())
    }

    /// 明确用户点击后，按绑定好的请求执行替换；请求一次性消耗。
    pub(crate) fn commit_request(
        &mut self,
        request_id: u64,
    ) -> Result<ReplaceReceipt, ReplaceError> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        let Some(mut request) = self.requests.remove(&request_id) else {
            return Err(ReplaceError::NoSelection);
        };
        if request.expires_at_ms <= now_ms {
            return Err(ReplaceError::Expired);
        }
        let Some(candidate) = request.staged.take() else {
            self.requests.insert(request_id, request);
            return Err(ReplaceError::NotStaged);
        };
        self.commit_evidence(request, candidate, now_ms)
    }

    /// 一次点击在同一把锁内完成候选登记与提交，避免同一请求 ID 被另一候选串入。
    pub(crate) fn replace_request(
        &mut self,
        request_id: u64,
        candidate: &str,
    ) -> Result<ReplaceReceipt, ReplaceError> {
        self.stage_request(request_id, candidate)?;
        self.commit_request(request_id)
    }

    /// 只登记候选改写文本，不写目标控件；必须等明确的用户点击再调用 `commit_replace`。
    #[cfg(test)]
    pub(crate) fn stage_candidate(
        &mut self,
        selection_id: u64,
        candidate: &str,
    ) -> Result<(), ReplaceError> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        let (token_id, expired) = match self.pending.as_ref() {
            Some(pending) => (pending.token_id, pending.expires_at_ms <= now_ms),
            None => return Err(ReplaceError::NoSelection),
        };
        if token_id != selection_id {
            return Err(ReplaceError::SelectionMismatch);
        }
        if expired {
            self.pending = None;
            return Err(ReplaceError::Expired);
        }
        let units = encode_utf16(candidate);
        validate_candidate_units(&units)?;
        if let Some(pending) = self.pending.as_mut() {
            pending.staged = Some(units);
        }
        Ok(())
    }

    /// 明确用户点击后执行替换：先复核 PID/目标/正文版本/范围，再只替换那一段；成功后压入撤销栈。
    #[cfg(test)]
    pub(crate) fn commit_replace(
        &mut self,
        selection_id: u64,
    ) -> Result<ReplaceReceipt, ReplaceError> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        let Some(mut pending) = self.pending.take() else {
            return Err(ReplaceError::NoSelection);
        };
        if pending.token_id != selection_id {
            self.pending = Some(pending);
            return Err(ReplaceError::SelectionMismatch);
        }
        if pending.expires_at_ms <= now_ms {
            return Err(ReplaceError::Expired);
        }
        let Some(candidate) = pending.staged.take() else {
            self.pending = Some(pending);
            return Err(ReplaceError::NotStaged);
        };
        self.commit_evidence(pending, candidate, now_ms)
    }

    fn commit_evidence(
        &mut self,
        pending: PendingSelection,
        candidate: Vec<u16>,
        now_ms: u64,
    ) -> Result<ReplaceReceipt, ReplaceError> {
        let expect = ExpectedState {
            identity: pending.identity.clone(),
            body_hash: pending.body_hash,
            selection: pending.range.clone(),
            selected: pending.original.clone(),
            check_selection: true,
        };
        let snapshot = self.backend.read(&pending.identity, self.own_pid)?;
        verify_expected(&expect, &snapshot)?;
        let new_len = snapshot
            .full_text
            .len()
            .saturating_sub(pending.range.len())
            .saturating_add(candidate.len());
        if new_len > MAX_BODY_UNITS {
            return Err(ReplaceError::TooLong);
        }
        self.backend
            .replace_verified(&expect, &candidate, self.own_pid)?;
        let post_snapshot = self
            .backend
            .read(&pending.identity, self.own_pid)
            .map_err(|_| ReplaceError::PostVerifyFailed)?;
        let post_text = splice(&snapshot.full_text, &pending.range, &candidate);
        let inserted = pending.range.start..pending.range.start + candidate.len();
        let post_expect = ExpectedState {
            identity: pending.identity.clone(),
            body_hash: hash_utf16(&post_text),
            selection: inserted.clone(),
            selected: candidate.clone(),
            check_selection: false,
        };
        verify_expected(&post_expect, &post_snapshot)
            .map_err(|_| ReplaceError::PostVerifyFailed)?;
        let undo_id = self.next_id();
        let expires_at_ms = now_ms.saturating_add(UNDO_TTL_MS);
        self.undo.push_back(UndoEntry {
            id: undo_id,
            target: pending.identity,
            body_hash_after: post_expect.body_hash,
            range: inserted,
            replaced: candidate,
            original: pending.original,
            expires_at_ms,
        });
        while self.undo.len() > MAX_UNDO {
            self.undo.pop_front();
        }
        Ok(ReplaceReceipt {
            undo_id,
            expires_in_ms: UNDO_TTL_MS,
        })
    }

    /// 明确用户点击撤销栈顶：复核目标、替换后的正文版本和替换范围仍匹配，再写回原文。
    pub(crate) fn undo(&mut self, undo_id: u64) -> Result<(), ReplaceError> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        let Some(top) = self.undo.back() else {
            return Err(ReplaceError::NothingToUndo);
        };
        if top.id != undo_id {
            return Err(ReplaceError::NotTop);
        }
        let Some(entry) = self.undo.pop_back() else {
            return Err(ReplaceError::NothingToUndo);
        };
        if entry.expires_at_ms <= now_ms {
            return Err(ReplaceError::Expired);
        }
        let expect = ExpectedState {
            identity: entry.target.clone(),
            body_hash: entry.body_hash_after,
            selection: entry.range.clone(),
            selected: entry.replaced.clone(),
            check_selection: false,
        };
        let snapshot = self.backend.read(&entry.target, self.own_pid)?;
        verify_expected(&expect, &snapshot)?;
        let new_len = snapshot
            .full_text
            .len()
            .saturating_sub(entry.range.len())
            .saturating_add(entry.original.len());
        if new_len > MAX_BODY_UNITS {
            return Err(ReplaceError::TooLong);
        }
        self.backend
            .replace_verified(&expect, &entry.original, self.own_pid)?;
        let post_snapshot = self
            .backend
            .read(&entry.target, self.own_pid)
            .map_err(|_| ReplaceError::PostVerifyFailed)?;
        let post_text = splice(&snapshot.full_text, &entry.range, &entry.original);
        let restored = entry.range.start..entry.range.start + entry.original.len();
        let post_expect = ExpectedState {
            identity: entry.target,
            body_hash: hash_utf16(&post_text),
            selection: restored,
            selected: entry.original,
            check_selection: false,
        };
        verify_expected(&post_expect, &post_snapshot)
            .map_err(|_| ReplaceError::PostVerifyFailed)?;
        Ok(())
    }

    /// 把栈顶撤销窗口对齐到「从现在起 remaining_ms 毫秒」；悬停暂停/恢复时用。
    pub(crate) fn refresh_undo(
        &mut self,
        undo_id: u64,
        remaining_ms: u64,
    ) -> Result<u64, ReplaceError> {
        let now_ms = self.now_ms();
        self.prune(now_ms);
        let Some(top) = self.undo.back_mut() else {
            return Err(ReplaceError::NothingToUndo);
        };
        if top.id != undo_id {
            return Err(ReplaceError::NotTop);
        }
        top.expires_at_ms = now_ms.saturating_add(remaining_ms);
        Ok(remaining_ms)
    }

    #[cfg(test)]
    fn undo_len(&self) -> usize {
        self.undo.len()
    }
}

static PRODUCTION: OnceLock<Mutex<ReplaceManager<WinEditBackend, SystemClock>>> = OnceLock::new();

fn production() -> &'static Mutex<ReplaceManager<WinEditBackend, SystemClock>> {
    PRODUCTION.get_or_init(|| {
        Mutex::new(ReplaceManager::new(
            WinEditBackend::new(),
            SystemClock::new(),
            std::process::id(),
        ))
    })
}

/// 新的划词/喂选中文字/关闭划词时调用，清掉旧选区证据。
pub(crate) fn clear_pending_selection() {
    if let Ok(mut manager) = production().lock() {
        manager.clear_pending();
    }
}

/// 工具栏读到文字后调用：只把能完整核验的经典 Edit 选区登记为可替换证据。
pub(crate) fn capture_current_selection(expected_text: &str) {
    if let Ok(mut manager) = production().lock() {
        let _ = manager.capture_current(expected_text);
    }
}

/// 后续 IPC 接入：把当前选区证据绑定到一次改写请求（点击工具栏「改写」时调用）。
pub(crate) fn begin_rewrite(expected_text: &str) -> Result<RewriteHandle, ReplaceError> {
    production()
        .lock()
        .map_err(|_| ReplaceError::Internal)?
        .begin_rewrite(expected_text)
}

/// 用户点「替换原文」后调用：同一把锁内登记候选并执行绑定请求的替换。
pub(crate) fn replace_request_rewrite(
    request_id: u64,
    candidate: &str,
) -> Result<ReplaceReceipt, ReplaceError> {
    production()
        .lock()
        .map_err(|_| ReplaceError::Internal)?
        .replace_request(request_id, candidate)
}

/// 后续 IPC 接入：悬停暂停时把栈顶撤销窗口对齐到从现在起 remaining_ms 毫秒。
pub(crate) fn refresh_undo_rewrite(undo_id: u64, remaining_ms: u64) -> Result<u64, ReplaceError> {
    production()
        .lock()
        .map_err(|_| ReplaceError::Internal)?
        .refresh_undo(undo_id, remaining_ms)
}

/// 后续 IPC 接入：明确用户点击后只撤销栈顶的这次替换。
pub(crate) fn undo_rewrite(undo_id: u64) -> Result<(), ReplaceError> {
    production()
        .lock()
        .map_err(|_| ReplaceError::Internal)?
        .undo(undo_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    const OUR_PID: u32 = 9001;
    const TARGET_PID: u32 = 42;

    struct FakeClock {
        now: Arc<AtomicU64>,
    }

    impl FakeClock {
        fn new() -> (Self, Arc<AtomicU64>) {
            let now = Arc::new(AtomicU64::new(1_000));
            (
                Self {
                    now: Arc::clone(&now),
                },
                now,
            )
        }
    }

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            self.now.load(Ordering::SeqCst)
        }
    }

    struct FakeState {
        identity: TargetIdentity,
        full_text: Vec<u16>,
        selection: Range<usize>,
        password: bool,
        read_only: bool,
        foreground: Foreground,
        focus_control: usize,
        fail_write: bool,
        corrupt_write: bool,
        calls: Vec<&'static str>,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Foreground {
        Source,
        OwnApp,
        ThirdParty,
    }

    #[derive(Clone)]
    struct FakeBackend {
        state: Arc<std::sync::Mutex<FakeState>>,
    }

    impl FakeBackend {
        fn new(text: &str, selection: Range<usize>) -> (Self, Arc<std::sync::Mutex<FakeState>>) {
            let state = Arc::new(std::sync::Mutex::new(FakeState {
                identity: TargetIdentity {
                    pid: TARGET_PID,
                    window: 0x1000,
                    control: 0x2000,
                    class: "Edit".into(),
                    kind: ControlKind::Edit,
                },
                full_text: encode_utf16(text),
                selection,
                password: false,
                read_only: false,
                foreground: Foreground::Source,
                focus_control: 0x2000,
                fail_write: false,
                corrupt_write: false,
                calls: Vec::new(),
            }));
            (
                Self {
                    state: Arc::clone(&state),
                },
                state,
            )
        }

        fn read_state(&self) -> std::sync::MutexGuard<'_, FakeState> {
            self.state.lock().unwrap()
        }
    }

    impl ControlBackend for FakeBackend {
        fn capture_current(&mut self, expected: &[u16]) -> Result<CapturedSelection, ReplaceError> {
            let mut st = self.read_state();
            st.calls.push("capture");
            if st.foreground != Foreground::Source || st.password || st.read_only {
                return Err(ReplaceError::TargetUnavailable);
            }
            let selected = st
                .full_text
                .get(st.selection.clone())
                .ok_or(ReplaceError::InvalidRange)?;
            if selected != expected {
                return Err(ReplaceError::SelectionChanged);
            }
            Ok(CapturedSelection {
                identity: st.identity.clone(),
                full_text: st.full_text.clone(),
                selection: st.selection.clone(),
                password: false,
                read_only: false,
            })
        }

        fn read(
            &mut self,
            target: &TargetIdentity,
            own_pid: u32,
        ) -> Result<ControlSnapshot, ReplaceError> {
            let mut st = self.read_state();
            st.calls.push("read");
            if target.pid == own_pid || st.identity != *target {
                return Err(ReplaceError::TargetMismatch);
            }
            match st.foreground {
                Foreground::ThirdParty => return Err(ReplaceError::FocusElsewhere),
                Foreground::Source if st.focus_control != target.control => {
                    return Err(ReplaceError::FocusMoved);
                }
                _ => {}
            }
            Ok(ControlSnapshot {
                identity: st.identity.clone(),
                full_text: st.full_text.clone(),
                selection: st.selection.clone(),
                password: st.password,
                read_only: st.read_only,
            })
        }

        fn replace_verified(
            &mut self,
            expect: &ExpectedState,
            replacement: &[u16],
            own_pid: u32,
        ) -> Result<(), ReplaceError> {
            let snapshot = self.read(&expect.identity, own_pid)?;
            verify_expected(expect, &snapshot)?;
            let mut st = self.read_state();
            st.calls.push("replace");
            if st.fail_write {
                return Err(ReplaceError::WriteFailed);
            }
            let mut next = splice(&st.full_text, &expect.selection, replacement);
            if st.corrupt_write && !next.is_empty() {
                next[0] = b'X' as u16;
            }
            let start = expect.selection.start;
            st.full_text = next;
            st.selection = start..start + replacement.len();
            Ok(())
        }
    }

    type TestManager = ReplaceManager<FakeBackend, FakeClock>;
    type TestState = Arc<std::sync::Mutex<FakeState>>;
    type TestNow = Arc<AtomicU64>;

    fn manager(text: &str, range: Range<usize>) -> (TestManager, TestState, TestNow) {
        let (backend, state) = FakeBackend::new(text, range);
        let (clock, now) = FakeClock::new();
        (ReplaceManager::new(backend, clock, OUR_PID), state, now)
    }

    #[test]
    fn capture_binds_exact_text_and_rejects_trim_mismatch() {
        let (mut m, _state, _now) = manager("原文\n第二行", 0..2);
        assert!(m.capture_current("原文").is_some());
        assert!(m.capture_current(" 原文 ").is_none());
        assert!(m.current_selection().is_none());
    }

    #[test]
    fn rejects_password_readonly_and_multiline_selection() {
        let (mut m, state, _now) = manager("secret", 0..6);
        state.lock().unwrap().password = true;
        assert!(m.capture_current("secret").is_none());
        state.lock().unwrap().password = false;
        state.lock().unwrap().read_only = true;
        assert!(m.capture_current("secret").is_none());
        state.lock().unwrap().read_only = false;
        let (mut m, _state, _now) = manager("第一行\n第二行", 0..4);
        assert!(m.capture_current("第一行\n").is_none());
    }

    #[test]
    fn own_app_foreground_is_allowed_and_password_readonly_rechecked() {
        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().foreground = Foreground::OwnApp;
        assert!(m.commit_replace(token.id).is_ok());

        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().password = true;
        assert_eq!(
            m.commit_replace(token.id),
            Err(ReplaceError::PasswordProtected)
        );

        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().read_only = true;
        assert_eq!(m.commit_replace(token.id), Err(ReplaceError::ReadOnly));
        assert!(state.lock().unwrap().calls.iter().all(|c| *c != "replace"));
    }

    #[test]
    fn rejects_own_process_as_capture_target() {
        let (mut m, state, _now) = manager("hello", 0..5);
        state.lock().unwrap().identity.pid = OUR_PID;
        assert!(m.capture_current("hello").is_none());
    }

    #[test]
    fn stage_does_not_write_and_commit_is_explicit() {
        let (mut m, state, _now) = manager("hello world", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "你好").unwrap();
        assert!(state.lock().unwrap().calls.iter().all(|c| *c != "replace"));
        let receipt = m.commit_replace(token.id).unwrap();
        assert!(receipt.undo_id > 0);
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("你好 world"));
        assert_eq!(m.undo_len(), 1);
    }

    #[test]
    fn evidence_is_one_shot_and_wrong_token_rejected() {
        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        assert_eq!(
            m.commit_replace(token.id + 99),
            Err(ReplaceError::SelectionMismatch)
        );
        assert!(m.commit_replace(token.id).is_ok());
        assert_eq!(m.commit_replace(token.id), Err(ReplaceError::NoSelection));
        assert_eq!(
            state
                .lock()
                .unwrap()
                .calls
                .iter()
                .filter(|c| **c == "replace")
                .count(),
            1
        );
    }

    #[test]
    fn rejects_body_version_selection_and_focus_changes_before_replace() {
        let (mut m, state, _now) = manager("hello world", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().full_text = encode_utf16("hello there");
        assert_eq!(m.commit_replace(token.id), Err(ReplaceError::BodyChanged));

        let (mut m, state, _now) = manager("hello world", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().selection = 0..4;
        assert_eq!(
            m.commit_replace(token.id),
            Err(ReplaceError::SelectionChanged)
        );

        let (mut m, state, _now) = manager("hello world", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().foreground = Foreground::ThirdParty;
        assert_eq!(
            m.commit_replace(token.id),
            Err(ReplaceError::FocusElsewhere)
        );

        let (mut m, state, _now) = manager("hello world", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().focus_control = 0x3000;
        assert_eq!(m.commit_replace(token.id), Err(ReplaceError::FocusMoved));
        assert!(state.lock().unwrap().calls.iter().all(|c| *c != "replace"));
    }

    #[test]
    fn rejects_cross_target_identity_mismatch() {
        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().identity.pid = 77;
        assert_eq!(
            m.commit_replace(token.id),
            Err(ReplaceError::TargetMismatch)
        );
        assert!(state.lock().unwrap().calls.iter().all(|c| *c != "replace"));
    }

    #[test]
    fn rejects_candidate_newline_nul_and_empty() {
        let (mut m, _state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        assert_eq!(
            m.stage_candidate(token.id, ""),
            Err(ReplaceError::InvalidCandidate)
        );
        assert_eq!(
            m.stage_candidate(token.id, "a\nb"),
            Err(ReplaceError::InvalidCandidate)
        );
        assert_eq!(
            m.stage_candidate(token.id, "a\0b"),
            Err(ReplaceError::InvalidCandidate)
        );
    }

    #[test]
    fn selection_and_undo_expire() {
        let (mut m, _state, now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        now.store(1_000 + SELECTION_TTL_MS, Ordering::SeqCst);
        assert!(m.current_selection().is_none());
        assert_eq!(
            m.stage_candidate(token.id, "hi"),
            Err(ReplaceError::NoSelection)
        );

        let (mut m, state, now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        let receipt = m.commit_replace(token.id).unwrap();
        now.store(1_000 + UNDO_TTL_MS, Ordering::SeqCst);
        assert_eq!(m.undo(receipt.undo_id), Err(ReplaceError::NothingToUndo));
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hi"));
    }

    #[test]
    fn replace_then_undo_restores_original_only_once() {
        let (mut m, state, _now) = manager("hello world", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "你好").unwrap();
        let receipt = m.commit_replace(token.id).unwrap();
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("你好 world"));
        assert!(m.undo(receipt.undo_id).is_ok());
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hello world"));
        assert_eq!(m.undo(receipt.undo_id), Err(ReplaceError::NothingToUndo));
        assert_eq!(
            state
                .lock()
                .unwrap()
                .calls
                .iter()
                .filter(|c| **c == "replace")
                .count(),
            2
        );
    }

    #[test]
    fn undo_restores_unicode_original_at_middle_range_with_utf16_length() {
        let full = "A🙂BCDE🙂F";
        let range = 1..7; // UTF-16：🙂BCDE，6 个码元（5 个字符）
        let expected = "🙂BCDE";
        for candidate in ["x", "🙂🙂LONGER"] {
            let (mut m, state, _now) = manager(full, range.clone());
            let token = m.capture_current(expected).unwrap();
            m.stage_candidate(token.id, candidate).unwrap();
            let receipt = m.commit_replace(token.id).unwrap();
            assert_eq!(
                state.lock().unwrap().full_text,
                encode_utf16(&format!("A{candidate}🙂F"))
            );
            assert!(m.undo(receipt.undo_id).is_ok());
            let st = state.lock().unwrap();
            assert_eq!(st.full_text, encode_utf16(full));
            assert_eq!(st.selection, range);
        }
    }

    #[test]
    fn undo_post_verify_failure_is_not_swallowed() {
        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        let receipt = m.commit_replace(token.id).unwrap();
        state.lock().unwrap().corrupt_write = true;
        assert_eq!(m.undo(receipt.undo_id), Err(ReplaceError::PostVerifyFailed));
        assert_eq!(m.undo(receipt.undo_id), Err(ReplaceError::NothingToUndo));
    }

    #[test]
    fn undo_rejects_changed_body_and_consumes_entry() {
        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        let receipt = m.commit_replace(token.id).unwrap();
        state.lock().unwrap().full_text = encode_utf16("hi!");
        assert_eq!(m.undo(receipt.undo_id), Err(ReplaceError::BodyChanged));
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hi!"));
        assert_eq!(m.undo(receipt.undo_id), Err(ReplaceError::NothingToUndo));
    }

    #[test]
    fn stack_keeps_ten_and_only_top_can_undo() {
        let (mut m, state, _now) = manager("0123456789", 0..1);
        let mut receipts = Vec::new();
        for i in 0u8..11 {
            let expected = {
                let mut st = state.lock().unwrap();
                st.selection = 0..1;
                String::from_utf16(&st.full_text[..1]).unwrap()
            };
            let token = m.capture_current(&expected).unwrap();
            let candidate = char::from(b'a' + i).to_string();
            m.stage_candidate(token.id, &candidate).unwrap();
            receipts.push(m.commit_replace(token.id).unwrap());
        }
        assert_eq!(m.undo_len(), MAX_UNDO);
        assert_eq!(m.undo(receipts[0].undo_id), Err(ReplaceError::NotTop));
        assert!(m.undo(receipts[10].undo_id).is_ok());
        assert!(m.undo(receipts[9].undo_id).is_ok());
        assert_eq!(
            state
                .lock()
                .unwrap()
                .calls
                .iter()
                .filter(|c| **c == "replace")
                .count(),
            13
        );
    }

    #[test]
    fn failed_write_or_post_verify_leaves_no_undo_entry() {
        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().fail_write = true;
        assert_eq!(m.commit_replace(token.id), Err(ReplaceError::WriteFailed));
        assert_eq!(m.undo_len(), 0);

        let (mut m, state, _now) = manager("hello", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        state.lock().unwrap().corrupt_write = true;
        assert_eq!(
            m.commit_replace(token.id),
            Err(ReplaceError::PostVerifyFailed)
        );
        assert_eq!(m.undo_len(), 0);
    }

    #[test]
    fn begin_rewrite_binds_request_and_survives_clear_pending() {
        let (mut m, state, _now) = manager("hello world", 0..5);
        let _token = m.capture_current("hello").unwrap();
        let handle = m.begin_rewrite("hello").unwrap();
        assert!(m.current_selection().is_none());
        m.clear_pending();
        m.stage_request(handle.id, "hi").unwrap();
        let receipt = m.commit_request(handle.id).unwrap();
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hi world"));
        assert!(m.undo(receipt.undo_id).is_ok());
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hello world"));
    }

    #[test]
    fn replace_request_stages_and_commits_in_one_call() {
        let (mut m, state, _now) = manager("hello world", 0..5);
        let _token = m.capture_current("hello").unwrap();
        let handle = m.begin_rewrite("hello").unwrap();
        let receipt = m.replace_request(handle.id, "hi").unwrap();
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hi world"));
        assert!(m.undo(receipt.undo_id).is_ok());
        assert_eq!(
            m.replace_request(handle.id, "again"),
            Err(ReplaceError::NoSelection)
        );
    }

    #[test]
    fn write_failures_tell_user_to_check_original() {
        for e in [ReplaceError::WriteFailed, ReplaceError::PostVerifyFailed] {
            assert!(e.message().contains("核对原文"));
            assert!(!e.message().contains("没有改动"));
        }
    }

    #[test]
    fn request_can_only_be_committed_once() {
        let (mut m, state, _now) = manager("hello world", 0..5);
        let _token = m.capture_current("hello").unwrap();
        let handle = m.begin_rewrite("hello").unwrap();
        m.stage_request(handle.id, "hi").unwrap();
        assert!(m.commit_request(handle.id).is_ok());
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hi world"));
        assert_eq!(
            m.stage_request(handle.id, "again"),
            Err(ReplaceError::NoSelection)
        );
        assert_eq!(m.commit_request(handle.id), Err(ReplaceError::NoSelection));
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hi world"));
    }

    #[test]
    fn bound_request_does_not_use_latest_selection() {
        let (mut m, state, _now) = manager("hello world", 0..5);
        let _token = m.capture_current("hello").unwrap();
        let handle = m.begin_rewrite("hello").unwrap();
        state.lock().unwrap().selection = 6..11;
        let _new_token = m.capture_current("world").unwrap();
        m.clear_pending();
        m.stage_request(handle.id, "hi").unwrap();
        assert_eq!(
            m.commit_request(handle.id),
            Err(ReplaceError::SelectionChanged)
        );
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hello world"));
        assert_eq!(m.commit_request(handle.id), Err(ReplaceError::NoSelection));
    }

    #[test]
    fn begin_rewrite_rejects_unsupported_and_mismatched_text() {
        let (mut m, _state, _now) = manager("hello", 0..5);
        assert_eq!(m.begin_rewrite("hello"), Err(ReplaceError::Unsupported));
        let _token = m.capture_current("hello").unwrap();
        assert_eq!(
            m.begin_rewrite("other"),
            Err(ReplaceError::SelectionChanged)
        );
        assert_eq!(m.begin_rewrite("hello"), Err(ReplaceError::Unsupported));
    }

    #[test]
    fn expired_request_is_not_revived_by_new_selection() {
        let (mut m, state, now) = manager("hello", 0..5);
        let _token = m.capture_current("hello").unwrap();
        let handle = m.begin_rewrite("hello").unwrap();
        now.store(1_000 + SELECTION_TTL_MS, Ordering::SeqCst);
        assert_eq!(
            m.stage_request(handle.id, "hi"),
            Err(ReplaceError::NoSelection)
        );
        let _new = m.capture_current("hello").unwrap();
        assert_eq!(
            m.stage_request(handle.id, "hi"),
            Err(ReplaceError::NoSelection)
        );
        assert_eq!(m.commit_request(handle.id), Err(ReplaceError::NoSelection));
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hello"));
    }

    #[test]
    fn refresh_undo_sets_remaining_window() {
        let (mut m, _state, now) = manager("hello", 0..5);
        assert_eq!(m.refresh_undo(1, 2_000), Err(ReplaceError::NothingToUndo));
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        let receipt = m.commit_replace(token.id).unwrap();
        assert_eq!(
            m.refresh_undo(receipt.undo_id + 99, 2_000),
            Err(ReplaceError::NotTop)
        );
        now.store(1_000 + 5_000, Ordering::SeqCst);
        assert_eq!(m.refresh_undo(receipt.undo_id, 2_000), Ok(2_000));
        now.store(1_000 + 6_999, Ordering::SeqCst);
        assert!(m.undo(receipt.undo_id).is_ok());
        assert_eq!(
            m.refresh_undo(receipt.undo_id, 2_000),
            Err(ReplaceError::NothingToUndo)
        );
    }

    #[test]
    fn hover_extension_keeps_top_undo_alive() {
        let (mut m, state, now) = manager("hello world", 0..5);
        let token = m.capture_current("hello").unwrap();
        m.stage_candidate(token.id, "hi").unwrap();
        let first = m.commit_replace(token.id).unwrap();
        let token2 = m.capture_current("hi").unwrap();
        m.stage_candidate(token2.id, "hey").unwrap();
        let top = m.commit_replace(token2.id).unwrap();
        assert_eq!(m.undo_len(), 2);
        assert_eq!(
            m.refresh_undo(first.undo_id, 60_000),
            Err(ReplaceError::NotTop)
        );
        now.store(1_000 + 5_000, Ordering::SeqCst);
        // 悬停暂停：把栈顶窗口重置为 60 秒，并在保持悬停时续期。
        assert_eq!(m.refresh_undo(top.undo_id, 60_000), Ok(60_000));
        now.store(1_000 + 29_000, Ordering::SeqCst);
        assert_eq!(m.refresh_undo(top.undo_id, 60_000), Ok(60_000));
        // 移开恢复：按暂停时剩余 1000 毫秒对齐，仍只允许撤销栈顶。
        now.store(1_000 + 39_000, Ordering::SeqCst);
        assert_eq!(m.refresh_undo(top.undo_id, 1_000), Ok(1_000));
        assert_eq!(
            m.refresh_undo(first.undo_id, 1_000),
            Err(ReplaceError::NotTop)
        );
        now.store(1_000 + 39_999, Ordering::SeqCst);
        assert_eq!(m.undo(first.undo_id), Err(ReplaceError::NotTop));
        assert!(m.undo(top.undo_id).is_ok());
        assert_eq!(state.lock().unwrap().full_text, encode_utf16("hi world"));
        assert_eq!(m.undo(first.undo_id), Err(ReplaceError::NothingToUndo));

        let (mut expired, _state, now) = manager("hello", 0..5);
        let token = expired.capture_current("hello").unwrap();
        expired.stage_candidate(token.id, "hi").unwrap();
        let receipt = expired.commit_replace(token.id).unwrap();
        now.store(1_000 + UNDO_TTL_MS, Ordering::SeqCst);
        assert_eq!(
            expired.refresh_undo(receipt.undo_id, 1_000),
            Err(ReplaceError::NothingToUndo)
        );
    }
}
