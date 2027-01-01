//! MCP 服务器（v3 加的）：名称、传输（stdio 启动本地命令 / http 连 Streamable HTTP 地址）、
//! 命令 / 参数 / 环境变量或网址 / 请求头、启用、只读。连接和工具适配在 crate::mcp 和 agent/tools/mcp.rs。
//!
//! 环境变量和请求头的值按密钥对待：值存系统钥匙串（和模型的 API Key 一样，见 secret.rs），
//! config.json 里只存引用 `keyring:mcp-<随机串>`；get_config 不把值交给界面（只给名字），
//! 诊断包里整段去掉（diag.rs）；连接时才用 [`McpServer::unsealed`] 换回真实的值。
//!
//! 建过的条目名都记在配置目录的清单 [`MCP_LEDGER`] 里（先记清单再写钥匙串，删掉条目后再从清单划掉），
//! Windows 卸载时勾选「删除应用程序数据」按它逐条删（windows/hooks.nsh）。
use super::*;
use std::collections::BTreeMap;

/// 最多配几个服务器
pub const MAX_MCP_SERVERS: usize = 16;
/// 服务器名称最长几个字符（工具名要拼成 mcp_<服务器>_<工具>，模型接口限 64 个字符）
pub const MCP_NAME_MAX: usize = 24;

pub const MCP_STDIO: &str = "stdio";
pub const MCP_HTTP: &str = "http";

/// config.json 里环境变量 / 请求头的值：这个前缀加钥匙串里的条目名
pub const MCP_SECRET_REF: &str = "keyring:";
/// 钥匙串条目名的前缀（后面是随机串：改名不用搬，删掉服务器时按引用删）
const MCP_SECRET_USER: &str = "mcp-";

/// 配置目录里的钥匙串条目清单：每行一个条目名（mcp-<随机串>），只有 ASCII。
/// Windows 卸载程序按行读它删凭据（windows/hooks.nsh），改格式要一起改
pub const MCP_LEDGER: &str = "mcp-secrets.txt";

/// 清单里认的条目名：mcp- 开头，后面只有字母、数字和 -（卸载程序也只删这样的）
pub(super) fn ledger_name_ok(u: &str) -> bool {
    u.len() > MCP_SECRET_USER.len()
        && u.len() <= 64
        && u.starts_with(MCP_SECRET_USER)
        && u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// 读清单：不合格的行跳过，去重，保持原来的顺序。没有文件就是空的
pub fn ledger_read(dir: &Path) -> Vec<String> {
    let text = fs::read_to_string(dir.join(MCP_LEDGER)).unwrap_or_default();
    let mut v: Vec<String> = vec![];
    for l in text.lines().map(str::trim) {
        if ledger_name_ok(l) && !v.iter().any(|x| x == l) {
            v.push(l.to_string());
        }
    }
    v
}

/// 整份写回（先写临时文件再改名）；空了就删掉文件
fn ledger_write(dir: &Path, v: &[String]) -> Result<(), String> {
    if crate::wipe::is_wiping() {
        return Err("正在清除全部数据和密钥".into());
    }
    let p = dir.join(MCP_LEDGER);
    if v.is_empty() {
        return match fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("更新密钥清单失败：{e}"))
            }
            _ => Ok(()),
        };
    }
    fs::create_dir_all(dir).map_err(|e| format!("更新密钥清单失败：{e}"))?;
    let tmp = dir.join(format!("{MCP_LEDGER}.tmp"));
    let body: String = v.iter().map(|u| format!("{u}\r\n")).collect();
    fs::write(&tmp, body)
        .and_then(|_| fs::rename(&tmp, &p))
        .map_err(|e| format!("更新密钥清单失败：{e}"))
}

/// 记进清单（写钥匙串之前调）
pub fn ledger_add(dir: &Path, users: &[String]) -> Result<(), String> {
    let mut v = ledger_read(dir);
    let before = v.len();
    for u in users {
        if ledger_name_ok(u) && !v.contains(u) {
            v.push(u.clone());
        }
    }
    if v.len() == before {
        return Ok(());
    }
    ledger_write(dir, &v)
}

/// 从清单划掉（钥匙串里删掉之后调）。写不进去只记日志：多记一条，卸载时删一条不存在的条目，无害
pub fn ledger_remove(dir: &Path, users: &[String]) {
    let v = ledger_read(dir);
    let left: Vec<String> = v.iter().filter(|u| !users.contains(u)).cloned().collect();
    if left.len() != v.len() {
        if let Err(e) = ledger_write(dir, &left) {
            log::warn!("{e}");
        }
    }
}

fn secret_user(v: &str) -> Option<&str> {
    v.strip_prefix(MCP_SECRET_REF)
        .filter(|u| u.starts_with(MCP_SECRET_USER))
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct McpServer {
    /// 名称：英文字母、数字、-、_，不分大小写不能重名。也是工具名前缀 mcp_<名称>_
    pub name: String,
    /// stdio（启动本地命令）或 http（Streamable HTTP）
    pub transport: String,
    /// stdio：命令和参数
    pub command: String,
    pub args: Vec<String>,
    /// stdio：额外的环境变量（值是密钥）
    pub env: BTreeMap<String, String>,
    /// http：服务器地址
    pub url: String,
    /// http：请求头（值是密钥）
    pub headers: BTreeMap<String, String>,
    pub enabled: bool,
    /// 只读：这个服务器的工具不问（读过本地内容后照样要确认；destructiveHint 的工具照样每次问）
    pub read_only: bool,
}

impl Default for McpServer {
    fn default() -> Self {
        Self {
            name: String::new(),
            transport: MCP_STDIO.into(),
            command: String::new(),
            args: vec![],
            env: BTreeMap::new(),
            url: String::new(),
            headers: BTreeMap::new(),
            enabled: true,
            read_only: false,
        }
    }
}

impl McpServer {
    pub fn is_stdio(&self) -> bool {
        self.transport != MCP_HTTP
    }

    /// 去掉首尾空白、清掉另一种传输的字段；不合法时返回给用户看的话
    pub fn normalized(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err("请填写名称".into());
        }
        if self.name.chars().count() > MCP_NAME_MAX
            || !self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!(
                "名称只能用英文字母、数字、- 和 _，最多 {MCP_NAME_MAX} 个字符"
            ));
        }
        let clean = |m: BTreeMap<String, String>| -> BTreeMap<String, String> {
            m.into_iter()
                .map(|(k, v)| (k.trim().to_string(), v))
                .filter(|(k, _)| !k.is_empty())
                .collect()
        };
        if self.transport == MCP_HTTP {
            self.url = self.url.trim().to_string();
            if !(self.url.starts_with("http://") || self.url.starts_with("https://")) {
                return Err("服务器地址要以 http:// 或 https:// 开头".into());
            }
            self.headers = clean(self.headers);
            if let Some(k) = self.headers.keys().find(|k| {
                !k.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            }) {
                return Err(format!("请求头名字「{k}」不合法"));
            }
            self.command.clear();
            self.args.clear();
            self.env.clear();
        } else {
            self.transport = MCP_STDIO.into();
            self.command = self.command.trim().to_string();
            if self.command.is_empty() {
                return Err("请填写要启动的命令".into());
            }
            self.args = self
                .args
                .into_iter()
                .map(|a| a.trim().to_string())
                .filter(|a| !a.is_empty())
                .collect();
            self.env = clean(self.env);
            if let Some(k) = self.env.keys().find(|k| k.contains('=')) {
                return Err(format!("环境变量名字「{k}」不能带 ="));
            }
            self.url.clear();
            self.headers.clear();
        }
        Ok(self)
    }

    /// 界面只拿到名字：值换成空字符串
    pub fn masked(&self) -> Self {
        let blank = |m: &BTreeMap<String, String>| {
            m.keys()
                .map(|k| (k.clone(), String::new()))
                .collect::<BTreeMap<_, _>>()
        };
        Self {
            env: blank(&self.env),
            headers: blank(&self.headers),
            ..self.clone()
        }
    }

    /// 界面发回来的值是空的：沿用原来存的（界面从没拿到过值）
    pub fn keep_secrets(&mut self, old: &McpServer) {
        for (mine, theirs) in [(&mut self.env, &old.env), (&mut self.headers, &old.headers)] {
            for (k, v) in mine.iter_mut() {
                if v.is_empty() {
                    if let Some(o) = theirs.get(k) {
                        v.clone_from(o);
                    }
                }
            }
        }
    }
}

impl McpServer {
    /// config 里引用到的钥匙串条目名
    pub fn secret_entries(&self) -> Vec<String> {
        self.env
            .values()
            .chain(self.headers.values())
            .filter_map(|v| secret_user(v))
            .map(String::from)
            .collect()
    }

    /// 把表单里填的明文值存进钥匙串，config 里换成引用。
    /// old：改之前存的那份。只有 old 里本来就有的引用才原样保留（界面发回空值时 keep_secrets 填进来的），
    /// 其他值（包括长得像引用的）一律当新值存。
    /// dir：配置目录。新条目名先记进清单（[`MCP_LEDGER`]）再写钥匙串，清单写不进去就一条都不建。
    /// 任何一条存不进去就撤掉这次新建的（钥匙串和清单都撤），返回错误。
    pub fn seal(&mut self, old: Option<&McpServer>, dir: &Path) -> Result<(), String> {
        let known = old.map(McpServer::secret_entries).unwrap_or_default();
        let mut todo: Vec<(&mut String, String)> = vec![];
        for v in self.env.values_mut().chain(self.headers.values_mut()) {
            if v.is_empty() || secret_user(v).is_some_and(|u| known.iter().any(|k| k == u)) {
                continue;
            }
            let user = format!("{MCP_SECRET_USER}{}", uuid::Uuid::new_v4().simple());
            todo.push((v, user));
        }
        if todo.is_empty() {
            return Ok(());
        }
        let users: Vec<String> = todo.iter().map(|(_, u)| u.clone()).collect();
        ledger_add(dir, &users)?;
        let mut made: Vec<String> = vec![];
        let mut fail = None;
        for (v, user) in todo {
            if let Err(e) = secret::set(&user, v) {
                fail = Some(e);
                break;
            }
            *v = format!("{MCP_SECRET_REF}{user}");
            made.push(user);
        }
        match fail {
            None => Ok(()),
            Some(e) => {
                forget_mcp_secrets(dir, &made);
                // 没建成的那几条也从清单划掉
                ledger_remove(dir, &users);
                Err(e)
            }
        }
    }

    /// 测试连接时表单里不能直接填引用：界面从来拿不到引用，填了只可能是想借别的条目的值，
    /// 而测试连接会按引用取值（保存时这种值当普通值存，见 [`McpServer::seal`]）。在 keep_secrets 之前调
    pub fn reject_refs(&self) -> Result<(), String> {
        for (what, m) in [("环境变量", &self.env), ("请求头", &self.headers)] {
            if let Some(k) = m
                .iter()
                .find(|(_, v)| secret_user(v).is_some())
                .map(|(k, _)| k)
            {
                return Err(format!(
                    "{what}「{k}」的值不能以 {MCP_SECRET_REF}{MCP_SECRET_USER} 开头"
                ));
            }
        }
        Ok(())
    }

    /// 连接用的一份：引用换回钥匙串里的值。找不到时返回给用户看的话
    pub fn unsealed(&self) -> Result<McpServer, String> {
        let mut s = self.clone();
        for (what, m) in [("环境变量", &mut s.env), ("请求头", &mut s.headers)] {
            for (k, v) in m.iter_mut() {
                if let Some(u) = secret_user(v) {
                    *v = secret::get(u).ok_or_else(|| {
                        format!("系统钥匙串里找不到{what}「{k}」的值，请在设置里重新填写")
                    })?;
                }
            }
        }
        Ok(s)
    }
}

/// 删掉钥匙串里的这些条目（config 已经存好、不再引用它们之后再调），删掉的从清单划掉。
/// 删不掉只记日志，留在清单里，卸载时再删
pub fn forget_mcp_secrets(dir: &Path, entries: &[String]) {
    let mut done: Vec<String> = vec![];
    for u in entries {
        match secret::set(u, "") {
            Ok(()) => done.push(u.clone()),
            Err(e) => log::warn!("MCP 密钥条目没删掉：{e}"),
        }
    }
    ledger_remove(dir, &done);
}

impl Config {
    pub fn mcp_server(&self, name: &str) -> Option<&McpServer> {
        self.mcp.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// 新增或修改一个服务器。old：改之前的名称（改名时用），None 表示新增。
    /// 新填的值存进钥匙串（[`McpServer::seal`]，dir 是配置目录，记清单用）；
    /// 返回不再用到的钥匙串条目，存好 config 后交给 [`forget_mcp_secrets`]
    pub fn upsert_mcp(
        &mut self,
        s: McpServer,
        old: Option<&str>,
        dir: &Path,
    ) -> Result<Vec<String>, String> {
        let mut s = s.normalized()?;
        let at = old.and_then(|o| self.mcp.iter().position(|x| x.name.eq_ignore_ascii_case(o)));
        if self
            .mcp
            .iter()
            .enumerate()
            .any(|(i, x)| Some(i) != at && x.name.eq_ignore_ascii_case(&s.name))
        {
            return Err(format!("已经有叫「{}」的服务器了", s.name));
        }
        match at {
            Some(i) => {
                let prev = &self.mcp[i];
                s.keep_secrets(prev);
                s.seal(Some(prev), dir)?;
                let now = s.secret_entries();
                let stale = prev
                    .secret_entries()
                    .into_iter()
                    .filter(|u| !now.contains(u))
                    .collect();
                self.mcp[i] = s;
                Ok(stale)
            }
            None => {
                if self.mcp.len() >= MAX_MCP_SERVERS {
                    return Err(format!("最多添加 {MAX_MCP_SERVERS} 个 MCP 服务器"));
                }
                s.seal(None, dir)?;
                self.mcp.push(s);
                Ok(vec![])
            }
        }
    }

    /// 删掉一个服务器；返回它在钥匙串里的条目，存好 config 后交给 [`forget_mcp_secrets`]
    pub fn remove_mcp(&mut self, name: &str) -> Vec<String> {
        let mut gone = vec![];
        self.mcp.retain(|s| {
            let hit = s.name.eq_ignore_ascii_case(name);
            if hit {
                gone.extend(s.secret_entries());
            }
            !hit
        });
        gone
    }
}
