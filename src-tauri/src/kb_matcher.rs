// KB 匹配器 - 严格对标 alpha9 WechatAIBot.Kb/KbMatcher.cs
// 8/15 02:56+ 老板拍板: KB 格式 = 问题 + 答案 + 关键词
// 8/15 02:59+ 老板拍板: KB 存本地 (用户隐私)
// KB 检索: 关键词匹配优先 (8/15 02:56+ 拍板) → 精确匹配 → 模糊匹配 → LLM 判定
// 100% 合规: 本地处理, 不外传
//
// Phase 2 范围: 纯 KB 检索模块, 不注册 tauri command

/// 关键词命中阈值 (0.0-1.0, 老板拍板默认 0.6)
pub const KEYWORD_THRESHOLD: f64 = 0.6;

/// 模糊匹配阈值 (0.0-1.0, 默认 0.5)
pub const FUZZY_THRESHOLD: f64 = 0.5;

/// 关键词命中基础分 (8/15 03:00+ 拍板: 关键词命中是强匹配, 应直接采用)
pub const KEYWORD_BASE_SCORE: f64 = 0.9;

/// 短消息纯关键词命中分数 (msg.Length <= kw.Length * 2)
pub const KEYWORD_SHORT_SCORE: f64 = 1.0;

/// 精确匹配分数
pub const EXACT_SCORE: f64 = 1.0;

/// 模糊匹配基础分
pub const FUZZY_BASE_SCORE: f64 = 0.5;

/// 模糊匹配长度比权重
pub const FUZZY_RATIO_WEIGHT: f64 = 0.3;

/// KB 单条记录 (对标 KbEntry)
#[derive(Debug, Clone)]
pub struct KbEntry {
    pub id: i64,
    pub question: String,
    pub answer: String,
    pub keywords: String,
    pub hit_count: u32,
}

/// KB 命中原因
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KbMatchReason {
    /// 关键词命中 (最高优先级, 8/15 02:56+ 老板拍板)
    KeywordHit = 1,
    /// 精确匹配 (整句相等)
    ExactMatch = 2,
    /// 模糊匹配 (子串包含)
    FuzzyMatch = 3,
}

/// KB 匹配结果
#[derive(Debug, Clone)]
pub struct KbMatchResult {
    pub entry: KbEntry,
    pub score: f64,
    pub reason: KbMatchReason,
    pub matched_keyword: Option<String>,
}

/// KB 匹配器
/// 8/15 02:56+ 老板拍板: 关键词匹配优先 (因为人工可控, 准确率高)
/// 检索顺序: 关键词命中 → 精确 → 模糊 → LLM
pub struct KbMatcher;

impl KbMatcher {
    pub fn new() -> Self {
        Self
    }

    /// 检索 KB: 关键词命中优先, 然后精确, 然后模糊
    /// 对标 alpha9 KbMatcher.Search (L59-71)
    pub fn search(entries: &[KbEntry], user_message: &str, top_k: usize) -> Vec<KbMatchResult> {
        if user_message.trim().is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        for entry in entries {
            if let Some(r) = Self::score_entry(entry, user_message) {
                results.push(r);
            }
        }
        results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        results.truncate(top_k);
        results
    }

    /// 单条 KB 评分 (对标 alpha9 L76-130)
    fn score_entry(entry: &KbEntry, user_message: &str) -> Option<KbMatchResult> {
        let msg = user_message.trim();

        // 1) 关键词命中 (8/15 02:56+ 老板拍板优先)
        if !entry.keywords.is_empty() {
            for kw in entry.keywords.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                if msg.to_lowercase().contains(&kw.to_lowercase()) {
                    // 关键词命中基础分 0.9, 短消息纯命中 1.0
                    // (8/15 03:00+ boss 拍板: 关键词命中是强匹配, 应直接采用)
                    let score = if msg.chars().count() <= kw.chars().count() * 2 {
                        KEYWORD_SHORT_SCORE
                    } else {
                        KEYWORD_BASE_SCORE
                    };
                    return Some(KbMatchResult {
                        entry: entry.clone(),
                        score,
                        reason: KbMatchReason::KeywordHit,
                        matched_keyword: Some(kw.to_string()),
                    });
                }
            }
        }

        // 2) 精确匹配 (整句相等)
        for q in entry.question.split('|').map(str::trim).filter(|s| !s.is_empty()) {
            if msg.eq_ignore_ascii_case(q) {
                return Some(KbMatchResult {
                    entry: entry.clone(),
                    score: EXACT_SCORE,
                    reason: KbMatchReason::ExactMatch,
                    matched_keyword: None,
                });
            }
        }

        // 3) 模糊匹配 (子串包含)
        for q in entry.question.split('|').map(str::trim).filter(|s| !s.is_empty()) {
            if q.chars().count() < 3 {
                continue;
            }
            let msg_lower = msg.to_lowercase();
            let q_lower = q.to_lowercase();
            if msg_lower.contains(&q_lower) || q_lower.contains(&msg_lower) {
                let min_len = msg.chars().count().min(q.chars().count());
                let max_len = msg.chars().count().max(q.chars().count());
                let ratio = min_len as f64 / max_len as f64;
                return Some(KbMatchResult {
                    entry: entry.clone(),
                    score: FUZZY_BASE_SCORE + FUZZY_RATIO_WEIGHT * ratio,
                    reason: KbMatchReason::FuzzyMatch,
                    matched_keyword: None,
                });
            }
        }

        None
    }

    /// 单条最佳匹配 (对标 alpha9 L135-141)
    pub fn find_best(entries: &[KbEntry], user_message: &str, min_score: f64) -> Option<KbMatchResult> {
        let results = Self::search(entries, user_message, 1);
        if results.is_empty() {
            return None;
        }
        if results[0].score < min_score {
            return None;
        }
        Some(results[0].clone())
    }
}

impl Default for KbMatcher {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, q: &str, a: &str, kw: &str) -> KbEntry {
        KbEntry {
            id,
            question: q.to_string(),
            answer: a.to_string(),
            keywords: kw.to_string(),
            hit_count: 0,
        }
    }

    #[test]
    fn test_keyword_hit_priority() {
        // 老板拍板: 关键词命中是强匹配, 应直接采用 (L89-99)
        let entries = vec![entry(1, "多少钱", "99元", "价格,多少钱")];
        let r = KbMatcher::find_best(&entries, "你好多少钱", 0.7).unwrap();
        assert_eq!(r.reason, KbMatchReason::KeywordHit);
        assert_eq!(r.score, KEYWORD_BASE_SCORE); // 0.9 (msg len=5 > kw len=2*2=4)
        assert_eq!(r.matched_keyword, Some("价格".to_string()));
    }

    #[test]
    fn test_keyword_short_message() {
        // 短消息纯命中 → 1.0
        let entries = vec![entry(1, "多少钱", "99元", "价格")];
        let r = KbMatcher::find_best(&entries, "价格", 0.7).unwrap();
        assert_eq!(r.score, KEYWORD_SHORT_SCORE); // 1.0
    }

    #[test]
    fn test_exact_match() {
        let entries = vec![entry(1, "你好", "您好!", "")];
        let r = KbMatcher::find_best(&entries, "你好", 0.7).unwrap();
        assert_eq!(r.reason, KbMatchReason::ExactMatch);
        assert_eq!(r.score, EXACT_SCORE);
    }

    #[test]
    fn test_fuzzy_match() {
        // 子串包含 → 0.5 + 0.3*ratio
        let entries = vec![entry(1, "你们的发货时间", "3天内", "")];
        let r = KbMatcher::find_best(&entries, "发货", 0.5).unwrap();
        assert_eq!(r.reason, KbMatchReason::FuzzyMatch);
        // msg.len=2, q.len=7 → min/max = 2/7 ≈ 0.286
        // score = 0.5 + 0.3 * 0.286 ≈ 0.586
        assert!(r.score > 0.5 && r.score < 1.0);
    }

    #[test]
    fn test_empty_message() {
        let entries = vec![entry(1, "test", "ans", "kw")];
        let r = KbMatcher::search(&entries, "", 5);
        assert!(r.is_empty());
    }

    #[test]
    fn test_min_score_filter() {
        let entries = vec![entry(1, "test", "ans", "")];
        // 没关键词, 没精确, 模糊匹配也不够长 → null
        let r = KbMatcher::find_best(&entries, "hi", 0.7);
        assert!(r.is_none());
    }

    #[test]
    fn test_top_k_limit() {
        let entries = vec![
            entry(1, "你好", "答1", "你好"),
            entry(2, "hello", "答2", "hello"),
        ];
        let r = KbMatcher::search(&entries, "你好hello", 1);
        assert_eq!(r.len(), 1);
    }
}
