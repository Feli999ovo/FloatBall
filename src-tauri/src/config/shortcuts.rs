//! 全局快捷键：各动作的绑定，以及迁移时新加的默认键和已有绑定冲突就留空
use super::*;

/// 「按住说话」的默认键：单独按住右 Alt（右 ⌥）。不是组合键，全局快捷键注册不了，由划词的后台线程读按键状态
pub const TALK_RALT: &str = "RightAlt";

impl Config {
    pub fn shortcut_bindings(&self) -> [(&str, &'static str); 8] {
        [
            (&self.shortcut, "toggle"),
            (&self.new_shortcut, "new_chat"),
            (&self.capture_shortcut, "capture"),
            (&self.tasks_shortcut, "tasks"),
            (&self.talk_shortcut, "talk"),
            (&self.win_shortcut, "capture_window"),
            (&self.share_shortcut, "share"),
            (&self.feed_shortcut, "feed"),
        ]
    }

    pub(super) fn clear_conflicting_shortcut_defaults(&mut self, raw: &Value) {
        let conflicts = |action, key: &str| {
            let Ok(key) = key.parse::<Shortcut>() else {
                return false;
            };
            self.shortcut_bindings().iter().any(|(other, name)| {
                *name != action && other.trim().parse::<Shortcut>().ok() == Some(key)
            })
        };
        let window =
            raw.get("win_shortcut").is_none() && conflicts("capture_window", &self.win_shortcut);
        let share = raw.get("share_shortcut").is_none() && conflicts("share", &self.share_shortcut);
        let feed = raw.get("feed_shortcut").is_none() && conflicts("feed", &self.feed_shortcut);
        if window {
            self.win_shortcut.clear();
        }
        if share {
            self.share_shortcut.clear();
        }
        if feed {
            self.feed_shortcut.clear();
        }
    }
}
