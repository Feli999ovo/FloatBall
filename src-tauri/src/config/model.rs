//! 模型库：每个模型的接口地址、模型名和能力；API Key 存系统钥匙串
//! （macOS 钥匙串 / Windows 凭据管理器），从不写进文件。
use super::*;

const KEYRING_SERVICE: &str = "com.floatball.desktop";
/// 模型库最多放这么多个。Windows 卸载程序按编号逐个清 Key（src-tauri/windows/hooks.nsh），改这里要一起改。
pub const MAX_MODELS: u32 = 32;

/// 模型库里的一个模型（OpenAI 兼容接口）
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Model {
    /// 编号 1…MAX_MODELS，删掉后可以再用；0 表示还没保存
    pub id: u32,
    /// 显示的名字，空着就显示模型名
    pub name: String,
    /// 接口地址，例如 https://api.openai.com/v1 、https://api.deepseek.com/v1 、http://localhost:11434/v1
    pub base_url: String,
    /// 模型名，例如 gpt-4o-mini、deepseek-chat、qwen2.5:7b
    pub model: String,
    /// 支持图片的模型（截屏提问时会把截图发给它）
    pub vision: bool,
    /// 不需要 API Key（本地 Ollama 等）
    pub no_key: bool,
    /// 设置窗口里选的服务商（OpenAI / DeepSeek / 通义千问 / Kimi / OpenRouter / Ollama（本地）/ 自定义），只用来显示和查能力
    pub provider: String,
    /// 能力：支持工具调用、推理（思考）、上下文长度（token）。None 表示不知道
    pub tools: Option<bool>,
    /// false：不知道支不支持图片（vision 这时按 true 处理，截图照发）
    pub vision_known: bool,
    pub reasoning: Option<bool>,
    pub ctx: Option<u64>,
    /// 能力从哪来：exact（models.dev 里这家服务商的这个模型）、lab（同名模型）、guess（相近的名字推断）、manual（用户点过）、none
    pub caps_src: String,
    /// models.dev 的服务商编号，界面按它找 logo
    pub logo: String,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            base_url: "https://api.openai.com/v1".into(),
            model: String::new(),
            vision: true,
            no_key: false,
            provider: String::new(),
            tools: None,
            vision_known: true,
            reasoning: None,
            ctx: None,
            caps_src: String::new(),
            logo: String::new(),
        }
    }
}

impl Model {
    /// 规范化接口地址：去掉结尾的 / 和误填的 /chat/completions
    pub fn base(&self) -> String {
        let b = self.base_url.trim().trim_end_matches('/');
        b.strip_suffix("/chat/completions").unwrap_or(b).to_string()
    }

    pub fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base())
    }
}

impl Config {
    /// 这个 Agent 用的模型：它自己选的，没选就用默认
    pub fn model_for(&self, a: &Agent) -> Option<&Model> {
        self.models
            .iter()
            .find(|m| m.id == a.model)
            .or_else(|| self.current())
    }

    /// 自动省钱时优先使用可以调用工具的免 Key 模型。
    pub fn effective_model_for(&self, agent: &Agent) -> Option<&Model> {
        if agent.auto {
            if let Some(model) = self
                .models
                .iter()
                .find(|m| m.no_key && m.tools != Some(false))
            {
                return Some(model);
            }
        }
        self.model_for(agent)
    }

    /// 提问时用的模型
    pub fn current(&self) -> Option<&Model> {
        self.models.iter().find(|m| m.id == self.default_model)
    }

    /// 新增（编号为 0 或不存在）或修改一个模型。返回它的编号，以及是不是新增的。
    /// 库里还没有默认模型时，新增的这个就是默认。
    pub fn upsert(&mut self, mut m: Model) -> Result<(u32, bool), String> {
        m.name = m.name.trim().to_string();
        m.base_url = m.base_url.trim().to_string();
        m.model = m.model.trim().to_string();
        if m.base_url.is_empty() || m.model.is_empty() {
            return Err("请填写接口地址和模型名".into());
        }
        let id = m.id;
        if let Some(old) = self.models.iter_mut().find(|x| id != 0 && x.id == id) {
            *old = m;
            return Ok((id, false));
        }
        let id = (1..=MAX_MODELS)
            .find(|i| !self.models.iter().any(|x| x.id == *i))
            .ok_or(format!("最多保存 {MAX_MODELS} 个模型"))?;
        m.id = id;
        self.models.push(m);
        if self.current().is_none() {
            self.default_model = id;
        }
        Ok((id, true))
    }

    /// 删掉一个模型；删的是默认模型时，默认换成剩下的第一个
    pub fn remove(&mut self, id: u32) {
        self.models.retain(|m| m.id != id);
        for a in &mut self.agents {
            if a.model == id {
                a.model = 0;
            }
            if a.fallback == id {
                a.fallback = 0;
            }
        }
        if self.default_model == id {
            self.default_model = self.models.first().map_or(0, |m| m.id);
        }
    }
}

/// 每个模型的 Key 在钥匙串里的名字。1 号沿用最早的名字，这样早期版本存的 Key 不用搬。
pub(super) fn key_user(id: u32) -> String {
    if id == 1 {
        "api_key".into()
    } else {
        format!("api_key_{id}")
    }
}

fn entry(id: u32) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, &key_user(id)).map_err(|e| e.to_string())
}

pub fn get_api_key(id: u32) -> Option<String> {
    entry(id)
        .ok()?
        .get_password()
        .ok()
        .filter(|s| !s.is_empty())
}

/// key 为空表示删除
pub fn set_api_key(id: u32, key: &str) -> Result<(), String> {
    let e = entry(id)?;
    if key.is_empty() {
        match e.delete_credential() {
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    } else {
        e.set_password(key).map_err(|err| err.to_string())
    }
}
