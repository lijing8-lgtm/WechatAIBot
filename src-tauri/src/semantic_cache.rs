// A30-D12 (老板 9/3 拍板 D12): 语义缓存 — LLM 调用量 -30~50% 的主力
//
// 铁律 (PLAN-2026-09-03-A27-A31.md A30 节 + D12):
//   1. **只缓存商家核对盖过章的答案** — 写入资格 = 本轮 KB top 命中 stamped=true
//      (upload 事实卡/采纳建议) 且 score >= WRITE_MIN_SCORE 且 LLM 真实回复
//      (llm_fallback_mock / dead_loop / 空文本全部不落缓存)
//   2. 归一化问题 (去空白/标点 + 小写) 做 key — 同店 7 天内 "多少钱啊"/"多少钱 ？"
//      视为同一问题, 命中直返, 不再烧 token
//   3. 改价清缓存: 同 q 事实卡重新盖章 (confirm_card) 或素材删除 (discard_doc) →
//      按 kb_q / source_ref 定向清除派生缓存; TTL 7 天兜底
//   4. 缓存的是 LLM 改写后的自然回复 (含称呼风险极小: 微信短句回复常态不含称谓),
//      不是 KB 原文 — 与 A10 "KB 永不直出" 不冲突: 直出的是"商家核对过的答案",
//      源头仍是盖章卡, 且跳过的是同一问题的重复 LLM 改写 (确定性输出)
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// TTL 7 天 (PLAN A30: "7 天内已核对回复 → 直返")
pub const TTL_SECS: i64 = 7 * 86400;
/// 写入资格最低分 — 低于此分说明只是蹭词命中, 直返有答非所问风险
pub const WRITE_MIN_SCORE: f64 = 0.6;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CacheEntry {
    /// LLM 改写后的回复 (直返内容)
    answer: String,
    /// 产生它的 KB 条目 q — 改价重盖章时按它定向清
    kb_q: String,
    /// KB 条目 source_ref — 素材删除时按它清
    source_ref: String,
    /// 写入时间 (unix 秒)
    created_at: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct CacheFile {
    #[serde(default)]
    entries: HashMap<String, CacheEntry>,
}

static CACHE: Lazy<RwLock<CacheFile>> = Lazy::new(|| RwLock::new(CacheFile::default()));

fn cache_path() -> std::path::PathBuf {
    crate::screenshot::data_path("reply_cache.json")
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ============ 归一化 (纯函数, 可 probe) ============

/// 归一化问题 key: trim + 小写 + 去掉全部空白与标点 (ASCII + 中文)
///   "多少钱 ？" / "多少 钱?" / "多少钱" → 同一 key "多少钱"
///   字母数字/汉字保留; 归一后为空返回空串 (调用方拒用)
pub fn normalize_query(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .filter(|c| {
            c.is_alphanumeric()
                || matches!(c, '\u{4e00}'..='\u{9fff}')
        })
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
}

// ============ 读写 ============

/// 启动加载 (lib.rs setup 调用) — 过期条目直接丢弃
pub fn load() {
    let path = cache_path();
    match std::fs::read_to_string(&path) {
        Ok(s) => match serde_json::from_str::<CacheFile>(&s) {
            Ok(mut f) => {
                let now = now_unix();
                let before = f.entries.len();
                f.entries.retain(|_, e| now - e.created_at < TTL_SECS);
                let alive = f.entries.len();
                // P1-5 (12-04 双线隔离): 键格式 `chat_id\u{1}归一化问题` —
                //   旧键 `wechat:{name}\u{1}...` 归个微迁移为 `wechat:weixin:{name}\u{1}...`,
                //   新键已存在时旧条目直接丢弃 (新键是线化后的权威数据)。
                let legacy: Vec<String> = f
                    .entries
                    .keys()
                    .filter(|k| {
                        let cid = k.split('\u{1}').next().unwrap_or("");
                        crate::target::migrate_legacy_chat_id(cid).is_some()
                    })
                    .cloned()
                    .collect();
                let mut migrated = 0usize;
                for old_key in legacy {
                    let (cid, nq) = match old_key.split_once('\u{1}') {
                        Some(x) => x,
                        None => continue,
                    };
                    let new_key = match crate::target::migrate_legacy_chat_id(cid) {
                        Some(nc) => format!("{}\u{1}{}", nc, nq),
                        None => continue,
                    };
                    if let Some(e) = f.entries.remove(&old_key) {
                        if !f.entries.contains_key(&new_key) {
                            f.entries.insert(new_key, e);
                            migrated += 1;
                        }
                    }
                }
                crate::runtime_log::info(&format!(
                    "[semantic_cache] 加载 OK: {} 条 (过期清 {}){}",
                    alive,
                    before - alive,
                    if migrated > 0 { format!(" (旧键迁移归个微 {})", migrated) } else { String::new() }
                ));
                *CACHE.write() = f;
                // 迁移过键就立刻回写磁盘, 避免每次启动重复扫描
                if migrated > 0 {
                    if let Ok(json) = serde_json::to_string_pretty(&*CACHE.read()) {
                        let _ = crate::atomic_write::write_atomic(&path, json.as_bytes());
                    }
                }
            }
            Err(e) => crate::runtime_log::warn(&format!("[semantic_cache] 解析失败(忽略): {}", e)),
        },
        Err(_) => crate::runtime_log::info("[semantic_cache] 无缓存文件, 空启动"),
    }
}

fn save() {
    let g = CACHE.read();
    match serde_json::to_string_pretty(&*g) {
        Ok(json) => {
            // v5.8.8 (9/13 P2): 原子写 — 截断的缓存文件会让 load() 整份丢弃 (7 天答案全没)
            if let Err(e) = crate::atomic_write::write_atomic(&cache_path(), json.as_bytes()) {
                crate::runtime_log::warn(&format!("[semantic_cache] 写盘失败: {}", e));
            }
        }
        Err(e) => crate::runtime_log::warn(&format!("[semantic_cache] 序列化失败: {}", e)),
    }
}

/// 缓存 key = 会话身份 + 归一化问题 (用 \u{1} 分隔, 正常文本里不会出现该控制符)
///
/// v5.8.8 (9/13 P1-9 修复): 原 key 只有 `normalize_query(user_text)` —— **不含会话身份**。
///   缓存本身是全店共享的一份 reply_cache.json, 于是联系人 A 问"多少钱"产生的答案写进缓存后,
///   联系人 B 问同样的话就**直接命中直返**(零 token), 完全绕过 B 自己的人设/关系/上下文
///   (注释写"同店问过"暗示有范围, 实际是全局)。现把 chat_id 拼进 key, 会话之间不再互相取答案。
///   兼容性: 旧条目 key 没有会话前缀, 天然不再命中 —— 由 load() 的 7 天过期回收,
///   下面的 get 也会顺手把运行期遇到过的过期项摘掉。
fn cache_key(chat_id: &str, norm_query: &str) -> String {
    format!("{}\u{1}{}", chat_id, norm_query)
}

/// 查缓存 (pipeline 步骤 0.8 调用)
/// 返回 Some(answer) = **同一会话**在 7 天内问过归一化相同的问题且有盖章卡支撑 → 直返
pub fn get(chat_id: &str, user_text: &str) -> Option<String> {
    let nq = normalize_query(user_text);
    if nq.is_empty() {
        return None;
    }
    let key = cache_key(chat_id, &nq);
    let now = now_unix();
    {
        let g = CACHE.read();
        match g.entries.get(&key) {
            Some(e) if now - e.created_at < TTL_SECS => return Some(e.answer.clone()),
            None => return None,
            // 命中但已过期 → 落到下面顺手清掉
            _ => {}
        }
    }
    // v5.8.8: 旧实现只在 load()/purge 时清过期项, 运行期过期的条目会一直躺在
    //   reply_cache.json 里 (读到才判过期但从不删)。这里遇到就摘掉。
    let removed = {
        let mut g = CACHE.write();
        g.entries.remove(&key).is_some()
    };
    if removed {
        save();
        crate::runtime_log::info(&format!("[semantic_cache] 过期清理: key='{}'", key));
    }
    None
}

/// 写缓存 (pipeline 步骤 7.5 调用; 资格判定在调用方: stamped + 分数 + 真实回复)
pub fn put(chat_id: &str, user_text: &str, answer: &str, kb_q: &str, source_ref: &str) {
    let nq = normalize_query(user_text);
    if nq.is_empty() || answer.trim().is_empty() {
        return;
    }
    let key = cache_key(chat_id, &nq);
    {
        let mut g = CACHE.write();
        g.entries.insert(
            key.clone(),
            CacheEntry {
                answer: answer.to_string(),
                kb_q: kb_q.to_string(),
                source_ref: source_ref.to_string(),
                created_at: now_unix(),
            },
        );
    }
    save();
    crate::runtime_log::info(&format!("[semantic_cache] put: key='{}' (kb_q='{}')", key, kb_q));
}

/// 改价清缓存: 某 KB 条目重新盖章/更新后, 按 kb_q 清掉它派生的全部答案缓存
pub fn purge_by_kb_q(kb_q: &str) -> usize {
    let mut g = CACHE.write();
    let before = g.entries.len();
    g.entries.retain(|_, e| e.kb_q != kb_q);
    let n = before - g.entries.len();
    if n > 0 {
        drop(g);
        save();
        crate::runtime_log::info(&format!("[semantic_cache] purge kb_q='{}': 清 {} 条", kb_q, n));
    }
    n
}

/// 素材删除联动: 按 source_ref 清
pub fn purge_by_source_ref(source_ref: &str) -> usize {
    let mut g = CACHE.write();
    let before = g.entries.len();
    g.entries.retain(|_, e| e.source_ref != source_ref);
    let n = before - g.entries.len();
    if n > 0 {
        drop(g);
        save();
        crate::runtime_log::info(&format!("[semantic_cache] purge ref='{}': 清 {} 条", source_ref, n));
    }
    n
}

/// UI: 缓存概况 (条数 + 最早/最晚写入)
#[derive(Clone, Debug, Serialize)]
pub struct CacheStats {
    pub count: usize,
    pub oldest_days: f64,
}

pub fn stats() -> CacheStats {
    let g = CACHE.read();
    let now = now_unix();
    let oldest = g.entries.values().map(|e| e.created_at).min().unwrap_or(now);
    CacheStats {
        count: g.entries.len(),
        oldest_days: (now - oldest) as f64 / 86400.0,
    }
}

/// UI: 一键清空 (商家改了一堆价但没逐条重盖章时的保底)
pub fn clear_all() -> usize {
    let n = {
        let mut g = CACHE.write();
        let n = g.entries.len();
        g.entries.clear();
        n
    };
    save();
    crate::runtime_log::info(&format!("[semantic_cache] clear_all: 清空 {} 条", n));
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize() {
        assert_eq!(normalize_query("多少钱 ？"), "多少钱");
        assert_eq!(normalize_query("多 少 钱?"), "多少钱");
        assert_eq!(normalize_query(" 发货时间：： "), "发货时间");
        // 字母数字保留并小写
        assert_eq!(normalize_query("GLM-5.3 怎么样?"), "glm53怎么样");
        // 全标点 → 空串
        assert_eq!(normalize_query("！！！"), "");
        assert_eq!(normalize_query("   "), "");
    }
}
