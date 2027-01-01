//! 对话历史：本地 SQLite（应用数据目录下 history.db），不上传任何地方。

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

mod favorites;

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConvSummary {
    pub id: i64,
    pub title: String,
    pub updated: i64,
    pub count: i64,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Msg {
    /// messages 表的稳定行 id，收藏等按消息关联的功能用它定位这一条
    pub id: i64,
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub created: i64,
    /// 产生这条回复的任务 id（前端发起 chat 时的 id）；这一轮改过文件才有，界面用它取改动清单
    #[serde(default)]
    pub task: Option<String>,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[allow(dead_code)] // 本 PR 只落数据库与命令层，接入 IPC 后移除
pub struct Favorite {
    pub id: i64,
    pub conv_id: i64,
    pub msg_id: i64,
    pub conv_title: String,
    pub content: String,
    pub created: i64,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[allow(dead_code)] // 本 PR 只落数据库与命令层，接入 IPC 后移除
pub struct Appended {
    pub conv_id: i64,
    pub msg_id: i64,
}

#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(Serialize)]
pub struct Memory {
    pub id: i64,
    pub text: String,
    pub created: i64,
}

pub struct Store {
    conn: Connection,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// 照原型 syncChat：最多 16 个码位，真的截断才加「…」。已截过的卡片标题再次通过也不变。
fn limit_title(text: &str) -> String {
    let mut chars = text.chars();
    let mut title: String = chars.by_ref().take(16).collect();
    if chars.next().is_some() {
        title.push('…');
    }
    title
}

fn make_title(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        "新对话".into()
    } else {
        limit_title(&flat)
    }
}

/// 当前的表结构版本（PRAGMA user_version）。
/// 0 → 1：最初的对话、消息、Agent 记忆表（老版本没记版本号，表都是 IF NOT EXISTS，重复执行无害）。
/// 1 → 2：消息记下产生它的任务 id；新增 file_changes 表，持久保存文件改动清单（重启后仍能撤回）。
/// 2 → 3：新增 favorites 收藏快照表（按会话 id + 消息 id 唯一；普通删对话后快照仍在）和
/// deleted_conversations 墓碑表（删对话/转临时/全清后拦住迟到写入重建历史）。
pub const SCHEMA_VERSION: i64 = 3;

/// 打开连接后先调用：设好 WAL、外键、忙等待，再把表结构升级到 SCHEMA_VERSION。
/// Store 和 changes::Changes 各开一个连接，都会调用；已是最新版本时什么也不做。
/// 版本号比程序认识的还新（用过新版本又装回旧版本）时不动表结构，照常使用。
pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    if version < 1 {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversations(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               title TEXT NOT NULL,
               created INTEGER NOT NULL,
               updated INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS messages(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               conv_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
               role TEXT NOT NULL,
               content TEXT NOT NULL,
               created INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS idx_msg_conv ON messages(conv_id, id);
             CREATE TABLE IF NOT EXISTS agent_memory(
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 agent_id TEXT NOT NULL,
                 text TEXT NOT NULL,
                 created INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS agent_memory_latest ON agent_memory(agent_id, id DESC);",
        )?;
    }
    if version < 2 {
        let has_task = tx
            .prepare("SELECT 1 FROM pragma_table_info('messages') WHERE name = 'task'")?
            .exists([])?;
        if !has_task {
            tx.execute_batch("ALTER TABLE messages ADD COLUMN task TEXT;")?;
        }
        // conv_id 在回复存进历史时才填上；删掉对话时它的改动记录一起删掉（备份由过期清理处理）。
        // backup：在数据目录里的存相对路径（便携版整个目录搬走、盘符变了也找得到）。
        // after_len / after_hash：改动后文件的长度和内容指纹，撤回前比对，判断之后有没有又被改过。
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS file_changes(
               id TEXT PRIMARY KEY,
               task_id TEXT NOT NULL,
               conv_id INTEGER REFERENCES conversations(id) ON DELETE CASCADE,
               agent_id TEXT NOT NULL,
               path TEXT NOT NULL,
               kind TEXT NOT NULL,
               backup TEXT,
               after_len INTEGER,
               after_hash TEXT,
               created INTEGER NOT NULL,
               status TEXT NOT NULL DEFAULT 'active');
             CREATE INDEX IF NOT EXISTS file_changes_task ON file_changes(task_id);",
        )?;
    }
    if version < 3 {
        // favorites 故意不设外键：普通删除对话后要保留回答快照，界面回退只读卡。
        // 转临时和全部清空由对应方法显式删除；消息身份用 messages.id（稳定，不靠标题/正文匹配）。
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS favorites(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               conv_id INTEGER NOT NULL,
               msg_id INTEGER NOT NULL,
               conv_title TEXT NOT NULL,
               content TEXT NOT NULL,
               created INTEGER NOT NULL,
               UNIQUE(conv_id, msg_id));
             CREATE INDEX IF NOT EXISTS idx_favorites_created ON favorites(created DESC, id DESC);
             CREATE INDEX IF NOT EXISTS idx_favorites_conv ON favorites(conv_id);
             CREATE TABLE IF NOT EXISTS deleted_conversations(
               id INTEGER PRIMARY KEY,
               deleted_at INTEGER NOT NULL);",
        )?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()
}

impl Store {
    pub fn open(dir: &Path) -> rusqlite::Result<Store> {
        std::fs::create_dir_all(dir).ok();
        Self::from_conn(Connection::open(dir.join("history.db"))?)
    }

    pub fn from_conn(conn: Connection) -> rusqlite::Result<Store> {
        migrate(&conn)?;
        Ok(Store { conn })
    }

    #[cfg(test)]
    pub fn append(
        &self,
        conv_id: Option<i64>,
        role: &str,
        content: &str,
        task: Option<&str>,
    ) -> rusqlite::Result<i64> {
        self.append_with_title(conv_id, role, content, task, None)
    }

    /// 追加一条消息，返回对话 id；只在新建对话时使用卡片标题，缺省仍取正文。
    /// task：这条回复所属任务的 id（这一轮改过文件时才传），重启后靠它找回改动清单。
    pub fn append_with_title(
        &self,
        conv_id: Option<i64>,
        role: &str,
        content: &str,
        task: Option<&str>,
        title: Option<&str>,
    ) -> rusqlite::Result<i64> {
        Ok(self.append_with_title_ref(conv_id, role, content, task, title)?.conv_id)
    }

    /// 追加一条消息并返回对话 id 和这条消息的稳定 id（messages.id）。
    /// 已删除的对话（普通删除/转临时/全部清空留下的墓碑）不能再由迟到任务重建。
    pub fn append_with_title_ref(
        &self,
        conv_id: Option<i64>,
        role: &str,
        content: &str,
        task: Option<&str>,
        title: Option<&str>,
    ) -> rusqlite::Result<Appended> {
        let t = now();
        let exists = match conv_id {
            Some(id) => self
                .conn
                .query_row(
                    "SELECT id FROM conversations WHERE id=?1",
                    params![id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?,
            None => None,
        };
        let id = match exists {
            Some(id) => id,
            None => {
                if let Some(id) = conv_id {
                    if self.is_deleted_conversation(id)? {
                        // 命令层把这个错误映射成「对话已删除」，不新建对话。
                        return Err(rusqlite::Error::QueryReturnedNoRows);
                    }
                }
                // 非空卡片标题的空白已经是显示内容的一部分，不再像正文那样折叠。
                let title = title
                    .filter(|s| !s.trim().is_empty())
                    .map_or_else(|| make_title(content), limit_title);
                self.conn.execute(
                    "INSERT INTO conversations(title,created,updated) VALUES(?1,?2,?2)",
                    params![title, t],
                )?;
                self.conn.last_insert_rowid()
            }
        };
        self.conn.execute(
            "INSERT INTO messages(conv_id,role,content,created,task) VALUES(?1,?2,?3,?4,?5)",
            params![id, role, content, t, task],
        )?;
        let msg_id = self.conn.last_insert_rowid();
        self.conn.execute(
            "UPDATE conversations SET updated=?2 WHERE id=?1",
            params![id, t],
        )?;
        Ok(Appended { conv_id: id, msg_id })
    }

    fn is_deleted_conversation(&self, id: i64) -> rusqlite::Result<bool> {
        self
            .conn
            .query_row(
                "SELECT 1 FROM deleted_conversations WHERE id=?1",
                params![id],
                |_| Ok(()),
            )
            .optional()
            .map(|row| row.is_some())
    }

    pub fn list(&self, limit: i64) -> rusqlite::Result<Vec<ConvSummary>> {
        let mut st = self.conn.prepare(
            "SELECT c.id, c.title, c.updated, (SELECT COUNT(*) FROM messages m WHERE m.conv_id=c.id)
             FROM conversations c ORDER BY c.updated DESC, c.id DESC LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit], |r| {
            Ok(ConvSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                updated: r.get(2)?,
                count: r.get(3)?,
            })
        })?;
        rows.collect()
    }

    pub fn load(&self, conv_id: i64) -> rusqlite::Result<Vec<Msg>> {
        let mut st = self.conn.prepare(
            "SELECT id, role, content, created, task FROM messages WHERE conv_id=?1 ORDER BY id",
        )?;
        let rows = st.query_map(params![conv_id], |r| {
            Ok(Msg {
                id: r.get(0)?,
                role: r.get(1)?,
                content: r.get(2)?,
                created: r.get(3)?,
                task: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// 普通删除对话：只删对话和消息（file_changes 随外键级联），收藏快照保留，供界面回退只读卡。
    /// 同时记下墓碑，之后到达的迟到写入不能再用这个 id 重建历史。
    pub fn delete(&self, conv_id: i64) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let removed = tx.execute("DELETE FROM conversations WHERE id=?1", params![conv_id])?;
        if removed > 0 {
            tx.execute(
                "INSERT OR IGNORE INTO deleted_conversations(id,deleted_at) VALUES(?1,?2)",
                params![conv_id, now()],
            )?;
        }
        tx.commit()
    }

    pub fn memory(&self, agent_id: &str, limit: u32) -> rusqlite::Result<Vec<Memory>> {
        let mut stmt = self.conn.prepare("SELECT id, text, created FROM agent_memory WHERE agent_id = ?1 ORDER BY id DESC LIMIT ?2")?;
        let rows = stmt.query_map(params![agent_id, limit], |r| {
            Ok(Memory {
                id: r.get(0)?,
                text: r.get(1)?,
                created: r.get(2)?,
            })
        })?;
        rows.collect()
    }

    pub fn memory_counts(&self) -> rusqlite::Result<std::collections::HashMap<String, u32>> {
        let mut stmt = self
            .conn
            .prepare("SELECT agent_id, COUNT(*) FROM agent_memory GROUP BY agent_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn remember(&self, agent_id: &str, text: &str) -> rusqlite::Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO agent_memory(agent_id, text, created) VALUES (?1, ?2, ?3)",
            params![agent_id, text, now()],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute("DELETE FROM agent_memory WHERE agent_id = ?1 AND id <= (SELECT id FROM agent_memory WHERE agent_id = ?1 ORDER BY id DESC LIMIT 1 OFFSET 100)", [agent_id])?;
        tx.commit()?;
        Ok(id)
    }

    pub fn delete_memory(&self, agent_id: &str, id: Option<i64>) -> rusqlite::Result<()> {
        if let Some(id) = id {
            self.conn.execute(
                "DELETE FROM agent_memory WHERE agent_id = ?1 AND id = ?2",
                params![agent_id, id],
            )?;
        } else {
            self.conn
                .execute("DELETE FROM agent_memory WHERE agent_id = ?1", [agent_id])?;
        }
        Ok(())
    }

    /// 全部清空：对话历史和收藏快照一起清空；留下墓碑拦住迟到写入重建历史。
    pub fn clear(&self) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO deleted_conversations(id,deleted_at) SELECT id, ?1 FROM conversations",
            params![now()],
        )?;
        tx.execute("DELETE FROM favorites", [])?;
        tx.execute("DELETE FROM conversations", [])?;
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_memory_limit_and_deletion_are_scoped() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        for n in 0..105 {
            s.remember("lead", &format!("条目 {n}")).unwrap();
        }
        s.remember("ag1", "只属于它").unwrap();
        assert_eq!(s.memory_counts().unwrap()["lead"], 100);
        let mem = s.memory("lead", 100).unwrap();
        assert_eq!(mem.first().unwrap().text, "条目 104");
        assert_eq!(mem.last().unwrap().text, "条目 5");
        let other = s.memory("ag1", 100).unwrap();
        s.delete_memory("lead", Some(other[0].id)).unwrap();
        assert_eq!(s.memory_counts().unwrap()["ag1"], 1);
        s.delete_memory("ag1", None).unwrap();
        assert!(s.memory("ag1", 100).unwrap().is_empty());
        assert_eq!(s.memory_counts().unwrap()["lead"], 100);
    }

    #[test]
    fn deleted_memory_ids_are_not_reused_for_undo() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let first = s.remember("lead", "first").unwrap();
        s.delete_memory("lead", Some(first)).unwrap();
        let second = s.remember("lead", "second").unwrap();
        assert_ne!(first, second);
        assert_eq!(s.memory("lead", 10).unwrap()[0].id, second);
        // Id deletion is scoped to its owning agent.
        s.remember("other", "other-agent row").unwrap();
        s.delete_memory("lead", Some(second)).unwrap();
        assert_eq!(s.memory("other", 10).unwrap()[0].text, "other-agent row");
    }

    #[test]
    fn crud() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let id = s
            .append(
                None,
                "user",
                "帮我总结一下今天的待办事项和明天要准备的会议材料，越短越好，谢谢你",
                None,
            )
            .unwrap();
        s.append(Some(id), "assistant", "好的", Some("c1-1"))
            .unwrap();
        let id2 = s.append(None, "user", "第二个", None).unwrap();
        assert_ne!(id, id2);
        let l = s.list(10).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].id, id2);
        assert!(l[1].title.ends_with('…'));
        assert_eq!(l[1].title.chars().count(), 17, "最多 16 个字 + 「…」");
        assert_eq!(l[1].count, 2);
        let loaded = s.load(id).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].task, None);
        assert_eq!(loaded[1].task.as_deref(), Some("c1-1"));
        s.delete(id).unwrap();
        assert!(s.load(id).unwrap().is_empty());
        assert_eq!(s.list(10).unwrap().len(), 1);
        // 不存在的 id 会新建
        let id3 = s.append(Some(9999), "user", "x", None).unwrap();
        assert_ne!(id3, 9999);
        s.clear().unwrap();
        assert!(s.list(10).unwrap().is_empty());
    }

    #[test]
    fn card_title_is_separate_from_message_and_only_used_on_create() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let content = "[截图]  请解释\n第二行";
        let heading = "🪟 窗口  标题\n第二行";
        let id = s
            .append_with_title(None, "user", content, None, Some(heading))
            .unwrap();
        let same = s
            .append_with_title(Some(id), "assistant", "好的", Some("t1"), Some("改名"))
            .unwrap();
        assert_eq!(same, id);
        assert_eq!(s.list(1).unwrap()[0].title, heading);
        let msgs = s.load(id).unwrap();
        assert_eq!(msgs[0].content, content);
        assert_eq!(msgs[1].task.as_deref(), Some("t1"));
    }

    #[test]
    fn card_title_limit_and_legacy_whitespace_fallback() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let exact = "🪟一二三四五六七八九十甲乙丙丁戊";
        let clipped = format!("{exact}…");
        let too_long = format!("{exact}己庚");
        for (title, expected) in [
            (Some(exact), exact),
            (Some(clipped.as_str()), clipped.as_str()),
            (Some(too_long.as_str()), clipped.as_str()),
            (Some("\t\u{3000}"), "首条 正文"),
            (None, "首条 正文"),
        ] {
            let id = s
                .append_with_title(None, "user", " 首条\t\n正文 ", None, title)
                .unwrap();
            let rows = s.list(10).unwrap();
            let row = rows.iter().find(|c| c.id == id).unwrap();
            assert_eq!(row.title, expected);
        }
    }

    /// 老版本（没有版本号、消息表没有 task 列）的数据库：升级后旧对话原样，新列和改动表都在
    #[test]
    fn migrates_old_database_without_losing_history() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL,
               created INTEGER NOT NULL, updated INTEGER NOT NULL);
             CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT,
               conv_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
               role TEXT NOT NULL, content TEXT NOT NULL, created INTEGER NOT NULL);
             INSERT INTO conversations(title,created,updated) VALUES('旧对话',1,1);
             INSERT INTO messages(conv_id,role,content,created) VALUES(1,'user','你好',1);",
        )
        .unwrap();
        let s = Store::from_conn(conn).unwrap();
        let version: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let msgs = s.load(1).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "你好");
        assert_eq!(msgs[0].task, None);
        s.append(Some(1), "assistant", "好的", Some("c9")).unwrap();
        assert_eq!(s.load(1).unwrap()[1].task.as_deref(), Some("c9"));
        assert!(s.list_favorites().unwrap().is_empty());
        // 再迁移一次什么也不做
        migrate(&s.conn).unwrap();
        s.remember("lead", "记一条").unwrap();
    }

    /// 已经是 v2 的数据库升级到 v3：旧对话和消息 id 原样保留，新表可用
    #[test]
    fn migrates_v2_database_and_adds_favorites() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE conversations(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL,
               created INTEGER NOT NULL, updated INTEGER NOT NULL);
             CREATE TABLE messages(id INTEGER PRIMARY KEY AUTOINCREMENT,
               conv_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
               role TEXT NOT NULL, content TEXT NOT NULL, created INTEGER NOT NULL, task TEXT);
             INSERT INTO conversations(title,created,updated) VALUES('旧对话',1,1);
             INSERT INTO messages(conv_id,role,content,created) VALUES(1,'user','你好',1);
             PRAGMA user_version = 2;",
        )
        .unwrap();
        let s = Store::from_conn(conn).unwrap();
        let version: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let loaded = s.load(1).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].content, "你好");
        let appended = s
            .append_with_title_ref(Some(1), "assistant", "回答", None, None)
            .unwrap();
        assert_eq!(appended.conv_id, 1);
        let favorite = s.add_favorite(1, appended.msg_id).unwrap().unwrap();
        assert_eq!(favorite.content, "回答");
        assert_eq!(s.list_favorites().unwrap().len(), 1);
        migrate(&s.conn).unwrap();
    }
}
