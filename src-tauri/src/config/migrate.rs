//! 配置文件迁移：每个版本一个函数，按 version 一步步升到 [`CONFIG_VERSION`]。
//! 加新版本：写 migrate_vN_to_vN1，在 migrate 的 match 里接上，CONFIG_VERSION 加一，
//! 再在 src-tauri/tests/fixtures/config/ 放一份 vN 的样例并生成快照（见 config/tests.rs 的 migration_snapshots）。
use super::*;

/// Version written to config.json after the legacy configuration has been migrated.
pub const CONFIG_VERSION: u32 = 3;

/// Upgrade the raw JSON one schema version at a time.
///
/// v0 is the unversioned format used before R7. The migration deliberately
/// deserializes through the existing defaults and repair rules so old files
/// keep their fields, references, and fallback behavior.
pub(super) fn migrate(mut raw: Value) -> Value {
    if !raw.is_object() {
        return raw;
    }
    let version = match raw.get("version") {
        None => 0,
        Some(v) => {
            let Some(version) = v.as_u64().and_then(|n| u32::try_from(n).ok()) else {
                return raw;
            };
            version
        }
    };
    for version in version..CONFIG_VERSION {
        raw = match version {
            0 => match migrate_v0_to_v1(raw) {
                Ok(next) => next,
                Err(orig) => return orig,
            },
            1 => migrate_v1_to_v2(raw),
            2 => migrate_v2_to_v3(raw),
            _ => unreachable!("missing configuration migration for v{version}"),
        };
    }
    raw
}

fn migrate_v0_to_v1(raw: Value) -> Result<Value, Value> {
    let Ok(mut c) = serde_json::from_value::<Config>(raw.clone()) else {
        return Err(raw);
    };
    // 早期版本只有一个模型，字段直接放在最外层
    if raw.get("models").is_none() {
        if let Some(model) = raw.get("model").and_then(Value::as_str) {
            let d = Model::default();
            c.models = vec![Model {
                id: 1,
                name: String::new(),
                base_url: raw
                    .get("base_url")
                    .and_then(Value::as_str)
                    .unwrap_or(&d.base_url)
                    .to_string(),
                model: model.to_string(),
                vision: raw.get("vision").and_then(Value::as_bool).unwrap_or(true),
                no_key: raw
                    .get("allow_no_key")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                ..Model::default()
            }];
            c.default_model = 1;
        }
    }
    c.clear_conflicting_shortcut_defaults(&raw);
    c.fix_agents(if raw.get("agents").is_none() {
        raw.get("system_prompt").and_then(Value::as_str)
    } else {
        None
    });
    c.version = 1;

    let normalized = serde_json::to_value(c).unwrap_or(Value::Null);
    Ok(match (raw, normalized) {
        (Value::Object(mut raw), Value::Object(normalized)) => {
            // Overlay the normalized known fields while retaining unknown fields for
            // forward compatibility. system_prompt is consumed by the Agent migration.
            raw.extend(normalized);
            raw.remove("system_prompt");
            Value::Object(raw)
        }
        (_, normalized) => normalized,
    })
}

/// v2 加了「自动检查更新」。旧文件里没有这个字段，按默认打开；已经有的（手改过的文件）原样保留。
fn migrate_v1_to_v2(mut raw: Value) -> Value {
    if let Value::Object(map) = &mut raw {
        map.entry("update_check")
            .or_insert(Value::Bool(super::UPDATE_CHECK_DEFAULT));
        map.insert("version".into(), Value::from(2));
    }
    raw
}

/// v3 加了 MCP 服务器列表。旧文件里没有，按空列表；已经有的（手改过的文件）原样保留，
/// 读入时按 McpServer 的默认值补齐缺的字段。
fn migrate_v2_to_v3(mut raw: Value) -> Value {
    if let Value::Object(map) = &mut raw {
        map.entry("mcp").or_insert(Value::Array(vec![]));
        map.insert("version".into(), Value::from(3));
    }
    raw
}
