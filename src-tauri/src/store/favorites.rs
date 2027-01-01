//! 收藏：回答快照按（会话 id + 消息 id）唯一保存；普通删对话后快照仍在，
//! 转临时在同一事务里删该会话历史和收藏，全部清空时一起清掉。
#![allow(dead_code)] // 本 PR 只落数据库与命令层，接入 IPC 后移除

use super::*;
use rusqlite::{params, OptionalExtension};

fn favorite_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Favorite> {
    Ok(Favorite {
        id: r.get(0)?,
        conv_id: r.get(1)?,
        msg_id: r.get(2)?,
        conv_title: r.get(3)?,
        content: r.get(4)?,
        created: r.get(5)?,
        conv_exists: r.get::<_, i64>(6)? != 0,
        msg_exists: r.get::<_, i64>(7)? != 0,
    })
}

impl Store {
    /// 收藏列表：按收藏时间倒序；时间相同按 id 倒序，保证顺序稳定。
    pub fn list_favorites(&self) -> rusqlite::Result<Vec<Favorite>> {
        let mut st = self.conn.prepare(
            "SELECT f.id, f.conv_id, f.msg_id, f.conv_title, f.content, f.created,
                    EXISTS(SELECT 1 FROM conversations c WHERE c.id=f.conv_id),
                    EXISTS(SELECT 1 FROM messages m WHERE m.id=f.msg_id AND m.conv_id=f.conv_id)
             FROM favorites f ORDER BY f.created DESC, f.id DESC",
        )?;
        let rows = st.query_map([], favorite_from_row)?;
        rows.collect()
    }

    /// 收藏一条已保存的助手回答，返回快照；消息不存在或不是助手回答时返回 None。
    /// 同一（conv_id, msg_id）重复收藏不新增行，返回已有快照。
    pub fn add_favorite(&self, conv_id: i64, msg_id: i64) -> rusqlite::Result<Option<Favorite>> {
        let row = self
            .conn
            .query_row(
                "SELECT c.title, m.role, m.content
                 FROM messages m JOIN conversations c ON c.id=m.conv_id
                 WHERE m.id=?1 AND m.conv_id=?2",
                params![msg_id, conv_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        let Some((conv_title, role, content)) = row else {
            return Ok(None);
        };
        if role != "assistant" {
            return Ok(None);
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO favorites(conv_id,msg_id,conv_title,content,created)
             VALUES(?1,?2,?3,?4,?5)",
            params![conv_id, msg_id, conv_title, content, now()],
        )?;
        let favorite = self.conn.query_row(
            "SELECT f.id, f.conv_id, f.msg_id, f.conv_title, f.content, f.created,
                    EXISTS(SELECT 1 FROM conversations c WHERE c.id=f.conv_id),
                    EXISTS(SELECT 1 FROM messages m WHERE m.id=f.msg_id AND m.conv_id=f.conv_id)
             FROM favorites f WHERE f.conv_id=?1 AND f.msg_id=?2",
            params![conv_id, msg_id],
            favorite_from_row,
        )?;
        Ok(Some(favorite))
    }

    /// 取消收藏：按会话 id + 消息 id 定位，重复取消不报错。
    pub fn remove_favorite(&self, conv_id: i64, msg_id: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "DELETE FROM favorites WHERE conv_id=?1 AND msg_id=?2",
            params![conv_id, msg_id],
        )?;
        Ok(())
    }

    /// 转临时：同一个事务里删该会话历史和该会话收藏；任一步失败全部回滚。
    /// 普通 history_delete 不调用这里，收藏快照仍保留。
    pub fn delete_temporary(&self, conv_id: i64) -> rusqlite::Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM favorites WHERE conv_id=?1", params![conv_id])?;
        tx.execute("DELETE FROM conversations WHERE id=?1", params![conv_id])?;
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_key_by_message_id_and_survive_normal_delete() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let first = s
            .append_with_title_ref(None, "user", "问题", None, Some("同名会话"))
            .unwrap();
        let conv_id = first.conv_id;
        let reply1 = s
            .append_with_title_ref(Some(conv_id), "assistant", "相同的回答", None, None)
            .unwrap();
        let reply2 = s
            .append_with_title_ref(Some(conv_id), "assistant", "相同的回答", None, None)
            .unwrap();
        assert_ne!(reply1.msg_id, reply2.msg_id);
        let loaded = s.load(conv_id).unwrap();
        assert_eq!(loaded[0].id, first.msg_id);
        assert_eq!(loaded[1].id, reply1.msg_id);
        assert_eq!(loaded[2].id, reply2.msg_id);

        // 只能收藏助手回答；用户消息和不存在的消息返回 None
        assert!(s.add_favorite(conv_id, first.msg_id).unwrap().is_none());
        assert!(s.add_favorite(conv_id, 9999).unwrap().is_none());

        // 同一段回答文字的两条不同消息各自独立收藏，不能按同名文字合并
        let fav1 = s.add_favorite(conv_id, reply1.msg_id).unwrap().unwrap();
        let fav2 = s.add_favorite(conv_id, reply2.msg_id).unwrap().unwrap();
        assert_ne!(fav1.id, fav2.id);
        assert!(fav1.conv_exists && fav1.msg_exists);
        assert_eq!(s.list_favorites().unwrap().len(), 2);
        // 重复收藏同一条消息幂等，不新增行
        let again = s.add_favorite(conv_id, reply1.msg_id).unwrap().unwrap();
        assert_eq!(again.id, fav1.id);
        assert_eq!(s.list_favorites().unwrap().len(), 2);

        // 取消第一条只删对应消息，另一条同文回答的收藏还在
        s.remove_favorite(conv_id, reply1.msg_id).unwrap();
        let list = s.list_favorites().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].conv_id, list[0].msg_id), (conv_id, reply2.msg_id));
        assert_eq!(list[0].content, "相同的回答");
        assert_eq!(list[0].conv_title, "同名会话");

        // 普通删除对话：历史和消息没了，收藏快照保留；迟到写入不能重建对话
        s.delete(conv_id).unwrap();
        assert!(s.load(conv_id).unwrap().is_empty());
        let list = s.list_favorites().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].content, "相同的回答");
        assert_eq!(list[0].conv_title, "同名会话");
        assert!(!list[0].conv_exists && !list[0].msg_exists);
        assert!(s.add_favorite(conv_id, reply2.msg_id).unwrap().is_none());
        let late = s.append_with_title_ref(Some(conv_id), "assistant", "迟到回答", None, None);
        assert!(late.is_err());
        assert!(s.list(10).unwrap().is_empty());
        assert_eq!(s.list_favorites().unwrap().len(), 1);
    }

    #[test]
    fn temporary_delete_removes_its_favorites_atomically() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let a = s
            .append_with_title_ref(None, "user", "会话 A", None, None)
            .unwrap();
        let a_reply = s
            .append_with_title_ref(Some(a.conv_id), "assistant", "回答 A", None, None)
            .unwrap();
        let b = s
            .append_with_title_ref(None, "user", "会话 B", None, None)
            .unwrap();
        let b_reply = s
            .append_with_title_ref(Some(b.conv_id), "assistant", "回答 B", None, None)
            .unwrap();
        s.add_favorite(a.conv_id, a_reply.msg_id).unwrap();
        s.add_favorite(b.conv_id, b_reply.msg_id).unwrap();

        // 删除对话那一步失败：同事务里已删的收藏必须回滚，会话和收藏都保留
        s.conn
            .execute_batch(&format!(
                "CREATE TRIGGER block_delete BEFORE DELETE ON conversations
                 WHEN OLD.id = {} BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
                a.conv_id
            ))
            .unwrap();
        assert!(s.delete_temporary(a.conv_id).is_err());
        assert_eq!(s.list(10).unwrap().len(), 2);
        assert_eq!(s.list_favorites().unwrap().len(), 2);
        assert_eq!(s.load(a.conv_id).unwrap().len(), 2);
        s.conn.execute_batch("DROP TRIGGER block_delete;").unwrap();

        // 成功后只删该会话的历史和收藏，其他会话与收藏不动
        s.delete_temporary(a.conv_id).unwrap();
        assert!(s.load(a.conv_id).unwrap().is_empty());
        let list = s.list(10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, b.conv_id);
        let favorites = s.list_favorites().unwrap();
        assert_eq!(favorites.len(), 1);
        assert_eq!(favorites[0].conv_id, b.conv_id);
        // 转临时后迟到写入同样不能重建历史
        let late = s.append_with_title_ref(Some(a.conv_id), "assistant", "迟到回答", None, None);
        assert!(late.is_err());
        assert_eq!(s.list(10).unwrap().len(), 1);
    }

    #[test]
    fn clear_removes_favorites_and_blocks_late_rebuilds() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let a = s
            .append_with_title_ref(None, "user", "会话 A", None, None)
            .unwrap();
        let a_reply = s
            .append_with_title_ref(Some(a.conv_id), "assistant", "回答 A", None, None)
            .unwrap();
        s.add_favorite(a.conv_id, a_reply.msg_id).unwrap();
        // 普通删除后收藏还在
        s.delete(a.conv_id).unwrap();
        assert_eq!(s.list_favorites().unwrap().len(), 1);

        let b = s
            .append_with_title_ref(None, "user", "会话 B", None, None)
            .unwrap();
        let b_reply = s
            .append_with_title_ref(Some(b.conv_id), "assistant", "回答 B", None, None)
            .unwrap();
        s.add_favorite(b.conv_id, b_reply.msg_id).unwrap();

        // 全部清空：对话和收藏一起清掉，之前普通删掉的那条收藏也不留
        s.clear().unwrap();
        assert!(s.list(10).unwrap().is_empty());
        assert!(s.list_favorites().unwrap().is_empty());
        let late_a = s.append_with_title_ref(Some(a.conv_id), "assistant", "迟到 A", None, None);
        assert!(late_a.is_err());
        let late_b = s.append_with_title_ref(Some(b.conv_id), "assistant", "迟到 B", None, None);
        assert!(late_b.is_err());
        assert!(s.list(10).unwrap().is_empty());
    }

    /// messages/conversations/favorites 都是 AUTOINCREMENT：删除后 id 不复用，收藏快照不会串到新会话/新回答
    #[test]
    fn ids_are_not_reused_after_delete() {
        let s = Store::from_conn(Connection::open_in_memory().unwrap()).unwrap();
        let a = s
            .append_with_title_ref(None, "user", "会话 A", None, None)
            .unwrap();
        let a_reply = s
            .append_with_title_ref(Some(a.conv_id), "assistant", "回答 A", None, None)
            .unwrap();
        let old_favorite = s.add_favorite(a.conv_id, a_reply.msg_id).unwrap().unwrap();
        s.delete(a.conv_id).unwrap();
        let b = s
            .append_with_title_ref(None, "user", "会话 B", None, None)
            .unwrap();
        let b_reply = s
            .append_with_title_ref(Some(b.conv_id), "assistant", "回答 B", None, None)
            .unwrap();
        assert_ne!(b.conv_id, a.conv_id);
        assert_ne!(b_reply.msg_id, a_reply.msg_id);
        let favorites = s.list_favorites().unwrap();
        assert_eq!(favorites.len(), 1);
        assert_eq!(
            (favorites[0].conv_id, favorites[0].msg_id),
            (a.conv_id, a_reply.msg_id)
        );
        assert!(!favorites[0].conv_exists && !favorites[0].msg_exists);
        s.remove_favorite(a.conv_id, a_reply.msg_id).unwrap();
        let new_favorite = s.add_favorite(b.conv_id, b_reply.msg_id).unwrap().unwrap();
        assert!(new_favorite.id > old_favorite.id);
    }
}
