// kb_embedding.rs - A40 词库坐标检索 (embedding)
//   老板 9/4 拍板: 双路并行取高分 (关键词 + embedding 都跑, 取较高分胜出)
//   老板 9/5 拍板: 服务端 embedding 从 text-embedding-v3 切 qwen3.7-text-embedding-flash
//     (更便宜: 0.063元/百万向量输入; 多语言 + AIRBench-zh +3%; 不再支持 1536 维, 上限 1024)
//   远程 DashScope qwen3.7-text-embedding-flash 通过老板 wechatbot-ai /api/embed 路由
//   索引: KB 条目 (id, source_ref, text) → embed → sqlite-vec (cosine top-k)
//   降级: 远程超时/失败 → 静默返回空 (上层 kb_matcher 走关键词路径)
//   老板钉死: 客户端零 key; 所有 key 在云端 wechatbot-ai .env
//
// 全模块无 panic: 网络/IO 错误一律吞错返空
use parking_lot::RwLock;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const EMBED_DIM: usize = 512;
const EMBED_TABLE: &str = "kb_embed_idx";  // 单表存所有 KB 来源的向量
const HTTP_TIMEOUT_MS: u64 = 3000;          // 单次远程 embed 超时 3s
const CACHE_FRESH_HOURS: i64 = 24 * 30;     // 30 天内同 text 复用向量 (避免反复算)
const COSINE_THRESHOLD: f64 = 0.70;         // A40 阈值: 老板拍板双路并行取高分
const TOP_K: usize = 5;                     // 取 top-5 候选

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmbedMatch {
    pub source_ref: String,  // "kb:123" / "suggest:45" / "pack:abc"
    pub text: String,        // 原 q + a 拼接文本 (debug 用)
    pub score: f64,          // cosine 相似度 0-1
    pub q: String,           // KB 原问题
    pub a: String,           // KB 原答案
}

static HTTP: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
/// v5.8.8 (9/13 审计 P2): 客户端构造失败不再 `.expect("reqwest build")`。
///   release 是 `panic = "abort"`, 一次 TLS 后端初始化失败就会让**整个进程瞬间消失**
///   (而且这条路径挂在回复链路上)。改成返回 None, 调用方按"向量检索不可用"静默降级
///   —— 本模块本来就有"无 Key / 服务端不可用 → 静默降级关键词路"的设计, 这里顺理成章。
fn http() -> Option<&'static reqwest::blocking::Client> {
    HTTP.get_or_init(|| {
        match crate::net::client_builder()
            .timeout(Duration::from_millis(HTTP_TIMEOUT_MS))
            .build()
        {
            Ok(c) => Some(c),
            Err(e) => {
                crate::runtime_log::err(&format!(
                    "[kb_embedding] HTTP 客户端构造失败 ({}) — 向量检索整体降级为关键词路",
                    e
                ));
                None
            }
        }
    })
    .as_ref()
}

/// 内存: (text, dimension) -> Vec<f32> 单次请求缓存 (老板多次问同一问, 不重复打云端)
static EMBED_CACHE: OnceLock<RwLock<std::collections::HashMap<String, Vec<f32>>>> = OnceLock::new();
fn embed_cache() -> &'static RwLock<std::collections::HashMap<String, Vec<f32>>> {
    EMBED_CACHE.get_or_init(|| RwLock::new(std::collections::HashMap::new()))
}

// ── 9/9 老板拍板: 修 kb_embed 429 刷屏 (云端 /api/embed 限流 30/min) ──
/// 全局节流: 两次远程 embed 请求最小间隔 2s (60/30 = 2s 安全间隔)
const MIN_REQ_INTERVAL_MS: u64 = 2000;
/// 429 冷却起点 60s, 每次连续 429 翻倍, 封顶 10 分钟
const BACKOFF_START_SECS: u64 = 60;
const BACKOFF_MAX_SECS: u64 = 600;

static LAST_REQ: OnceLock<RwLock<Option<Instant>>> = OnceLock::new();
fn last_req() -> &'static RwLock<Option<Instant>> {
    LAST_REQ.get_or_init(|| RwLock::new(None))
}
/// 429 后的全局冷却截止时刻; 冷却期内 embed_remote 直接降级关键词, 不打网络不刷日志
static BACKOFF_UNTIL: OnceLock<RwLock<Option<Instant>>> = OnceLock::new();
fn backoff_until() -> &'static RwLock<Option<Instant>> {
    BACKOFF_UNTIL.get_or_init(|| RwLock::new(None))
}
/// 连续 429 计数 (成功后归零); 用于只在新等级升级时 log 一次
static BACKOFF_LEVEL: OnceLock<std::sync::atomic::AtomicU32> = OnceLock::new();
fn backoff_level() -> &'static std::sync::atomic::AtomicU32 {
    BACKOFF_LEVEL.get_or_init(|| std::sync::atomic::AtomicU32::new(0))
}

/// 老板 wechatai endpoint (config.json ai.auth_url 同根域)
fn embed_url() -> String {
    // ai.endpoint 是 ai-proxy; auth 走 auth_url; embed 跟 ai 走
    if let Ok(s) = std::fs::read_to_string(crate::screenshot::data_path("config.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if let Some(ep) = v.get("ai").and_then(|a| a.get("endpoint")).and_then(|e| e.as_str()) {
                return format!("{}/api/embed", ep.trim_end_matches('/'));
            }
        }
    }
    // 默认走 base64 解码 (A38 加固)
    String::from_utf8_lossy(&base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL2FpLXByb3h5L2FwaS9lbWJlZA==",
    ).unwrap_or_default()).into_owned()
}

/// 远程调云端 /api/embed, 返回 [f32; EMBED_DIM]
/// A40: 失败/超时一律返 None (上层走关键词)
pub fn embed_remote(text: &str) -> Option<Vec<f32>> {
    if text.is_empty() || text.len() > 2048 {
        return None;
    }
    // 缓存 key
    let key = format!("{}|{}", text, EMBED_DIM);
    if let Some(v) = embed_cache().read().get(&key) {
        return Some(v.clone());
    }
    // 429 冷却期内: 直接降级关键词路径 (零网络请求, 不刷日志)
    if let Some(until) = *backoff_until().read() {
        if Instant::now() < until {
            return None;
        }
    }
    // 全局节流: 距上次请求不足 2s 就等待 (回填批量连发 37ms 的根治)
    {
        let mut last = last_req().write();
        if let Some(t) = *last {
            let elapsed = t.elapsed().as_millis() as u64;
            if elapsed < MIN_REQ_INTERVAL_MS {
                std::thread::sleep(Duration::from_millis(MIN_REQ_INTERVAL_MS - elapsed));
            }
        }
        *last = Some(Instant::now());
    }
    // A38: 拿 JWT 复用现有 ai 客户端鉴权
    let token = crate::auth::AUTH_CLIENT.ensure_token().ok()?;

    // 找 endpoint
    let url = embed_url();

    let body = serde_json::json!({
        "texts": [text],
        "dimension": EMBED_DIM,
    });

    // v5.8.8: http() 现在可能为 None (客户端构造失败) → 走既有的"不可用即降级"路径
    let resp = http()?.post(&url)
        .bearer_auth(&token)
        .json(&body)
        .send()
        .ok()?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        if status == 429 {
            // 9/9 修复: 429 指数退避 — 冷却期内全模块静默降级关键词, 只在等级升级时 log 一次
            let level = backoff_level().fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let secs = BACKOFF_START_SECS
                .saturating_mul(1u64 << (level - 1).min(20))
                .min(BACKOFF_MAX_SECS);
            let secs = if secs < BACKOFF_START_SECS { BACKOFF_START_SECS } else { secs };
            *backoff_until().write() = Some(Instant::now() + Duration::from_secs(secs));
            // 每个新等级只 log 一次 (等级 1,2,4,8...), 不再 37ms 连发刷屏
            if level == 1 || level.is_power_of_two() {
                crate::runtime_log::warn(&format!(
                    "[kb_embed] 429 限流, 冷却 {}s (第{}级), 期间降级关键词路径", secs, level
                ));
            }
        } else {
            crate::runtime_log::warn(&format!("[kb_embed] embed HTTP {}", status));
        }
        return None;
    }
    // 成功: 429 计数归零, 清冷却
    backoff_level().store(0, std::sync::atomic::Ordering::SeqCst);
    *backoff_until().write() = None;
    let parsed: serde_json::Value = resp.json().ok()?;
    // 老板 9/5 拍板: 记服务端返的 model 名 (qwen3.7-text-embedding-flash 等) — 排查「模型到底用对没」
    if let Some(model_name) = parsed.get("model").and_then(|m| m.as_str()) {
        crate::runtime_log::info(&format!("[kb_embed] upstream model={}", model_name));
    }
    let vectors = parsed.get("vectors")?.as_array()?;
    let first = vectors.first()?.as_array()?;
    if first.len() != EMBED_DIM {
        crate::runtime_log::warn(&format!("[kb_embed] dim mismatch: got {}", first.len()));
        return None;
    }
    let v: Vec<f32> = first.iter()
        .filter_map(|x| x.as_f64().map(|f| f as f32))
        .collect();
    if v.len() != EMBED_DIM {
        return None;
    }
    embed_cache().write().insert(key, v.clone());
    Some(v)
}

// ── v5.9.37 (老板 9/27 拍板 1+3): 批量嵌入 — 治"登录后等很久" ──
//   真机取证 (ECS nginx 日志 9/27): 客户登录本身 3 秒, 但登录后词库向量回填
//   每次只嵌 1 条, 108 次请求 × 2s 节流 + 多轮 429 冷却 (60s→120s→…) = 用户
//   感知"登录等了 11 分钟"。云端 /api/embed **本来就支持 32 条/批**
//   (MAX_EMBED_BATCH=32), 客户端一直没用。批量后 108 次 → 4 次, 分钟级→秒级。

/// 单批最大条数 (与服务端 MAX_EMBED_BATCH=32 对齐)
const BATCH_SIZE: usize = 32;

/// 批量远程嵌入: 一次 POST 多条, 返回与输入等长的向量数组 (失败位为 None)。
///   复用单条的鉴权/节流/429 冷却; 批内任一文本非法由服务端整批拒绝,
///   所以发送前先本地过滤 (空/超长), 保证送出去的都是合法的。
fn embed_remote_batch(texts: &[String]) -> Vec<Option<Vec<f32>>> {
    let n = texts.len();
    if n == 0 {
        return vec![];
    }
    let mut out: Vec<Option<Vec<f32>>> = vec![None; n];
    // 本地过滤非法文本 (防整批 400)
    let mut idxs: Vec<usize> = Vec::with_capacity(n);
    for (i, t) in texts.iter().enumerate() {
        if !t.is_empty() && t.len() <= 2048 {
            idxs.push(i);
        }
    }
    if idxs.is_empty() {
        return out;
    }
    // 缓存命中位直接填 (批内可能混着已嵌过的)
    let mut pending: Vec<usize> = Vec::with_capacity(idxs.len());
    for &i in &idxs {
        let key = format!("{}|{}", texts[i], EMBED_DIM);
        if let Some(v) = embed_cache().read().get(&key) {
            out[i] = Some(v.clone());
        } else {
            pending.push(i);
        }
    }
    if pending.is_empty() {
        return out;
    }
    // 429 冷却期内: 全批降级 (与单条同语义)
    if let Some(until) = *backoff_until().read() {
        if Instant::now() < until {
            return out;
        }
    }
    // 全局节流
    {
        let mut last = last_req().write();
        if let Some(t) = *last {
            let elapsed = t.elapsed().as_millis() as u64;
            if elapsed < MIN_REQ_INTERVAL_MS {
                std::thread::sleep(Duration::from_millis(MIN_REQ_INTERVAL_MS - elapsed));
            }
        }
        *last = Some(Instant::now());
    }
    let token = match crate::auth::AUTH_CLIENT.ensure_token() {
        Ok(t) => t,
        Err(_) => return out,
    };
    let url = embed_url();
    let payload_texts: Vec<&str> = pending.iter().map(|&i| texts[i].as_str()).collect();
    let body = serde_json::json!({
        "texts": payload_texts,
        "dimension": EMBED_DIM,
    });
    let resp = match http() {
        Some(c) => match c.post(&url).bearer_auth(&token).json(&body).send() {
            Ok(r) => r,
            Err(_) => return out,
        },
        None => return out,
    };
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        if status == 429 {
            let level = backoff_level().fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let secs = BACKOFF_START_SECS
                .saturating_mul(1u64 << (level - 1).min(20))
                .min(BACKOFF_MAX_SECS);
            let secs = if secs < BACKOFF_START_SECS { BACKOFF_START_SECS } else { secs };
            *backoff_until().write() = Some(Instant::now() + Duration::from_secs(secs));
            if level == 1 || level.is_power_of_two() {
                crate::runtime_log::warn(&format!(
                    "[kb_embed] 批量 429 限流, 冷却 {}s (第{}级)", secs, level
                ));
            }
        } else {
            crate::runtime_log::warn(&format!("[kb_embed] 批量 embed HTTP {}", status));
        }
        return out;
    }
    backoff_level().store(0, std::sync::atomic::Ordering::SeqCst);
    *backoff_until().write() = None;
    let parsed: serde_json::Value = match resp.json() {
        Ok(p) => p,
        Err(_) => return out,
    };
    let vectors = match parsed.get("vectors").and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return out,
    };
    if vectors.len() != pending.len() {
        crate::runtime_log::warn(&format!(
            "[kb_embed] 批量返回数不符: 发 {} 得 {}",
            pending.len(), vectors.len()
        ));
        return out;
    }
    for (k, jv) in vectors.iter().enumerate() {
        let i = pending[k];
        let arr = match jv.as_array() {
            Some(a) => a,
            None => continue,
        };
        if arr.len() != EMBED_DIM {
            continue;
        }
        let v: Vec<f32> = arr.iter()
            .filter_map(|x| x.as_f64().map(|f| f as f32))
            .collect();
        if v.len() != EMBED_DIM {
            continue;
        }
        let key = format!("{}|{}", texts[i], EMBED_DIM);
        embed_cache().write().insert(key, v.clone());
        out[i] = Some(v);
    }
    out
}

/// 进度回调签名: (done, total) — backfill 每批后调用一次, 前端显示同步进度
pub type BackfillProgress = Box<dyn Fn(usize, usize) + Send + Sync>;

/// v5.9.37 批量回填: 扫全部 KB 条目, 缺向量/文本变更的批量嵌好后一次落库。
///   返回 (需嵌条数, 实际新嵌成功数)。进度回调可选 (None = 静默)。
pub fn backfill_batch(progress: Option<&BackfillProgress>) -> (usize, usize) {
    let entries = crate::kb::kb_entries_snapshot();
    // 先筛出需要嵌入的 (文本没变的跳过 — 沿用 v5.6.1 判据, 但一次查询批量比对)
    // R2-P1-K2 (二轮审计 9/29): 元组带上 a (纯答案) — 旧版落库 a 列恒写 "" ,
    //   下游 kb_matcher 直接用 emb.a 渲染"参考回答"/额度撞墙 KB 直出, 全部拿到空答案。
    let mut todo: Vec<(String, String, String, String)> = Vec::new(); // (source_ref, q, a→text, a)
    {
        let conn = match open_conn() {
            Some(c) => c,
            None => return (0, 0),
        };
        for e in &entries {
            let text = if e.answer.is_empty() { e.question.clone() } else { format!("{}\n{}", e.question, e.answer) };
            // R3-P1-2 (9/29): 存量迁移 — 旧版(≤5.9.44)写入的行 a 列恒 "" 但 text 同为 "q\na",
            //   只比 text 则恒判 unchanged → 存量 KB 空答案永不愈合 (语义命中空参考/额度撞墙恒
            //   留言模式/冲突误报三症状保留)。判据补一条: 存的 a 空**且条目本身有答案** = 旧版
            //   漏写 → 视为需重嵌。e.answer 为空的条目不触发 (否则无答案行会每轮重嵌烧云端额度)。
            let answer_pending = !e.answer.is_empty();
            let unchanged: Result<bool, _> = conn.query_row(
                &format!("SELECT text, a FROM {EMBED_TABLE} WHERE source_ref = ?"),
                params![e.kb_source_ref],
                |r| {
                    let t: String = r.get(0)?;
                    let a: String = r.get(1)?;
                    Ok(t == text && !(answer_pending && a.is_empty()))
                },
            );
            if !matches!(unchanged, Ok(true)) {
                todo.push((e.kb_source_ref.clone(), e.question.clone(), text, e.answer.clone()));
            }
        }
    }
    let total = todo.len();
    if total == 0 {
        if let Some(cb) = progress { cb(0, 0); }
        return (0, 0);
    }
    let conn = match open_conn() {
        Some(c) => c,
        None => return (total, 0),
    };
    let mut done = 0usize;
    for chunk in todo.chunks(BATCH_SIZE) {
        let texts: Vec<String> = chunk.iter().map(|(_, _, t, _)| t.clone()).collect();
        let vecs = embed_remote_batch(&texts);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        for (k, (source_ref, q, text, a)) in chunk.iter().enumerate() {
            if let Some(v) = &vecs[k] {
                let blob: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
                let _ = conn.execute(
                    &format!(
                        "INSERT OR REPLACE INTO {EMBED_TABLE} (source_ref, text, q, a, vec, updated_at) VALUES (?, ?, ?, ?, ?, ?)"
                    ),
                    params![source_ref, text, q, a, blob, now],
                );
                done += 1;
            }
        }
        if let Some(cb) = progress {
            cb(done.min(total), total);
        }
    }
    crate::runtime_log::info(&format!(
        "[kb_embed] 批量回填完成: {}/{} (批大小 {})",
        done, total, BATCH_SIZE
    ));
    (total, done)
}

/// cosine 相似度
fn cosine_sim(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (x, y) in a.iter().zip(b.iter()) {
        let x = *x as f64;
        let y = *y as f64;
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom < 1e-9 { 0.0 } else { dot / denom }
}

/// 打开 kb 数据 sqlite, 在同库追加向量索引表 (老板用 sqlite + history_store 已在用)
fn open_conn() -> Option<Connection> {
    let path = crate::screenshot::data_path("history.db");
    Connection::open(&path).ok()
}

/// 确保向量索引表存在
pub fn ensure_table() {
    if let Some(conn) = open_conn() {
        let _ = conn.execute(
            &format!(
                "CREATE TABLE IF NOT EXISTS {EMBED_TABLE} (
                    source_ref TEXT PRIMARY KEY,
                    text TEXT NOT NULL,
                    q TEXT,
                    a TEXT,
                    vec BLOB NOT NULL,
                    updated_at INTEGER NOT NULL
                )"
            ),
            [],
        );
        let _ = conn.execute(
            &format!("CREATE INDEX IF NOT EXISTS idx_{EMBED_TABLE}_updated ON {EMBED_TABLE}(updated_at)"),
            [],
        );
    }
}

/// 写入/更新 KB 条目向量 (source_ref 是 KB 内唯一键, e.g. "kb:123")
pub fn upsert(source_ref: &str, q: &str, a: &str) {
    // q 与 a 拼接成单一文本做语义向量 (业界标准)
    let text = if a.is_empty() { q.to_string() } else { format!("{}\n{}", q, a) };
    if let Some(conn) = open_conn() {
        // v5.6.1 (9/7 实测): 启动 backfill 每次全量重嵌 → DashScope 429 刷屏 + 白烧额度。
        //   文本没变就跳过, 只嵌新增/变更条目。
        let unchanged: Result<bool, _> = conn.query_row(
            &format!("SELECT text FROM {EMBED_TABLE} WHERE source_ref = ?"),
            params![source_ref],
            |r| {
                let t: String = r.get(0)?;
                Ok(t == text)
            },
        );
        if matches!(unchanged, Ok(true)) {
            return;
        }
        let vec = match embed_remote(&text) {
            Some(v) => v,
            None => return,
        };
        let blob: Vec<u8> = vec.iter().flat_map(|f| f.to_le_bytes()).collect();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let _ = conn.execute(
            &format!(
                "INSERT OR REPLACE INTO {EMBED_TABLE} (source_ref, text, q, a, vec, updated_at) VALUES (?, ?, ?, ?, ?, ?)"
            ),
            params![source_ref, text, q, a, blob, now],
        );
    }
}

/// 删除 KB 条目向量 (删除时调用; v5.9.92 业务 KB 删除入口)
pub fn remove(source_ref: &str) {
    if let Some(conn) = open_conn() {
        let _ = conn.execute(
            &format!("DELETE FROM {EMBED_TABLE} WHERE source_ref = ?"),
            params![source_ref],
        );
    }
}

/// v5.9.92: 清指定套包的全部业务 KB 向量行 (套包切走/卸载时由 kb_pack 调用, 防跨包漏答)。
///   LIKE 'packbusiness:{industry}::%' 精确到行业前缀, 不误伤 pack: 行业话术向量。
pub fn purge_business_vectors(industry: &str) {
    if let Some(conn) = open_conn() {
        match conn.execute(
            &format!("DELETE FROM {EMBED_TABLE} WHERE source_ref LIKE ?"),
            params![format!("packbusiness:{}::%", industry)],
        ) {
            Ok(n) if n > 0 => crate::runtime_log::info(&format!(
                "[kb_embed] 业务KB向量已清: {} 行 (industry={})", n, industry
            )),
            _ => {}
        }
    }
}

/// 查询: 给定 query 文本, 返回 top-K cosine 相似候选 (含 q/a)
/// A40: query_text 与 KB 已索引条目比对, 老板拍板 cosine ≥ 0.70 才返回
pub fn search(query_text: &str) -> Vec<EmbedMatch> {
    let query_vec = match embed_remote(query_text) {
        Some(v) => v,
        None => return vec![],  // 远程失败 → 静默返空 (降级)
    };
    let conn = match open_conn() {
        Some(c) => c,
        None => return vec![],
    };
    // 老板拍板: 30 天内的条目才比 (旧数据让位新资料)
    let cutoff = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
        - CACHE_FRESH_HOURS * 3600;

    let mut stmt = match conn.prepare(
        &format!("SELECT source_ref, text, q, a, vec FROM {EMBED_TABLE} WHERE updated_at > ?")
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    let rows = match stmt.query_map(params![cutoff], |row| {
        let blob: Vec<u8> = row.get(4)?;
        let vec: Vec<f32> = blob.chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            vec,
        ))
    }) {
        Ok(r) => r,
        Err(_) => return vec![],
    };

    let mut scored: Vec<EmbedMatch> = rows
        .filter_map(|r| r.ok())
        .map(|(source_ref, text, q, a, vec)| EmbedMatch {
            source_ref: source_ref.clone(),
            text: text.clone(),
            score: cosine_sim(&query_vec, &vec),
            q: q.clone(),
            a: a.clone(),
        })
        .filter(|m| m.score >= COSINE_THRESHOLD)
        // v5.9.92: 业务 KB 隔层 — packbusiness:{industry}::* 的行仅当该套包**当前激活**才可见;
        //   否则切 A→B 后 A 的旧向量会作为"无主知识"漏进 B 的回答 (向量库是全量索引)
        .filter(|m| match m.source_ref.strip_prefix("packbusiness:") {
            Some(rest) => crate::kb_pack::active_industry()
                .map(|a| rest.starts_with(&format!("{}::", a)))
                .unwrap_or(false),
            None => true,
        })
        .collect();
    // 老板钉: 取 top-K
    scored.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(TOP_K);
    scored
}

/// 索引条目总数 (供前端状态显示)
pub fn count_indexed() -> i64 {
    if let Some(conn) = open_conn() {
        conn.query_row::<i64, _, _>(
            &format!("SELECT COUNT(*) FROM {EMBED_TABLE}"),
            [],
            |r| r.get(0),
        ).unwrap_or(0)
    } else { 0 }
}

/// 删除所有向量索引 (老板手工"重建索引"按钮用)
pub fn clear_all() {
    if let Some(conn) = open_conn() {
        let _ = conn.execute(&format!("DELETE FROM {EMBED_TABLE}"), []);
    }
}