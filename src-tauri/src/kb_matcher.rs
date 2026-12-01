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

/// v5.9.9: 纯疑问词关键词黑名单 — 这类词在几乎任何消息里都能出现, 不构成"强匹配"证据。
///   (9/18 老板实测: 语音"最低温度是多少呢"凭关键词层被无关条目 0.90 强命中, 回复被带偏。)
///   只拦"整词等值"的纯疑问词 (如关键词就叫"多少"); 带话题的组合词不受影响 ("多少钱"/"怎么卖"照常命中)。
const GENERIC_QUESTION_KEYWORDS: &[&str] = &[
    "多少", "几个", "多大", "多久", "什么", "为什么", "为啥",
    "怎么", "怎么样", "怎么办", "哪个", "哪些", "几点",
];

/// 短消息纯关键词命中分数 (msg.Length <= kw.Length * 2)
pub const KEYWORD_SHORT_SCORE: f64 = 1.0;

/// 精确匹配分数
pub const EXACT_SCORE: f64 = 1.0;

/// 模糊匹配基础分
pub const FUZZY_BASE_SCORE: f64 = 0.5;

/// 模糊匹配长度比权重
pub const FUZZY_RATIO_WEIGHT: f64 = 0.3;

/// A7-1(老板 9/2 拍板): 覆盖度匹配 — 最低覆盖率 (2 个单元命中 1 个 = 0.5 起)
pub const COVERAGE_MIN: f64 = 0.34;
/// 覆盖度基础分 (A10 老板 9/2 拍板废除 Direct, KB 命中一律 InPrompt, 阈值见 kb_context_builder)
pub const COVERAGE_BASE_SCORE: f64 = 0.3;
/// 覆盖度权重 (0.3 + 0.5*1.0 = 0.8 顶, 仍 < 0.85 → 不照搬, 交给 LLM 消化)
pub const COVERAGE_WEIGHT: f64 = 0.5;

/// A7-1: 拆检索单元 — 连续字母/数字(含 . 连接如 5.3)为一个单元, 其余非空白字符逐字
///   虚词过滤: "的是了吗呢啊吧呀是什么怎有个在这那我你他她它们不要会能就都也和还很对把被让给上下"
///   不参与 (否则 "是什么" 的 是/什/么 会到处误命中)
pub fn coverage_units(msg: &str) -> Vec<String> {
    const STOP: &str = "的是了吗呢啊吧呀是什么怎有个在这那我你他她它们不要会能就都也还很对把被让给上下着过与和之其为可以什么怎么哪";
    let s = msg.to_lowercase();
    let mut units = Vec::new();
    let mut buf = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || (c == '.' && !buf.is_empty() && buf.ends_with(|ch: char| ch.is_ascii_digit())) {
            buf.push(c);
        } else {
            if !buf.is_empty() {
                units.push(std::mem::take(&mut buf));
            }
            if !c.is_whitespace() && !c.is_ascii_punctuation() && !STOP.contains(c) {
                // 中文实词字逐字入单元
                units.push(c.to_string());
            }
        }
    }
    if !buf.is_empty() {
        units.push(buf);
    }
    units
}

/// KB 单条记录 (对标 KbEntry)
#[derive(Debug, Clone)]
pub struct KbEntry {
    pub id: i64,
    pub question: String,
    pub answer: String,
    pub keywords: String,
    pub hit_count: u32,
    /// A7-1(老板 9/2 拍板): 附加检索文本 (上传素材 = 文件名等)
    ///   实测: 客户问"智谱5.3是什么", 上传文档 KB 条目 Q="GLM-5.3-Flash 有哪些核心优势"
    ///   字面零重叠 → 旧匹配 0 分 → 上传知识永远不命中
    ///   文件名 "智谱5.3flash.txt" 含 "智谱5.3" → 覆盖度匹配可桥接
    pub ref_text: String,
    /// A30-D12(老板 9/3 拍板): 商家核对盖章资格 — 语义缓存只认这个为 true 的命中.
    ///   true = source="upload" 事实卡核对入库, 或"采纳建议"商家点过采纳;
    ///   且未触发 D11 时效降级 (价格/库存超 14 天的 stale 卡为 false, 不缓存)
    pub stamped: bool,
    /// A30: 完整 source_ref ("doc:xxx.pdf" / "suggest:12") — 透传给 semantic_cache,
    ///   素材删除时按它定向清派生缓存 (ref_text 只有文件名, 不够精确)
    pub kb_source_ref: String,
    /// 12-01 双端: 条目适用线 shared/weixin/wecom —— 关键词路径靠上游快照已过滤,
    ///   这里给 embedding 命中做同款过滤, 排障时也能看清归属。
    pub scope: String,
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
    /// A7-1: 字符/数字元覆盖度匹配 (中文分字 + 字母数字段, 跨表述桥接)
    CoverageMatch = 4,
    /// A40: 词库坐标检索 (embedding cosine 命中, 阈值 0.70, 老板拍板双路并行取高分)
    EmbeddingHit = 5,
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
    /// A40 (老板 9/4 拍板): 双路并行取高分 — 关键词 + embedding 都跑, 较高分胜出
    ///   关键词路径: 0.6 阈值 (强匹配优先)
    ///   embedding 路径: 0.70 cosine 阈值 (云端 text-embedding-v3 远程算, 失败静默返空)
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

        // A40: 双路并行取高分 — 关键词 + embedding 各自评分, 取较高分胜出
        //   不删原 results, 而是再叠加 embedding 命中 (可能跨多个条目)
        let emb_hits = crate::kb_embedding::search(user_message);
        for emb in emb_hits {
            // 把 embedding 命中转成 KbMatchResult (同 q/a)
            // 找匹配的 entry — 用 source_ref 反查 entries 列表
            // 不强求 entry 在 entries 里 (embedding 可能命中 AI 建议/套包条目)
            let (q_text, a_text, src) = (emb.q.clone(), emb.a.clone(), emb.source_ref.clone());
            // 12-01 双端: 向量库是全量索引 → 命中后按归属线复核, 另一线专属条目直接丢弃
            let emb_scope = crate::kb::scope_for_source_ref(&src);
            if !crate::kb::scope_allows(&emb_scope, crate::target::round_target()) {
                continue;
            }
            // 老板拍板: cosine 0.70 起算 — 与 KEYWORD_BASE_SCORE 0.9 同档或更高
            //   保留: embedding 命中 ≥ 0.70 时, score = cosine 直接 (0.70-1.0), 与关键词同台竞争
            let kr = KbMatchResult {
                entry: KbEntry {
                        id: 0,
                        question: q_text.clone(),
                        answer: a_text.clone(),
                        keywords: format!("cosine={:.3}", emb.score),
                        kb_source_ref: src.clone(),
                        ref_text: String::new(),
                        hit_count: 0,
                        stamped: false,
                        scope: emb_scope,
                    },
                score: emb.score,  // 直接用 cosine, 与关键词 score 同台比较
                reason: KbMatchReason::EmbeddingHit,
                matched_keyword: None,
            };
            // 如果 embedding 命中条目已在关键词结果里 (source_ref 重合), 保留高分
            let already = results.iter().position(|r| r.entry.kb_source_ref == src && r.entry.question == q_text);
            match already {
                Some(idx) if results[idx].score >= emb.score => {} // 关键词已胜, 不覆盖
                Some(idx) => results[idx] = kr, // embedding 更高分, 覆盖
                None => results.push(kr),
            }
        }
        // 再次按分排序 + 截 top_k (embedding 可能拉高某条)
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
                // v5.9.9: 纯疑问词关键词不给强匹配 (见 GENERIC_QUESTION_KEYWORDS 注释)
                if GENERIC_QUESTION_KEYWORDS.contains(&kw) {
                    continue;
                }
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

        // 4) A7-1(老板 9/2 拍板): 覆盖度匹配 — 客户消息的"检索单元"在 KB 条目
        //    (问题 + ref_text 文件名) 里出现的比例. 中文按单字, 字母/数字按连续段
        //    ("智谱5.3是什么" → [智,谱,5.3,是,什,么]; KB "GLM-5.3-Flash 有哪些核心优势"
        //     + ref "智谱5.3flash.txt" → "5.3" 命中; 若 ref 含"智谱" → 2/6=0.33 起)
        //    分数 = 0.3 + 0.5*coverage (0.3-0.8 区间 → 只进 InPrompt 永不 Direct, 防照搬)
        let units = coverage_units(msg);
        if units.len() >= 2 {
            let hay = format!("{} {}", entry.question, entry.ref_text).to_lowercase();
            let hit = units.iter().filter(|u| hay.contains(u.as_str())).count();
            let coverage = hit as f64 / units.len() as f64;
            if coverage >= COVERAGE_MIN {
                return Some(KbMatchResult {
                    entry: entry.clone(),
                    score: COVERAGE_BASE_SCORE + COVERAGE_WEIGHT * coverage,
                    reason: KbMatchReason::CoverageMatch,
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
            ref_text: String::new(),
            stamped: false,
            kb_source_ref: String::new(),
            scope: "shared".to_string(),
        }
    }

    #[test]
    fn test_keyword_hit_priority() {
        // 老板拍板: 关键词命中是强匹配, 应直接采用 (L89-99)
        // 注: 消息 "你好多少钱" (5 字) 命中的关键词是 "多少钱" (3 字, 5 <= 3*2=6)
        //     → 走短消息纯命中路径 1.0, "价格" 不在消息里根本不会命中
        let entries = vec![entry(1, "多少钱", "99元", "价格,多少钱")];
        let r = KbMatcher::find_best(&entries, "你好多少钱", 0.7).unwrap();
        assert_eq!(r.reason, KbMatchReason::KeywordHit);
        assert_eq!(r.score, KEYWORD_SHORT_SCORE);
        assert_eq!(r.matched_keyword, Some("多少钱".to_string()));
    }

    #[test]
    fn test_keyword_short_message() {
        // 短消息纯命中 → 1.0
        let entries = vec![entry(1, "多少钱", "99元", "价格")];
        let r = KbMatcher::find_best(&entries, "价格", 0.7).unwrap();
        assert_eq!(r.score, KEYWORD_SHORT_SCORE); // 1.0
    }

    #[test]
    fn test_generic_question_keyword_not_strong_hit() {
        // v5.9.9 老板 9/18 实测: 语音"那今天最低温度是多少呢？"凭纯疑问词关键词(多少)
        //   被无关条目 0.90 强命中, 回复被带偏 → 纯疑问词关键词不再走关键词强命中层
        //   (宽形容词类关键词如"最低"不在黑名单 — 治理走套包改成"最低价" + 注入头"无关条目无视"指令)
        let entries = vec![entry(1, "能便宜点吗", "价格做不了主哈", "多少")];
        let r = KbMatcher::find_best(&entries, "那今天最低温度是多少呢", 0.85);
        assert!(r.is_none(), "纯疑问词关键词不应构成 0.9 强命中");
    }

    #[test]
    fn test_topic_keyword_still_hits() {
        // 带话题的组合词不受黑名单影响: "多少钱" 照常强命中
        let entries = vec![entry(1, "这个多少钱", "99元", "多少钱")];
        let r = KbMatcher::find_best(&entries, "这个多少钱", 0.7).unwrap();
        assert_eq!(r.reason, KbMatchReason::KeywordHit);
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
