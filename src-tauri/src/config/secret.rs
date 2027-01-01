//! 系统钥匙串（macOS 钥匙串 / Windows 凭据管理器 / Linux Secret Service）：模型的 API Key、
//! MCP 服务器环境变量和请求头的值都存这里，服务名都是 [`KEYRING_SERVICE`]，从不写进 config.json。
//!
//! 单元测试里换成进程内的一张表（[`fake`]），不碰真钥匙串：CI 机器上没有钥匙串服务，
//! 而且测试不能在开发者自己的钥匙串里留下东西。

#[cfg_attr(test, allow(dead_code))]
pub(super) const KEYRING_SERVICE: &str = "com.floatball.desktop";

/// 钥匙串读写和清除共用一把锁：清除开始后不会再有迟到的写入落到删除之后
static KEYRING_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 读一条；没有、读不到、空字符串都算没有
pub(super) fn get(user: &str) -> Option<String> {
    let _guard = KEYRING_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    imp::get(user).filter(|s| !s.is_empty())
}

/// 写一条；value 为空表示删除（本来就没有也算成功）
pub(super) fn set(user: &str, value: &str) -> Result<(), String> {
    let _guard = KEYRING_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if crate::wipe::is_wiping() {
        return Err("正在清除全部数据和密钥".into());
    }
    if value.is_empty() {
        imp::delete(user)
    } else {
        imp::set(user, value)
    }
}

/// 删除一条，只给清除数据用（不受上面的停写保护）
pub(super) fn delete(user: &str) -> Result<(), String> {
    let _guard = KEYRING_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    imp::delete(user)
}

#[cfg(not(test))]
mod imp {
    use super::KEYRING_SERVICE;

    fn entry(user: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYRING_SERVICE, user).map_err(|e| e.to_string())
    }

    pub fn get(user: &str) -> Option<String> {
        entry(user).ok()?.get_password().ok()
    }

    pub fn set(user: &str, value: &str) -> Result<(), String> {
        entry(user)?
            .set_password(value)
            .map_err(|e| format!("存进系统钥匙串失败：{e}"))
    }

    pub fn delete(user: &str) -> Result<(), String> {
        match entry(user)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("从系统钥匙串删除失败：{e}")),
        }
    }
}

#[cfg(test)]
mod imp {
    pub fn get(user: &str) -> Option<String> {
        super::fake::all().get(user).cloned()
    }

    /// 替身里以 fail: 开头的值写不进去，用来测撤回
    pub fn set(user: &str, value: &str) -> Result<(), String> {
        if value.starts_with("fail:") {
            return Err("存进系统钥匙串失败：测试里故意失败".into());
        }
        super::fake::all().insert(user.into(), value.into());
        Ok(())
    }

    pub fn delete(user: &str) -> Result<(), String> {
        super::fake::all().remove(user);
        Ok(())
    }
}

/// 测试用的钥匙串替身：整个测试进程共用一张表。测试并行跑，各自用不重名的条目（MCP 的条目名带随机串）。
#[cfg(test)]
pub(crate) mod fake {
    use std::collections::BTreeMap;
    use std::sync::{Mutex, MutexGuard};

    static STORE: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

    pub(crate) fn all() -> MutexGuard<'static, BTreeMap<String, String>> {
        STORE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
