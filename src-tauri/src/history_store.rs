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
    created_at TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0,
    edited INTEGER NOT NULL DEFAULT 0,
    -- 12-01 双端: 这条记录属于哪条线 (weixin 个微 / wecom 企微)。
    --   存量行全部是单端时代写的个微 → 默认值即正确归属, 老库零破坏。
    target TEXT NOT NULL DEFAULT 'weixin'
);
CREATE INDEX IF NOT EXISTS idx_history_user_msg ON history(user_msg);
-- 9/20 老板拍板(排障地基): 轮次轨迹表 —— history 只记成功发出的回复, 于是
--   某条为什么没回在库里查不到 (发布版 info/debug 不落盘, 重启即无现场)。
--   每轮结束 (成功/跳过/失败) 都写一行: 谁、结果、原因、耗时。成功行也写, 用来对账。
CREATE TABLE IF NOT EXISTS msg_trace (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    chat_title TEXT NOT NULL DEFAULT '',
    preview TEXT NOT NULL DEFAULT '',
    outcome TEXT NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    latency_ms INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    target TEXT NOT NULL DEFAULT 'weixin'
);
CREATE INDEX IF NOT EXISTS idx_msg_trace_created ON msg_trace(created_at);
";

/// 9/20: 轮次轨迹条目 (前端"最近处理记录"直接展示这条)
#[derive(Debug, Clone, serde::Serialize)]
pub struct MsgTrace {
    pub id: i64,
    pub chat_title: String,
    pub preview: String,
    /// ok(已回复) | skipped(未回复-跳过) | failed(未回复-失败)
    pub outcome: String,
    pub reason: String,
    pub latency_ms: i64,
    pub created_at: String,
    /// 12-01 双端: weixin / wecom (存量行默认 weixin)
    pub target: String,
}

/// 历史条目
#[derive(Debug, Clone)]
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
pub struct HistoryItem {
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    pub id: i64,
    pub user_msg: String,
    pub bot_reply: String,
    pub source: String,
    pub created_at: String,
}

/// 11/29 (老板令·极简版): "消息处理记录"一行 = 一次落库处理 (成功/跳过/失败都算)。
///   骨架来自 msg_trace (每轮必写), 成功轮再按 会话+时间邻近 挂上 history 的问答 —
///   前端一张卡里同时看到"过程结果"和"AI 回答", 并能直接改答/存知识库, 不再单做看板页。
#[derive(Debug, Clone, serde::Serialize)]
pub struct FeedEntry {
    /// history 行 id (0 = 该轮没落 history: 跳过/失败, 或历史已被裁剪)
    pub id: i64,
    pub chat: String,
    /// trace 里的消息预览 (跳过/失败轮也有内容)
    pub preview: String,
    pub q: String,
    pub a: String,
    pub source: String,
    pub confidence: f64,
    pub edited: bool,
    /// ok / skipped / failed (msg_trace 口径)
    pub outcome: String,
    pub reason: String,
    pub latency_ms: i64,
    pub created_at: String,
    /// 12-01 双端: 这条处理记录属于哪条线 (weixin / wecom)
    pub target: String,
}

/// 当天列表口径: 本机本地 0 点换算成 UTC rfc3339 (created_at 全存 UTC, 字符串可直接比大小)
fn local_day_start_utc() -> String {
    use chrono::{Local, Utc};
    let now = Local::now();
    let naive = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap_or_else(|| now.naive_local());
    match chrono::TimeZone::from_local_datetime(&Local, &naive).earliest() {
        Some(dt) => dt.with_timezone(&Utc).to_rfc3339(),
        None => Utc::now().to_rfc3339(),
    }
}

/// rfc3339 → epoch 秒 (解析失败按 0, 只用于配对时间差)
fn parse_ts_secs(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp())
        .unwrap_or(0)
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

    /// **永不 panic** 的构造 (P0-2, 9/13 全量漏洞审计)。
    ///
    /// 背景: 启动期 `HISTORY` 静态与 `main_loop` 都用 `.expect()` 接 `HistoryStore::new`
    ///   的错误, 而 release 是 `panic = "abort"` —— 只要 data/history.db 被独占、损坏或
    ///   磁盘满, 进程就**瞬间消失且无崩溃弹窗**, 连日志都来不及写。
    ///   "历史库用不了"绝不该等于"机器人打不开"。
    ///
    /// 降级链: 主库 → 同目录备用库 (主库文件本身损坏) → 系统临时目录 → 退化实例。
    ///   退化实例的 db_path 指向一个必然打不开的路径, 各方法照常返 Err, 调用方原有
    ///   "失败只记日志不中断"的处理继续生效 —— 全程零 panic。
    pub fn open_resilient(primary: PathBuf) -> Self {
        match Self::new(primary.clone()) {
            Ok(s) => return s,
            Err(e) => crate::runtime_log::err(&format!(
                "[history_store] 主库初始化失败 ({}): {} — 尝试备用库",
                primary.display(),
                e
            )),
        }
        let alt = crate::screenshot::data_path("history_recovered.db");
        match Self::new(alt.clone()) {
            Ok(s) => {
                crate::runtime_log::err(&format!(
                    "[history_store] 已降级到备用库: {} (主库不可用, 历史不连续但不中断)",
                    alt.display()
                ));
                return s;
            }
            Err(e) => crate::runtime_log::err(&format!(
                "[history_store] 备用库也失败 ({}): {} — 尝试临时目录",
                alt.display(),
                e
            )),
        }
        let tmp = std::env::temp_dir().join("weikeai_history_fallback.db");
        match Self::new(tmp.clone()) {
            Ok(s) => {
                crate::runtime_log::err(&format!(
                    "[history_store] 已降级到临时库: {} (数据盘不可写, 历史仅本机临时保留)",
                    tmp.display()
                ));
                s
            }
            Err(e) => {
                crate::runtime_log::err(&format!(
                    "[history_store] 临时库也失败 ({}): {} — 历史功能整体降级 (各方法返 Err, 不中断)",
                    tmp.display(),
                    e
                ));
                // 退化实例: 各方法都会在 connect() 处 Err, 不 panic
                Self {
                    db_path: std::path::PathBuf::from("\u{0}history-degraded"),
                }
            }
        }
    }

    fn init_schema(&self) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute_batch(CREATE_SCHEMA_SQL)
            .map_err(|e| format!("初始化 history 表失败: {}", e))?;
        self.migrate_add_chat_title(&conn)?;
        self.migrate_add_feed_cols(&conn)?;
        self.migrate_add_target_cols(&conn)
    }

    /// 12-01 双端: 老库补 target 列 (两张表各自独立补, 容忍并发重复加列)。
    fn migrate_add_target_cols(&self, conn: &Connection) -> Result<(), String> {
        for sql in [
            "ALTER TABLE history ADD COLUMN target TEXT NOT NULL DEFAULT 'weixin'",
            "ALTER TABLE msg_trace ADD COLUMN target TEXT NOT NULL DEFAULT 'weixin'",
        ] {
            if let Err(e) = conn.execute_batch(sql) {
                if !e.to_string().to_lowercase().contains("duplicate column name") {
                    return Err(format!("迁移双端归属列失败: {}", e));
                }
            }
        }
        Ok(())
    }

    /// 11/29: AI 看板用 — 置信度与"人工改过"标记 (老库补列, 容忍并发)
    fn migrate_add_feed_cols(&self, conn: &Connection) -> Result<(), String> {
        for sql in [
            "ALTER TABLE history ADD COLUMN confidence REAL NOT NULL DEFAULT 0",
            "ALTER TABLE history ADD COLUMN edited INTEGER NOT NULL DEFAULT 0",
        ] {
            if let Err(e) = conn.execute_batch(sql) {
                if !e.to_string().to_lowercase().contains("duplicate column name") {
                    return Err(format!("迁移 history 看板列失败: {}", e));
                }
            }
        }
        Ok(())
    }

    /// 历史保留裁剪 (v5.8.9 根治"history 表无限增长 → 最终撑爆磁盘")。
    ///
    /// 为什么需要: `save()` 每来一条真实互动就插一行, 而**没有任何**保留策略 ——
    ///   原代码只对哨兵类小表 (ocr_snapshot / last_reply / sent_bubble / sent_card)
    ///   做了上限, 主 `history` 表是无限增长的。长期跑下去 history.db 会一直变大,
    ///   最终写满客户磁盘 (那时连回复都写不进去)。
    ///
    /// 为什么裁剪是安全的: `history` 的所有消费方都是**短窗口** ——
    ///   RAG 相似检索 (top5 相近问题)、回声闸 (近 300 秒)、dedup (上一条)、
    ///   OCR 比对 (最近快照)。裁掉最旧的数据不会碰到其中任何一个;
    ///   被裁掉的只是久远的聊天留档 (每日备份也另有 data/backup/ 一份)。
    ///
    /// 双闸 (任一超限即裁, 两者都 0 表示不裁):
    ///   ① 行数上限: 用 id 单调递增的性质裁"最旧的行", 比按日期字符串比较更稳更快。
    ///   ② 时间上限: 删掉早于 keep_days 天前的行。
    /// 裁剪后尝试 VACUUM 回收磁盘 (失败不致命, 下次启动再收)。
    pub fn prune_history(&self, keep_days: i64, keep_rows: i64) -> Result<(usize, usize), String> {
        let conn = self.connect()?;
        let mut removed_rows = 0usize;
        let mut removed_old = 0usize;

        if keep_rows > 0 {
            let max_id: Option<i64> = conn
                .query_row("SELECT MAX(id) FROM history", [], |r| r.get::<_, Option<i64>>(0))
                .map_err(|e| format!("查询 history 最大 id 失败: {}", e))?;
            if let Some(max_id) = max_id {
                let floor = max_id - keep_rows;
                if floor > 0 {
                    removed_rows = conn
                        .execute("DELETE FROM history WHERE id <= ?1", params![floor])
                        .map_err(|e| format!("按行数裁剪 history 失败: {}", e))?;
                }
            }
        }

        if keep_days > 0 {
            let before = (chrono::Utc::now() - chrono::Duration::days(keep_days)).to_rfc3339();
            removed_old = conn
                .execute("DELETE FROM history WHERE created_at < ?1", params![before])
                .map_err(|e| format!("按时间裁剪 history 失败: {}", e))?;
        }

        if removed_rows + removed_old > 0 {
            // VACUUM 需要独占库; 拿不到锁就放弃 (busy_timeout 会先等一会儿), 不影响功能
            if let Err(e) = conn.execute_batch("VACUUM") {
                crate::runtime_log::warn(&format!(
                    "[history_store] VACUUM 失败 (不影响功能, 下次再收): {}",
                    e
                ));
            }
            crate::runtime_log::warn(&format!(
                "[history_store] 历史保留裁剪: 按行上限删 {} 行, 按时限删 {} 行 (保留 {} 天 / {} 行)",
                removed_rows, removed_old, keep_days, keep_rows
            ));
        }
        Ok((removed_rows, removed_old))
    }

    /// 启动期维护: 按 config.json 的保留策略裁一次 (缺省 365 天 / 20 万行 ≈ 100MB 量级)。
    /// 在后台线程调用, 不阻塞启动。
    /// v5.9.13 (老板 9/19 令「全部修复 + 删除所有垃圾知识库」): 启动自愈 —
    ///   把"场景性碎片"清出历史教材池。9/19 19:1x 实锤: 两台都挂微客AI 的机器互发消息,
    ///   学习/RAG 把对方 AI 的输出记成教材, "这图19:13是电脑版微信界面, 说明软件在本地
    ///   电脑正常运行没抽风" 这类**离开当时那张截图就毫无含义**的碎片被当范文喂 LLM,
    ///   LLM 照句式现编时间戳复读。判据 = `ai::textbook_junk_hit` (与学习准入/RAG 洗白
    ///   同一把确定性尺), 正常历史 ("我 19:13 到店" 这类) 不受影响。
    ///   返回 (删除条数, 总条数)。与 maintenance_prune 同一后台线程跑, 不阻塞启动。
    pub fn purge_junk_textbook(&self) -> Result<(usize, usize), String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare("SELECT id, user_msg, bot_reply FROM history")
            .map_err(|e| format!("history 全表读取失败: {}", e))?;
        let rows: Vec<(i64, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| format!("history 遍历失败: {}", e))?
            .collect::<Result<_, _>>()
            .map_err(|e| format!("history 行解析失败: {}", e))?;
        let total = rows.len();
        let junk_ids: Vec<i64> = rows
            .iter()
            .filter(|(_, q, a)| {
                crate::ai::textbook_junk_hit(q) || crate::ai::textbook_junk_hit(a)
            })
            .map(|(id, _, _)| *id)
            .collect();
        if junk_ids.is_empty() {
            return Ok((0, total));
        }
        for id in &junk_ids {
            conn.execute("DELETE FROM history WHERE id = ?1", params![id])
                .map_err(|e| format!("history 垃圾条目删除失败 (id={}): {}", id, e))?;
        }
        Ok((junk_ids.len(), total))
    }

    pub fn maintenance_prune(&self) {        let read_num = |key: &str, dflt: i64| -> i64 {
            std::fs::read_to_string(crate::screenshot::data_path("config.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|v| v.get(key).and_then(|x| x.as_i64()))
                .unwrap_or(dflt)
        };
        let days = read_num("history_retention_days", 365);
        let rows = read_num("history_max_rows", 200_000);
        if days <= 0 && rows <= 0 {
            crate::runtime_log::info("[history_store] 保留策略为 0 (不裁剪), 跳过维护");
            return;
        }
        match self.prune_history(days, rows) {
            // 用 WARN 而非 info: release 下 info 是**空操作**, 若这行走 info, 启动维护到底跑没跑
            //   在 runtime.log 里完全看不出来 (本项目已吃过"成功路径两眼摸黑"的亏)。
            //   每次启动一行, 不刷屏。
            Ok((0, 0)) => crate::runtime_log::warn(&format!(
                "[history_store] 历史保留检查完成: 无需裁剪 (保留 {} 天 / {} 行)",
                days, rows
            )),
            Ok(_) => {}
            Err(e) => crate::runtime_log::warn(&format!("[history_store] 历史裁剪失败: {}", e)),
        }
        // 9/20: 轨迹表同款保留策略 (每轮都写一行, 不裁会长期堆积)
        match self.prune_trace(days, rows) {
            Ok(0) => {}
            Ok(n) => crate::runtime_log::warn(&format!("[history_store] 已裁剪 {} 条处理记录", n)),
            Err(e) => crate::runtime_log::warn(&format!("[history_store] 处理记录裁剪失败: {}", e)),
        }
    }

    /// F1: 幂等迁移 — 旧库 history 表缺 chat_title 列时补上
    fn migrate_add_chat_title(&self, conn: &Connection) -> Result<(), String> {
        let mut has_col = false;
        {
            let mut stmt = conn
                .prepare("PRAGMA table_info(history)")
                .map_err(|e| format!("查询 history 表结构失败: {}", e))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|e| format!("读取 history 列名失败: {}", e))?;
            for r in rows {
                if r.map_err(|e| format!("history 列名解析失败: {}", e))? == "chat_title" {
                    has_col = true;
                }
            }
        }
        if !has_col {
            // v5.38.8: 容忍并发建列 — 上面是"先查后改", 两个线程/进程同时迁移同一个 db 时,
            //   后到的 ALTER 会撞 duplicate column name (9/10 全量单测实测炸过一次, 单跑却过)。
            //   目标状态已达到即算成功, 不再当致命错误抛。
            if let Err(e) = conn
                .execute_batch("ALTER TABLE history ADD COLUMN chat_title TEXT NOT NULL DEFAULT ''")
            {
                if !e.to_string().to_lowercase().contains("duplicate column name") {
                    return Err(format!("迁移 history.chat_title 列失败: {}", e));
                }
            }
        }
        Ok(())
    }

    /// 打开连接 — 每个操作一条连接 (与 main_loop / HISTORY 静态 / kb_embedding 并存)。
    ///
    /// v5.8.8 (9/13 全量漏洞审计 P0-2): 补 `busy_timeout` + `journal_mode=WAL`。
    ///   历史注释一直写着"复用 SQLite WAL 多连接安全", 但全仓库 grep 不到任何
    ///   journal_mode / busy_timeout —— 实际跑在默认 rollback journal 且**无** busy_timeout,
    ///   多连接一撞就是立刻返回 SQLITE_BUSY ("database is locked"), 而启动期 `HISTORY`
    ///   静态用 `.expect()` 接这个 Error, panic="abort" 下 = 进程瞬间消失。
    ///   busy_timeout 让并发写**等待**而不是立刻失败 (5s 远大于任何单次写的耗时)。
    ///   两项都是"设不上也不致命": 失败仅降级为旧行为, 绝不因此中断。
    fn connect(&self) -> Result<Connection, String> {
        let conn = Connection::open(&self.db_path)
            .map_err(|e| format!("打开 history.db 失败: {}", e))?;
        if let Err(e) = conn.busy_timeout(std::time::Duration::from_secs(5)) {
            crate::runtime_log::warn(&format!("[history_store] busy_timeout 设置失败: {}", e));
        }
        if let Err(e) = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0)) {
            crate::runtime_log::warn(&format!(
                "[history_store] WAL 设置失败 (退化 rollback journal): {}",
                e
            ));
        }
        Ok(conn)
    }

    /// 保存历史 (对标 alpha9 SaveAsync L44-62)
    /// F1: 补 chat_title 列 (会话导出 CSV 的"联系人"字段)
    /// 失败不抛错, 只记日志 (caller 自己打印 eprintln)
    /// 注意: target 列取 round_target() —— **只能在 PROCESS_LOCK 轮内调用**;
    ///   锁外的 UI 命令 (manual_pending_resume 等) 必须改用 save_for_target。
    pub fn save(&self, chat_title: &str, user_msg: &str, bot_reply: &str, source: &str) -> Result<(), String> {
        self.save_for_target(crate::target::round_target().key(), chat_title, user_msg, bot_reply, source)
    }

    /// 12-04 盘查 P1-8 修复 (老板令): 显式传线归属的 save —— 供**锁外 UI 命令**用。
    ///   旧版 manual_pending_resume 直接调 save(), 而 save 内部读全局 round_target();
    ///   UI 命令跑在 Tauri 命令线程 (不持 PROCESS_LOCK), 此刻没有轮次在钉线 →
    ///   round_target() 恒返回默认 Weixin → 老板给企微联系人写的总结被记成 weixin
    ///   (本机 history.db id=2277 实锤: 该会话实际由企微线处理)。
    pub fn save_for_target(&self, target: &str, chat_title: &str, user_msg: &str, bot_reply: &str, source: &str) -> Result<(), String> {
        let conn = self.connect()?;
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO history (user_msg, bot_reply, source, created_at, chat_title, target) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![user_msg, bot_reply, source, now, chat_title, target],
        )
        .map_err(|e| format!("保存 history 失败: {}", e))?;
        Ok(())
    }

    /// 11/29 AI 看板: 带置信度落库 (0~1; 缺省走 save 的老路径)
    pub fn save_with_meta(&self, chat_title: &str, user_msg: &str, bot_reply: &str, source: &str, confidence: f64) -> Result<(), String> {
        let conn = self.connect()?;
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO history (user_msg, bot_reply, source, created_at, chat_title, confidence, target) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![user_msg, bot_reply, source, now, chat_title, confidence, crate::target::round_target().key()],
        )
        .map_err(|e| format!("保存 history 失败: {}", e))?;
        Ok(())
    }

    /// 11/29 (老板令·极简版): "消息处理记录"当天列表 (新→旧)。
    ///   骨架取 msg_trace (每轮必写, 跳过/失败也在), outcome=ok 的行按
    ///   会话名 + 时间邻近 (≤300s) 挂上 history 的问答;
    ///   当天没用掉的 history 行再补成 outcome=ok (防 trace 被裁剪后问答丢失)。
    pub fn feed_entries(&self, limit: usize) -> Result<Vec<FeedEntry>, String> {
        let limit = limit.clamp(1, 2000);
        let conn = self.connect()?;
        let day_start = local_day_start_utc();

        // 1) 当天 history (待配对池) —— 末位 target 用于同行配对 (双端绝不串)
        let mut hist: Vec<(i64, String, String, String, String, f64, bool, String, String)> = Vec::new();
        {
            let mut stmt = conn
                .prepare(
                    // 12-02 (老板实机报「消息处理记录混进哨兵行」): last_reply::/sent_bubble::/
                    //   sent_card:: 哨兵行 bot_reply 非空, 逃过下方 bot_reply != '' 过滤, trace 配对
                    //   失败后走「补位」分支被渲染成真问答。统一排除 source 含 "::" 的哨兵行
                    //   (比逐条 NOT LIKE 更简洁, 天然覆盖未来新增哨兵前缀; 与 SENTINEL_EXCL 同源口径)。
                    "SELECT id, chat_title, user_msg, bot_reply, source, confidence, edited, created_at, target \
                     FROM history WHERE created_at >= ?1 AND bot_reply != '' AND source NOT LIKE '%::%' \
                     ORDER BY id DESC LIMIT ?2",
                )
                .map_err(|e| format!("查询处理记录失败: {}", e))?;
            let rows = stmt
                .query_map(params![day_start, limit as i64], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                        row.get::<_, Option<i64>>(6)?.unwrap_or(0) != 0,
                        row.get::<_, String>(7)?,
                        row.get::<_, Option<String>>(8)?.unwrap_or_else(|| "weixin".into()),
                    ))
                })
                .map_err(|e| format!("读取处理记录失败: {}", e))?;
            for r in rows {
                hist.push(r.map_err(|e| format!("解析处理记录行失败: {}", e))?);
            }
        }

        // 2) 当天 msg_trace (骨架)
        let mut traces: Vec<MsgTrace> = Vec::new();
        {
            let mut stmt = conn
                .prepare(
                    "SELECT id, chat_title, preview, outcome, reason, latency_ms, created_at, target \
                     FROM msg_trace WHERE created_at >= ?1 ORDER BY id DESC LIMIT ?2",
                )
                .map_err(|e| format!("查询处理记录失败: {}", e))?;
            let rows = stmt
                .query_map(params![day_start, limit as i64], |row| {
                    Ok(MsgTrace {
                        id: row.get(0)?,
                        chat_title: row.get(1)?,
                        preview: row.get(2)?,
                        outcome: row.get(3)?,
                        reason: row.get(4)?,
                        latency_ms: row.get(5)?,
                        created_at: row.get(6)?,
                        target: row.get(7)?,
                    })
                })
                .map_err(|e| format!("读取处理记录失败: {}", e))?;
            for r in rows {
                traces.push(r.map_err(|e| format!("解析处理记录行失败: {}", e))?);
            }
        }

        const PAIR_WINDOW_SECS: i64 = 300;
        let mut used = vec![false; hist.len()];
        let hist_ts: Vec<i64> = hist.iter().map(|h| parse_ts_secs(&h.7)).collect();
        let mut entries: Vec<FeedEntry> = Vec::with_capacity(traces.len() + hist.len());

        for t in &traces {
            let mut entry = FeedEntry {
                id: 0,
                chat: t.chat_title.clone(),
                preview: t.preview.clone(),
                q: String::new(),
                a: String::new(),
                source: String::new(),
                confidence: 0.0,
                edited: false,
                outcome: t.outcome.clone(),
                reason: t.reason.clone(),
                latency_ms: t.latency_ms,
                created_at: t.created_at.clone(),
                target: t.target.clone(),
            };
            // 成功轮: 连线 history。trace 的 chat_title 写库前截到 60 字, history 存全名 → 前缀匹配。
            if t.outcome == "ok" {
                let t_ts = parse_ts_secs(&t.created_at);
                let mut best: Option<usize> = None;
                let mut best_gap = i64::MAX;
                for (i, h) in hist.iter().enumerate() {
                    if used[i] {
                        continue;
                    }
                    // 双端隔离: 个微的轨迹绝不挂企微的回答 (反之亦然)
                    if h.8 != t.target {
                        continue;
                    }
                    let chat_ok = h.1 == t.chat_title
                        || (!t.chat_title.is_empty() && h.1.starts_with(&t.chat_title));
                    if !chat_ok {
                        continue;
                    }
                    let gap = (hist_ts[i] - t_ts).abs();
                    if gap <= PAIR_WINDOW_SECS && gap < best_gap {
                        best = Some(i);
                        best_gap = gap;
                    }
                }
                if let Some(i) = best {
                    used[i] = true;
                    let h = &hist[i];
                    entry.id = h.0;
                    entry.q = h.2.clone();
                    entry.a = h.3.clone();
                    entry.source = h.4.clone();
                    entry.confidence = h.5;
                    entry.edited = h.6;
                    if entry.preview.is_empty() {
                        entry.preview = crate::reply_pipeline::truncate_chars(&h.2, 120);
                    }
                }
            }
            entries.push(entry);
        }

        // 3) 没用掉的 history 行补位 (trace 裁剪/漏记时的兜底)
        for (i, h) in hist.iter().enumerate() {
            if used[i] {
                continue;
            }
            entries.push(FeedEntry {
                id: h.0,
                chat: h.1.clone(),
                preview: crate::reply_pipeline::truncate_chars(&h.2, 120),
                q: h.2.clone(),
                a: h.3.clone(),
                source: h.4.clone(),
                confidence: h.5,
                edited: h.6,
                outcome: "ok".into(),
                reason: String::new(),
                latency_ms: 0,
                created_at: h.7.clone(),
                target: h.8.clone(),
            });
        }

        entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        entries.truncate(limit);
        Ok(entries)
    }

    /// 11/29 (老板令「一键汇总低置信度的信息」): "待确认" = 当天有 AI 回答、但置信度低的轮次。
    ///   置信度档由回复路径决定 (1.0 知识库/关键词直答、0.9 语义缓存复用、0.8 模型临场生成),
    ///   所以"低"就是模型自己编的那批 —— 最该老板过一眼、改完存知识库。
    ///   老库没有档的行 (0.0) 也算待确认, 宁可多看一眼。
    pub const PENDING_CONF_THRESHOLD: f64 = 0.85;

    pub fn pending_entries(&self, limit: usize) -> Result<Vec<FeedEntry>, String> {
        let all = self.feed_entries(limit.max(1))?;
        Ok(all
            .into_iter()
            .filter(|e| !e.a.trim().is_empty() && e.confidence < Self::PENDING_CONF_THRESHOLD)
            .collect())
    }

    /// 11/29 AI 看板: 人工修改某条 AI 回答 (留档 edited=1; 不影响已发出的消息)
    pub fn update_reply(&self, id: i64, new_reply: &str) -> Result<usize, String> {
        if new_reply.trim().is_empty() {
            return Err("回答不能为空".into());
        }
        let conn = self.connect()?;
        conn.execute(
            "UPDATE history SET bot_reply = ?1, edited = 1 WHERE id = ?2",
            params![new_reply.trim(), id],
        )
        .map_err(|e| format!("修改回答失败: {}", e))
    }

    /// 方案B (老板 9/22 拍板"上"): 该联系人最近 n 条我方回复 (新→旧), 带 created_at。
    ///   v5.9.24b: 一并回 created_at (rfc3339), 调用方拼 "text｜28分钟前" 时间标记 —
    ///   防"一周前的价格被当新事实" (点评采纳: 记忆必须带时效)。
    ///   空 chat_title 直接回空 (F1 迁移前旧行 chat_title='' 会串会话, 不能给);
    ///   失败报错给调用方静默跳过 — 防重复是增益, 绝不影响回复主链。
    /// 12-04 盘查 P1-6 修复 (老板令): ① 加 `target = 本线` —— 旧版只按 chat_title,
    ///   双线同名人互相污染 prompt (个微张三说过的话喂进企微张三); ② 排除哨兵行
    ///   (`source NOT LIKE '%::%'`) —— 旧版把 last_reply::/sent_bubble:: 行一起捞,
    ///   同一条回复重复 3 次占满 3 个名额 (调用点 reply_pipeline.rs:922 在轮内, 钉线可靠)。
    pub fn recent_bot_replies(&self, chat_title: &str, n: usize) -> Result<Vec<(String, String)>, String> {
        if chat_title.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT bot_reply, created_at FROM history \
                 WHERE chat_title = ?1 AND bot_reply != '' AND target = ?2 \
                 AND source NOT LIKE '%::%' \
                 ORDER BY id DESC LIMIT ?3",
            )
            .map_err(|e| format!("查询 recent_bot_replies 失败: {}", e))?;
        let rows = stmt
            .query_map(params![chat_title, crate::target::round_target().key(), n as i64], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| format!("读取 recent_bot_replies 失败: {}", e))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("读取 recent_bot_replies 行失败: {}", e))?);
        }
        Ok(out)
    }

    /// 2026-12-04 老板令: 人工让位期间记录的客户消息 (source='manual_hold'), 供
    ///   恢复对话框「填写总结」参考/复制。从新到旧, 最多 limit 条。
    /// 12-04 盘查 P1-6/P1-8 修复: 加 target 参数 —— 旧版只按 chat_title, 双线同名人
    ///   的让位消息混进同一个恢复对话框 (老板照着复制 = 直接串线)。
    pub fn load_hold_msgs(&self, chat_title: &str, target: &str, limit: usize) -> Result<Vec<String>, String> {        if chat_title.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT user_msg FROM history \
                 WHERE chat_title = ?1 AND source = 'manual_hold' AND user_msg != '' AND target = ?2 \
                 ORDER BY id DESC LIMIT ?3",
            )
            .map_err(|e| format!("查询 hold_msgs 失败: {}", e))?;
        let rows = stmt
            .query_map(params![chat_title, target, limit as i64], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| format!("读取 hold_msgs 失败: {}", e))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("读取 hold_msgs 行失败: {}", e))?);
        }
        Ok(out)
    }

    /// 2026-12-04 老板拍板 A: AI 互聊熔断 — 取**另一条线**最近 limit 条我方 AI 回复
    ///   (bot_reply + RFC3339 created_at, 时间过滤在 Rust 侧做)。互聊指纹检测用:
    ///   对方消息在复读另一线的 AI 回复 = 两个 AI 在互聊。
    /// 12-04 盘查 P1-6 修复: 排除哨兵行 (`source NOT LIKE '%::%'`) —— 旧版把
    ///   last_reply::/sent_bubble:: 行 (全部默认 target='weixin') 捞进池子, 企微轮
    ///   查"另一线回复"时捞到**本线自己刚发的气泡** → 客户复读 AI 整句话 3 次
    ///   即企微线自熔断。只认真正由 AI 生成的 auto/manual_resume 类回复行。
    pub fn recent_bot_replies_other_line(&self, exclude_target: &str, limit: usize) -> Result<Vec<(String, String)>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT bot_reply, created_at FROM history \
                 WHERE target IS NOT NULL AND target != ?1 AND bot_reply != '' \
                 AND source NOT LIKE '%::%' \
                 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(|e| format!("查询 other_line replies 失败: {}", e))?;
        let rows = stmt
            .query_map(params![exclude_target, limit as i64], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| format!("读取 other_line replies 失败: {}", e))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("读取 other_line replies 行失败: {}", e))?);
        }
        Ok(out)
    }

    /// 9/20 老板拍板(排障地基): 记一条轮次轨迹。
    ///   每轮 process_once 结束都调 (Ok/Skip/Fail), 让"某条消息为什么没回"在库里可查 ——
    ///   旧实现只有 history (成功回复), 出事后只能翻内存事件流, 重启即无。
    ///   失败只记 WARN 不中断主流程 (排障设施不得反过来影响回复)。
    pub fn trace_add(
        &self,
        chat_title: &str,
        preview: &str,
        outcome: &str,
        reason: &str,
        latency_ms: u64,
    ) -> Result<(), String> {
        // 兼容旧调用: 归属取当轮钉住的端 (轮内调用即精确; 轮外默认 weixin)
        self.trace_add_for_target(
            crate::target::round_target().key(),
            chat_title,
            preview,
            outcome,
            reason,
            latency_ms,
        )
    }

    /// 12-01 双端: 显式指定归属端的轨迹写入 (主循环/定时任务在轮外调用时用)。
    pub fn trace_add_for_target(
        &self,
        target: &str,
        chat_title: &str,
        preview: &str,
        outcome: &str,
        reason: &str,
        latency_ms: u64,
    ) -> Result<(), String> {
        let conn = self.connect()?;
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO msg_trace (chat_title, preview, outcome, reason, latency_ms, created_at, target) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                crate::reply_pipeline::truncate_chars(chat_title, 60),
                crate::reply_pipeline::truncate_chars(preview, 120),
                outcome,
                crate::reply_pipeline::truncate_chars(reason, 200),
                latency_ms as i64,
                now,
                target
            ],
        )
        .map_err(|e| format!("写 msg_trace 失败: {}", e))?;
        Ok(())
    }

    /// 9/20: 读最近 N 条轮次轨迹 (新→旧), 前端"最近处理记录"用
    pub fn trace_recent(&self, limit: usize) -> Result<Vec<MsgTrace>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, chat_title, preview, outcome, reason, latency_ms, created_at, target \
                 FROM msg_trace ORDER BY id DESC LIMIT ?1",
            )
            .map_err(|e| format!("查询 msg_trace 失败: {}", e))?;
            let rows = stmt
                .query_map(params![limit as i64], |row| {
                    Ok(MsgTrace {
                        id: row.get(0)?,
                        chat_title: row.get(1)?,
                        preview: row.get(2)?,
                        outcome: row.get(3)?,
                        reason: row.get(4)?,
                        latency_ms: row.get(5)?,
                        created_at: row.get(6)?,
                        target: row.get(7)?,
                    })
                })
            .map_err(|e| format!("读取 msg_trace 失败: {}", e))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("解析 msg_trace 行失败: {}", e))?);
        }
        Ok(out)
    }

    /// 9/20: 轨迹表保留裁剪 (与 history 同款双闸, 避免无限增长)
    pub fn prune_trace(&self, keep_days: i64, keep_rows: i64) -> Result<usize, String> {
        let conn = self.connect()?;
        let mut removed = 0usize;
        if keep_rows > 0 {
            removed += conn
                .execute(
                    "DELETE FROM msg_trace WHERE id <= (SELECT MAX(id) - ?1 FROM msg_trace)",
                    params![keep_rows],
                )
                .map_err(|e| format!("裁剪 msg_trace 行失败: {}", e))?;
        }
        if keep_days > 0 {
            let cutoff = (chrono::Utc::now() - chrono::Duration::days(keep_days)).to_rfc3339();
            removed += conn
                .execute(
                    "DELETE FROM msg_trace WHERE created_at < ?1",
                    params![cutoff],
                )
                .map_err(|e| format!("裁剪 msg_trace 时间失败: {}", e))?;
        }
        Ok(removed)
    }

    /// 12-04 盘查 P1-6 修复 (老板令): 哨兵 source 键 = `{前缀}::{线}::{会话名}`。
    ///   旧键 `{前缀}::{会话名}` 无维度 → 双线同名人共用一行互相覆盖 (个微张三的
    ///   last_reply 被企微张三挤掉 → 死循环防线/TextDiffer 失效), 且 INSERT 不写
    ///   target 列靠表默认值落 'weixin' → 企微线自己发的气泡被互聊指纹当成
    ///   "另一线的回复" (自熔断隐患)。写侧全在 PROCESS_LOCK 轮内, round_target() 可靠。
    fn sentinel_key(prefix: &str, chat_title: &str) -> String {
        format!("{}::{}::{}", prefix, crate::target::round_target().key(), chat_title)
    }

    /// 12-04 P1-6: 读侧候选键 (新键优先)。个微线兼容迁移前旧键一次 (历史数据全标
    ///   weixin, 归个微读是对的); 企微线**绝不回退旧键** —— 旧行实际都来自个微线,
    ///   回退等于把刚修掉的跨线串扰重新引进来。
    fn sentinel_key_candidates(prefix: &str, chat_title: &str) -> Vec<String> {
        let line = crate::target::round_target().key();
        let mut v = vec![format!("{}::{}::{}", prefix, line, chat_title)];
        if line == "weixin" {
            v.push(format!("{}::{}", prefix, chat_title));
        }
        v
    }

    /// P11-B (老板 8/30 16:43 拍板 B): 存 OCR 文本快照 (供下次 TextDiffer 找新增行)
    /// 复用 history 表, 但 source 字段用 "ocr_snapshot_<chat>" 区分
    /// 一个 chat 只保留最新一条 (UPSERT 语义)
    /// v5.31 P0 F-3 修复: DELETE+INSERT 用事务包起来, 保证原子性 (中间 INSERT 失败不会丢历史)
    pub fn save_last_ocr(&self, chat_title: &str, ocr_text: &str) -> Result<(), String> {
        let mut conn = self.connect()?;
        let key = Self::sentinel_key("ocr_snapshot", chat_title);
        let line = crate::target::round_target().key();
        let tx = conn.transaction().map_err(|e| format!("开事务失败: {}", e))?;
        tx.execute(
            "DELETE FROM history WHERE source = ?1 OR source = ?2",
            params![key, format!("ocr_snapshot::{}", chat_title)],
        ).map_err(|e| format!("清理旧 OCR 快照失败: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO history (user_msg, bot_reply, source, created_at, chat_title, target) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ocr_text, "", key, now, chat_title, line],
        ).map_err(|e| format!("保存 OCR 快照失败: {}", e))?;
        tx.commit().map_err(|e| format!("提交 OCR 快照事务失败: {}", e))?;
        Ok(())
    }

    /// P11-B: 取上次 OCR 文本快照
    pub fn load_last_ocr(&self, chat_title: &str) -> Result<Option<String>, String> {
        let conn = self.connect()?;
        for key in Self::sentinel_key_candidates("ocr_snapshot", chat_title) {
            let r = conn.query_row(
                "SELECT user_msg FROM history WHERE source = ?1 ORDER BY id DESC LIMIT 1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| format!("读 OCR 快照失败: {}", e))?;
            if r.is_some() {
                return Ok(r);
            }
        }
        Ok(None)
    }

    /// v5.17 (老板 8/31 18:10+ 拍板 B): 存 LLM 最近一次回复 (供 watcher OCR 比对剔除死循环)
    ///   runtime.log 18:08:28 实测: OCR 把 LLM 自己刚发的"您好,有什么可以帮您?"当对方消息,
    ///   即便 sample_bubble_color 修了也可能漏判, 这里再做最后一道防线
    ///   复用 history 表 + source = 'last_reply::<chat>' 区分
    /// v5.31 P0 F-3 修复: 事务化 DELETE+INSERT (save_last_ocr 同款)
    /// 12-04 P1-6 修复: 键加线 + 显式写 target (见 sentinel_key 注释)。
    pub fn save_last_reply(&self, chat_title: &str, reply: &str) -> Result<(), String> {
        if reply.trim().is_empty() {
            return Ok(()); // 空回复不存, 避免后续比对误命中
        }
        let mut conn = self.connect()?;
        let key = Self::sentinel_key("last_reply", chat_title);
        let line = crate::target::round_target().key();
        let tx = conn.transaction().map_err(|e| format!("开事务失败: {}", e))?;
        tx.execute(
            "DELETE FROM history WHERE source = ?1 OR source = ?2",
            params![key, format!("last_reply::{}", chat_title)],
        ).map_err(|e| format!("清理旧 LLM reply 快照失败: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO history (user_msg, bot_reply, source, created_at, chat_title, target) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![reply, reply, key, now, chat_title, line],
        ).map_err(|e| format!("保存 LLM reply 快照失败: {}", e))?;
        tx.commit().map_err(|e| format!("提交 LLM reply 快照事务失败: {}", e))?;
        Ok(())
    }

    /// v5.17: 取上次 LLM 回复 (watcher OCR 比对用)
    pub fn load_last_reply(&self, chat_title: &str) -> Result<Option<String>, String> {
        let conn = self.connect()?;
        for key in Self::sentinel_key_candidates("last_reply", chat_title) {
            let r = conn.query_row(
                "SELECT bot_reply FROM history WHERE source = ?1 ORDER BY id DESC LIMIT 1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| format!("读 LLM reply 快照失败: {}", e))?;
            if r.is_some() {
                return Ok(r);
            }
        }
        Ok(None)
    }

    /// v5.9.33 (真机 09:17 实锤, 排障地基补洞): **撤销**一条"写了但其实没发出去"的记录。
    ///
    ///   背景 (09:17 三次"会话已切走"拦截的铁证): pipeline 步骤7 在**生成回复时**就写了
    ///   `auto` 行 + `last_reply::<chat>` 快照, 而会话闸在**步骤9 发送前**才拦 ——
    ///   拦截轮里库里躺着 4 条 auto + 1 条 last_reply, 记的是**从未发出**的回复:
    ///     · `last_reply` 会被下一轮当"我方上次说过的话"参与死循环剔除 → 误剔客户真消息;
    ///     · `recent_bot_replies` 把它当"已说过"注入 prompt (防重复说法) → 凭空认为说过;
    ///     · "最近处理记录"/复盘对账时, 以为这条回复发出去了。
    ///   (watcher.rs 原注释声称"拦截不会把内容写进 history"与实现不符 — 此函数是那个断言的兑现。)
    ///
    ///   只删本轮那条 (按 chat + 内容 + source 精确定位, 且只删最近一条 id), 不碰历史其他行。
    pub fn rollback_unsent_reply(&self, chat_title: &str, reply: &str, user_msg: &str) -> Result<usize, String> {
        if reply.trim().is_empty() {
            return Ok(0);
        }
        let conn = self.connect()?;
        let mut removed = 0usize;
        // ① last_reply 快照 (仅当内容确实是这条未发出的回复时才删 —— 防误删真发过的)
        //   12-04 P1-6: 键与 save_last_reply 同步加线 (本函数在轮内调用, round_target 可靠);
        //   旧无维键一并清 (迁移窗口内旧键行可能还躺着本轮刚写的, 双键都试删)。
        let key_new = Self::sentinel_key("last_reply", chat_title);
        let key_old = format!("last_reply::{}", chat_title);
        let n1 = conn
            .execute(
                "DELETE FROM history WHERE id = (
                     SELECT id FROM history
                     WHERE (source = ?1 OR (source = ?2 AND target = 'weixin')) AND bot_reply = ?3
                     ORDER BY id DESC LIMIT 1
                 )",
                params![key_new, key_old, reply],
            )
            .map_err(|e| format!("撤销 last_reply 快照失败: {}", e))?;
        removed += n1;
        // ② auto 行 (本轮消息 ↔ 这条回复): 同样的精确匹配才算数
        //   12-04 P1-6: 补 target 过滤 —— 旧版连 chat_title 都不带, 双线同内容时
        //   可能删掉另一条线的真实记录。
        let n2 = conn
            .execute(
                "DELETE FROM history WHERE id = (
                     SELECT id FROM history WHERE source = 'auto' AND bot_reply = ?1 AND user_msg = ?2 \
                     AND target = ?3 ORDER BY id DESC LIMIT 1
                 )",
                params![reply, user_msg, crate::target::round_target().key()],
            )
            .map_err(|e| format!("撤销 auto 记录失败: {}", e))?;
        removed += n2;
        Ok(removed)
    }

    /// A27 (老板拍板 D6 逐气泡回环加固): 登记每一条已发送气泡 (拆条后每条单独存)
    ///   v5.17 单值 last_reply 只能防"整条一致", 拆条后 OCR 可能只读到第 2/3 条气泡,
    ///   跟整条 reply 比对不上 → 每条气泡单独登记, watcher 逐条比对
    ///   复用 history 表 + source = 'sent_bubble::<chat>' 区分, 每 chat 只保留最近 8 条
    /// 12-04 P1-6 修复: 键加线 + 显式写 target (见 sentinel_key 注释)。
    pub fn save_sent_bubble(&self, chat_title: &str, bubble: &str) -> Result<(), String> {
        if bubble.trim().is_empty() {
            return Ok(()); // 空气泡不存, 避免比对误命中
        }
        let mut conn = self.connect()?;
        let key = Self::sentinel_key("sent_bubble", chat_title);
        let line = crate::target::round_target().key();
        let tx = conn.transaction().map_err(|e| format!("开事务失败: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO history (user_msg, bot_reply, source, created_at, chat_title, target) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![bubble, bubble, key, now, chat_title, line],
        )
        .map_err(|e| format!("保存 sent bubble 失败: {}", e))?;
        // 只保留最近 8 条/会话 (拆条最多 3 条 + 余量, 8 条足够覆盖上一轮拆条的全部气泡)
        //   12-04 P1-6: 裁剪**只按新键** —— 旧无维键行归 weixin 侧候选继续读, 企微轮不得
        //   顺手删掉个微线的历史气泡登记 (8 条窗口跨线互挤正是原 bug 的一部分)。
        tx.execute(
            "DELETE FROM history WHERE source = ?1 AND id NOT IN (
                SELECT id FROM history WHERE source = ?1 ORDER BY id DESC LIMIT 8
            )",
            params![key],
        )
        .map_err(|e| format!("清理旧 sent bubble 失败: {}", e))?;
        tx.commit().map_err(|e| format!("提交 sent bubble 事务失败: {}", e))?;
        Ok(())
    }

    /// A27: 取该 chat 最近已发送气泡 (新→旧, 最多 8 条), watcher OCR 比对用
    pub fn load_recent_sent_bubbles(&self, chat_title: &str) -> Result<Vec<String>, String> {
        let conn = self.connect()?;
        let mut out = Vec::new();
        for key in Self::sentinel_key_candidates("sent_bubble", chat_title) {
            let mut stmt = conn
                .prepare("SELECT user_msg FROM history WHERE source = ?1 ORDER BY id DESC LIMIT 8")
                .map_err(|e| format!("prepare 失败: {}", e))?;
            let rows = stmt
                .query_map(params![key], |row| row.get::<_, String>(0))
                .map_err(|e| format!("读 sent bubble 失败: {}", e))?;
            for r in rows {
                out.push(r.map_err(|e| format!("row 解析失败: {}", e))?);
            }
            if !out.is_empty() {
                break; // 新键有数据就不看旧键
            }
        }
        Ok(out)
    }

    /// v5.38.6 (老板 9/10 目标① 防复读): 该 chat 最近 max_age_secs 内已发送气泡 (新→旧)。
    ///   created_at 是 chrono rfc3339 (UTC 带毫秒+T), SQLite 字符串时区比较不可靠 → Rust 侧解析过滤。
    pub fn load_recent_sent_bubbles_since(&self, chat_title: &str, max_age_secs: i64) -> Result<Vec<String>, String> {
        let conn = self.connect()?;
        let mut out = Vec::new();
        for key in Self::sentinel_key_candidates("sent_bubble", chat_title) {
            let mut stmt = conn
                .prepare("SELECT user_msg, created_at FROM history WHERE source = ?1 ORDER BY id DESC LIMIT 8")
                .map_err(|e| format!("prepare 失败: {}", e))?;
            let rows = stmt
                .query_map(params![key], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(|e| format!("读 sent bubble 失败: {}", e))?;
            let cutoff = chrono::Utc::now() - chrono::Duration::seconds(max_age_secs);
            for r in rows {
                let (msg, at) = r.map_err(|e| format!("row 解析失败: {}", e))?;
                let fresh = chrono::DateTime::parse_from_rfc3339(&at)
                    .map(|t| t.with_timezone(&chrono::Utc) >= cutoff)
                    .unwrap_or(false);
                if fresh {
                    out.push(msg);
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    /// v5.38.6 回声闸判据 (纯函数可单测): 拟发气泡与窗口内已发任一条完全相同 → 复读
    pub fn is_echo(recent: &[String], bubble: &str) -> bool {
        recent.iter().any(|s| s == bubble)
    }

    /// 老板 9/8 拍板 (收藏定位卡片 OCR 污染防线): 登记已发出的定位卡片
    ///   定位卡片发出后, 地址文本会留在聊天区 → 下轮 OCR 抓到 → AI 自己回自己
    ///   **独立 key sent_card::{chat}**, 不复用 sent_bubble (那个只留最近 8 条,
    ///   写卡片会挤掉真实气泡, 削弱 A27 原有防线)
    ///   每 chat 只保留最近 4 条 (只做"本会话发过卡片"的持久标记 + 文本比对余量)
    /// 9/11 发送功能移除后当前无调用方; 保留 API (历史数据兼容 + 防线 3 的写入对偶)
    /// 12-04 P1-6 修复: 键加线 + 显式写 target (与 sent_bubble 同款)。
    #[allow(dead_code)]
    pub fn save_sent_card(&self, chat_title: &str, text: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            return Ok(()); // 空文本不存, 避免比对误命中
        }
        let mut conn = self.connect()?;
        let key = Self::sentinel_key("sent_card", chat_title);
        let line = crate::target::round_target().key();
        let tx = conn.transaction().map_err(|e| format!("开事务失败: {}", e))?;
        let now = chrono::Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO history (user_msg, bot_reply, source, created_at, chat_title, target) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![text, text, key, now, chat_title, line],
        )
        .map_err(|e| format!("保存 sent card 失败: {}", e))?;
        tx.execute(
            "DELETE FROM history WHERE source = ?1 AND id NOT IN (
                SELECT id FROM history WHERE source = ?1 ORDER BY id DESC LIMIT 4
            )",
            params![key],
        )
        .map_err(|e| format!("清理旧 sent card 失败: {}", e))?;
        tx.commit().map_err(|e| format!("提交 sent card 事务失败: {}", e))?;
        Ok(())
    }

    /// 老板 9/8: 取该 chat 最近已发出的定位卡片文本 (新→旧, 最多 4 条)
    pub fn load_recent_sent_cards(&self, chat_title: &str) -> Result<Vec<String>, String> {
        let conn = self.connect()?;
        let mut out = Vec::new();
        for key in Self::sentinel_key_candidates("sent_card", chat_title) {
            let mut stmt = conn
                .prepare("SELECT user_msg FROM history WHERE source = ?1 ORDER BY id DESC LIMIT 4")
                .map_err(|e| format!("prepare 失败: {}", e))?;
            let rows = stmt
                .query_map(params![key], |row| row.get::<_, String>(0))
                .map_err(|e| format!("读 sent card 失败: {}", e))?;
            for r in rows {
                out.push(r.map_err(|e| format!("row 解析失败: {}", e))?);
            }
            if !out.is_empty() {
                break;
            }
        }
        Ok(out)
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

    /// v5.9.28 (老板 9/24 P1): **按会话隔离**的相似历史检索 —— 回复主链该用这一支。
    ///
    /// 两个必须同时成立的隔离(本函数把两件事一次做掉):
    ///
    /// ① **按会话隔离** (真机实锤): 原 `search_similar` 不认会话, 全库 LIKE。实测
    ///    query="报价单" 时 5/5 条全部来自「张女士」会话, 而调用方是「文件传输助手」——
    ///    AI 照着**别的客户**的往来记录当范文, 把 A 客户的商品名/价格/语气学给 B 客户。
    ///
    /// ② **排除哨兵行** (老板 9/24 问"它从哪里知道对方要听课？"的**真正答案**):
    ///    `sent_bubble::<chat>` / `last_reply::<chat>` / `sent_card::<chat>` 这几类行车
    ///    **不是客户消息**, 是我们自己为防复读(OCR 比对)写的内部记账 —— user_msg 里存的
    ///    是**我方发出的原话**。原检索不过滤它们, 于是 AI 把自己发的句子当成"对方说过的话"
    ///    再喂回给 LLM, 形成**自问自答的回声闭环**:
    ///      9/21 对方真说过一次"我下课了" → AI 回"你下课直接回来吃"
    ///      → watcher 把这句存进 sent_bubble::老婆 → 下一轮它被当"对方消息"命中"
    ///      → 教材里出现"听课/下课" → AI 越说越信, 最后变成每晚都"你刚下课？"
    ///    真机证据: query="好好听课" 命中 #1786 [sent_bubble::老婆]; query="都快十一点了"
    ///    命中 #1816/#1817 (last_reply/sent_bubble)。全库此类哨兵共 43 条。
    ///    导出 CSV 早就排除这几类了(见 export_csv), RAG 这一路当时漏了。
    ///
    /// ③ **人工确认闸** (老板 12-03 C6/C7/C8「学习库必须人工确认才能加进去」「纯人工闸,
    ///    先空池起步」): 只喂 `edited = 1` 的问答 —— 即商家在「消息处理记录」页**人工改答
    ///    确认过**的 (update_reply 置位)。12-03 真机事故: AI 把 500 条额度错答成"500 元
    ///    直接到账", 该错答若留在教材池, 下个客户问分销还会照错样学 —— auto 行未经人工
    ///    过目一律不进范文。代价 (老板已接受): 改闸即刻起范文池清空, 只靠 KB + 人设 +
    ///    STYLE_RULES 兜质量, 商家每改答一条才攒一条真范文。
    ///
    /// 隔离口径: `chat_title` 精确相等。空 chat_title (F1 迁移前的脏行) 一律不给 ——
    ///   与 `recent_bot_replies` 同一守卫, 空标题串会话是已修过的老坑。
    ///
    /// 命中不足时**不**回退到全库 (那正是污染源): 宁少给教材, 不给错教材。
    pub fn search_similar_in_chat(
        &self,
        chat_title: &str,
        query: &str,
        top_k: usize,
    ) -> Result<Vec<HistoryItem>, String> {
        if chat_title.trim().is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.connect()?;
        let keywords = extract_keywords(query);
        let mut items = Vec::new();

        // 哨兵/内部记录排除 (与我们自己导出一致口径)
        const SENTINEL_EXCL: &str = "source NOT LIKE 'ocr_snapshot::%' \
             AND source NOT LIKE 'last_reply::%' \
             AND source NOT LIKE 'sent_bubble::%' \
             AND source NOT LIKE 'sent_card::%'";
        // 12-03 C8 人工确认闸: 只有商家改答确认过 (edited=1, 见 update_reply) 的问答
        // 才能当范文。auto 行未经人工过目一律不进 RAG —— 错答自愈通道就此关闭。
        const HUMAN_GATE: &str = "edited = 1";
        // 12-04 P1-6 修复: RAG 范文加本线 target 过滤 —— 旧版只按 chat_title, 双线同名
        //   人的老板改答范文互相串 (个微张三改过的答案成企微张三的范文)。target 值是
        //   'weixin'/'wecom' 硬枚举 (非用户输入), 字符串内嵌避免打乱动态占位符编号。
        let line_sql = format!("target = '{}'", crate::target::round_target().key());

        if keywords.is_empty() {
            // 无关键词 → 本会话最近 top_k 条人工确认过的 (仍排除哨兵)
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT id, user_msg, bot_reply, source, created_at FROM history \
                     WHERE chat_title = ?1 AND {} AND {} AND {} ORDER BY id DESC LIMIT ?2",
                    SENTINEL_EXCL, HUMAN_GATE, line_sql
                ))
                .map_err(|e| format!("prepare 失败: {}", e))?;
            let rows = stmt
                .query_map(params![chat_title, top_k as i64], |row| {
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
            // (kw1 LIKE ?1 OR kw2 LIKE ?2 ...) AND chat_title = ?N AND 非哨兵 AND 人工确认
            let cond: Vec<String> = (0..keywords.len())
                .map(|i| format!("user_msg LIKE ?{}", i + 1))
                .collect();
            let chat_ph = keywords.len() + 1;
            let limit_ph = keywords.len() + 2;
            let sql = format!(
                "SELECT id, user_msg, bot_reply, source, created_at FROM history \
                 WHERE ({}) AND chat_title = ?{} AND {} AND {} AND {} ORDER BY id DESC LIMIT ?{}",
                cond.join(" OR "),
                chat_ph,
                SENTINEL_EXCL,
                HUMAN_GATE,
                line_sql,
                limit_ph
            );
            let like_patterns: Vec<String> =
                keywords.iter().map(|kw| format!("%{}%", kw)).collect();
            let mut params_vec: Vec<&dyn rusqlite::ToSql> = Vec::new();
            for p in &like_patterns {
                params_vec.push(p);
            }
            params_vec.push(&chat_title);
            let top_k_param: i64 = top_k as i64;
            params_vec.push(&top_k_param);
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| format!("prepare 失败: {}", e))?;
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
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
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

    /// P13-D (老板 8/30 22:21 拍板 B+D+G): 拿 chat 元信息 (历史条数 + 今日条数 + 上次回复时间)
    /// 给 LLM 拼 prompt 时作为上下文, 让 AI 知道"该客户已交互多少次, 是否老客户"
    /// 实现: history 表里 user_msg 存的是 OCR 文本快照, 不含 chat_title。
    ///   替代方案: 用 bot_reply LIKE '%<chat>%' (LLM 输出里 prefix 有时含 chat) 不靠谱;
    ///   实际方案: 用 source='ocr_snapshot::<chat>' 反查只能拿最近 1 条。
    ///   简化: 全表按 created_at desc 算 (因为本机器单 bot 单聊, 不存在跨客户干扰)
    ///   进一步简化: 用 history 表里 "非 ocr_snapshot_* 的条目" 总数当作 total_count,
    ///     今日条数用 created_at >= today 00:00 算。
    /// 12-04 跨天记忆修复 (实锤 bug): 本函数此前**忽略 chat_title** — 「这个客户的近况」
    ///   实为全库统计 (total_count 恒 ≥ 熟客阈值、"上次回对方"是全局时间), 熟客判定/
    ///   开场白抑制全部错位。现按 (chat_title, target) 过滤, 才是 P13-D 注释里的本意。
    pub fn get_metadata(&self, chat_title: &str) -> ChatMetadata {
        self.get_metadata_for(chat_title, crate::target::round_target().key())
    }

    /// 显式传线版本 (锁外调用方用; 锁内走 get_metadata 即可)
    pub fn get_metadata_for(&self, chat_title: &str, target: &str) -> ChatMetadata {
        let mut meta = ChatMetadata::default();
        let conn = match self.connect() {
            Ok(c) => c,
            Err(e) => {
                crate::runtime_log::warn(&format!("[history_store] get_metadata connect fail: {}", e));
                return meta;
            }
        };
        let internal_excl = "source NOT LIKE 'ocr_snapshot::%' \
                    AND source NOT LIKE 'last_reply::%' AND source NOT LIKE 'sent_bubble::%'";
        // 总条数 (排除 ocr_snapshot / last_reply / sent_bubble 内部防线数据 — 它们不是客户交互)
        // A27 注: last_reply 之前就被误计入, 这里一并修正
        let total: i64 = conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM history WHERE chat_title = ?1 AND target = ?2 AND {internal_excl}"
                ),
                params![chat_title, target],
                |row| row.get(0),
            )
            .unwrap_or(0);
        meta.total_count = total;
        // 今日条数
        let today_prefix = chrono::Utc::now().format("%Y-%m-%d").to_string();
        let today: i64 = conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM history WHERE chat_title = ?1 AND target = ?2 AND {internal_excl} \
                     AND created_at >= ?3"
                ),
                params![chat_title, target, format!("{}T00:00:00", today_prefix)],
                |row| row.get(0),
            )
            .unwrap_or(0);
        meta.today_count = today;
        // 上次回复时间 (该客户该线最近一条真实交互)
        let last: Option<String> = conn
            .query_row(
                &format!(
                    "SELECT created_at FROM history WHERE chat_title = ?1 AND target = ?2 AND {internal_excl} \
                     ORDER BY id DESC LIMIT 1"
                ),
                params![chat_title, target],
                |row| row.get(0),
            )
            .optional()
            .unwrap_or(None);
        meta.last_reply_at = last.unwrap_or_default();
        crate::runtime_log::info(&format!(
            "[history_store] get_metadata: chat='{}' target={} today={} total={} last='{}'",
            chat_title, target, meta.today_count, meta.total_count, meta.last_reply_at
        ));
        meta
    }

    // ── 12-04 跨天记忆 (memory.rs 用) ──

    /// 该会话自 since_id 之后的新轮数与最大 rowid。
    ///   轮 = source='auto' 的完整问答行 (主回复链每轮落一行, 含 user_msg+bot_reply)。
    ///   返回 (新轮数, 本批最大 id); 无新轮返回 (0, since_id)。
    pub fn memory_rounds_since(&self, chat_title: &str, target: &str, since_id: i64) -> (i64, i64) {
        let conn = match self.connect() {
            Ok(c) => c,
            Err(e) => {
                crate::runtime_log::warn(&format!("[memory] rounds_since 查询失败: {}", e));
                return (0, since_id);
            }
        };
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM history WHERE chat_title = ?1 AND target = ?2 AND source = 'auto' AND id > ?3",
                params![chat_title, target, since_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let max_id: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(id), ?3) FROM history WHERE chat_title = ?1 AND target = ?2 AND source = 'auto' AND id > ?3",
                params![chat_title, target, since_id],
                |row| row.get(0),
            )
            .unwrap_or(since_id);
        (count, max_id)
    }

    /// 该会话自 since_id 之后的对话原文 (从旧到新, 最多 limit 轮): (id, 客户消息, 我方回复)
    pub fn memory_rounds_text(
        &self,
        chat_title: &str,
        target: &str,
        since_id: i64,
        limit: usize,
    ) -> Result<Vec<(i64, String, String)>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, user_msg, bot_reply FROM history \
                 WHERE chat_title = ?1 AND target = ?2 AND source = 'auto' AND id > ?3 \
                 ORDER BY id ASC LIMIT ?4",
            )
            .map_err(|e| format!("memory_rounds_text 查询失败: {}", e))?;
        let rows = stmt
            .query_map(
                params![chat_title, target, since_id, limit as i64],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    ))
                },
            )
            .map_err(|e| format!("memory_rounds_text 读取失败: {}", e))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| format!("解析记忆轮失败: {}", e))?);
        }
        Ok(out)
    }

    /// 该会话最近一次我方回复时刻 (unix 秒) — 重逢判定用; 无记录返回 None。
    ///   created_at 是 RFC3339 (save 统一写入), 解析失败按无记录处理。
    pub fn last_bot_reply_unix(&self, chat_title: &str, target: &str) -> Option<i64> {
        let conn = self.connect().ok()?;
        let last: Option<String> = conn
            .query_row(
                "SELECT created_at FROM history \
                 WHERE chat_title = ?1 AND target = ?2 AND source = 'auto' AND bot_reply != '' \
                 ORDER BY id DESC LIMIT 1",
                params![chat_title, target],
                |row| row.get(0),
            )
            .optional()
            .unwrap_or(None);
        chrono::DateTime::parse_from_rfc3339(&last?)
            .ok()
            .map(|t| t.timestamp())
    }

    /// F1: 会话导出 CSV → data/exports/history_YYYYMMDD_HHMMSS.csv
    /// UTF-8 带 BOM (Excel 直接打开不乱码); 排除内部防线数据 (ocr_snapshot / last_reply /
    /// sent_bubble / sent_card 哨兵行, 它们不是客户交互), 返回导出文件绝对路径
    pub fn export_csv(&self) -> Result<String, String> {
        let dir = crate::screenshot::data_path("exports");
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建 exports 目录失败: {}", e))?;
        // 9/9: 文件名加毫秒 — 秒级时间戳下同秒两次导出 (含并行单测) 会同名互覆,
        //   实锤过测试竞态 (读到对方/半截文件), 生产上双击导出同样会踩
        // 9/10 补: 毫秒仍会撞 (9/10 单测实锤 left=2/right=1 — 两个并行测试同毫秒导出,
        //   一个读到了另一个的文件) → 再加进程内自增序号, 彻底消掉同名窗口
        static EXPORT_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let file_name = format!(
            "history_{}_{}.csv",
            chrono::Local::now().format("%Y%m%d_%H%M%S%3f"),
            EXPORT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let path = dir.join(file_name);

        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT user_msg, bot_reply, source, created_at, chat_title FROM history \
                 WHERE source NOT LIKE 'ocr_snapshot::%' AND source NOT LIKE 'last_reply::%' \
                   AND source NOT LIKE 'sent_bubble::%' AND source NOT LIKE 'sent_card::%' \
                 ORDER BY id ASC",
            )
            .map_err(|e| format!("准备导出查询失败: {}", e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })
            .map_err(|e| format!("导出查询失败: {}", e))?;

        let mut out = String::from("\u{FEFF}时间,联系人,客户消息,AI回复,来源\n");
        for r in rows {
            let (user_msg, bot_reply, source, created_at, chat_title) =
                r.map_err(|e| format!("导出行解析失败: {}", e))?;
            let time_fmt = chrono::DateTime::parse_from_rfc3339(&created_at)
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string()
                })
                .unwrap_or(created_at);
            out.push_str(&format!(
                "{},{},{},{},{}\n",
                csv_escape(&time_fmt),
                csv_escape(&chat_title),
                csv_escape(&user_msg),
                csv_escape(&bot_reply),
                csv_escape(&source),
            ));
        }
        std::fs::write(&path, out).map_err(|e| format!("写 CSV 失败: {}", e))?;
        // 9/28 审计: 导出即清理超期旧 CSV -- 导出件是**全量会话明文**, 旧版落盘后永久堆积无上限
        prune_old_exports(&dir);
        let abs = path.to_string_lossy().to_string();
        crate::runtime_log::info(&format!("[history_store] 导出会话 CSV: {}", abs));
        Ok(abs)
    }
}

/// 9/28 审计: 导出 CSV 保留期 90 天 (判据纯函数, 单测钉死)。
const EXPORT_RETENTION_SECS: u64 = 90 * 24 * 3600;
fn export_age_is_stale(age_secs: u64) -> bool {
    age_secs > EXPORT_RETENTION_SECS
}
/// 扫 exports/ 删 history_*.csv 超期件。best-effort: 任何失败静默, 绝不阻断导出本身。
fn prune_old_exports(dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("history_") || !name.ends_with(".csv") {
            continue;
        }
        let age = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| std::time::SystemTime::now().duration_since(t).ok())
            .map(|d| d.as_secs());
        if let Some(age) = age {
            if export_age_is_stale(age) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// v5.17 (老板 8/31 18:10+ 拍板 B): 全局 HISTORY 实例 (watcher OCR 比对用)
///   跟 main_loop.rs 启动时创建的 history 是同一个 db 路径, 复用 SQLite WAL 多连接安全
/// v5.8.8 (9/13 P0-2): 原为 `.expect("初始化 HISTORY 失败")` —— release panic="abort" 下
///   一个被独占/损坏的 history.db 就能让进程瞬间消失且无弹窗。改走永不 panic 的
///   `open_resilient`(主库→备用库→临时库→退化实例), 历史不可用不再等于机器人打不开。
pub static HISTORY: once_cell::sync::Lazy<HistoryStore> = once_cell::sync::Lazy::new(|| {
    HistoryStore::open_resilient(crate::screenshot::data_path("history.db"))
});

/// P13-D: 聊天会话元信息 (供 LLM 拼 prompt 用)
#[derive(Debug, Clone, Default)]
pub struct ChatMetadata {
    pub today_count: i64,
    pub total_count: i64,
    pub last_reply_at: String,
}

/// F1: CSV 字段转义 — 含逗号/引号/换行时加引号, 内部引号翻倍
fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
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
    #[test]
    fn export_retention_verdict_pinned() {
        // 9/28 审计: CSV 保留期判据钉死 -- 90 天整不删, 超一天才删
        assert!(!export_age_is_stale(EXPORT_RETENTION_SECS));
        assert!(!export_age_is_stale(EXPORT_RETENTION_SECS - 1));
        assert!(export_age_is_stale(EXPORT_RETENTION_SECS + 1));
        assert!(export_age_is_stale(86400 * 400));
    }

    use super::*;

    fn temp_db() -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("history_test_{}.db", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)));
        p
    }

    /// 12-03 C8: 测试用 —— 把整库标记为"人工确认过" (模拟商家逐条改答后的理想态),
    /// 让只验隔离/哨兵的旧测试不受人工闸影响。真实链路里 edited=1 只能来自 update_reply。
    fn mark_all_edited(path: &PathBuf) {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute("UPDATE history SET edited = 1", []).unwrap();
    }

    #[test]
    fn test_create_and_save() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("张女士", "你好", "您好!", "manual").unwrap();
        let count = s.count().unwrap();
        assert_eq!(count, 1);
        std::fs::remove_file(path).ok();
    }

    // 方案B (老板 9/22 拍板"上"): recent_bot_replies — 会话隔离 / 新→旧序 / n 上限 / 空标题守卫
    #[test]
    fn test_recent_bot_replies_scoped_and_ordered() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("张女士", "问1", "答1", "auto").unwrap();
        s.save("张女士", "问2", "答2", "auto").unwrap();
        s.save("张女士", "问3", "", "auto").unwrap(); // 空回复必须被过滤
        s.save("张女士", "问4", "答4", "auto").unwrap();
        s.save("王先生", "问X", "答X", "auto").unwrap(); // 别人的会话不能串进来
        let got: Vec<String> = s.recent_bot_replies("张女士", 3).unwrap().into_iter().map(|(t, _)| t).collect();
        assert_eq!(got, vec!["答4".to_string(), "答2".to_string(), "答1".to_string()]);
        let one: Vec<String> = s.recent_bot_replies("张女士", 1).unwrap().into_iter().map(|(t, _)| t).collect();
        assert_eq!(one, vec!["答4".to_string()]);
        // v5.9.24b: created_at 必须随行带回 (调用方据此拼时间标记)
        let with_ts = s.recent_bot_replies("张女士", 1).unwrap();
        assert!(!with_ts[0].1.is_empty(), "created_at 不得为空");
        assert!(s.recent_bot_replies("没人", 3).unwrap().is_empty());
        // 空 chat_title 守卫: 迁移前旧行 chat_title='' 不得串会话
        assert!(s.recent_bot_replies("", 3).unwrap().is_empty());
        std::fs::remove_file(path).ok();
    }

    // 11/29 极简版: 处理记录列表(空回复剔除/把握度带回) + 改答留档 edited=1 + 空答拒绝
    #[test]
    fn test_feed_entries_pair_and_update_reply() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save_with_meta("张女士", "问1", "答1", "auto", 0.82).unwrap();
        s.save_with_meta("张女士", "问2", "答2", "auto", 0.5).unwrap();
        s.save("张女士", "问3", "", "auto").unwrap(); // 空回复(未发出)不得进列表
        s.save("", "问4", "答4", "auto").unwrap(); // 无会话名也允许, chat 为空串
        let mut entries = s.feed_entries(10).unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|e| e.outcome == "ok"));
        assert!(!entries.iter().any(|e| e.q == "问3"), "空回复不出现");
        let e2 = entries.iter().find(|e| e.q == "问2").unwrap().clone();
        assert_eq!(e2.a, "答2");
        assert_eq!(e2.chat, "张女士");
        assert_eq!(e2.source, "auto");
        assert!((e2.confidence - 0.5).abs() < 1e-6, "把握度必须落库带回");
        assert!(!e2.edited);
        assert!(!e2.created_at.is_empty());
        assert_eq!(s.feed_entries(1).unwrap().len(), 1, "limit 生效");
        // 改答: 写入 + edited=1 (只留档, 不动已发出的消息)
        assert_eq!(s.update_reply(e2.id, "  改好的答2  ").unwrap(), 1);
        entries = s.feed_entries(10).unwrap();
        let row = entries.iter().find(|e| e.id == e2.id).unwrap();
        assert_eq!(row.a, "改好的答2", "应去掉首尾空白");
        assert!(row.edited, "改过必须标记 edited");
        // 空答拒绝 / 不存在的 id 不报错但 0 行
        assert!(s.update_reply(e2.id, "   ").is_err());
        assert_eq!(s.update_reply(999999, "x").unwrap(), 0);
        std::fs::remove_file(path).ok();
    }

    // 12-02 (老板实机报「消息处理记录混进哨兵行」): last_reply::/sent_bubble::/sent_card::
    //   三类哨兵行 bot_reply 非空, 曾逃过 feed_entries 的 bot_reply != '' 过滤, 在 trace
    //   配对失败后走补位分支被渲染成真问答。本测试钉死: 任何 source 含 "::" 的行
    //   绝不进 feed_entries / pending_entries。
    #[test]
    fn test_feed_entries_excludes_sentinel_rows() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        // 一条真问答 (低置信度, 正常应进 pending)
        s.save_with_meta("张女士", "问1", "答1", "auto", 0.5).unwrap();
        // 三类哨兵 (全部 bot_reply 非空, 且都不带对应 trace → 旧版会走补位漏进列表)
        s.save_last_reply("李女士", "哨兵-上次回复").unwrap();
        s.save_sent_bubble("王先生", "哨兵-气泡1").unwrap();
        s.save_sent_bubble("王先生", "哨兵-气泡2").unwrap();
        s.save_sent_card("赵小姐", "哨兵-卡片").unwrap();
        let entries = s.feed_entries(10).unwrap();
        assert_eq!(entries.len(), 1, "只留真问答, 哨兵行一条都不许进");
        assert!(entries.iter().all(|e| !e.source.contains("::")), "source 不得含 :: 哨兵前缀");
        assert_eq!(entries[0].q, "问1");
        // pending_entries 复用 feed_entries, 同样不得漏哨兵 (哨兵行 confidence=0.0 最易中招)
        let pending = s.pending_entries(10).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].q, "问1");
        assert!(pending.iter().all(|e| !e.source.contains("::")));
        std::fs::remove_file(path).ok();
    }

    // 11/29 极简版: trace 做骨架 —— 跳过/失败也出现, 成功轮按 会话+时间邻近 挂上问答
    #[test]
    fn test_feed_entries_trace_skeleton_and_pairing() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.trace_add("张女士", "问1预览", "ok", "", 1200).unwrap();
        s.save_with_meta("张女士", "问1", "答1", "auto", 0.9).unwrap();
        s.trace_add("李先生", "问2预览", "skipped", "群聊未启用", 5).unwrap();
        s.trace_add("王女士", "问3预览", "failed", "发送超时", 900).unwrap();
        let entries = s.feed_entries(10).unwrap();
        assert_eq!(entries.len(), 3, "三个轮次都要出现");
        let ok = entries.iter().find(|e| e.outcome == "ok").unwrap();
        assert_eq!(ok.q, "问1", "成功轮挂上 history 问答");
        assert_eq!(ok.a, "答1");
        assert!(ok.id > 0);
        let sk = entries.iter().find(|e| e.outcome == "skipped").unwrap();
        assert_eq!(sk.chat, "李先生");
        assert_eq!(sk.preview, "问2预览");
        assert_eq!(sk.reason, "群聊未启用");
        assert!(sk.a.is_empty());
        assert_eq!(sk.id, 0, "没落 history 的行 id=0");
        assert!(entries.iter().any(|e| e.outcome == "failed"));
        assert!(!entries.iter().any(|e| e.q == "问2" && e.outcome == "ok"), "跳过轮不冒充问答");
        std::fs::remove_file(path).ok();
    }

    // 11/29 (老板令): 一键汇总只挑"待确认" —— 模型临场生成的低置信度回答 (含老库无档行),
    //   知识库/关键词直答 (1.0) 和缓存复用 (0.9) 不进清单
    #[test]
    fn test_pending_entries_only_low_confidence() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save_with_meta("张女士", "知识库问", "知识库答", "auto", 1.0).unwrap();
        s.save_with_meta("张女士", "缓存问", "缓存答", "auto", 0.9).unwrap();
        s.save_with_meta("张女士", "模型问", "模型答", "auto", 0.8).unwrap();
        s.save_with_meta("张女士", "老库问", "老库答", "auto", 0.0).unwrap();
        s.save("张女士", "空答问", "", "auto").unwrap();
        let pending = s.pending_entries(20).unwrap();
        assert_eq!(pending.len(), 2, "只有 0.8 和 0.0 两行进待确认");
        assert!(pending.iter().any(|e| e.q == "模型问"));
        assert!(pending.iter().any(|e| e.q == "老库问"));
        assert!(!pending.iter().any(|e| e.q == "知识库问"));
        assert!(!pending.iter().any(|e| e.q == "缓存问"));
        assert!(!pending.iter().any(|e| e.q == "空答问"), "没回答的轮次不算待确认");
        std::fs::remove_file(path).ok();
    }

    // 11/29: 老库(无 confidence/edited)开库自动补列, 旧行按 0 / 未改 展示
    #[test]
    fn test_migrate_add_feed_cols() {
        let dir = std::env::temp_dir().join("waib_test_migrate_feed");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_old_feed.db");
        std::fs::remove_file(&path).ok();
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE history (id INTEGER PRIMARY KEY AUTOINCREMENT, user_msg TEXT NOT NULL,
                 bot_reply TEXT NOT NULL, source TEXT NOT NULL DEFAULT 'auto', created_at TEXT NOT NULL,
                 chat_title TEXT NOT NULL DEFAULT '');",
            )
            .unwrap();
            let now = chrono::Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO history (user_msg, bot_reply, source, created_at, chat_title) VALUES ('旧问', '旧答', 'auto', ?1, '旧会话')",
                [&now],
            )
            .unwrap();
        }
        let s = HistoryStore::new(path.clone()).unwrap();
        let entries = s.feed_entries(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].chat, "旧会话");
        assert_eq!(entries[0].confidence, 0.0);
        assert!(!entries[0].edited);
        // 补列后改答照常可用
        assert_eq!(s.update_reply(entries[0].id, "新答").unwrap(), 1);
        assert!(s.feed_entries(10).unwrap()[0].edited);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn prune_history_bounds_growth_and_keeps_newest() {
        // v5.8.9 根治回归: history 表原本**无限增长** (只有哨兵小表有上限),
        //   长期运行会撑满客户磁盘。这里验证保留策略真的把增长兜住, 且保留的是**最新**数据。
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        for i in 0..50 {
            s.save("张女士", &format!("问{}", i), &format!("答{}", i), "auto")
                .unwrap();
        }
        assert_eq!(s.count().unwrap(), 50);
        // 行数上限 10 → 删掉最旧的 40, 剩 10
        let (by_rows, by_days) = s.prune_history(0, 10).unwrap();
        assert_eq!(by_rows, 40, "应按行数上限删掉 40 行");
        assert_eq!(by_days, 0, "keep_days=0 表示不做时间裁剪");
        assert_eq!(s.count().unwrap(), 10, "裁剪后应剩 10 行");
        // 保留的必须是最新的 10 条 (id 单调 → 最新 = 后写入的)
        let recent = s.recent(50).unwrap();
        let msgs: Vec<String> = recent.iter().map(|r| r.user_msg.clone()).collect();
        assert!(msgs.iter().any(|m| m == "问49"), "最新的那一条必须还在: {:?}", msgs);
        assert!(!msgs.iter().any(|m| m == "问0"), "最旧的那条应已被裁剪");
        // 上限大于总行数 → 不动
        let (r2, _) = s.prune_history(0, 1000).unwrap();
        assert_eq!(r2, 0, "上限大于行数时不应删除任何行");
        assert_eq!(s.count().unwrap(), 10);
        // 两个都设 0 = 完全不裁 (用户可显式关闭)
        let (r3, d3) = s.prune_history(0, 0).unwrap();
        assert_eq!((r3, d3), (0, 0), "都设 0 时必须一行都不删");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_search_similar_by_keyword() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("测试会话", "你们的发货时间", "3天内发货", "manual").unwrap();
        s.save("测试会话", "价格多少", "99元", "auto").unwrap();
        let r = s.search_similar("发货", 5).unwrap();
        assert!(!r.is_empty());
        assert!(r[0].user_msg.contains("发货"));
        std::fs::remove_file(path).ok();
    }

    // v5.9.28 (老板 9/24 P1): 会话隔离检索 —— 教材不许跨会话串味。
    //   复刻真机事故: query="报价单" 在「文件传输助手」里检索到 5/5 条全是「张女士」的往来。
    #[test]
    fn test_search_similar_in_chat_isolates_sessions() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        // 张女士会话: 大量报价单往来
        for i in 0..5 {
            s.save("张女士", &format!("把报价单发我{}", i), &format!("行 这就发您{}", i), "auto")
                .unwrap();
        }
        // 文件传输助手: 完全没提过报价单
        s.save("文件传输助手", "小程序", "您是想看新上的课还是查进度", "auto").unwrap();
        // 12-03 C8 人工闸: 本测试验会话隔离, 范文必须先过人工确认 (edited=1) 才可见
        mark_all_edited(&path);

        // 旧接口(全库): 会捞到别的会话 —— 这就是污染, 保留旧行为但主链不再用
        let cross = s.search_similar("报价单", 5).unwrap();
        assert!(
            cross.iter().any(|r| r.user_msg.contains("把报价单发我")),
            "旧接口本就会跨会话(用于反向证明隔离生效)"
        );

        // 新接口: 本会话没提过报价单 → 必须一条都不给 (宁少给不错给)
        let scoped = s.search_similar_in_chat("文件传输助手", "报价单", 5).unwrap();
        assert!(
            scoped.is_empty(),
            "本会话没提过的话题, 绝不能拿别会话的当教材; 实际拿到 {:?}",
            scoped.iter().map(|r| r.user_msg.clone()).collect::<Vec<_>>()
        );

        // 本会话真提过 → 只回本会话的
        let own = s.search_similar_in_chat("张女士", "报价单", 5).unwrap();
        assert_eq!(own.len(), 5, "本会话有 5 条, 应全部拿到");
        assert!(
            own.iter().all(|r| r.user_msg.contains("把报价单发我")),
            "隔离后必须全部来自张女士会话 (她的问句带编号)"
        );

        // 无关键词分支同样要隔离: 空会话 vs 有内容的会话
        let empty_chat = s.search_similar_in_chat("查无此会话", "", 5).unwrap();
        assert!(empty_chat.is_empty(), "无关键词也不许回退全库");

        // 空 chat_title (F1 迁移前脏行) 一律不给 — 与 recent_bot_replies 同守卫
        assert!(
            s.search_similar_in_chat("", "报价单", 5).unwrap().is_empty(),
            "空 chat_title 必须回空 (否则串会话)"
        );
        assert!(
            s.search_similar_in_chat("   ", "报价单", 5).unwrap().is_empty(),
            "空白 chat_title 也必须回空"
        );

        std::fs::remove_file(path).ok();
    }

    // v5.9.28 (老板 9/24「它从哪里知道对方要听课？」的根因回归):
    //   哨兵行 (sent_bubble::/last_reply::/sent_card::) 里 user_msg 存的是**我方发出的原话**,
    //   不是客户消息。若被 RAG 当"对方说过的话"喂回 LLM, 就形成自问自答回声闭环:
    //   对方偶然说一次"我下课了" → AI 回复被记进 sent_bubble → 下轮当教材命中 → 越说越信。
    //   真机证据: query="好好听课" 命中 #1786 [sent_bubble::老婆]。
    #[test]
    fn test_search_similar_in_chat_excludes_sentinels() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        // 真实一来一往: 对方问, 我方答
        s.save("老婆", "周末想去看电影", "行 那我订票", "auto").unwrap();
        // 哨兵行: 我方发出的原话被记账 (user_msg 里也是我方的话)
        s.save_last_reply("老婆", "行 那我订票").unwrap();
        s.save_sent_bubble("老婆", "行 那我订票").unwrap();
        // 12-03 C8 人工闸: 本测试验哨兵排除, 全部行过人工确认, 隔离出哨兵这一变量
        mark_all_edited(&path);

        // 哨兵行确实进了库 (否则这条测试没意义)
        let all = s.search_similar("行 那我订票", 10).unwrap();
        assert!(
            all.iter().any(|r| r.source.starts_with("sent_bubble::") || r.source.starts_with("last_reply::")),
            "哨兵行应当已写入(用于证明下面真的被排除)"
        );

        // 新接口: 必须只回真实那一轮, 哨兵行一条都不许出现。
        //   注意检索只 LIKE 匹配 user_msg —— 真实行的 user_msg 是**客户问句**, 哨兵行的
        //   user_msg 是**我方回复**, 所以用"看电影"(只在客户问句里)当 query 才能命中真实行。
        let got = s.search_similar_in_chat("老婆", "看电影", 10).unwrap();
        assert!(
            got.iter().all(|r| !r.source.starts_with("sent_bubble::")
                && !r.source.starts_with("last_reply::")
                && !r.source.starts_with("sent_card::")
                && !r.source.starts_with("ocr_snapshot::")),
            "RAG 教材里绝不许出现内部哨兵行(否则 AI 会把自己的话学成客户的话); 实际: {:?}",
            got.iter().map(|r| (r.source.clone(), r.user_msg.clone())).collect::<Vec<_>>()
        );
        assert!(
            got.iter().any(|r| r.user_msg == "周末想去看电影"),
            "真实那一轮必须还在"
        );

        // 关键回归: 拿**我方回复原话**当 query (真机事故形态 query="好好听课") ——
        //   旧接口会命中哨兵行; 新接口必须一条都不给 (本会话真实行里没这句)
        let boiler = s.search_similar_in_chat("老婆", "行 那我订票", 10).unwrap();
        assert!(
            boiler.is_empty(),
            "哨兵原文当 query 时不许回吐任何行(这正是「听课」越说越信的机制); 实际: {:?}",
            boiler.iter().map(|r| (r.source.clone(), r.user_msg.clone())).collect::<Vec<_>>()
        );

        // 无关键词分支也要排哨兵
        let got2 = s.search_similar_in_chat("老婆", "", 10).unwrap();
        assert!(
            got2.iter().all(|r| !r.source.starts_with("sent_bubble::") && !r.source.starts_with("last_reply::")),
            "无关键词分支同样不许带哨兵行"
        );

        std::fs::remove_file(path).ok();
    }

    // 12-03 (老板 C6/C7/C8「学习库必须人工确认才能加进去」「纯人工闸, 先空池起步」):
    //   RAG 范文只认 edited=1 (商家在消息处理记录页人工改答确认过)。
    //   真机事故: AI 把"500 条额度"错答成"500 元直接到账", auto 行无闸直通教材 →
    //   错答被下个客户问分销时照抄, 形成错误自愈闭环。本测试锁死这道闸。
    #[test]
    fn test_search_similar_in_chat_human_gate() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        // 两条同话题问答: 一条纯 auto (未经人工), 一条商家改答过 (edited=1)
        s.save("李晶", "你们这个能做分销吗", "AI 错答: 返 500 元直接到账", "auto")
            .unwrap();
        s.save("李晶", "分销怎么弄", "推荐好友双方各得 500 条额度", "auto")
            .unwrap();
        s.update_reply(2, "推荐好友双方各得 500 条额度, 有效期 1 个月").unwrap();

        // 有关键词分支: 只回人工确认那条, auto 错答一条不许进教材
        let got = s.search_similar_in_chat("李晶", "分销", 10).unwrap();
        assert_eq!(
            got.len(), 1,
            "只有 edited=1 的行可当范文; 实际 {:?}",
            got.iter().map(|r| (&r.user_msg, &r.bot_reply)).collect::<Vec<_>>()
        );
        assert_eq!(got[0].id, 2, "必须是人工改答确认过的那条");
        assert!(
            !got.iter().any(|r| r.bot_reply.contains("直接到账")),
            "未经人工确认的错答绝不能再出现在教材里"
        );

        // 无关键词分支同样过闸: 库里 2 行只认 1 行
        let recent = s.search_similar_in_chat("李晶", "", 10).unwrap();
        assert_eq!(recent.len(), 1, "无关键词分支也必须只回人工确认行");
        assert_eq!(recent[0].id, 2);

        // 全部未确认 → 教材池为空 (老板接受的"空池起步"态), 绝不回退全库
        s.save("赵六", "价格多少", "68 一个月", "auto").unwrap();
        assert!(
            s.search_similar_in_chat("赵六", "价格", 10).unwrap().is_empty(),
            "纯 auto 会话必须回空池 (宁缺毋滥)"
        );

        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_search_recent() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("测试会话", "a", "A", "manual").unwrap();
        s.save("测试会话", "b", "B", "manual").unwrap();
        s.save("测试会话", "c", "C", "manual").unwrap();
        let r = s.recent(2).unwrap();
        assert_eq!(r.len(), 2);
        // DESC 排序, 最新的是 "c"
        assert_eq!(r[0].user_msg, "c");
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_extract_keywords() {
        // 长度 2-12 区间 (提取内部用 HashSet, 顺序不保证 → 排序后比较)
        let mut got = extract_keywords("你好,世界");
        got.sort();
        assert_eq!(got, vec!["世界".to_string(), "你好".to_string()]);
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
        s.save("测试会话", "a", "A", "manual").unwrap();
        assert_eq!(s.count().unwrap(), 1);
        s.clear().unwrap();
        assert_eq!(s.count().unwrap(), 0);
        std::fs::remove_file(path).ok();
    }

    // 9/20 排障地基: 轮次轨迹表 (成功/跳过/失败三种都落库, 读回来新→旧)
    #[test]
    fn test_trace_add_and_recent() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.trace_add("张女士", "在吗", "ok", "已回复", 0).unwrap();
        s.trace_add("", "", "skipped", "在黑名单, 跳过", 0).unwrap();
        s.trace_add("", "", "failed", "微信未运行", 0).unwrap();
        let rows = s.trace_recent(10).unwrap();
        assert_eq!(rows.len(), 3, "三条都应落库");
        // 新→旧
        assert_eq!(rows[0].outcome, "failed");
        assert_eq!(rows[2].outcome, "ok");
        assert_eq!(rows[2].chat_title, "张女士");
        assert_eq!(rows[1].reason, "在黑名单, 跳过");
        std::fs::remove_file(path).ok();
    }

    // 9/20: 轨迹表裁剪 (只留最近 N 行) + 长文本截断不炸
    #[test]
    fn test_trace_prune_and_truncate() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        for i in 0..15 {
            s.trace_add("会话", &format!("消息{}", i), "ok", "已回复", 0).unwrap();
        }
        let removed = s.prune_trace(0, 10).unwrap();
        assert_eq!(removed, 5, "15 条保留 10 条 → 删 5");
        assert_eq!(s.trace_recent(100).unwrap().len(), 10);
        // 超长字段截断 (不 panic, 落库成功)
        let long = "很".repeat(500);
        s.trace_add(&long, &long, "ok", &long, 0).unwrap();
        let r = s.trace_recent(1).unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].chat_title.chars().count() <= 60);
        assert!(r[0].reason.chars().count() <= 200);
        std::fs::remove_file(path).ok();
    }

    // v5.33 (老板 9/1 10:34+ 拍 C): F-3 事务原子性测试
    //   save_last_ocr / save_last_reply 用 conn.transaction(), 中间失败应回滚
    #[test]
    fn test_save_last_ocr_idempotent_overwrite() {
        let dir = std::env::temp_dir().join("waib_test_ocr");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_ocr.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save_last_ocr("张女士", "在吗？").unwrap();
        s.save_last_ocr("张女士", "在吗? 几点?").unwrap();
        let loaded = s.load_last_ocr("张女士").unwrap().unwrap();
        assert_eq!(loaded, "在吗? 几点?", "应覆盖为最新 OCR");
        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    #[test]
    fn test_save_last_reply_empty_skips() {
        let dir = std::env::temp_dir().join("waib_test_reply");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_reply.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save_last_reply("张三", "您好").unwrap();
        s.save_last_reply("张三", "").unwrap();  // 空回复不存, 避免误命中
        s.save_last_reply("张三", "  ").unwrap(); // 纯空白也不存
        let loaded = s.load_last_reply("张三").unwrap().unwrap();
        assert_eq!(loaded, "您好", "空/空白 reply 不应覆盖已有");
        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    /// v5.9.33 (真机 09:17 实锤): 会话闸拦下的回复**从未发出**, 库里那条记录必须能撤销 ——
    ///   不撤销的话, last_reply 会让下一轮把客户真消息误判成"我方说过的话"剔掉 (永久漏回)。
    #[test]
    fn test_rollback_unsent_reply_removes_only_that_reply() {
        let dir = std::env::temp_dir().join("waib_test_rollback");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_rollback.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();

        // 真发过的一轮 (不该被撤)
        s.save("张女士", "在吗", "在的哈", "auto").unwrap();
        s.save_last_reply("张女士", "在的哈").unwrap();

        // 被拦截的一轮 (pipeline 已落库, 发送前被会话闸拦下)
        s.save("张文宇", "你这边大概需要多少资金", "啥资金 咱说的是软件那块不？", "auto").unwrap();
        s.save_last_reply("张文宇", "啥资金 咱说的是软件那块不？").unwrap();

        let n = s
            .rollback_unsent_reply("张文宇", "啥资金 咱说的是软件那块不？", "你这边大概需要多少资金")
            .unwrap();
        assert_eq!(n, 2, "last_reply + auto 各一行都该撤掉");

        // 本轮这条已消失
        assert!(s.load_last_reply("张文宇").unwrap().is_none(), "未发出的 last_reply 必须清掉");
        // 别人真发过的记录纹丝不动
        assert_eq!(s.load_last_reply("张女士").unwrap().unwrap(), "在的哈", "不得误删已发出的记录");

        // 幂等: 再撤一次不报错也不再删
        let n2 = s
            .rollback_unsent_reply("张文宇", "啥资金 咱说的是软件那块不？", "你这边大概需要多少资金")
            .unwrap();
        assert_eq!(n2, 0, "重复撤销应为 0 (不误伤历史行)");

        // 内容对不上时不得删 (护栏: 只删确实是这条未发出回复的行)
        s.save("王某", "报价单发我", "行 这就发您", "auto").unwrap();
        s.save_last_reply("王某", "行 这就发您").unwrap();
        let n3 = s.rollback_unsent_reply("王某", "另一句完全不同的话", "报价单发我").unwrap();
        assert_eq!(n3, 0, "内容不匹配时一行都不许删");
        assert_eq!(s.load_last_reply("王某").unwrap().unwrap(), "行 这就发您");

        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    // v5.38.6 (老板 9/10 目标① 防复读): 时间窗回声闸 — 刚发的在窗内, 旧的/失败查询放行
    #[test]
    fn test_echo_gate_time_window() {
        let dir = std::env::temp_dir().join("waib_test_echo");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_echo.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save_sent_bubble("张女士", "在的 有啥事说哈").unwrap();
        // 5 分钟窗内: 刚发的命中 → 是复读
        let recent = s.load_recent_sent_bubbles_since("张女士", 300).unwrap();
        assert!(HistoryStore::is_echo(&recent, "在的 有啥事说哈"), "窗内应命中复读");
        // 1 秒窗: 等条目龄 >1s 后再查 → 时间过滤把它排除 (真实验证 created_at 过滤生效)
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let recent_1s = s.load_recent_sent_bubbles_since("张女士", 1).unwrap();
        assert!(!HistoryStore::is_echo(&recent_1s, "在的 有啥事说哈"), "条目龄超 1s 窗不应命中");
        // 别的 chat 隔离
        let other = s.load_recent_sent_bubbles_since("王先生", 300).unwrap();
        assert!(!HistoryStore::is_echo(&other, "在的 有啥事说哈"));
        // 纯函数: 空列表(查询失败兜底路径) 放行
        assert!(!HistoryStore::is_echo(&[], "任意"));
        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    // A27: 逐气泡登记 — 两条气泡都存进去, OCR 比对能逐条取回
    #[test]
    fn test_sent_bubbles_roundtrip() {        let dir = std::env::temp_dir().join("waib_test_bubble");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_bubble.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save_sent_bubble("张女士", "这个我给您确认一下").unwrap();
        s.save_sent_bubble("张女士", "稍后马上回您哈").unwrap();
        let bubbles = s.load_recent_sent_bubbles("张女士").unwrap();
        assert_eq!(bubbles.len(), 2, "bubbles={:?}", bubbles);
        // 新→旧排序
        assert_eq!(bubbles[0], "稍后马上回您哈");
        assert_eq!(bubbles[1], "这个我给您确认一下");
        // 空/空白气泡不存
        s.save_sent_bubble("张女士", "  ").unwrap();
        assert_eq!(s.load_recent_sent_bubbles("张女士").unwrap().len(), 2);
        // 会话隔离
        assert!(s.load_recent_sent_bubbles("王先生").unwrap().is_empty());
        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    // A27: 每 chat 只保留最近 8 条气泡
    #[test]
    fn test_sent_bubbles_keep_8() {
        let dir = std::env::temp_dir().join("waib_test_bubble8");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_bubble8.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        for i in 0..12 {
            s.save_sent_bubble("赵六", &format!("气泡{}", i)).unwrap();
        }
        let bubbles = s.load_recent_sent_bubbles("赵六").unwrap();
        assert_eq!(bubbles.len(), 8, "应只保留最近 8 条");
        assert_eq!(bubbles[0], "气泡11", "最新在前");
        assert_eq!(bubbles[7], "气泡4", "最老保留到第 5 条");
        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    // A27: sent_bubble / last_reply 内部数据不计入 get_metadata 客户交互统计
    #[test]
    fn test_metadata_excludes_internal_rows() {
        let dir = std::env::temp_dir().join("waib_test_meta");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_meta.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("张女士", "你好", "您好", "manual").unwrap();          // 真实交互 1 条
        s.save_last_reply("张女士", "内部防线数据").unwrap();
        s.save_sent_bubble("张女士", "内部气泡").unwrap();
        let meta = s.get_metadata("张女士");
        assert_eq!(meta.total_count, 1, "内部防线数据不应计入 total_count");
        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    // 12-04 跨天记忆: memory_rounds_since / memory_rounds_text / last_bot_reply_unix
    //   + get_metadata 按会话隔离 (修"这个客户的近况"实为全库统计的串味 bug)
    #[test]
    fn test_memory_rounds_and_metadata_per_chat() {
        let dir = std::env::temp_dir().join("waib_test_memory");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_memory.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save_for_target("weixin", "张三", "q1", "a1", "auto").unwrap();
        s.save_for_target("weixin", "张三", "q2", "a2", "auto").unwrap();
        // 别线同名联系人: 互不串 (12-04 双线隔离口径)
        s.save_for_target("wecom", "张三", "qw", "aw", "auto").unwrap();
        // 哨兵行: 不算轮
        s.save_for_target("weixin", "张三", "内部", "", "sent_bubble::weixin:张三").unwrap();

        let (count, max_id) = s.memory_rounds_since("张三", "weixin", 0);
        assert_eq!(count, 2, "个微线 2 轮 (哨兵行不计)");
        assert!(max_id > 0);
        let rounds = s.memory_rounds_text("张三", "weixin", 0, 40).unwrap();
        assert_eq!(rounds.len(), 2);
        assert_eq!(rounds[0].1, "q1", "从旧到新");
        assert_eq!(rounds[1].2, "a2");
        // 增量游标: 只拉首行之后
        let (count2, _) = s.memory_rounds_since("张三", "weixin", rounds[0].0);
        assert_eq!(count2, 1);
        // 别线隔离
        let (wc, _) = s.memory_rounds_since("张三", "wecom", 0);
        assert_eq!(wc, 1);
        // 最后回复时刻 (秒级 unix)
        let t = s.last_bot_reply_unix("张三", "weixin").expect("应有最后回复");
        assert!(t > 1_700_000_000, "unix 秒合理值: {}", t);
        assert!(s.last_bot_reply_unix("李四", "weixin").is_none(), "无记录返回 None");

        // get_metadata 按会话+线 (旧版全局统计 = 串味 bug)
        let m = s.get_metadata_for("张三", "weixin");
        assert_eq!(m.total_count, 2, "只算本会话本线");
        assert_eq!(m.today_count, 2);
        let m2 = s.get_metadata_for("李四", "weixin");
        assert_eq!(m2.total_count, 0, "别的会话不串进来");

        std::fs::remove_file(path).ok();
        std::fs::remove_dir(dir).ok();
    }

    // F1: 旧库 (无 chat_title 列) 打开时自动补列, 且旧数据 chat_title=''
    #[test]
    fn test_migrate_add_chat_title() {
        let dir = std::env::temp_dir().join("waib_test_migrate");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_old.db");
        std::fs::remove_file(&path).ok();
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE history (id INTEGER PRIMARY KEY AUTOINCREMENT, user_msg TEXT NOT NULL,
                 bot_reply TEXT NOT NULL, source TEXT NOT NULL DEFAULT 'auto', created_at TEXT NOT NULL)",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO history (user_msg, bot_reply, source, created_at) VALUES ('旧消息', '旧回复', 'auto', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        }
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("新客户", "新消息", "新回复", "auto").unwrap();
        assert_eq!(s.count().unwrap(), 2, "旧数据 + 新数据共存");
        let csv = s.export_csv().unwrap();
        let content = std::fs::read_to_string(&csv).unwrap();
        assert!(content.starts_with('\u{FEFF}'), "应带 UTF-8 BOM");
        assert!(content.contains("旧客户消息") == false && content.contains("新客户消息") == false, "列应为表头: 时间,联系人...");
        assert!(content.contains("时间,联系人,客户消息,AI回复,来源"));
        assert!(content.contains("新客户"), "新条目应带联系人");
        // 9/9 修正: 断言极性原本写反 — 语义应是"旧条目联系人为空但仍应导出",
        //   即 CSV 里必须出现旧条目内容 (含 旧消息); 原来却断言 !contains 必然失败
        assert!(content.contains("旧消息"), "旧条目联系人为空但仍应导出");
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(csv).ok();
        std::fs::remove_dir(dir).ok();
    }

    // F1: CSV 转义 — 含逗号/引号/换行的字段正确包裹
    #[test]
    fn test_csv_escape() {
        assert_eq!(csv_escape("普通"), "普通");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("说\"好\""), "\"说\"\"好\"\"\"");
        assert_eq!(csv_escape("行1\n行2"), "\"行1\n行2\"");
    }

    // F1: export_csv 排除内部防线哨兵行
    #[test]
    fn test_export_csv_excludes_sentinels() {
        let dir = std::env::temp_dir().join("waib_test_export");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("history_export.db");
        std::fs::remove_file(&path).ok();
        let s = HistoryStore::new(path.clone()).unwrap();
        s.save("张女士", "在吗", "在的", "auto").unwrap();
        s.save_last_reply("张女士", "在的").unwrap(); // 哨兵, 不导出
        let csv = s.export_csv().unwrap();
        let content = std::fs::read_to_string(&csv).unwrap();
        let data_rows = content.lines().count() - 1; // 减表头
        assert_eq!(data_rows, 1, "只应导出 1 条真实交互");
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(csv).ok();
        std::fs::remove_dir(dir).ok();
    }

    // ===== 12-01 双端: 历史/轨迹归属 target =====

    /// 老库补列 + 存量行默认 weixin (单端时代的记录必须仍归属个微, 不能变成"未知")。
    #[test]
    fn legacy_db_without_target_column_migrates_to_weixin() {
        let path = temp_db();
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE history (id INTEGER PRIMARY KEY AUTOINCREMENT, user_msg TEXT NOT NULL,
                    bot_reply TEXT NOT NULL, source TEXT NOT NULL DEFAULT 'auto', created_at TEXT NOT NULL);
                 INSERT INTO history (user_msg, bot_reply, source, created_at) VALUES ('旧问', '旧答', 'auto', '2026-01-01T00:00:00Z');
                 CREATE TABLE msg_trace (id INTEGER PRIMARY KEY AUTOINCREMENT, chat_title TEXT NOT NULL DEFAULT '',
                    preview TEXT NOT NULL DEFAULT '', outcome TEXT NOT NULL, reason TEXT NOT NULL DEFAULT '',
                    latency_ms INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL);",
            ).unwrap();
        }
        let s = HistoryStore::new(path.clone()).unwrap();
        let conn = s.connect().unwrap();
        let t: String = conn.query_row("SELECT target FROM history WHERE user_msg = '旧问'", [], |r| r.get(0)).unwrap();
        assert_eq!(t, "weixin", "存量行必须默认归个微");
        // 新写入走 round_target (未钉 = weixin)
        crate::target::clear_round_target();
        s.save("张女士", "问", "答", "auto").unwrap();
        let t2: String = conn.query_row("SELECT target FROM history ORDER BY id DESC LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(t2, "weixin");
        drop(conn);
        std::fs::remove_file(&path).ok();
    }

    /// 轮内钉企微 → history/trace 都记 wecom; 轮后自动回落 weixin。
    #[test]
    fn round_target_pins_history_and_trace_ownership() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        {
            let _g = crate::target::RoundTargetGuard::enter(crate::target::Target::WeCom);
            s.save("企微客户", "在吗", "在的", "auto").unwrap();
            s.trace_add("企微客户", "在吗", "ok", "已回复", 10).unwrap();
        }
        let traces = s.trace_recent(5).unwrap();
        assert_eq!(traces[0].target, "wecom");
        let feeds = s.feed_entries(5).unwrap();
        assert!(feeds.iter().any(|f| f.target == "wecom"), "处理记录要带企微归属");
        // 轮外 (清钉后) 再写 → weixin
        s.save("个微客户", "你好", "您好", "auto").unwrap();
        let conn = s.connect().unwrap();
        let t: String = conn.query_row(
            "SELECT target FROM history WHERE chat_title = '个微客户'", [], |r| r.get(0)).unwrap();
        assert_eq!(t, "weixin");
        drop(conn);
        std::fs::remove_file(&path).ok();
    }

    /// 显式 target 写入 (轮外调用方) + 处理记录配对不同线时绝不互挂。
    #[test]
    fn explicit_target_trace_never_pairs_with_other_line_history() {
        let path = temp_db();
        let s = HistoryStore::new(path.clone()).unwrap();
        crate::target::clear_round_target();
        // history 是个微的
        s.save("张女士", "个微的问题", "个微的回答", "auto").unwrap();
        // trace 却是企微的 (显式) —— 同会话名 + 同时间也不许配成一条
        s.trace_add_for_target("wecom", "张女士", "企微的问题", "ok", "已回复", 0).unwrap();
        let traces = s.trace_recent(3).unwrap();
        assert_eq!(traces[0].target, "wecom");
        let feeds = s.feed_entries(10).unwrap();
        let wecom_row = feeds.iter().find(|f| f.target == "wecom").expect("企微轨迹在");
        assert_eq!(wecom_row.q, "", "不得挂上个微的问答");
        let weixin_row = feeds.iter().find(|f| f.target == "weixin").expect("个微历史补位在");
        assert_eq!(weixin_row.q, "个微的问题");
        assert_eq!(weixin_row.a, "个微的回答");
        std::fs::remove_file(&path).ok();
    }
}
