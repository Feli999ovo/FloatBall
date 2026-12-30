//! 发邮件：在用户的邮件程序里打开写好的邮件，用户点发送（设置里「发邮件」）
use super::*;

pub(super) struct SendEmail;

/// mailto 里的百分号编码
fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

impl Tool for SendEmail {
    fn name(&self) -> &'static str {
        "send_email"
    }
    fn description(&self, _: &Task) -> String {
        "在用户的邮件程序里打开一封写好的邮件，用户确认后由用户点发送".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("to", "收件人邮箱"), ("subject", "主题"), ("body", "正文")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("发邮件")
    }
    fn risk(&self, a: &Value, _: &Ctx) -> Risk {
        Risk::new(
            2,
            "发送",
            format!("发送邮件给 {}：{}", arg(a, "to"), arg(a, "subject")),
        )
        .access(Access::External)
    }
    fn scope(&self, a: &Value) -> String {
        arg(a, "to")
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("发送邮件".into(), arg(a, "to"))
    }
    fn edit_field(&self) -> &'static str {
        "body"
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let url = format!(
                "mailto:{}?subject={}&body={}",
                enc(&arg(a, "to")),
                enc(&arg(a, "subject")),
                enc(a.get("body").and_then(Value::as_str).unwrap_or(""))
            );
            cx.task.world.open(&url)?;
            Ok("已在邮件程序里打开这封邮件，等用户点发送".into())
        })
    }
}
