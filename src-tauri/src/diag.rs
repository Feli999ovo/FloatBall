//! 诊断包：用户在设置「通用」页点「导出诊断包」时生成一个 zip，由用户自己决定发给谁。不做自动上报。
//!
//! 里面有：最近的日志（最多 LOG_TAIL 字节）、去敏后的配置（只留结构和版本）、系统版本、程序版本、
//! 显示器数和缩放、扫描到的命令行工具名单。去敏是纯函数（redact_config / scrub_text），有单测。
//! 路径里的用户主目录（带着用户名）一律换成 ~（scrub_home）。
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

/// 日志最多带最近这么多（applog 超过 1 MB 会从头重写，所以通常是整份）
pub const LOG_TAIL: usize = 2 << 20;
/// 被去掉的值换成这个
pub const REMOVED: &str = "[已去除]";

/// 名字里带这些词的字段一律去掉值（Key、Token、密码、请求头里的认证……）
const SECRET_WORDS: [&str; 12] = [
    "key",
    "token",
    "secret",
    "password",
    "passwd",
    "pwd",
    "auth",
    "cookie",
    "credential",
    "bearer",
    "signature",
    "private",
];

/// 这些字段的值是程序里的选项（不是用户写的话），留着方便排查
const KEEP_TEXT: [&str; 15] = [
    "provider",
    "logo",
    "caps_src",
    "screen",
    "eye",
    "tint",
    "mode",
    "tr",
    "lang",
    "after",
    "engine",
    "stt",
    "kind",
    "model",
    "transport",
];

/// 本机的用户主目录（HOME、USERPROFILE、HOMEDRIVE+HOMEPATH），去重。
/// 只有根目录一级的（比如「/」「C:\」）不算，免得把整段路径都换掉
fn home_dirs() -> &'static [String] {
    static HOMES: OnceLock<Vec<String>> = OnceLock::new();
    HOMES.get_or_init(|| {
        let mut v: Vec<String> = vec![];
        let mut add = |h: String| {
            let h = h.trim().trim_end_matches(['/', '\\']).to_string();
            let parts = h
                .trim_start_matches(r"\\?\")
                .split(['/', '\\'])
                .filter(|p| !p.is_empty())
                .count();
            if parts >= 2 && !v.iter().any(|x| x.eq_ignore_ascii_case(&h)) {
                v.push(h);
            }
        };
        for k in ["HOME", "USERPROFILE"] {
            if let Ok(h) = std::env::var(k) {
                add(h);
            }
        }
        if let (Ok(d), Ok(p)) = (std::env::var("HOMEDRIVE"), std::env::var("HOMEPATH")) {
            add(format!("{d}{p}"));
        }
        v
    })
}

/// 一个主目录 → 匹配它各种写法的正则：\ 和 / 混用、日志里转义成 \\ 的、\\?\ 前缀、大小写不同
fn home_regex(home: &str) -> Option<regex::Regex> {
    let parts: Vec<&str> = home
        .trim_start_matches(r"\\?\")
        .split(['/', '\\'])
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let body = parts
        .iter()
        .map(|p| regex::escape(p))
        .collect::<Vec<_>>()
        .join(r"[\\/]+");
    // Unix 路径以 / 开头；Windows 路径以盘符开头，前面可能有 \\?\
    let lead = if parts[0].ends_with(':') {
        r"(?:[\\/]{2,}\?[\\/]+)?"
    } else {
        r"[\\/]+"
    };
    // 用户名后面必须到头（分隔符、空格、引号……），/home/j 不能把 /home/jack 换掉
    let end = if parts.last()?.chars().last()?.is_alphanumeric() {
        r"\b"
    } else {
        ""
    };
    regex::RegexBuilder::new(&format!("{lead}{body}{end}"))
        .case_insensitive(true)
        .build()
        .ok()
}

/// 不知道是谁的主目录时的通用写法：Windows（含 \\?\ 前缀，大小写不敏感）、macOS、Linux
fn generic_home_regexes() -> &'static [regex::Regex] {
    static RES: OnceLock<Vec<regex::Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        // 用户名里不会有的字符：分隔符、空白、引号和 Windows 不许用的符号
        let name = r#"[^\\/\s"'<>|:*?`,;()\[\]{}]+"#;
        [
            format!(r"(?i)(?:[\\/]{{2,}}\?[\\/]+)?\b[a-z]:[\\/]+users[\\/]+{name}"),
            format!(r"/Users/{name}"),
            format!(r"/home/{name}"),
        ]
        .iter()
        .filter_map(|p| regex::Regex::new(p).ok())
        .collect()
    })
}

/// 把文字里的用户主目录换成 ~：先按本机实际的主目录精确换，再用通用写法兜底。纯函数（除了读一次环境变量）
pub fn scrub_home(s: &str) -> String {
    scrub_home_with(s, home_dirs())
}

fn scrub_home_with(s: &str, homes: &[String]) -> String {
    let mut out = s.to_string();
    // 长的先换：C:\Users\j\work 这种主目录在 C:\Users\j 之前
    let mut homes: Vec<&String> = homes.iter().collect();
    homes.sort_by_key(|h| std::cmp::Reverse(h.len()));
    for h in homes {
        if let Some(re) = home_regex(h) {
            out = re.replace_all(&out, "~").into_owned();
        }
    }
    for re in generic_home_regexes() {
        out = re.replace_all(&out, "~").into_owned();
    }
    out
}

/// 像不像一个绝对路径（/…、~/…、C:\…、\\…）
fn looks_like_path(s: &str) -> bool {
    let b = s.as_bytes();
    s.starts_with('/')
        || s.starts_with("~/")
        || s.starts_with("~\\")
        || s.starts_with(r"\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/'))
}

fn is_secret_name(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|w| k.contains(w))
}

fn keeps_text(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    KEEP_TEXT.contains(&k.as_str()) || k.ends_with("shortcut") || k == "id" || k == "term"
}

/// 一段字符串只留形状：网址只留协议和主机；其余写成「[文本 N 字]」
fn shape(s: &str) -> Value {
    if s.is_empty() {
        return Value::String(String::new());
    }
    if let Some(origin) = url_origin(s) {
        return Value::String(origin);
    }
    if looks_like_path(s) {
        // 文件夹名是用户写的，只说在不在主目录下和长度
        let n = s.chars().count();
        return Value::String(if scrub_home(s).starts_with('~') {
            format!("[路径 ~/… {n} 字]")
        } else {
            format!("[路径 {n} 字]")
        });
    }
    Value::String(format!("[文本 {} 字]", s.chars().count()))
}

/// http(s)://user:pass@host:port/path?q → http(s)://host:port/…（不带账号、路径和参数）
fn url_origin(s: &str) -> Option<String> {
    let (scheme, rest) = s.trim().split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    if host.is_empty() {
        return None;
    }
    let more = rest.len() > authority.len();
    Some(format!(
        "{}://{host}{}",
        scheme.to_ascii_lowercase(),
        if more { "/…" } else { "" }
    ))
}

/// 去敏后的配置：开关、数字、结构和版本原样保留；Key / Token / 密码、自定义请求头的值、环境变量的值、代理里的一切都去掉；
/// 用户写的文字（提示词、名字、文件夹、命令）只留长度。纯函数。
/// 最后再把键名和留下的值里的用户主目录换成 ~（比如以路径为键的表、handoff.dirs）。纯函数。
pub fn redact_config(v: &Value) -> Value {
    home_out(redact(v, None, false))
}

fn home_out(v: Value) -> Value {
    match v {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, x)| (scrub_home(&k), home_out(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(home_out).collect()),
        Value::String(s) => Value::String(scrub_home(&s)),
        other => other,
    }
}

fn redact(v: &Value, name: Option<&str>, wipe: bool) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, x) in map {
                let lower = k.to_ascii_lowercase();
                // 请求头、代理、环境变量（MCP 服务器的 env）：键名留着（看得出配了哪些），值全部去掉
                let wipe_inside = wipe
                    || lower.contains("header")
                    || lower.contains("proxy")
                    || lower == "env"
                    || lower.contains("environment");
                // 「tokens」是预算里的 token 数，不是令牌
                let count = x.is_number() && lower.ends_with("tokens");
                let y = if is_secret_name(k) && !x.is_boolean() && !x.is_null() && !count {
                    Value::String(REMOVED.into())
                } else {
                    redact(x, Some(k), wipe_inside)
                };
                out.insert(k.clone(), y);
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| redact(x, name, wipe)).collect()),
        Value::String(s) if wipe => {
            if s.is_empty() {
                Value::String(String::new())
            } else {
                Value::String(REMOVED.into())
            }
        }
        Value::Number(_) if wipe => Value::String(REMOVED.into()),
        Value::String(s) => {
            let keep = name.is_some_and(keeps_text);
            // 就算是选项字段，长得像 Key 的也去掉
            if keep && scrub_text(s) == *s && !s.contains("://") {
                Value::String(s.clone())
            } else {
                shape(s)
            }
        }
        other => other.clone(),
    }
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~' | '+' | '/' | '=')
}

/// 日志等自由文本里去掉像密钥的东西：sk-… 形式的 Key、Bearer 后面的令牌、
/// key= / token= / password= 之类参数的值、网址里的账号密码；路径里的用户主目录换成 ~。纯函数。
pub fn scrub_text(s: &str) -> String {
    let s = scrub_home(s);
    let s = s.as_str();
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_ascii_lowercase()).collect();
    let starts = |i: usize, pat: &str| {
        let p: Vec<char> = pat.chars().collect();
        lower.len() >= i + p.len() && lower[i..i + p.len()] == p[..]
    };
    let token_end = |mut j: usize| {
        while j < chars.len() && is_token_char(chars[j]) {
            j += 1;
        }
        j
    };
    let mut i = 0;
    while i < chars.len() {
        let boundary = i == 0 || !chars[i - 1].is_ascii_alphanumeric();
        // sk-xxxxxxxx / sk_xxxxxxxx（OpenAI、DeepSeek 等的 Key）
        if boundary && (starts(i, "sk-") || starts(i, "sk_")) {
            let end = token_end(i + 3);
            if end - (i + 3) >= 8 {
                out.push_str(REMOVED);
                i = end;
                continue;
            }
        }
        // Bearer xxx / Basic xxx
        if let Some(scheme) = ["bearer ", "basic "]
            .into_iter()
            .find(|p| boundary && starts(i, p))
        {
            let from = i + scheme.len();
            let end = token_end(from);
            if end > from {
                out.extend(&chars[i..from]);
                out.push_str(REMOVED);
                i = end;
                continue;
            }
        }
        // key=xxx、api_key: xxx、"token":"xxx"、password=xxx ……
        if boundary {
            let mut j = i;
            while j < chars.len()
                && (chars[j].is_ascii_alphanumeric() || chars[j] == '_' || chars[j] == '-')
            {
                j += 1;
            }
            if j > i {
                let word: String = lower[i..j].iter().collect();
                if is_secret_name(&word) {
                    let mut k = j;
                    if k < chars.len() && chars[k] == '"' {
                        k += 1;
                    }
                    while k < chars.len() && chars[k] == ' ' {
                        k += 1;
                    }
                    if k < chars.len() && (chars[k] == '=' || chars[k] == ':') {
                        k += 1;
                        while k < chars.len() && (chars[k] == ' ' || chars[k] == '"') {
                            k += 1;
                        }
                        let end = token_end(k);
                        if end > k {
                            out.extend(&chars[i..k]);
                            out.push_str(REMOVED);
                            i = end;
                            continue;
                        }
                    }
                }
            }
        }
        // 网址里的账号密码：scheme://user:pass@host
        if starts(i, "://") {
            let from = i + 3;
            let mut j = from;
            while j < chars.len() && !matches!(chars[j], '/' | '@' | ' ' | '"' | '\'' | '?' | '#') {
                j += 1;
            }
            if j < chars.len() && chars[j] == '@' && j > from {
                out.push_str("://");
                out.push_str(REMOVED);
                out.push('@');
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 只要最后 max 字节，并从下一整行开始（不把半行或半个汉字带进去）
pub fn tail(bytes: &[u8], max: usize) -> &[u8] {
    if bytes.len() <= max {
        return bytes;
    }
    let cut = &bytes[bytes.len() - max..];
    match cut.iter().position(|&b| b == b'\n') {
        Some(p) => &cut[p + 1..],
        None => cut,
    }
}

/// 一块显示器（物理像素和缩放）
pub struct Monitor {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub primary: bool,
}

/// 系统和程序的情况，写进 info.json
pub struct Facts {
    pub app_version: String,
    pub config_version: u32,
    pub os: String,
    pub os_version: String,
    pub arch: String,
    pub monitors: Vec<Monitor>,
    pub cli_tools: Vec<String>,
    pub terminals: Vec<String>,
    pub created: String,
}

pub fn info_json(f: &Facts) -> Value {
    json!({
        "app_version": f.app_version,
        "config_version": f.config_version,
        "os": f.os,
        "os_version": f.os_version,
        "arch": f.arch,
        "monitor_count": f.monitors.len(),
        "monitors": f.monitors.iter().map(|m| json!({
            "width": m.width,
            "height": m.height,
            "scale": m.scale,
            "primary": m.primary,
        })).collect::<Vec<_>>(),
        "cli_tools": f.cli_tools,
        "terminals": f.terminals,
        "created": f.created,
    })
}

/// 写 zip。entries：（包里的文件名，内容）
pub fn write_zip(out: &Path, entries: &[(&str, Vec<u8>)]) -> Result<(), String> {
    let file =
        std::fs::File::create(out).map_err(|e| format!("建不了文件 {}：{e}", out.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644);
    for (name, data) in entries {
        zip.start_file(*name, opts).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

/// 整个诊断包的内容。config_raw 是 config.json 的原文（读不到时为空），logs 是（文件名，内容）
pub fn entries(
    facts: &Facts,
    config_raw: Option<&str>,
    logs: &[(String, Vec<u8>)],
) -> Vec<(String, Vec<u8>)> {
    let mut v = vec![(
        "info.json".to_string(),
        serde_json::to_vec_pretty(&info_json(facts)).unwrap_or_default(),
    )];
    let config = match config_raw.map(serde_json::from_str::<Value>) {
        Some(Ok(c)) => redact_config(&c),
        Some(Err(e)) => {
            json!({ "error": format!("config.json 不是有效的 JSON：第 {} 行", e.line()) })
        }
        None => json!({ "error": "没有 config.json（还没保存过设置）" }),
    };
    v.push((
        "config.redacted.json".to_string(),
        serde_json::to_vec_pretty(&config).unwrap_or_default(),
    ));
    for (name, data) in logs {
        let text = String::from_utf8_lossy(tail(data, LOG_TAIL)).into_owned();
        v.push((format!("logs/{name}"), scrub_text(&text).into_bytes()));
    }
    v.push((
        "README.txt".to_string(),
        "悬浮球诊断包。\n\n\
         info.json：程序版本、系统版本、显示器数和缩放、扫描到的命令行工具。\n\
         config.redacted.json：设置的结构和版本。Key、Token、密码、请求头、环境变量和代理的值已去掉，你写的文字只留字数。\n\
         logs/：最近的程序日志（不记对话内容），像 Key 的字符串已去掉，路径里的用户名换成了 ~。\n\n\
         这个文件只保存在你的电脑上，程序不会自动上传。\n"
            .as_bytes()
            .to_vec(),
    ));
    v
}

/// 系统版本：macOS 读 sw_vers，Windows 读 ver，Linux 读 /etc/os-release
pub fn os_version() -> String {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未知".into())
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/c", "ver"])
            .creation_flags(0x0800_0000)
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未知".into())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                    .map(|v| v.trim_matches('"').to_string())
            })
            .unwrap_or_else(|| "未知".into())
    }
}

/// 在文件管理器里显示这个文件（选中它）
pub fn reveal(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let r = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let r = std::process::Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRETS: [&str; 8] = [
        "sk-live-abcdefghijklmnop1234",
        "tok_9f8e7d6c5b4a",
        "hunter2-proxy-pass",
        "X-Custom-Secret-Value",
        "Bearer-abc123xyz",
        "my-private-cookie",
        "sk-or-v1-0123456789abcdef",
        "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ012345",
    ];

    fn sample() -> Value {
        json!({
            "version": 2,
            "update_check": true,
            "models": [{
                "id": 1,
                "name": "我的模型",
                "provider": "OpenAI",
                "base_url": "https://user:hunter2-proxy-pass@api.example.com/v1?key=sk-live-abcdefghijklmnop1234",
                "model": "gpt-4o-mini",
                "api_key": "sk-live-abcdefghijklmnop1234",
                "no_key": false,
                "headers": { "X-Custom": "X-Custom-Secret-Value", "Authorization": "Bearer-abc123xyz" },
                "custom_headers": [{ "name": "X-Org", "value": "my-private-cookie" }],
            }],
            "proxy": { "url": "http://bob:hunter2-proxy-pass@10.0.0.1:8080", "username": "bob", "password": "hunter2-proxy-pass", "port": 8080 },
            "token": "tok_9f8e7d6c5b4a",
            "github": { "access_token": "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ012345" },
            "openrouter_key": "sk-or-v1-0123456789abcdef",
            "agents": [{ "id": "lead", "name": "主控", "prompt": "帮我处理家里的账单", "model": 1 }],
            "handoff": { "dirs": ["/Users/j/秘密项目"], "custom": "my-agent --token tok_9f8e7d6c5b4a {file}", "term": "iterm" },
            "shortcut": "Alt+Space",
            "eye": "#FFF1DC",
            "limits": { "tokens": 50000, "steps": 50 },
            "refresh_tokens": ["tok_9f8e7d6c5b4a"],
            "position": [3.0, 4.0],
        })
    }

    #[test]
    fn redacted_config_has_no_secrets() {
        let out = serde_json::to_string(&redact_config(&sample())).unwrap();
        for s in SECRETS {
            assert!(!out.contains(s), "导出里还有 {s}：{out}");
        }
        assert!(!out.contains("hunter2"), "{out}");
        assert!(!out.contains("bob"), "{out}");
        // 用户写的文字也不在
        for s in ["我的模型", "帮我处理家里的账单", "秘密项目", "my-agent"] {
            assert!(!out.contains(s), "导出里还有用户文字 {s}：{out}");
        }
    }

    #[test]
    fn redacted_config_keeps_structure_and_version() {
        let out = redact_config(&sample());
        assert_eq!(out["version"], 2);
        assert_eq!(out["update_check"], true);
        assert_eq!(out["models"][0]["id"], 1);
        assert_eq!(out["models"][0]["provider"], "OpenAI");
        assert_eq!(out["models"][0]["model"], "gpt-4o-mini");
        assert_eq!(out["models"][0]["no_key"], false);
        assert_eq!(out["models"][0]["api_key"], REMOVED);
        assert_eq!(out["models"][0]["base_url"], "https://api.example.com/…");
        // 请求头：看得出配了哪几个，值没了
        assert_eq!(out["models"][0]["headers"]["X-Custom"], REMOVED);
        assert_eq!(out["models"][0]["custom_headers"][0]["value"], REMOVED);
        assert_eq!(out["proxy"]["password"], REMOVED);
        assert_eq!(out["proxy"]["port"], REMOVED);
        assert_eq!(out["agents"][0]["id"], "lead");
        assert_eq!(out["agents"][0]["prompt"], "[文本 9 字]");
        assert_eq!(out["handoff"]["term"], "iterm");
        assert_eq!(out["shortcut"], "Alt+Space");
        assert_eq!(out["limits"]["tokens"], 50000);
        assert_eq!(out["position"][0], 3.0);
    }

    #[test]
    fn scrub_text_removes_keys_from_log_lines() {
        let log = "1 [INFO] [main] 请求 https://bob:hunter2-proxy-pass@api.x.com/v1 Authorization: Bearer sk-live-abcdefghijklmnop1234\n\
                   2 [WARN] [-] api_key=tok_9f8e7d6c5b4a&x=1 \"token\":\"ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ012345\"\n\
                   3 [INFO] [-] key: sk-or-v1-0123456789abcdef 普通的一行 task-key 也在\n";
        let out = scrub_text(log);
        for s in SECRETS {
            assert!(!out.contains(s), "日志里还有 {s}：{out}");
        }
        assert!(!out.contains("hunter2"), "{out}");
        assert!(out.contains("普通的一行"), "{out}");
        assert!(out.contains("api.x.com"), "{out}");
        assert_eq!(
            scrub_text("启动 0.2.0，log 记录器 装上了"),
            "启动 0.2.0，log 记录器 装上了"
        );
    }

    #[test]
    fn tail_starts_on_a_whole_line() {
        let s = "第一行\n第二行\n第三行\n".as_bytes();
        assert_eq!(tail(s, 1000), s);
        let t = tail(s, 12);
        assert_eq!(std::str::from_utf8(t).unwrap(), "第三行\n");
    }

    #[test]
    fn zip_contains_redacted_parts_and_no_secrets() {
        let facts = Facts {
            app_version: "0.2.0".into(),
            config_version: 2,
            os: "macos".into(),
            os_version: "15.1".into(),
            arch: "aarch64".into(),
            monitors: vec![
                Monitor {
                    width: 3024,
                    height: 1964,
                    scale: 2.0,
                    primary: true,
                },
                Monitor {
                    width: 2560,
                    height: 1440,
                    scale: 1.0,
                    primary: false,
                },
            ],
            cli_tools: vec!["Claude Code".into(), "Codex".into()],
            terminals: vec!["终端".into()],
            created: "2026-11-29 10:00:00".into(),
        };
        let raw = serde_json::to_string(&sample()).unwrap();
        let logs = vec![(
            "floatball.log".to_string(),
            b"1 [INFO] [-] key=sk-live-abcdefghijklmnop1234\n".to_vec(),
        )];
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("diag.zip");
        let e = entries(&facts, Some(&raw), &logs);
        let refs: Vec<(&str, Vec<u8>)> = e.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
        write_zip(&out, &refs).unwrap();

        let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut names = vec![];
        let mut all = String::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            names.push(f.name().unwrap().to_string());
            std::io::Read::read_to_string(&mut f, &mut all).unwrap();
        }
        assert_eq!(
            names,
            [
                "info.json",
                "config.redacted.json",
                "logs/floatball.log",
                "README.txt"
            ]
        );
        for s in SECRETS {
            assert!(!all.contains(s), "诊断包里还有 {s}");
        }
        let info: Value = serde_json::from_str(&{
            let mut s = String::new();
            std::io::Read::read_to_string(&mut z.by_name("info.json").unwrap(), &mut s).unwrap();
            s
        })
        .unwrap();
        assert_eq!(info["monitor_count"], 2);
        assert_eq!(info["monitors"][0]["scale"], 2.0);
        assert_eq!(info["cli_tools"][1], "Codex");
        assert_eq!(info["app_version"], "0.2.0");
    }

    /// MCP 服务器：环境变量和请求头的值是密钥，名字留着；命令、参数、网址路径按用户文字处理
    #[test]
    fn mcp_env_and_headers_are_redacted() {
        let c = json!({
            "version": 3,
            "mcp": [
                {"name": "github", "transport": "stdio", "command": "npx",
                 "args": ["-y", "@modelcontextprotocol/server-github", "--token=ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ012345"],
                 "env": {"GITHUB_PERSONAL_ACCESS_TOKEN": "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ012345", "LOG_LEVEL": "debug-verbose-mode", "PORT": 8123},
                 "url": "", "headers": {}, "enabled": true, "read_only": true},
                {"name": "tracker", "transport": "http", "command": "", "args": [], "env": {},
                 "url": "https://mcp.example.com/mcp/tok_9f8e7d6c5b4a?key=sk-live-abcdefghijklmnop1234",
                 "headers": {"Authorization": "Bearer-abc123xyz", "X-Team": "my-private-cookie"},
                 "enabled": false, "read_only": false}
            ]
        });
        let out = redact_config(&c);
        let text = serde_json::to_string(&out).unwrap();
        for s in SECRETS
            .iter()
            .chain(&["debug-verbose-mode", "8123", "server-github"])
        {
            assert!(!text.contains(s), "导出里还有 {s}：{text}");
        }
        let env = &out["mcp"][0]["env"];
        assert_eq!(env["GITHUB_PERSONAL_ACCESS_TOKEN"], REMOVED);
        assert_eq!(env["LOG_LEVEL"], REMOVED);
        assert_eq!(env["PORT"], REMOVED);
        assert_eq!(out["mcp"][1]["headers"]["Authorization"], REMOVED);
        assert_eq!(out["mcp"][1]["headers"]["X-Team"], REMOVED);
        // 结构和开关留着，方便排查
        assert_eq!(out["mcp"][0]["transport"], "stdio");
        assert_eq!(out["mcp"][1]["transport"], "http");
        assert_eq!(out["mcp"][0]["read_only"], true);
        assert_eq!(out["mcp"][1]["enabled"], false);
        assert_eq!(out["mcp"][1]["url"], "https://mcp.example.com/…");
        assert_eq!(out["mcp"][0]["args"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn broken_or_missing_config_is_reported_not_copied() {
        let facts = Facts {
            app_version: "0.2.0".into(),
            config_version: 2,
            os: "windows".into(),
            os_version: "10".into(),
            arch: "x86_64".into(),
            monitors: vec![],
            cli_tools: vec![],
            terminals: vec![],
            created: String::new(),
        };
        let e = entries(
            &facts,
            Some("{\"api_key\": \"sk-live-abcdefghijklmnop1234\""),
            &[],
        );
        let cfg = String::from_utf8(e[1].1.clone()).unwrap();
        assert!(cfg.contains("不是有效的 JSON"), "{cfg}");
        assert!(!cfg.contains("sk-live"), "{cfg}");
        let e = entries(&facts, None, &[]);
        assert!(String::from_utf8(e[1].1.clone())
            .unwrap()
            .contains("没有 config.json"));
    }
    #[test]
    fn scrub_home_replaces_actual_home_in_every_spelling() {
        let homes = vec![r"C:\Users\Zhang San".to_string()];
        let cases = [
            (
                r"读 C:\Users\Zhang San\AppData\Roaming\floatball\config.json",
                r"读 ~\AppData\Roaming\floatball\config.json",
            ),
            ("读 C:/Users/Zhang San/Desktop", "读 ~/Desktop"),
            (
                r"打开 \\?\C:\Users\Zhang San\Documents",
                r"打开 ~\Documents",
            ),
            (r"小写 c:\users\zhang san\x", r"小写 ~\x"),
            // 日志里 Debug 打印的路径，反斜杠是两个
            (r#"path: "C:\\Users\\Zhang San\\x""#, r#"path: "~\\x""#),
        ];
        for (input, want) in cases {
            assert_eq!(scrub_home_with(input, &homes), want, "{input}");
        }
        // 主目录是 /home/j 时，/home/jack 不是它（但通用规则照样把 jack 换掉）
        let homes = vec!["/home/j".to_string()];
        assert_eq!(
            scrub_home_with("/home/j/a 和 /home/jack/b", &homes),
            "~/a 和 ~/b"
        );
    }

    #[test]
    fn scrub_home_falls_back_to_generic_patterns() {
        let none: Vec<String> = vec![];
        let cases = [
            (
                r"C:\Users\alice\AppData\Local\悬浮球\logs",
                r"~\AppData\Local\悬浮球\logs",
            ),
            ("D:/USERS/Bob/proj", "~/proj"),
            (r"\\?\C:\Users\carol\x.txt", r"~\x.txt"),
            ("/Users/dave/Library/Logs/悬浮球", "~/Library/Logs/悬浮球"),
            ("cwd=/home/erin/code", "cwd=~/code"),
            (r#"["/Users/张三/秘密项目"]"#, r#"["~/秘密项目"]"#),
            ("/home/frank", "~"),
        ];
        for (input, want) in cases {
            assert_eq!(scrub_home_with(input, &none), want, "{input}");
        }
        // 不是主目录的路径不动
        for keep in [
            "/usr/local/bin/claude",
            "/opt/homebrew/bin",
            r"C:\Program Files\Git",
            "https://example.com/v1",
        ] {
            assert_eq!(scrub_home_with(keep, &none), keep);
        }
    }

    #[test]
    fn scrub_text_removes_user_names_from_paths() {
        let log =
            "1 [INFO] [-] 配置在 C:\\Users\\alice\\AppData\\Roaming\\floatball\\config.json\n\
                   2 [INFO] [-] 交接目录 /Users/bob/work，日志 /home/carol/.local/share/floatball\n\
                   3 [WARN] [-] 打不开 \\\\?\\C:\\Users\\dave\\x\n";
        let out = scrub_text(log);
        for name in ["alice", "bob", "carol", "dave"] {
            assert!(!out.contains(name), "日志里还有用户名 {name}：{out}");
        }
        assert!(
            out.contains(r"~\AppData\Roaming\floatball\config.json"),
            "{out}"
        );
        assert!(out.contains("~/work"), "{out}");
    }

    #[test]
    fn redacted_config_has_no_user_names_in_paths() {
        let cfg = json!({
            "handoff": {
                "dirs": [r"C:\Users\alice\项目", "/Users/bob/秘密项目", "/home/carol/code", r"\\?\C:\Users\dave\x", "/opt/shared"],
                "term": r"C:\Users\erin\AppData\Local\wt.exe",
            },
            "folders": { "/Users/frank/notes": true, r"C:\Users\gina\docs": 1 },
            "data_dir": "/home/hank/.local/share/floatball",
        });
        let out = redact_config(&cfg);
        let text = serde_json::to_string(&out).unwrap();
        for name in [
            "alice", "bob", "carol", "dave", "erin", "frank", "gina", "hank", "项目",
        ] {
            assert!(!text.contains(name), "导出里还有 {name}：{text}");
        }
        assert_eq!(out["handoff"]["dirs"][0], "[路径 ~/… 17 字]");
        assert_eq!(out["handoff"]["dirs"][4], "[路径 11 字]");
        assert!(out["folders"].get("~/notes").is_some(), "{text}");
        assert_eq!(out["folders"][r"~\docs"], 1);
    }
}
