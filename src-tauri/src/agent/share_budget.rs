//! 共享「自动提问」的后端严格金额校验（只在发请求前对带 fb_auto_share 标记的请求生效）。
//!
//! 客户端会在最后一条用户消息的 content 数组里附带
//! `{ type: "fb_auto_share", remaining_cny, max_output_tokens }`。
//! 这里先剥离标记，再用后端自己的目录价格、模型上下文上限和输出上限复核最坏费用；
//! 无价、无可靠上下文、输出上限无效或估算超过剩余额度时直接拒绝，不发出任何模型请求。
//! 手动提问不带标记，完全走原来的路径。

use crate::catalog::{self, Catalog};
use crate::config::{Config, Model};
use serde_json::Value;

pub(crate) const MARKER: &str = "fb_auto_share";
const EPS: f64 = 1e-9;
const AUTO_LIMIT_CNY: f64 = 1.0;
const AUTO_MAX_OUTPUT_TOKENS: u64 = 512;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AutoShareRequest {
    pub remaining_cny: f64,
    pub max_output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AutoSharePlan {
    pub max_output_tokens: u64,
    pub estimate_cny: f64,
}

/// 从最后一条用户消息里取出自动提问标记并从 messages 中剥离；没有标记返回 None（手动路径不动）。
pub(crate) fn take_auto_share(messages: &mut [Value]) -> Result<Option<AutoShareRequest>, String> {
    let Some(pos) = messages
        .iter()
        .rposition(|m| m.get("role").and_then(Value::as_str) == Some("user"))
    else {
        return Ok(None);
    };
    let Some(parts) = messages[pos]
        .get_mut("content")
        .and_then(Value::as_array_mut)
    else {
        return Ok(None);
    };
    let mut req: Option<AutoShareRequest> = None;
    let mut i = 0;
    while i < parts.len() {
        let is_marker = parts[i].get("type").and_then(Value::as_str) == Some(MARKER);
        if !is_marker {
            i += 1;
            continue;
        }
        if req.is_some() {
            return Err("自动提问请求标记重复".into());
        }
        let remaining_cny = parts[i]
            .get("remaining_cny")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(|| "自动提问缺少有效的剩余额度".to_string())?;
        if remaining_cny > AUTO_LIMIT_CNY + EPS {
            return Err("自动提问剩余额度超出单次共享上限".into());
        }
        let max_output_tokens = parts[i]
            .get("max_output_tokens")
            .and_then(Value::as_u64)
            .filter(|v| *v > 0)
            .ok_or_else(|| "自动提问缺少有效的输出上限".to_string())?;
        req = Some(AutoShareRequest {
            remaining_cny,
            max_output_tokens,
        });
        parts.remove(i);
    }
    Ok(req)
}

/// 用后端目录价格与模型明确支持的上下文上限复核最终请求的最坏费用。
pub(crate) fn validate_auto_share(
    cfg: &Config,
    catalog: &Catalog,
    model: &Model,
    req: &AutoShareRequest,
) -> Result<AutoSharePlan, String> {
    if !model.vision {
        return Err("当前模型不支持图片，不能自动提问".into());
    }
    if req.max_output_tokens == 0 || req.max_output_tokens > AUTO_MAX_OUTPUT_TOKENS {
        return Err(format!(
            "自动提问输出上限必须在 1–{AUTO_MAX_OUTPUT_TOKENS} 之间"
        ));
    }
    if !req.remaining_cny.is_finite()
        || req.remaining_cny < 0.0
        || req.remaining_cny > AUTO_LIMIT_CNY + EPS
    {
        return Err("自动提问剩余额度无效".into());
    }
    let Some(price) = catalog.price(&model.base_url, &model.model, &model.provider) else {
        return Err("当前模型没有可靠价格资料，不能自动提问".into());
    };
    // 只信目录里 exact/lab 明确查到的完整上下文上限，且必须与模型保存的值一致；
    // 手工/推断/随意填的小 ctx 都不算可靠值。
    let caps = catalog.lookup(&model.provider, &model.base_url, &model.model);
    let ctx = match (caps.src, caps.ctx) {
        ("exact" | "lab", Some(v)) if v > 0 => v,
        _ => return Err("模型缺少可靠的上下文上限，算不出自动提问费用".into()),
    };
    let source_ok = model.caps_src == "exact" || model.caps_src == "lab";
    if !source_ok || model.ctx != Some(ctx) {
        return Err("模型上下文上限不可靠或与资料不一致，不能自动提问".into());
    }
    // 最坏输入直接用完整 ctx（输入可能独立受限/输入单价更高），输出再另算 max_output_tokens。
    let estimate = catalog::estimate_cny(Some(price), ctx, req.max_output_tokens, cfg.usd_cny)
        .ok_or_else(|| "费用估算失败，不能自动提问".to_string())?;
    if estimate > req.remaining_cny + EPS {
        return Err(format!(
            "自动提问预估约 ¥{:.2}，超过本次剩余额度 ¥{:.2}",
            estimate, req.remaining_cny
        ));
    }
    Ok(AutoSharePlan {
        max_output_tokens: req.max_output_tokens,
        estimate_cny: estimate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use serde_json::json;

    fn priced_catalog() -> Catalog {
        Catalog::trim(
            &json!({
                "openai": {
                    "name": "OpenAI",
                    "api": "https://api.openai.com/v1",
                    "models": {
                        "m": {
                            "modalities": {"input": ["text", "image"], "output": ["text"]},
                            "tool_call": true,
                            "limit": {"context": 128000},
                            "cost": {"input": 0.15, "output": 0.6}
                        }
                    }
                }
            }),
            &Value::Null,
            "2026-11-21",
        )
    }

    fn model(ctx: Option<u64>) -> Model {
        Model {
            id: 1,
            model: "m".into(),
            base_url: "https://api.openai.com/v1".into(),
            provider: "OpenAI".into(),
            vision: true,
            ctx,
            caps_src: "exact".into(),
            ..Model::default()
        }
    }

    fn cfg() -> Config {
        let mut c = Config::default();
        c.usd_cny = 7.2;
        c
    }

    #[test]
    fn marker_is_extracted_and_stripped() {
        let mut msgs = vec![json!({
            "role": "user",
            "content": [
                {"type": "text", "text": "看画面"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AA=="}},
                {"type": "fb_auto_share", "remaining_cny": 1.0, "max_output_tokens": 512}
            ]
        })];
        let req = take_auto_share(&mut msgs).unwrap().unwrap();
        assert_eq!(req.remaining_cny, 1.0);
        assert_eq!(req.max_output_tokens, 512);
        let parts = msgs[0]["content"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p["type"] != "fb_auto_share"));
    }

    #[test]
    fn manual_messages_are_untouched() {
        let mut msgs = vec![json!({"role": "user", "content": "普通提问"})];
        let before = msgs.clone();
        assert_eq!(take_auto_share(&mut msgs).unwrap(), None);
        assert_eq!(msgs, before);
    }

    #[test]
    fn priced_model_estimates_and_rejects_over_budget() {
        let cat = priced_catalog();
        let c = cfg();
        let m = model(Some(128000));
        let req = AutoShareRequest {
            remaining_cny: 1.0,
            max_output_tokens: 512,
        };
        let plan = validate_auto_share(&c, &cat, &m, &req).unwrap();
        assert_eq!(plan.max_output_tokens, 512);
        let expected = ((128000.0 * 0.15 + 512.0 * 0.6) / 1_000_000.0) * 7.2;
        assert!((plan.estimate_cny - expected).abs() < 1e-12);
        let low = AutoShareRequest {
            remaining_cny: 0.0001,
            max_output_tokens: 512,
        };
        assert!(validate_auto_share(&c, &cat, &m, &low).is_err());
    }

    #[test]
    fn unknown_price_or_context_blocks_before_send() {
        let cat = priced_catalog();
        let c = cfg();
        let req = AutoShareRequest {
            remaining_cny: 1.0,
            max_output_tokens: 512,
        };
        assert!(validate_auto_share(&c, &cat, &model(None), &req).is_err());
        assert!(validate_auto_share(&c, &cat, &model(Some(2000)), &req).is_err());
        let mut manual = model(Some(128000));
        manual.caps_src = "manual".into();
        assert!(validate_auto_share(&c, &cat, &manual, &req).is_err());
        let mut no_price = model(Some(128000));
        no_price.base_url = "https://unknown.example/v1".into();
        no_price.provider.clear();
        assert!(validate_auto_share(&c, &cat, &no_price, &req).is_err());
        let too_big = AutoShareRequest {
            remaining_cny: 1.0,
            max_output_tokens: 513,
        };
        assert!(validate_auto_share(&c, &cat, &model(Some(128000)), &too_big).is_err());
        let bad_marker = json!({"role": "user", "content": [
            {"type": "fb_auto_share", "remaining_cny": 2.0, "max_output_tokens": 512}
        ]});
        let mut msgs = vec![bad_marker];
        assert!(take_auto_share(&mut msgs).is_err());
    }
}
