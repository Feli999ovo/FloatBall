//! 本机文件：读文件、看文件夹（「读文件」），写文件（「写文件」），删除（「删除」）。
//! 允许范围和敏感路径在 approval.rs 判断，这里只管做
use super::*;

pub(super) struct ReadFile;

impl Tool for ReadFile {
    fn name(&self) -> &'static str {
        "read_file"
    }
    fn description(&self, _: &Task) -> String {
        "读取本机一个文本文件（最多 200 KB）".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("path", "文件的完整路径")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("读文件")
    }
    fn plan_safe(&self) -> bool {
        true
    }
    fn risk(&self, _: &Value, _: &Ctx) -> Risk {
        Risk::new(0, "读文件", String::new()).access(Access::Read { dir: false })
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("读取文件".into(), file_name(&arg(a, "path")))
    }
    fn pill_path(&self, a: &Value) -> Option<String> {
        Some(arg(a, "path"))
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let out = crate::capture::read_text_file(&arg(a, "path"))
                .map(|(_, t)| t)
                .map_err(|e| e.message)?;
            // 读到的本地内容：之后外发要比对
            cx.task.boundary.lock().unwrap().taint(&out);
            Ok(out)
        })
    }
}

pub(super) struct ListDir;

impl Tool for ListDir {
    fn name(&self) -> &'static str {
        "list_dir"
    }
    fn description(&self, _: &Task) -> String {
        "列出本机一个文件夹里的文件和子文件夹".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("path", "文件夹的完整路径")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("读文件")
    }
    fn plan_safe(&self) -> bool {
        true
    }
    fn risk(&self, _: &Value, _: &Ctx) -> Risk {
        Risk::new(0, "读文件", String::new()).access(Access::Read { dir: true })
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("查看文件夹".into(), arg(a, "path"))
    }
    fn pill_path(&self, a: &Value) -> Option<String> {
        Some(arg(a, "path"))
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let out = list_dir(&arg(a, "path"))?;
            cx.task.boundary.lock().unwrap().taint(&out);
            Ok(out)
        })
    }
}

fn list_dir(p: &str) -> Result<String, String> {
    let mut v: Vec<String> = std::fs::read_dir(p)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| {
            let dir = e.file_type().is_ok_and(|t| t.is_dir());
            let n = e.file_name().to_string_lossy().to_string();
            if dir {
                n + "/"
            } else {
                format!("{n}（{} 字节）", e.metadata().map_or(0, |m| m.len()))
            }
        })
        .collect();
    v.sort();
    let n = v.len();
    v.truncate(200);
    Ok(if n == 0 {
        "空文件夹".into()
    } else if n > 200 {
        v.join("\n") + &format!("\n…共 {n} 项，只列了前 200 项")
    } else {
        v.join("\n")
    })
}

pub(super) struct WriteFile;

impl Tool for WriteFile {
    fn name(&self) -> &'static str {
        "write_file"
    }
    fn description(&self, _: &Task) -> String {
        "把文字写进本机一个文件（已存在就覆盖）".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("path", "文件的完整路径"), ("content", "要写入的全部内容")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("写文件")
    }
    fn auto_write_safe(&self) -> bool {
        true
    }
    fn risk(&self, a: &Value, _: &Ctx) -> Risk {
        Risk::new(1, "写入", format!("写入文件 {}", arg(a, "path"))).access(Access::Write)
    }
    fn scope(&self, a: &Value) -> String {
        folder(&arg(a, "path"))
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("写入文件".into(), file_name(&arg(a, "path")))
    }
    fn pill_path(&self, a: &Value) -> Option<String> {
        Some(arg(a, "path"))
    }
    fn edit_field(&self) -> &'static str {
        "content"
    }
    fn undo(&self) -> Option<Undo> {
        Some(Undo::Revert)
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let t = cx.task;
            let p = arg(a, "path");
            if p.is_empty() {
                return Err("没有给文件路径".into());
            }
            let content = a.get("content").and_then(Value::as_str).unwrap_or("");
            let change = t
                .changes
                .write(
                    Path::new(&p),
                    content,
                    &t.backup,
                    cx.call,
                    &cx.agent.id,
                    t.task_id.get().map_or("", String::as_str),
                )
                .map_err(|e| e.to_string())?;
            (t.emit)(ChatEvent::Change { change });
            Ok(format!("已写入 {p}（{} 字）", content.chars().count()))
        })
    }
}

pub(super) struct DeleteFile;

impl Tool for DeleteFile {
    fn name(&self) -> &'static str {
        "delete_file"
    }
    fn description(&self, _: &Task) -> String {
        "删除本机一个文件（移到悬浮球回收站，可以找回）".into()
    }
    fn parameters(&self) -> Value {
        obj(&[("path", "文件的完整路径")])
    }
    fn group(&self) -> Option<&'static str> {
        Some("删除")
    }
    fn risk(&self, a: &Value, _: &Ctx) -> Risk {
        Risk::new(2, "删除", format!("删除 {}", arg(a, "path"))).access(Access::Write)
    }
    fn scope(&self, a: &Value) -> String {
        folder(&arg(a, "path"))
    }
    fn label(&self, a: &Value) -> (String, String) {
        ("删除文件".into(), file_name(&arg(a, "path")))
    }
    fn pill_path(&self, a: &Value) -> Option<String> {
        Some(arg(a, "path"))
    }
    fn undo(&self) -> Option<Undo> {
        Some(Undo::Restore)
    }
    fn run<'a>(&'a self, a: &'a Value, cx: &'a Ctx<'a>) -> Run<'a> {
        Box::pin(async move {
            let t = cx.task;
            let p = PathBuf::from(arg(a, "path"));
            let change = t
                .changes
                .delete(
                    &p,
                    &t.trash,
                    &cx.agent.id,
                    t.task_id.get().map_or("", String::as_str),
                )
                .map_err(|e| e.to_string())?;
            let result = format!(
                "已删除 {}，移到了悬浮球回收站：{}",
                p.display(),
                change.backup.as_deref().unwrap().display()
            );
            (t.emit)(ChatEvent::Change { change });
            Ok(result)
        })
    }
}
