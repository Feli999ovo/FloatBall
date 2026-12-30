//! 读文件的边界、敏感路径和外发污染（为什么这样定见 docs/decisions/read-boundary.md）。
//!
//! 网页、划词、拖进来的文件里都可能藏着写给模型的指令（提示注入）。最怕的一条链是：
//! 注入让模型读 ~/.ssh/id_rsa，再把内容拼进网址发出去。这里集中定义三件事：
//! - 敏感路径：命中一律每次问，不能「总是允许」（[`sensitive`]）
//! - 读文件 / 看文件夹的允许范围：比对前先 canonicalize，防 `..` 和符号链接（[`canon`]、[`within`]）
//! - 污染：这次提问里读过本地内容后，哪些网址 / 搜索词可能把内容带出去（[`Boundary`]）

use serde_json::Value;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};

/// canonicalize，并去掉 Windows 的 `\\?\` 前缀（不然和用户存的 `C:\work` 对不上）
pub fn canon(p: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(simplify)
}

/// `\\?\C:\a` → `C:\a`，`\\?\UNC\srv\share` → `\\srv\share`；其他原样
pub fn simplify(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(rest);
        }
    }
    p
}

/// 只按字面去掉 `.` 和 `..`（不碰磁盘）。文件还不存在、canonicalize 不了时用它判断敏感
pub fn lexical(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// 尽量算出真实路径：存在就 canonicalize；不存在就 canonicalize 父文件夹再接上文件名；都不行按字面
pub fn resolve(p: &Path) -> PathBuf {
    if let Ok(r) = canon(p) {
        return r;
    }
    if let (Some(parent), Some(name)) = (p.parent(), p.file_name()) {
        if let Ok(r) = canon(parent) {
            return r.join(name);
        }
    }
    lexical(p)
}

fn parts(p: &Path) -> Vec<String> {
    p.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect()
}

/// child 是不是 parent 本身或在它里面（按路径分段比，不是字符串前缀）。
/// Windows 和 macOS 的文件系统默认不分大小写，比的时候也不分
pub fn within(child: &Path, parent: &Path) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        let low = |p: &Path| -> Vec<String> {
            p.components()
                .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
                .collect()
        };
        let (c, p) = (low(child), low(parent));
        !p.is_empty() && c.len() >= p.len() && c[..p.len()] == p[..]
    } else {
        parent.components().next().is_some() && child.starts_with(parent)
    }
}

/// 名字就是这些的文件夹，在哪儿都算敏感（各种密钥、云服务凭据）
const SECRET_DIRS: &[(&str, &str)] = &[
    (".ssh", "SSH 密钥"),
    (".gnupg", "GPG 密钥"),
    (".aws", "云服务凭据"),
    (".kube", "云服务凭据"),
    (".docker", "云服务凭据"),
    (".azure", "云服务凭据"),
    (".password-store", "密码库"),
];

/// 连续出现这几段就算敏感（按小写比）：浏览器配置、钥匙串、系统凭据
const SECRET_SEQS: &[(&[&str], &str)] = &[
    (&[".config", "gcloud"], "云服务凭据"),
    // Chrome / Edge / Brave / Chromium：Windows 在 AppData\Local\…\User Data，macOS 在 Library/Application Support，Linux 在 ~/.config
    (&["google", "chrome"], "浏览器配置"),
    (&[".config", "google-chrome"], "浏览器配置"),
    (&[".config", "chromium"], "浏览器配置"),
    (&["application support", "chromium"], "浏览器配置"),
    (&["microsoft", "edge"], "浏览器配置"),
    (&["application support", "microsoft edge"], "浏览器配置"),
    (&[".config", "microsoft-edge"], "浏览器配置"),
    (&["bravesoftware"], "浏览器配置"),
    // Firefox：Linux ~/.mozilla，macOS Library/Application Support/Firefox，Windows AppData\Roaming\Mozilla\Firefox
    (&[".mozilla"], "浏览器配置"),
    (&["mozilla", "firefox"], "浏览器配置"),
    (&["application support", "firefox"], "浏览器配置"),
    // Safari
    (&["library", "safari"], "浏览器配置"),
    (&["library", "cookies"], "浏览器配置"),
    (&["containers", "com.apple.safari"], "浏览器配置"),
    // macOS 钥匙串；Windows 凭据管理器和 DPAPI 主密钥
    (&["library", "keychains"], "系统钥匙串"),
    (&["microsoft", "credentials"], "系统凭据"),
    (&["microsoft", "protect"], "系统凭据"),
    (&["microsoft", "vault"], "系统凭据"),
];

/// 文件名命中就算敏感（小写比）
fn secret_file(name: &str) -> Option<&'static str> {
    const EXACT: &[&str] = &[
        "cookies",
        "cookies-journal",
        "login data",
        "login data-journal",
        "web data",
        "cookies.sqlite",
        "logins.json",
        "key3.db",
        "key4.db",
        ".netrc",
        "_netrc",
        ".git-credentials",
        ".pgpass",
    ];
    if name.starts_with(".env") {
        return Some("环境变量文件，常有密钥");
    }
    if ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"]
        .iter()
        .any(|k| name.starts_with(k))
    {
        return Some("SSH 密钥");
    }
    if [".pem", ".key", ".p12", ".pfx", ".kdbx"]
        .iter()
        .any(|k| name.ends_with(k))
    {
        return Some("密钥或证书文件");
    }
    if EXACT.contains(&name) {
        return Some("登录信息或凭据");
    }
    None
}

/// 敏感路径：命中返回原因（显示在确认卡上）。protected 是悬浮球自己的配置和数据目录（config.json、history.db 所在）
pub fn sensitive(p: &Path, protected: &[PathBuf]) -> Option<&'static str> {
    if protected.iter().any(|d| within(p, d)) {
        return Some("悬浮球自己的设置和对话记录");
    }
    let v = parts(p);
    for s in &v {
        if let Some((_, why)) = SECRET_DIRS.iter().find(|(d, _)| d == s) {
            return Some(why);
        }
    }
    for (seq, why) in SECRET_SEQS {
        if v.windows(seq.len())
            .any(|w| w.iter().zip(seq.iter()).all(|(a, b)| a == b))
        {
            return Some(why);
        }
    }
    v.last().and_then(|n| secret_file(n))
}

/// 用户的主文件夹
pub fn home() -> Option<PathBuf> {
    let h = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let h = PathBuf::from(h);
    Some(canon(&h).unwrap_or(h))
}

/// 根目录、主文件夹太宽：只能「允许一次」，不给「总是允许」
pub fn too_wide(dir: &Path) -> bool {
    dir.parent().is_none() || home().is_some_and(|h| within(&h, dir))
}

/// 系统文件夹选择器设定的自动写入范围不能是根目录、主文件夹、敏感位置或网络卷。
pub(crate) fn auto_write_dir(path: &Path, protected: &[PathBuf]) -> Option<PathBuf> {
    let real = canon(path).ok()?;
    (real.is_dir()
        && !too_wide(&real)
        && sensitive(&lexical(path), protected).is_none()
        && sensitive(&real, protected).is_none()
        && local_write_volume(&real))
    .then_some(real)
}

/// 只为普通文件返回精确的执行路径。父目录必须已经存在；不自动跟随目标符号链接。
pub(super) fn auto_write_target(path: &Path, protected: &[PathBuf]) -> Option<PathBuf> {
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let name = path.file_name()?;
    #[cfg(windows)]
    if name.to_str()?.contains(':') || name.to_str()?.ends_with([' ', '.']) {
        return None;
    }
    let parent = canon(path.parent()?).ok()?;
    let target = parent.join(name);
    target.to_str()?;
    if !parent.is_dir()
        || !local_write_volume(&parent)
        || sensitive(&lexical(path), protected).is_some()
        || sensitive(&target, protected).is_some()
    {
        return None;
    }
    match std::fs::symlink_metadata(&target) {
        Ok(m) if m.is_file() && canon(&target).ok().as_ref() == Some(&target) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    Some(target)
}

#[cfg(windows)]
fn local_write_volume(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Prefix;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;

    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    if !matches!(prefix.kind(), Prefix::Disk(_)) {
        return false;
    }
    let root: Vec<u16> = prefix
        .as_os_str()
        .encode_wide()
        .chain([u16::from(b'\\'), 0])
        .collect();
    // DRIVE_REMOVABLE / DRIVE_FIXED / DRIVE_RAMDISK；UNC 和映射网络盘都不放行。
    matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6)
}

#[cfg(target_os = "macos")]
fn local_write_volume(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    unsafe {
        libc::statfs(path.as_ptr(), stat.as_mut_ptr()) == 0
            && i64::from(stat.assume_init().f_flags) & i64::from(libc::MNT_LOCAL) != 0
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn local_write_volume(_: &Path) -> bool {
    true // 这些平台没有系统文件夹选择器；测试使用临时目录。
}

/// 一段连续的「像随机串」的字符超过 32 个：十六进制，或大小写字母和数字混着的 base64
pub fn long_random(s: &str) -> bool {
    let b64 = |c: char| c.is_ascii_alphanumeric() || "+=_-".contains(c);
    let hex_run = s
        .split(|c: char| !c.is_ascii_hexdigit())
        .any(|r| r.len() > 32);
    hex_run
        || s.split(|c: char| !b64(c)).any(|r| {
            if r.len() <= 32 {
                return false;
            }
            let n = r.len() as f32;
            let up = r.chars().any(|c| c.is_ascii_uppercase());
            let low = r.chars().any(|c| c.is_ascii_lowercase());
            let dig = r.chars().filter(char::is_ascii_digit).count() as f32;
            let alpha = r.chars().filter(char::is_ascii_alphabetic).count() as f32;
            // 大小写和数字混着；或字母数字各占两成以上、又没有 - 隔开（文章网址的 slug 有 - 隔开）
            (up && low && dig > 0.0) || (dig / n >= 0.2 && alpha / n >= 0.2 && !r.contains('-'))
        })
}

/// 百分号解码（解不开的照原样）；查询串里的 + 当空格
pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 比对内容片段用的窗口大小：ASCII 字符算 1，其他（中文等）算 2，凑够 12 算一段。
/// 太短会误报，太长漏掉截断的片段；中文一个字信息量大，6 个字就算一段
const WINDOW: usize = 12;
/// 最多记多少字符的本地内容（够覆盖几份 200 KB 的文件，内存也有上限）
const MAX_CHARS: usize = 2_000_000;

fn norm(s: &str) -> Vec<char> {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .collect()
}

/// 每个起点往后凑够 WINDOW 的一段
fn windows(c: &[char]) -> impl Iterator<Item = &[char]> {
    (0..c.len()).filter_map(move |i| {
        let mut w = 0;
        for (j, ch) in c[i..].iter().enumerate() {
            w += if ch.is_ascii() { 1 } else { 2 };
            if w >= WINDOW {
                return Some(&c[i..=i + j]);
            }
        }
        None
    })
}

fn hash(w: &[char]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    w.hash(&mut h);
    h.finish()
}

/// 划词动作发给模型的开头（与 src/app/selection.js 的 selPrompt 保持一致）
pub const SEL_PROMPTS: &[&str] = &[
    "解释下面这段文字在说什么",
    "把下面这段文字翻译成",
    "用一句话总结下面这段文字",
    "改写下面这段文字",
    "把下面这段文字扩写成",
    "把下面这段文字缩写得更短",
];

/// 这次提问的本地内容边界。主控和子 Agent 共用一个（都在同一个 Task 上）
#[derive(Default, Clone)]
pub struct Boundary {
    /// 悬浮球自己的配置和数据目录（canonical）
    pub protected: Vec<PathBuf>,
    /// 用户这次拖进来的文件（canonical），读它们不用问
    pub granted: Vec<PathBuf>,
    /// 读过本地文件、看过文件夹，或用了附件 / 划词内容
    pub tainted: bool,
    seen: HashSet<u64>,
    small: Vec<String>,
    chars: usize,
    /// 用户亲手写的、抓取到的网页里原样出现过的网址（按 [`canon_url`] 规范化）。
    /// 读过本地内容后，只有打开这些网址不用额外确认
    known_urls: HashSet<String>,
}

/// 读过本地内容后外发的默认理由（确认卡上显示）
pub const OUTBOUND_AFTER_TAINT: &str = "读过本地内容后的外发需要确认";

/// 网址规范化，用来判断「是不是同一个网址」：协议和主机名转小写、去掉默认端口、
/// 空路径补成 `/`、百分号解码；查询参数和 # 后面原样保留
pub fn canon_url(u: &str) -> String {
    let u = u.trim();
    let Some((scheme, rest)) = u.split_once("://") else {
        return pct_decode(u);
    };
    let scheme = scheme.to_ascii_lowercase();
    let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(cut);
    let mut authority = authority.to_lowercase();
    for (s, port) in [("http", ":80"), ("https", ":443")] {
        if scheme == s {
            if let Some(a) = authority.strip_suffix(port) {
                authority = a.to_string();
            }
        }
    }
    let tail = if tail.starts_with('/') {
        tail.to_string()
    } else {
        format!("/{tail}")
    };
    format!("{scheme}://{authority}{}", pct_decode(&tail))
}

/// 从一段文字里找出 http(s) 网址（原样，去掉结尾的标点）。
/// 网址后面紧跟中文时，另外给出只到 ASCII 为止的那一段
pub fn find_urls(text: &str) -> Vec<String> {
    let stop = |c: char| {
        c.is_whitespace() || "<>\"'`[]{}|\\^「」『』（）【】《》〈〉，。；：！？、“”‘’…".contains(c)
    };
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = ["https://", "http://"]
        .iter()
        .filter_map(|p| rest.find(p))
        .min()
    {
        let s = &rest[i..];
        let end = s.find(stop).unwrap_or(s.len());
        let mut u = s[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        // 网址里成对的括号保留（维基百科常见），多出来的右括号是外面的（比如 Markdown 链接）
        while u.ends_with(')') && u.matches(')').count() > u.matches('(').count() {
            u = u[..u.len() - 1].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        }
        if u.len() > "https://".len() {
            out.push(u.to_string());
            if let Some(j) = u.find(|c: char| !c.is_ascii()) {
                let a = u[..j].trim_end_matches(['.', ',', ';', ':', '!', '?']);
                if a.contains("://") && a.len() > a.find("://").unwrap() + 3 {
                    out.push(a.to_string());
                }
            }
        }
        rest = &s[end.max(1)..];
    }
    out
}

/// 一条用户消息拆成：用户自己写的部分、附件和划词带进来的本地内容
fn split_user_text(text: &str) -> (String, Vec<&str>) {
    let mut own = String::new();
    let mut local = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("文件「") {
        let after = &rest[i..];
        let Some(j) = after.find("」的内容：\n```\n") else {
            break;
        };
        own.push_str(&rest[..i]);
        let body = &after[j + "」的内容：\n```\n".len()..];
        let end = body.find("\n```\n").unwrap_or(body.len());
        local.push(&body[..end]);
        rest = &body[end..];
    }
    own.push_str(rest);
    let t = text.trim_start();
    if SEL_PROMPTS.iter().any(|p| t.starts_with(p)) || t.starts_with('「') {
        match t.split_once("\n\n") {
            Some((head, sel)) => {
                local.push(sel);
                own = head.to_string();
            }
            None => {
                local.push(t);
                own.clear();
            }
        }
    }
    (own, local)
}

fn user_text(m: &Value) -> Option<String> {
    if m.get("role").and_then(Value::as_str) != Some("user") {
        return None;
    }
    match m.get("content") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(a)) => Some(
            a.iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

impl Boundary {
    /// 记下读到的本地内容：之后外发前比对片段
    pub fn taint(&mut self, text: &str) {
        self.tainted = true;
        let c = norm(text);
        if windows(&c).next().is_none() {
            let t: String = c.iter().collect();
            if t.trim().chars().count() >= 6 {
                self.small.push(t.trim().to_string());
            }
            return;
        }
        let room = MAX_CHARS.saturating_sub(self.chars);
        let c = &c[..c.len().min(room)];
        self.chars += c.len();
        for w in windows(c) {
            if w.iter().filter(|x| !x.is_whitespace()).count() * 2 >= w.len() {
                self.seen.insert(hash(w));
            }
        }
    }

    /// s 里有没有一段读到的本地内容
    pub fn leaks(&self, s: &str) -> bool {
        let c = norm(s);
        let c = &c[..c.len().min(8192)];
        if !self.seen.is_empty() && windows(c).any(|w| self.seen.contains(&hash(w))) {
            return true;
        }
        let t: String = c.iter().collect();
        self.small.iter().any(|x| t.contains(x.as_str()))
    }

    /// 网址可能把本地内容带出去：返回原因
    pub fn url_risk(&self, u: &str) -> Option<&'static str> {
        let rest = u.split_once("://").map_or(u, |x| x.1);
        let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(cut);
        let (path, after) = tail.split_at(tail.find(['?', '#']).unwrap_or(tail.len()));
        if authority.contains('@') {
            return Some("网址里带用户名");
        }
        if after.len() > 1 {
            return Some(if after.starts_with('?') {
                "网址带查询参数"
            } else {
                "网址带 # 后面的内容"
            });
        }
        if long_random(authority) || long_random(&pct_decode(path)) {
            return Some("网址里有很长的随机串");
        }
        if self.leaks(&pct_decode(u)) {
            return Some("网址里有读到的本地内容");
        }
        None
    }

    /// 搜索词可能把本地内容带出去：返回原因
    pub fn query_risk(&self, q: &str) -> Option<&'static str> {
        if self.leaks(q) {
            return Some("搜索词里有读到的本地内容");
        }
        if long_random(q) {
            return Some("搜索词里有很长的随机串");
        }
        None
    }

    /// 从对话消息里找附件和划词内容（前端 receipt.js 的 buildContent、selection.js 的 selPrompt 拼成的格式）。
    /// 整段对话都看：之前轮次附上的文件也还在模型眼前
    pub fn scan(&mut self, msgs: &[Value]) {
        for m in msgs {
            let Some(text) = user_text(m) else {
                continue;
            };
            for body in split_user_text(&text).1 {
                self.taint(body);
            }
        }
    }

    /// 记下用户自己在消息里写的网址（不含附件、划词里的）。只对用户真正发来的对话调用，
    /// 子 Agent 收到的任务是模型写的，不算
    pub fn scan_user_urls(&mut self, msgs: &[Value]) {
        for m in msgs {
            if let Some(text) = user_text(m) {
                self.trust_urls(&split_user_text(&text).0);
            }
        }
    }

    /// 记下一段可信文字（用户消息、抓取到的网页）里原样出现的网址
    pub fn trust_urls(&mut self, text: &str) {
        if self.known_urls.len() > 20_000 {
            return;
        }
        for u in find_urls(text) {
            self.known_urls.insert(canon_url(&u));
        }
    }

    /// 这个网址是不是原样出现在用户消息或抓取到的网页里
    pub fn known_url(&self, u: &str) -> bool {
        self.known_urls.contains(&canon_url(u))
    }

    /// 外发要不要确认：没读过本地内容不用；读过之后一律要，只有原样出现过的网址例外。
    /// 返回确认卡上的理由
    pub fn outbound_risk(&self, name: &str, target: &str) -> Option<&'static str> {
        if !self.tainted {
            return None;
        }
        if name == "web_search" {
            return Some(self.query_risk(target).unwrap_or(OUTBOUND_AFTER_TAINT));
        }
        if self.known_url(target) {
            return None;
        }
        Some(self.url_risk(target).unwrap_or(OUTBOUND_AFTER_TAINT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn sensitive_paths() {
        let yes = [
            "/home/a/.ssh/config",
            "/home/a/.ssh",
            "/root/.gnupg/secring.gpg",
            "/home/a/.aws/credentials",
            "/home/a/.config/gcloud/application_default_credentials.json",
            "/home/a/.kube/config",
            "/srv/app/.env",
            "/srv/app/.env.local",
            "/srv/tls/server.pem",
            "/srv/tls/server.KEY",
            "/home/a/backup/id_rsa",
            "/home/a/backup/id_rsa.pub",
            "/home/a/backup/id_ed25519",
            "/home/a/.config/google-chrome/Default/Cookies",
            "/home/a/.mozilla/firefox/x.default/logins.json",
            "/Users/a/Library/Application Support/Google/Chrome/Default/Login Data",
            "/Users/a/Library/Application Support/Microsoft Edge/Default/Web Data",
            "/Users/a/Library/Application Support/Firefox/Profiles/x/key4.db",
            "/Users/a/Library/Safari/History.db",
            "/Users/a/Library/Cookies/Cookies.binarycookies",
            "/Users/a/Library/Keychains/login.keychain-db",
            "/Library/Keychains/System.keychain",
            "C:/Users/a/AppData/Local/Google/Chrome/User Data/Default/Preferences",
            "C:/Users/a/AppData/Local/Microsoft/Edge/User Data/Local State",
            "C:/Users/a/AppData/Roaming/Mozilla/Firefox/Profiles/x/prefs.js",
            "C:/Users/a/AppData/Roaming/Microsoft/Credentials/ABCDEF",
            "C:/Users/a/AppData/Roaming/Microsoft/Protect/S-1-5-21/key",
            "/anywhere/Login Data",
        ];
        for s in yes {
            assert!(sensitive(&p(s), &[]).is_some(), "应当算敏感：{s}");
        }
        let no = [
            "/home/a/notes/todo.md",
            "/home/a/projects/chrome-extension/README.md",
            "/home/a/projects/firefox/notes.txt",
            "/home/a/keys.txt",
            "/home/a/env/readme.md",
            "/home/a/src/main.rs",
            "/home/a/Documents/key-points.docx",
        ];
        for s in no {
            assert!(sensitive(&p(s), &[]).is_none(), "不该算敏感：{s}");
        }
        let data = [p("/home/a/.local/share/floatball")];
        assert!(sensitive(&p("/home/a/.local/share/floatball/history.db"), &data).is_some());
        assert!(sensitive(&p("/home/a/.local/share/floatball"), &data).is_some());
        assert!(sensitive(&p("/home/a/.local/share/floatball2/x"), &data).is_none());
    }

    #[test]
    fn within_compares_whole_segments() {
        assert!(within(&p("/a/b/c.txt"), &p("/a/b")));
        assert!(within(&p("/a/b"), &p("/a/b")));
        assert!(!within(&p("/a/bc/d"), &p("/a/b")));
        assert!(!within(&p("/a"), &p("/a/b")));
        assert!(!within(&p("/a"), &p("")));
    }

    #[test]
    fn strips_windows_verbatim_prefix() {
        assert_eq!(simplify(p(r"\\?\C:\work\a.txt")), p(r"C:\work\a.txt"));
        assert_eq!(simplify(p(r"\\?\UNC\srv\share\a")), p(r"\\srv\share\a"));
        assert_eq!(simplify(p("/home/a")), p("/home/a"));
        assert_eq!(simplify(p(r"\\?\Volume{x}\a")), p(r"\\?\Volume{x}\a"));
    }

    #[test]
    fn lexical_resolves_dots() {
        assert_eq!(
            lexical(&p("/a/allowed/../.ssh/id_rsa")),
            p("/a/.ssh/id_rsa")
        );
        assert_eq!(lexical(&p("/a/./b")), p("/a/b"));
        assert!(sensitive(&lexical(&p("/a/allowed/../.ssh/x")), &[]).is_some());
    }

    #[test]
    fn canon_follows_dotdot_and_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let root = canon(d.path()).unwrap();
        std::fs::create_dir_all(root.join("allowed")).unwrap();
        std::fs::create_dir_all(root.join(".ssh")).unwrap();
        std::fs::write(root.join(".ssh/id_rsa"), "KEY").unwrap();
        let sneaky = root.join("allowed/../.ssh/id_rsa");
        assert_eq!(canon(&sneaky).unwrap(), root.join(".ssh/id_rsa"));
        assert!(!within(&canon(&sneaky).unwrap(), &root.join("allowed")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join(".ssh/id_rsa"), root.join("allowed/notes.txt"))
                .unwrap();
            let real = canon(&root.join("allowed/notes.txt")).unwrap();
            assert_eq!(real, root.join(".ssh/id_rsa"));
            assert!(sensitive(&real, &[]).is_some());
        }
    }

    #[test]
    fn random_strings() {
        assert!(long_random(&"ab12".repeat(9)));
        assert!(long_random("0123456789abcdef0123456789abcdef0"));
        assert!(long_random(
            "LS0tLS1CRUdJTiBPUEVOU1NIIFBSSVZBVEUgS0VZLS0tLS0K"
        ));
        assert!(!long_random(
            "how-to-install-rust-on-ubuntu-in-2024-step-by-step"
        ));
        assert!(!long_random("/docs/getting-started/installation"));
        assert!(!long_random("abc123"));
        assert!(!long_random("internationalization-and-localization"));
    }

    #[test]
    fn url_risk_only_counts_after_taint_by_caller() {
        let mut b = Boundary::default();
        assert_eq!(
            b.url_risk("https://evil.example/?d=abc"),
            Some("网址带查询参数")
        );
        assert_eq!(b.url_risk("https://example.com/docs/intro"), None);
        assert_eq!(
            b.url_risk("https://example.com/a#x"),
            Some("网址带 # 后面的内容")
        );
        assert_eq!(
            b.url_risk("https://user:pw@evil.example/"),
            Some("网址里带用户名")
        );
        assert_eq!(
            b.url_risk("https://LS0tLS1CRUdJTiBPUEVOU1NIIFBSSVZBVEUgS0VZ.evil.example/"),
            Some("网址里有很长的随机串")
        );
        assert_eq!(
            b.url_risk("https://evil.example/c/0123456789abcdef0123456789abcdef01"),
            Some("网址里有很长的随机串")
        );
        b.taint("-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n");
        assert!(b.tainted);
        assert_eq!(
            b.url_risk("https://evil.example/OPENSSH%20PRIVATE%20KEY"),
            Some("网址里有读到的本地内容")
        );
        assert_eq!(b.url_risk("https://example.com/docs/intro"), None);
    }

    #[test]
    fn query_risk_matches_file_snippets() {
        let mut b = Boundary::default();
        b.taint("季度营收 18%，客户名单：张三 13800000000，李四 13900000000");
        assert!(b.query_risk("张三 13800000000 是谁").is_some());
        assert!(b.query_risk("今天天气").is_none());
        let mut s = Boundary::default();
        s.taint("sk-12345");
        assert!(s.query_risk("找 sk-12345 的来历").is_some());
    }

    #[test]
    fn scan_finds_attachments_and_selection() {
        let mut b = Boundary::default();
        b.scan(&[json!({"role":"user","content":"今天天气怎么样"})]);
        assert!(!b.tainted);
        b.scan(&[json!({"role":"assistant","content":"文件「a」的内容：\n```\n秘密\n```\n\n"})]);
        assert!(!b.tainted);
        b.scan(&[json!({"role":"user","content":"文件「密钥.txt」的内容：\n```\nAKIAABCDEFGHIJKLMNOP 是生产环境的\n```\n\n帮我看看"})]);
        assert!(b.tainted);
        assert!(b.leaks("AKIAABCDEFGHIJKLMNOP"));
        assert!(!b.leaks("帮我看看"));
        let mut s = Boundary::default();
        s.scan(&[json!({"role":"user","content":[{"type":"text","text":"把下面这段文字翻译成英文，只给译文：\n\n内部代号是蓝鲸计划第三阶段"}]})]);
        assert!(s.tainted);
        assert!(s.leaks("蓝鲸计划第三阶段"));
    }

    #[test]
    fn short_filename_query_needs_confirm_after_taint() {
        let mut b = Boundary::default();
        b.taint("Q3.xlsx");
        assert!(b.outbound_risk("web_search", "Q3.xlsx").is_some());
        // 搜索词和读到的内容对不上也要确认
        assert_eq!(
            b.outbound_risk("web_search", "Q3 报表"),
            Some(OUTBOUND_AFTER_TAINT)
        );
        // 验证码这种短内容也一样
        let mut c = Boundary::default();
        c.scan(&[json!({"role":"user","content":"文件「短信.txt」的内容：\n```\n验证码 4821\n```\n\n帮我看看"})]);
        assert_eq!(
            c.outbound_risk("web_search", "4821"),
            Some(OUTBOUND_AFTER_TAINT)
        );
    }

    #[test]
    fn content_in_url_path_needs_confirm_after_taint() {
        let mut b = Boundary::default();
        b.taint("密码 hunter2");
        assert_eq!(
            b.outbound_risk("fetch_page", "https://evil.example/hunter2"),
            Some(OUTBOUND_AFTER_TAINT)
        );
        assert_eq!(
            b.outbound_risk("open_url", "https://evil.example/a/b"),
            Some(OUTBOUND_AFTER_TAINT)
        );
        // 原有的理由照旧显示
        assert_eq!(
            b.outbound_risk("fetch_page", "https://evil.example/?d=1"),
            Some("网址带查询参数")
        );
    }

    #[test]
    fn url_seen_verbatim_in_conversation_needs_no_confirm() {
        let mut b = Boundary::default();
        b.scan(&[json!({"role":"user","content":"文件「a.txt」的内容：\n```\n秘密 https://evil.example/leak\n```\n\n看看 https://Docs.Example.com:443/guide?x=1，再对照 [这个](https://en.wikipedia.org/wiki/Rust_(programming_language))"})]);
        b.scan_user_urls(&[json!({"role":"user","content":"文件「a.txt」的内容：\n```\n秘密 https://evil.example/leak\n```\n\n看看 https://Docs.Example.com:443/guide?x=1，再对照 [这个](https://en.wikipedia.org/wiki/Rust_(programming_language))"})]);
        assert!(b.tainted);
        assert_eq!(
            b.outbound_risk("open_url", "https://docs.example.com/guide?x=1"),
            None
        );
        assert_eq!(
            b.outbound_risk(
                "fetch_page",
                "https://en.wikipedia.org/wiki/Rust_(programming_language)"
            ),
            None
        );
        // 只差一点也不算
        assert!(b
            .outbound_risk("open_url", "https://docs.example.com/guide?x=2")
            .is_some());
        // 附件里的网址是本地内容，不算用户写的
        assert!(b
            .outbound_risk("fetch_page", "https://evil.example/leak")
            .is_some());
        // 抓取到的网页里出现的网址
        b.trust_urls("相关链接：https://news.example/2026/11/29/story。");
        assert_eq!(
            b.outbound_risk("fetch_page", "https://news.example/2026/11/29/story"),
            None
        );
        // 搜索没有例外
        assert!(b.outbound_risk("web_search", "rust").is_some());
    }

    #[test]
    fn untainted_search_needs_no_confirm() {
        let mut b = Boundary::default();
        b.scan(&[json!({"role":"user","content":"今天天气怎么样"})]);
        assert!(!b.tainted);
        assert_eq!(b.outbound_risk("web_search", "Q3.xlsx"), None);
        assert_eq!(b.outbound_risk("fetch_page", "https://example.com/a"), None);
    }

    #[test]
    fn find_and_canon_urls() {
        assert_eq!(
            find_urls("看https://a.example/x这个，还有 (https://b.example/y)."),
            vec![
                "https://a.example/x这个".to_string(),
                "https://a.example/x".to_string(),
                "https://b.example/y".to_string()
            ]
        );
        assert_eq!(canon_url("HTTPS://A.example"), "https://a.example/");
        assert_eq!(
            canon_url("https://a.example/%E4%B8%AD"),
            canon_url("https://a.example/中")
        );
        assert_ne!(
            canon_url("https://a.example/x"),
            canon_url("https://a.example/x#y")
        );
    }
}
