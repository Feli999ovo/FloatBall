//! 搜索网页、读取网页（设置里「搜索网页」）
use super::*;

pub(super) struct WebSearch;

impl Tool for WebSearch {
    fn name(&self) -> &'static str {
        "web_search"
    }
    fn description(&self, _: &Task) -> String {
        "联网搜索，返回前几条结果的标题、链接和摘要".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("query", "搜索词")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("搜索网页")
    }
    fn plan_safe(&self) -> bool {
        true
    }
    fn risk(&self, _: &Value, _: &Ctx) -> Risk {
        Risk::read_only(self.name()).access(Access::Send(Outbound::Query))
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("搜索网页".into(), arg(a, "query"))
    }
    fn edit_field(&self) -> &'static str {
        "query"
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let out = cx.task.world.search(&arg(a, "query")).await?;
            // 搜索结果里原样出现的网址：之后打开它们不算把本地内容带出去
            cx.task.boundary.lock().unwrap().trust_urls(&out);
            Ok(out)
        })
    }
}

pub(super) struct FetchPage;

impl Tool for FetchPage {
    fn name(&self) -> &'static str {
        "fetch_page"
    }
    fn description(&self, _: &Task) -> String {
        "读取一个网页的正文文字".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("url", "网址，http 或 https 开头")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("搜索网页")
    }
    fn plan_safe(&self) -> bool {
        true
    }
    fn risk(&self, _: &Value, _: &Ctx) -> Risk {
        Risk::read_only(self.name()).access(Access::Send(Outbound::Url {
            verb: "读取网页"
        }))
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("读取网页".into(), host(&arg(a, "url")))
    }
    fn edit_field(&self) -> &'static str {
        "url"
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let u = arg(a, "url");
            http_url(&u)?;
            let out = cx.task.world.fetch(&u).await?;
            // 抓取到的网页里原样出现的网址：之后打开它们不算把本地内容带出去
            cx.task.boundary.lock().unwrap().trust_urls(&out);
            Ok(out)
        })
    }
}
