// dedup.rs - v5.2 Phase 1
// 对标旧版 alpha9 DedupFilter.cs + TextDiffer
// 8/14 18:20+ 老板拍板 DedupFilter 升级:
//   - 文本行级 dedup: 把 OCR 文本拆行, 跟上次对比, 找出新增行
//   - 保留原 md5 整段去重 + 买家冷却 (兜底)
//   - 借鉴 dingdong-v5 engine/dedup.py + text_differ.py
//
// 用法 (端到端):
//   1. OCR 出来一段文本 (5-10 个消息行 + 噪声)
//   2. differ.extract_new_lines(prev_text, current_text) → 找出新增行
//   3. 对每条新增行, 用 dedup.check(buyer, line) 决定是否回复
//   4. 回复后 dedup.mark_replied(buyer, line)

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

/// 去重结果
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DedupResult {
    Allow,
    SkipDuplicate,  // 内容 60s 内重复
    SkipCooldown,   // 同一买家 30s 冷却
}

/// 文本行级差异器 — 找出 OCR 新增的行 (新消息)
/// 老板 8/14 18:20+ 拍板: 文本行级 dedup, 避免重复回复同一批消息
///
/// 算法: 简单 set difference (保序)
///   - 当前行不在上次集合中 = 新增
///   - 跳过空行 / 噪声行 (默认长度 < 2 的行)
pub struct TextDiffer;

impl TextDiffer {
    pub fn new() -> Self {
        Self
    }

    /// 找当前文本相对上次文本的新增行 (保序, 去重)
    pub fn extract_new_lines(&self, previous: Option<&str>, current: &str) -> Vec<String> {
        if current.is_empty() {
            return Vec::new();
        }
        let prev_lines: HashSet<String> = (previous.unwrap_or(""))
            .split('\n')
            .map(|l| l.trim())
            .filter(|l| l.len() >= 2)
            .map(String::from)
            .collect();

        let mut result = Vec::new();
        let mut seen = HashSet::new();
        for raw in current.split('\n') {
            let line = raw.trim();
            if line.len() < 2 {
                continue;
            }
            if prev_lines.contains(line) {
                continue;
            }
            if !seen.insert(line.to_string()) {
                continue;
            }
            result.push(line.to_string());
        }
        result
    }
}

impl Default for TextDiffer {
    fn default() -> Self {
        Self::new()
    }
}

/// 消息去重 + 买家冷却 (md5 整段 + 买家冷却)
/// 跟 TextDiffer 配合: 先 TextDiffer 找新行, 再 DedupFilter 决定是否回
pub struct DedupFilter {
    content_cache: parking_lot::Mutex<HashMap<String, i64>>,
    buyer_reply_at: parking_lot::Mutex<HashMap<String, i64>>,
}

/// 老板拍板照搬 (alpha9)
/// P11 (老板 8/30 16:14 拍板 A): 30s 冷却太凶, 用户连问 3 条全部被拒
///   实测铁证 15:58:11: "你在哪里?" → "我在安徽" → "你在哪里?"
///   utf-8 中文字符 1 字 = 3 字节, "你在哪儿" 5 字 = 15 字节 (>ACK_MAX_LEN=8 阈值)
///   → 没被当 ack → 30s 冷却 → 拒
///   "您好,有什么可以帮您?" 9 字 = 27 字节 → 同上
/// P11-B (老板 8/30 16:43 拍板 B): 30s/8s 都不行, 老板原话"2秒内连发3条要合并回1条"
///   改: CONTENT_TTL=0 (同一内容立刻可以再回, 比如用户说"在吗"机器人答了, 用户又打一遍"在吗"也允许)
///       BUYER_COOLDOWN=0 (放弃冷却, 完全靠 RAG + history + TextDiffer 拼上下文, 多次 fire 都处理)
///   实测: 当前架构 fire 一次→process_once 一次, "合并"只能靠:
///     1) OCR 抓最新 1 条 (老板同意"每次只取 1 条")
///     2) RAG.search_similar 从 history.db 调 5 条相似上下文
///     3) TextDiffer 从本次 OCR 里提取"上次 OCR 没出现的新行" (P3 已实现, 但没用上)
///   这三层加一起 LLM 能感知完整对话流, 不需要"冷却+合并窗口"等 2 秒
const CONTENT_TTL_SEC: i64 = 0;
const BUYER_COOLDOWN_SEC: i64 = 0;
const ACK_MAX_LEN: usize = 8;

impl DedupFilter {
    pub fn new() -> Self {
        Self {
            content_cache: parking_lot::Mutex::new(HashMap::new()),
            buyer_reply_at: parking_lot::Mutex::new(HashMap::new()),
        }
    }

    /// 检查: md5 整段去重 + 买家冷却
    /// 短确认消息 (< 8 字符) 放行 (避免被误认未回复) - 老板拍板
    pub fn check(&self, from_user: &str, message: &str) -> DedupResult {
        let now = now_secs();
        self.clean_expired(now);

        // 1. 内容去重 (md5)
        let content_hash = md5_hex(message);
        let cache = self.content_cache.lock();
        if let Some(&last_t) = cache.get(&content_hash) {
            if now - last_t < CONTENT_TTL_SEC {
                return DedupResult::SkipDuplicate;
            }
        }
        drop(cache);

        // 2. 买家冷却 (短确认 <8 字符放行)
        let buyer_lock = self.buyer_reply_at.lock();
        if let Some(&last_reply) = buyer_lock.get(from_user) {
            let is_ack = message.chars().count() < ACK_MAX_LEN;
            if !is_ack && now - last_reply < BUYER_COOLDOWN_SEC {
                return DedupResult::SkipCooldown;
            }
        }
        drop(buyer_lock);

        DedupResult::Allow
    }

    /// 标记已回复 (写买家冷却 + 内容哈希)
    pub fn mark_replied(&self, from_user: &str, content: Option<&str>) {
        let now = now_secs();
        self.buyer_reply_at.lock().insert(from_user.to_string(), now);
        if let Some(c) = content {
            self.content_cache.lock().insert(md5_hex(c), now);
        }
    }

    /// 兜底清理 (TTL×2 过期)
    fn clean_expired(&self, now: i64) {
        let mut cache = self.content_cache.lock();
        let stale: Vec<String> = cache
            .iter()
            .filter(|(_, v)| now - **v > CONTENT_TTL_SEC * 2)
            .map(|(k, _)| k.clone())
            .collect();
        for k in stale {
            cache.remove(&k);
        }
        drop(cache);

        let mut buyer = self.buyer_reply_at.lock();
        let stale: Vec<String> = buyer
            .iter()
            .filter(|(_, v)| now - **v > BUYER_COOLDOWN_SEC * 2)
            .map(|(k, _)| k.clone())
            .collect();
        for k in stale {
            buyer.remove(&k);
        }
    }
}

impl Default for DedupFilter {
    fn default() -> Self {
        Self::new()
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// md5 hex — 跟 .NET MD5.HashData 完全一致 (FIPS180-4, 跨语言)
fn md5_hex(text: &str) -> String {
    let digest = md5::compute(text.as_bytes());
    format!("{:x}", digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_differ_extract_new_lines_basic() {
        let d = TextDiffer::new();
        let prev = Some("hello\nworld\n");
        let cur = "hello\nworld\nfoo\nbar\n";
        let new_lines = d.extract_new_lines(prev, cur);
        assert_eq!(new_lines, vec!["foo", "bar"]);
    }

    #[test]
    fn text_differ_skip_short_lines() {
        let d = TextDiffer::new();
        let prev = None;
        let cur = "a\nhi\nhello\n";
        let new_lines = d.extract_new_lines(prev, cur);
        // 长度闸按 UTF-8 字节数: len < 2 跳过 → 单字节 "a" 跳过, "hi" (2 字节) 保留
        // (中文 1 字 = 3 字节, 永远不会被此闸误伤)
        assert_eq!(new_lines, vec!["hi", "hello"]);
    }

    #[test]
    fn text_differ_dedup_within_current() {
        let d = TextDiffer::new();
        let prev = None;
        let cur = "hello\nhello\nworld\n";
        let new_lines = d.extract_new_lines(prev, cur);
        // 同段内重复跳过
        assert_eq!(new_lines, vec!["hello", "world"]);
    }

    #[test]
    fn text_differ_empty_current() {
        let d = TextDiffer::new();
        assert_eq!(d.extract_new_lines(Some("prev"), ""), Vec::<String>::new());
    }

    #[test]
    fn dedup_first_call_allow() {
        let f = DedupFilter::new();
        assert_eq!(f.check("alice", "hello"), DedupResult::Allow);
    }

    #[test]
    fn dedup_zero_cooldown_allows_immediate_repeat() {
        // 老板 8/30 P11-B + 9/2 零冷却铁律: CONTENT_TTL=0 / BUYER_COOLDOWN=0,
        // 禁一切时间冷却, 100% 每条必回。本测试是拍板护栏: 若有人把 TTL/冷却改回正数即红。
        let f = DedupFilter::new();
        f.mark_replied("alice", Some("hello"));
        // 同内容立即再问 → Allow (不再 SkipDuplicate)
        assert_eq!(f.check("alice", "hello"), DedupResult::Allow);
        // 不同内容连发 → Allow (不再 SkipCooldown)
        f.mark_replied("alice", Some("first message"));
        assert_eq!(f.check("alice", "second message"), DedupResult::Allow);
    }

    #[test]
    fn dedup_short_ack_passes_cooldown() {
        let f = DedupFilter::new();
        f.mark_replied("alice", Some("first long message"));
        // 短确认 < 8 字符, 放行冷却
        let r = f.check("alice", "ok");
        assert_eq!(r, DedupResult::Allow);
    }

    #[test]
    fn md5_hex_known_value() {
        // 老板拍板: 跨 .NET / Rust md5 必须一致
        assert_eq!(md5_hex("hello"), "5d41402abc4b2a76b9719d911017c592");
        assert_eq!(md5_hex(""), "d41d8cd98f00b204e9800998ecf8427e");
    }
}