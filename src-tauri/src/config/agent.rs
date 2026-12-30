//! Agents：主控和小伙伴、各自能用的工具和技能、权限（总是允许）和预算
use super::*;

/// 工具（Agent 能用哪些）。名字就是界面上显示的字。
pub const TOOLS: [&str; 6] = ["搜索网页", "读文件", "写文件", "删除", "发邮件", "浏览器"];
pub const MAX_AGENTS: usize = 16;
pub(super) const MAX_SKILLS: usize = 50;

/// 整个 Agent 任务的权限上限；「先问我」沿用已有审批，自动执行只放行范围内的可撤回写入。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    ReadOnly,
    #[default]
    Ask,
    Auto,
}

impl PermissionMode {
    pub fn from_setting(s: &str) -> Option<Self> {
        match s {
            "read_only" => Some(Self::ReadOnly),
            "ask" => Some(Self::Ask),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    pub(super) fn deserialize_compat<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        Ok(raw
            .as_str()
            .and_then(Self::from_setting)
            .unwrap_or_default())
    }
}

/// 技能 = 一份做法说明书（照原型技能库）：名称 · 说明（Agent 靠它判断什么时候用）· 做法 · 附带文件 · 需要的工具。
/// 谁能用不存在这里：就是各个 Agent 的 skills（Agent 编辑页「会的技能」），两边是同一份数据。
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Skill {
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// 说明：做什么、什么时候用
    pub when: String,
    /// 做法（Markdown：流程 / 规则 / 输出格式 / 检查）
    pub steps: String,
    /// 启用：停用后 Agent 不会再用它
    #[serde(default = "skill_on")]
    pub on: bool,
    /// 图标：原型的图标名（write、pdf…）；空 = ✦
    #[serde(default)]
    pub icon: String,
    /// 来源：mine 我创建的 / chat 从对话保存 / imp 导入
    #[serde(default)]
    pub src: String,
    /// 需要的工具（取自 SKILL_TOOLS）
    #[serde(default)]
    pub tools: Vec<String>,
    /// 附带文件：用到时才读取（read_skill 的 file 参数）
    #[serde(default)]
    pub files: Vec<SkillFile>,
    /// 用过几次、上次什么时候（毫秒时间戳；Agent 读这个技能时记一次）
    #[serde(default)]
    pub uses: u32,
    #[serde(default)]
    pub last: Option<i64>,
}

fn skill_on() -> bool {
    true
}

impl Default for Skill {
    fn default() -> Self {
        Skill {
            id: String::new(),
            name: String::new(),
            when: String::new(),
            steps: String::new(),
            on: true,
            icon: String::new(),
            src: String::new(),
            tools: vec![],
            files: vec![],
            uses: 0,
            last: None,
        }
    }
}

/// 技能的附带文件：存在数据目录「技能文件」下（key = 子目录/文件名），不是用户原来那个文件
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkillFile {
    pub key: String,
    pub name: String,
    /// tpl 模板 / ex 示例 / script 脚本
    pub kind: String,
    pub size: u32,
}

/// 技能可以写「需要的工具」：Agent 的工具加上「运行脚本」（照原型 SK_TOOLS）
pub const SKILL_TOOLS: [&str; 7] = [
    "搜索网页",
    "读文件",
    "写文件",
    "删除",
    "发邮件",
    "浏览器",
    "运行脚本",
];
pub const MAX_SKILL_FILES: usize = 10;
impl Skill {
    fn kind_src(&self) -> &str {
        if self.src.is_empty() {
            "mine"
        } else {
            &self.src
        }
    }
}

/// 附带文件的 key：「一个子目录/文件名」，不许带 .. 或别的路径分隔，免得读到技能文件目录外面
pub fn skill_file_key_ok(key: &str) -> bool {
    let mut parts = key.split('/');
    let (Some(dir), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let ok = |p: &str| !p.is_empty() && p != "." && p != ".." && !p.contains(['\\', ':', '\0']);
    ok(dir) && ok(name)
}
pub const LEAD: &str = "lead";

/// 一个 Agent：主控（id = lead，不能删）或用户建的小伙伴
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    /// 一句话职责，主控按它决定交给谁
    pub role: String,
    /// 指令（它的系统提示词）
    pub prompt: String,
    /// 头像颜色（#RRGGBB）和头像上的一个字或 emoji
    pub tint: String,
    pub emoji: String,
    /// 能用的工具，取自 TOOLS
    pub tools: Vec<String>,
    pub skills: Vec<String>,
    /// 用哪个模型（模型编号），0 = 跟随默认
    pub model: u32,
    /// 备用模型：主模型出错时换它，0 = 无
    pub fallback: u32,
    /// 自动省钱：简单步骤换便宜 / 本地模型
    pub auto: bool,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            role: String::new(),
            prompt: String::new(),
            tint: "#E6D49A".into(),
            emoji: String::new(),
            tools: vec!["读文件".into()],
            skills: vec![],
            model: 0,
            fallback: 0,
            auto: false,
        }
    }
}

impl Agent {
    pub fn lead(prompt: &str) -> Self {
        Self {
            id: LEAD.into(),
            name: "主控".into(),
            role: "拆解与分派".into(),
            prompt: prompt.into(),
            tint: "#C9B8F2".into(),
            tools: vec!["读文件".into(), "写文件".into()],
            ..Self::default()
        }
    }
}

/// 总是允许的一类操作：种类（写入 / 打开网页 / 删除 / 发送）+ 范围（文件夹名、网站、收件人）
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Allow {
    pub kind: String,
    pub scope: String,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Limits {
    pub tokens: u64,
    pub steps: u32,
    pub parallel: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            tokens: 50_000,
            steps: 50,
            parallel: 3,
        }
    }
}

/// 第一次用时的 4 个 Agent（照原型）：主控 + 研究员 / 整理员 / 写手。
/// 研究员默认只带「读文件」：搜索网页默认不带（J 定的），要联网时在设置里给它勾上。
pub fn default_agents() -> Vec<Agent> {
    let ag = |id: &str, name: &str, role: &str, tint: &str, tools: &[&str], prompt: &str| Agent {
        id: id.into(),
        name: name.into(),
        role: role.into(),
        tint: tint.into(),
        prompt: prompt.into(),
        tools: tools.iter().map(|t| t.to_string()).collect(),
        ..Agent::default()
    };
    vec![
        Agent::lead(DEFAULT_PROMPT),
        ag(
            "research",
            "研究员",
            "搜索与阅读",
            "#A9BEDB",
            &["读文件"],
            "你是研究员。按要求查找、阅读资料，给出要点和出处；不确定的标明不确定。",
        ),
        ag(
            "organize",
            "整理员",
            "文件与表格",
            "#AECDB6",
            &["读文件", "写文件"],
            "你是整理员。把资料整理成清楚的表格、清单或文件；保持数据原样，不编造。",
        ),
        ag(
            "writer",
            "写手",
            "起草与润色",
            "#DCC0A8",
            &["读文件", "写文件"],
            "你是写手。根据给你的材料起草或润色文字，结构清楚、语气自然，默认用中文。",
        ),
    ]
}

pub const DEFAULT_PROMPT: &str = "你是住在用户桌面上的悬浮球助手。回答简洁、具体，默认用中文。";

impl Config {
    /// 主控永远在第一个；早期版本的系统提示词搬进主控的指令；指向已删模型的 Agent 改回跟随默认
    pub(super) fn fix_agents(&mut self, old_prompt: Option<&str>) {
        if !self.agents.iter().any(|a| a.id == LEAD) {
            self.agents
                .insert(0, Agent::lead(old_prompt.unwrap_or(DEFAULT_PROMPT)));
        }
        if let Some(i) = self.agents.iter().position(|a| a.id == LEAD) {
            let lead = self.agents.remove(i);
            self.agents.insert(0, lead);
        }
        if let Some(p) = old_prompt {
            self.agents[0].prompt = p.to_string();
        }
        self.system_prompt.clear();
        let ids: Vec<u32> = self.models.iter().map(|m| m.id).collect();
        for a in &mut self.agents {
            if !ids.contains(&a.model) {
                a.model = 0;
            }
            if !ids.contains(&a.fallback) {
                a.fallback = 0;
            }
            a.tools.retain(|t| TOOLS.contains(&t.as_str()));
        }
        if !self.agents[0].tools.iter().any(|t| t == "读文件") {
            self.agents[0].tools.push("读文件".into());
        }
    }

    pub fn lead(&self) -> &Agent {
        &self.agents[0]
    }

    /// 新建（id 为空）或修改一个技能，返回它的 id。
    /// 新建的技能默认所有 Agent 都能用（原型「谁能用」默认「全部 Agent」）；用过几次、来源由程序记，界面传来的不算数
    pub fn save_skill(&mut self, mut skill: Skill) -> Result<String, String> {
        skill.name = skill.name.trim().to_string();
        skill.when = skill.when.trim().to_string();
        skill.steps = skill.steps.trim().to_string();
        if skill.name.is_empty() || skill.steps.is_empty() {
            return Err("请填写技能名字和做法".into());
        }
        if skill.name.chars().count() > 60
            || skill.when.chars().count() > 1024
            || skill.steps.chars().count() > 6000
        {
            return Err("技能内容超过长度限制".into());
        }
        if skill.files.len() > MAX_SKILL_FILES {
            return Err(format!("附带文件最多 {MAX_SKILL_FILES} 个"));
        }
        let mut seen = vec![];
        skill.tools.retain(|t| {
            SKILL_TOOLS.contains(&t.as_str()) && !seen.contains(t) && {
                seen.push(t.clone());
                true
            }
        });
        skill.files.retain(|f| skill_file_key_ok(&f.key));
        for f in &mut skill.files {
            if !matches!(f.kind.as_str(), "tpl" | "ex" | "script") {
                f.kind = "ex".into();
            }
        }
        if !matches!(skill.kind_src(), "mine" | "chat" | "imp") {
            skill.src = "mine".into();
        }
        if skill.id.is_empty() {
            if self.skills.len() >= MAX_SKILLS {
                return Err("技能库最多保存 50 个技能".into());
            }
            skill.id = (1..)
                .map(|n| format!("sk{n}"))
                .find(|id| !self.skills.iter().any(|s| &s.id == id))
                .unwrap();
            skill.uses = 0;
            skill.last = None;
            let id = skill.id.clone();
            self.skills.push(skill);
            for agent in &mut self.agents {
                agent.skills.push(id.clone());
            }
            Ok(id)
        } else {
            let saved = self
                .skills
                .iter_mut()
                .find(|s| s.id == skill.id)
                .ok_or("这个技能已被删除")?;
            skill.uses = saved.uses;
            skill.last = saved.last;
            skill.src = saved.src.clone();
            let id = skill.id.clone();
            *saved = skill;
            Ok(id)
        }
    }

    /// 技能库「谁能用」：改的是各个 Agent 的 skills。至少留一个
    pub fn set_skill_agents(&mut self, id: &str, agents: &[String]) -> Result<(), String> {
        if !self.skills.iter().any(|s| s.id == id) {
            return Err("这个技能已被删除".into());
        }
        if !self.agents.iter().any(|a| agents.contains(&a.id)) {
            return Err("至少留一个 Agent".into());
        }
        for agent in &mut self.agents {
            let has = agent.skills.iter().any(|s| s == id);
            let want = agents.contains(&agent.id);
            if want && !has {
                agent.skills.push(id.to_string());
            } else if !want && has {
                agent.skills.retain(|s| s != id);
            }
        }
        Ok(())
    }

    /// Agent 读了一次这个技能：用过次数 +1，记下时间
    pub fn skill_used(&mut self, id: &str, now: i64) -> bool {
        match self.skills.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.uses = s.uses.saturating_add(1);
                s.last = Some(now);
                true
            }
            None => false,
        }
    }

    pub fn remove_skill(&mut self, id: &str) {
        self.skills.retain(|s| s.id != id);
        for agent in &mut self.agents {
            agent.skills.retain(|s| s != id);
        }
    }

    pub(crate) fn assigned_skills<'a>(
        &'a self,
        agent: &'a Agent,
    ) -> impl Iterator<Item = &'a Skill> {
        self.skills
            .iter()
            .filter(move |skill| skill.on && agent.skills.contains(&skill.id))
    }

    pub fn agent_prompt(&self, agent: &Agent) -> String {
        let mut prompt = agent.prompt.clone();
        let mut skills = self.assigned_skills(agent).peekable();
        if skills.peek().is_some() {
            prompt.push_str("\n\n你会的技能（需要时调用 read_skill 读完整步骤）：");
            for skill in skills {
                let when = if skill.when.trim().is_empty() {
                    "（没写什么时候用）"
                } else {
                    &skill.when
                };
                prompt.push_str(&format!("\n- {}：{when}", skill.name));
            }
        }
        prompt
    }

    /// 新增（id 为空或不存在）或修改一个 Agent，返回它的 id
    pub fn upsert_agent(&mut self, mut a: Agent) -> Result<String, String> {
        a.name = a.name.trim().chars().take(12).collect();
        if a.name.is_empty() {
            a.name = "未命名".into();
        }
        a.role = a.role.trim().chars().take(40).collect();
        a.prompt = a.prompt.trim().to_string();
        a.emoji = a
            .emoji
            .trim()
            .chars()
            .last()
            .map(String::from)
            .unwrap_or_default();
        let mut seen = vec![];
        a.tools.retain(|t| {
            TOOLS.contains(&t.as_str()) && !seen.contains(t) && {
                seen.push(t.clone());
                true
            }
        });
        let mut assigned = std::collections::HashSet::new();
        a.skills
            .retain(|id| self.skills.iter().any(|s| &s.id == id) && assigned.insert(id.clone()));
        if !self.models.iter().any(|m| m.id == a.model) {
            a.model = 0;
        }
        if !self.models.iter().any(|m| m.id == a.fallback) || a.fallback == a.model && a.model != 0
        {
            a.fallback = 0;
        }
        if let Some(old) = self
            .agents
            .iter_mut()
            .find(|x| !a.id.is_empty() && x.id == a.id)
        {
            if a.id == LEAD && !a.tools.iter().any(|t| t == "读文件") {
                a.tools.push("读文件".into());
            }
            *old = a.clone();
            return Ok(a.id);
        }
        if self.agents.len() >= MAX_AGENTS {
            return Err(format!("最多 {MAX_AGENTS} 个 Agent"));
        }
        a.id = format!("ag-{}", uuid::Uuid::new_v4());
        self.agents.push(a.clone());
        Ok(a.id)
    }

    pub fn remove_agent(&mut self, id: &str) -> Result<(), String> {
        if id == LEAD {
            return Err("主控不能删".into());
        }
        self.agents.retain(|a| a.id != id);
        Ok(())
    }
}
