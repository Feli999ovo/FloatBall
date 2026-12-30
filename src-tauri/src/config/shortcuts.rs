//! 全局快捷键：配置、冲突校验和注册时的临时回退
use super::*;

pub const TOGGLE_DEFAULT: &str = "Alt+Space";
pub const TOGGLE_FALLBACK: &str = "Alt+J";
pub const CAPTURE_DEFAULT: &str = "Alt+S";
pub const SHARE_DEFAULT: &str = "Alt+Shift+S";

type Binding = (Shortcut, &'static str);

#[derive(Default)]
pub(crate) struct RegisteredShortcuts {
    pub active: Vec<Binding>,
    pub toggle_fallback: bool,
    pub warning: Option<String>,
}

/// 只在系统拒绝默认唤起键时尝试回退；其他动作的配置优先，绝不抢占。
pub(crate) fn activate_shortcuts(
    bindings: &[Binding],
    mut register: impl FnMut(Shortcut) -> Result<(), String>,
) -> RegisteredShortcuts {
    let primary = TOGGLE_DEFAULT.parse::<Shortcut>().unwrap();
    let fallback = TOGGLE_FALLBACK.parse::<Shortcut>().unwrap();
    let mut registered = RegisteredShortcuts::default();
    let mut errors = vec![];
    for &(key, action) in bindings {
        match register(key) {
            Ok(()) => registered.active.push((key, action)),
            Err(e) => {
                let mut error = format!("{key} 被别的程序占用了（{e}）");
                if action == "toggle" && key == primary {
                    if bindings.iter().any(|(other, _)| *other == fallback) {
                        error.push_str(&format!("，{TOGGLE_FALLBACK} 已分给其他操作"));
                    } else {
                        match register(fallback) {
                            Ok(()) => {
                                registered.active.push((fallback, action));
                                registered.toggle_fallback = true;
                                continue;
                            }
                            Err(e) => {
                                error.push_str(&format!("，{TOGGLE_FALLBACK} 也被占用（{e}）"))
                            }
                        }
                    }
                }
                errors.push(error);
            }
        }
    }
    if !errors.is_empty() {
        registered.warning = Some(errors.join("；"));
    }
    registered
}

/// 每个配置目录只提示一次，不为此改写 config.json 或迁移旧键。
pub(crate) fn mark_shortcut_notice(dir: &Path) -> bool {
    let result = fs::create_dir_all(dir).and_then(|()| {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join("shortcut-defaults-notified"))
    });
    match result {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(e) => {
            log::warn!("记录快捷键首次提示失败：{e}");
            false
        }
    }
}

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

    pub(crate) fn shortcut_plan(&self) -> Result<Vec<Binding>, String> {
        let mut list = Vec::new();
        for (key, action) in self.shortcut_bindings() {
            let key = key.trim();
            // 默认的右 Alt 由划词线程读按键状态。
            if key.is_empty() || (action == "talk" && key == TALK_RALT) {
                continue;
            }
            let parsed = key
                .parse::<Shortcut>()
                .map_err(|e| format!("快捷键「{key}」写法不对：{e}"))?;
            if list.iter().any(|(other, _)| *other == parsed) {
                return Err(format!("快捷键「{key}」重复了，每个只能用一次"));
            }
            list.push((parsed, action));
        }
        Ok(list)
    }

    pub(super) fn clear_conflicting_shortcut_defaults(&mut self, raw: &Value) {
        let keys = self
            .shortcut_bindings()
            .map(|(key, _)| key.trim().parse::<Shortcut>().ok());
        let clear = |field: &str, value: &mut String| {
            if raw.get(field).is_some() {
                return;
            }
            let Ok(key) = value.trim().parse::<Shortcut>() else {
                return;
            };
            if keys.iter().filter(|&&other| other == Some(key)).count() > 1 {
                value.clear();
            }
        };
        clear("shortcut", &mut self.shortcut);
        clear("new_shortcut", &mut self.new_shortcut);
        clear("capture_shortcut", &mut self.capture_shortcut);
        clear("tasks_shortcut", &mut self.tasks_shortcut);
        clear("talk_shortcut", &mut self.talk_shortcut);
        clear("win_shortcut", &mut self.win_shortcut);
        clear("share_shortcut", &mut self.share_shortcut);
        clear("feed_shortcut", &mut self.feed_shortcut);
    }
}
