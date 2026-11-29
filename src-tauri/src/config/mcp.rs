//! MCP 服务器（v3 加的）：名称、传输（stdio 启动本地命令 / http 连 Streamable HTTP 地址）、
//! 命令 / 参数 / 环境变量或网址 / 请求头、启用、只读。连接和工具适配在 crate::mcp 和 agent/tools/mcp.rs。
//!
//! 环境变量和请求头的值按密钥对待：get_config 不把值交给界面（只给名字），诊断包里整段去掉（diag.rs）。
use super::*;
use std::collections::BTreeMap;

/// 最多配几个服务器
pub const MAX_MCP_SERVERS: usize = 16;
/// 服务器名称最长几个字符（工具名要拼成 mcp_<服务器>_<工具>，模型接口限 64 个字符）
pub const MCP_NAME_MAX: usize = 24;

pub const MCP_STDIO: &str = "stdio";
pub const MCP_HTTP: &str = "http";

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

impl Config {
    pub fn mcp_server(&self, name: &str) -> Option<&McpServer> {
        self.mcp.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// 新增或修改一个服务器。old：改之前的名称（改名时用），None 表示新增
    pub fn upsert_mcp(&mut self, s: McpServer, old: Option<&str>) -> Result<(), String> {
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
                s.keep_secrets(&self.mcp[i]);
                self.mcp[i] = s;
            }
            None => {
                if self.mcp.len() >= MAX_MCP_SERVERS {
                    return Err(format!("最多添加 {MAX_MCP_SERVERS} 个 MCP 服务器"));
                }
                self.mcp.push(s);
            }
        }
        Ok(())
    }

    pub fn remove_mcp(&mut self, name: &str) {
        self.mcp.retain(|s| !s.name.eq_ignore_ascii_case(name));
    }
}
