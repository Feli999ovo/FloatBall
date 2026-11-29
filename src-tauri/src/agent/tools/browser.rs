//! 在浏览器打开网页（设置里「浏览器」）
use super::*;

pub(super) struct OpenUrl;

impl Tool for OpenUrl {
    fn name(&self) -> &'static str {
        "open_url"
    }
    fn description(&self, _: &Task) -> String {
        "在用户的浏览器里打开一个网页".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("url", "网址，http 或 https 开头")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("浏览器")
    }
    fn risk(&self, a: &Value, _: &Ctx) -> Risk {
        Risk::new(1, "打开网页", format!("在浏览器打开 {}", arg(a, "url"))).access(Access::Send(
            Outbound::Url {
                verb: "在浏览器打开",
            },
        ))
    }
    fn scope(&self, a: &Value) -> String {
        host(&arg(a, "url"))
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("打开网页".into(), host(&arg(a, "url")))
    }
    fn edit_field(&self) -> &'static str {
        "url"
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let u = arg(a, "url");
            http_url(&u)?;
            cx.task.world.open(&u)?;
            Ok(format!("已在浏览器打开 {u}"))
        })
    }
}
