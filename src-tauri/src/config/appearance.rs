//! 外观：悬停快捷入口（小球上的小泡）。小球大小、玻璃、眼睛颜色等是 Config 上的平铺字段，默认值见 config/mod.rs
use super::*;

/// 悬停快捷入口（原型的 hoverEntries）。order 里 show 的前 4 个按顺序排开
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hover {
    pub on: bool,
    /// 停多久后弹出（毫秒）：快 200、中 350、慢 600
    pub delay: u32,
    pub order: Vec<HoverItem>,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HoverItem {
    pub id: String,
    pub show: bool,
}

/// 原型 hoverEntries 的顺序；只有前 4 项默认勾选。
const HOVER_IDS: [&str; 8] = [
    "shot", "win", "voice", "new", "hist", "skills", "cron", "tasks",
];
const HOVER_MAX: usize = 4;

impl Default for Hover {
    fn default() -> Self {
        Self {
            on: true,
            delay: 350,
            order: HOVER_IDS
                .iter()
                .enumerate()
                .map(|(i, id)| HoverItem {
                    id: id.to_string(),
                    show: i < HOVER_MAX,
                })
                .collect(),
        }
    }
}

impl Hover {
    /// 去掉不认识的、重复的，补上缺的；最多显示 4 个
    pub fn normalized(mut self) -> Self {
        let mut seen = vec![];
        self.order.retain(|o| {
            HOVER_IDS.contains(&o.id.as_str()) && !seen.contains(&o.id) && {
                seen.push(o.id.clone());
                true
            }
        });
        for id in HOVER_IDS {
            if !self.order.iter().any(|o| o.id == id) {
                self.order.push(HoverItem {
                    id: id.into(),
                    show: false,
                });
            }
        }
        let mut n = 0;
        for o in &mut self.order {
            if o.show {
                n += 1;
                if n > HOVER_MAX {
                    o.show = false;
                }
            }
        }
        self.delay = self.delay.clamp(100, 1500);
        self
    }
}
