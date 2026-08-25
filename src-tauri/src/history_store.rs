// SQLite 历史回溯 (人工 + AI 自动), 提供简单 LIKE 检索
// 后续可扩展: bge-small-zh embedding + sqlite-vec 向量检索
// 严格对标 alpha9 WechatAIBot.Core/RAG/HistoryStore.cs
use rusqlite::{params, Connection, OptionalExtension};
use std::path::PathBuf;

/// 历史表 schema (对标 alpha9 L31-40):
/// CREATE TABLE IF NOT EXISTS history (
///     id INTEGER PRIMARY KEY AUTOINCREMENT,
///     user_msg TEXT NOT NULL,
///     bot_reply TEXT NOT NULL,
///     source TEXT NOT NULL DEFAULT 'auto',
///     created_at TEXT NOT NULL
/// );
/// CREATE INDEX IF NOT EXISTS idx_history_user_msg ON history(user_msg);
pub const CREATE_SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_msg TEXT NOT NULL,
    bot_reply TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'auto',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_user_msg ON history(user_msg);
";

/// 历史条目
#[derive(Debug, Clone)]
pub struct HistoryItem {
    pub id: i64,
    pub user_msg: String,
    pub bot_reply: String,
    pub source: String,
    pub created_at: String,
}

/// 历史存储 (对标 alpha9 HistoryStore L11-130)
pub struct HistoryStore {
    db_path: PathBuf,
}

impl HistoryStore {
    /// 新建 + 初始化 schema (对标 alpha9 ctor L17-24)
    pub fn new(db_path: PathBuf) -> Result<Self, String> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建 db 目录失败: {}", e))?;
        }
        let store = Self { db_path };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute_batch(CREATE_SCHEMA_SQL)
            .map_err(|e| format!("初始化 history 表失败: {}", e))?;
        Ok(())
    }

    fn connect(&self) -> Result<Connection, String> {
        Connection::open(&self.db_path).map_err(|e| format!("打开 history.db 失败: {}", e))
    }

    /// 保存历史 (对标 alpha9 SaveAsync L44-62)
    /// 失败不抛错, 只记日志 (caller 自己打印 eprintln)
    pub fn save(&self, user_msg: &str, bot_reply: &str, source: &str) -> Result<(), String> {
        let conn = self.connect()?;
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO history (user_msg, bot_reply, source, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![user_msg, bot_reply, source, now],
        )
        .map_err(|e| format!("保存 history 失败: {}", e))?;
        Ok(())
    }

    /// 简单 LIKE 关键词检索 (取最近 N 条)
    /// 对标 alpha9 SearchSimilarAsync L67-111
    /// 后续可替换为 embedding 余弦相似度
    pub fn search_similar(&self, query: &str, top_k: usize) -> Result<Vec<HistoryItem>, String> {
        let conn = self.connect()?;
        let keywords = extract_keywords(query);
        let mut stmt;
        let mut items = Vec::new();

        if keywords.is_empty() {
            // 无关键词 → 取最近 top_k 条
            stmt = conn
                .prepare("SELECT id, user_msg, bot_reply, source, created_at FROM history ORDER BY id DESC LIMIT ?1")
                .map_err(|e| format!("prepare 失败: {}", e))?;
            let rows = stmt
                .query_map(params![top_k as i64], |row| {
                    Ok(HistoryItem {
                        id: row.get(0)?,
                        user_msg: row.get(1)?,
                        bot_reply: row.get(2)?,
                        source: row.get(3)?,
                        created_at: row.get(4)?,
                    })
                })
                .map_err(|e| format!("query 失败: {}", e))?;
            for r in rows {
                items.push(r.map_err(|e| format!("row 解析失败: {}", e))?);
            }
        } else {
            // LIKE 匹配 - 持有 owned String 到 query_map 结束
            let conditions: Vec<String> = (0..keywords.len())
                .map(|i| format!("user_msg LIKE ?{}", i + 1))
                .collect();
            let sql = format!(
                "SELECT id, user_msg, bot_reply, source, created_at FROM history WHERE {} ORDER BY id DESC LIMIT ?{}",
                conditions.join(" OR "),
                keywords.len() + 1
            );
            // 持有 owned strings 避免 borrow 失效
            let like_patterns: Vec<String> =
                keywords.iter().map(|kw| format!("%{}%", kw)).collect();
            let top_k_param: i64 = top_k as i64;
            stmt = conn
                .prepare(&sql)
                .map_err(|e| format!("prepare 失败: {}", e))?;
            let mut params_vec: Vec<&dyn rusqlite::ToSql> = Vec::new();
            for p in &like_patterns {
                params_vec.push(p);
            }
            params_vec.push(&top_k_param);
            let rows = stmt
                .query_map(params_vec.as_slice(), |row| {
                    Ok(HistoryItem {
                        id: row.get(0)?,
                        user_msg: row.get(1)?,
                        bot_reply: row.get(2)?,
                        source: row.get(3)?,
                        created_at: row.get(4)?,
                    })
                })
                .map_err(|e| format!("query 失败: {}", e))?;
            for r in rows {
                items.push(r.map_err(|e| format!("row 解析失败: {}", e))?);
            }
        }
        Ok(items)
    }

    /// 取最近 N 条 (无关键词场景)
    pub fn recent(&self, top_k: usize) -> Result<Vec<HistoryItem>, String> {
        self.search_similar("", top_k)
    }

    /// 清空所有历史
    #[allow(dead_code)]
    pub fn clear(&self) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM history", [])
            .map_err(|e| format!("清空 history 失败: {}", e))?;
        Ok(())
    }

    /// 取总数
    #[allow(dead_code)]
    pub fn count(&self) -> Result<i64, String> {
        let conn = self.connect()?;
        conn.query_row("SELECT COUNT(*) FROM history", [], |row| row.get(0))
            .optional()
            .map(|v| v.unwrap_or(0))
            .map_err(|e| format!("count 失败: {}", e))
    }
}

/// 关键词提取 (对标 alpha9 ExtractKeywords L113-124)
/// 简化: 取长度 2-12 的非空格片段, 最多 5 个
fn extract_keywords(text: &str) -> Vec<String> {
    use std::collections::HashSet;
    let separators = [
        ' ', ',', '.', '?', '!', '\n', '\r', '\t', '。', '，', ';', '；', '、', ':', '：',
    ];
    let mut keywords: HashSet<String> = HashSet::new();
    for w in text.split(|c: char| separators.contains(&c)) {
        let len = w.chars().count();
        if len >= 2 && len <= 12 {
            keywords.insert(w.to_string());
        }
    }
    keywords.into_iter().take(5).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("history_test_{}.db", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));
        p
    }

    #[test]
    fn test_create_and_save() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("你好", "您好!", "manual").unwrap();
        let count = s.count().unwrap();
        assert_eq!(count, 1);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_search_similar_by_keyword() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("你们的发货时间", "3天内发货", "manual").unwrap();
        s.save("价格多少", "99元", "auto").unwrap();
        let r = s.search_similar("发货", 5).unwrap();
        assert!(!r.is_empty());
        assert!(r[0].user_msg.contains("发货"));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_search_recent() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("a", "A", "manual").unwrap();
        s.save("b", "B", "manual").unwrap();
        s.save("c", "C", "manual").unwrap();
        let r = s.recent(2).unwrap();
        assert_eq!(r.len(), 2);
        // DESC 排序, 最新的是 "c"
        assert_eq!(r[0].user_msg, "c");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_extract_keywords() {
        // 长度 2-12 区间
        assert_eq!(extract_keywords("你好,世界"), vec!["你好".to_string(), "世界".to_string()]);
        // 过短 (1字) 过滤
        assert!(extract_keywords("a").is_empty());
        // 过长 (13字) 过滤
        assert!(extract_keywords("abcdefghijklm").is_empty());
        // 取最多 5 个
        let kws = extract_keywords("一二三四五六七八九十");
        assert!(kws.len() <= 5);
    }

    #[test]
    fn test_clear() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("a", "A", "manual").unwrap();
        assert_eq!(s.count().unwrap(), 1);
        s.clear().unwrap();
        assert_eq!(s.count().unwrap(), 0);
        std::fs::remove_file(path).ok();
    }
}
