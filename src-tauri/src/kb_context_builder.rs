// KB 上下文构建器 - 严格对标 alpha9 WechatAIBot.Kb/KbContextBuilder.cs
// 8/15 02:56+ 老板拍板: KB 命中, 提示词 + KB 一起给 AI 作为上下文
// 8/15 02:59+ 老板拍板: KB 存本地, 不外传
// 命中分支:
//   - Score >= 0.85 (关键词命中) → Mode=Direct, 直接用 KB 答案, 不调 LLM (省钱 + 准)
//   - 0.5 <= Score < 0.85 (模糊命中) → Mode=InPrompt, 拼到 system prompt 让 AI 参照
//   - Score < 0.5 → Mode=None, 不拼

use crate::kb_matcher::{KbMatchReason, KbMatchResult};

/// 直接采用 KB 答案的分数阈值 (默认 0.85, 关键词命中 0.7+ 即可)
pub const DIRECT_THRESHOLD: f64 = 0.85;

/// 拼到 prompt 的分数阈值 (默认 0.5)
pub const PROMPT_THRESHOLD: f64 = 0.5;

/// 拼到 prompt 时的最大条目数 (避免 prompt 过长)
pub const MAX_PROMPT_ITEMS: usize = 3;

/// 问题截断长度
pub const Q_TRUNC: usize = 100;

/// 答案截断长度
pub const A_TRUNC: usize = 200;

/// KB 命中模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KbMode {
    /// 无 KB 命中 (score < 0.5 或没条目)
    None = 0,
    /// KB 命中分数高 (>= 0.85), 直接用 KB 答案, 不调 LLM
    Direct = 1,
    /// KB 模糊命中 (0.5-0.85), 拼到 prompt 给 AI 参照
    InPrompt = 2,
}

/// KB 上下文 (从 KbMatcher 命中 → 决策模式 + Direct 答案 / Prompt 块)
#[derive(Debug, Clone)]
pub struct KbContext {
    pub mode: KbMode,
    pub direct_answer: Option<String>,
    pub prompt_block: Option<String>,
    pub top_match: Option<KbMatchResult>,
}

impl KbContext {
    pub const fn empty() -> Self {
        Self {
            mode: KbMode::None,
            direct_answer: None,
            prompt_block: None,
            top_match: None,
        }
    }

    pub fn has_answer(&self) -> bool {
        self.mode == KbMode::Direct && self.direct_answer.is_some()
    }

    pub fn has_prompt_context(&self) -> bool {
        self.mode == KbMode::InPrompt && self.prompt_block.is_some()
    }
}

/// KB 上下文构建器
/// 8/15 02:56+ 老板拍板: 提示词 + KB 一起给 AI 作为上下文
pub struct KbContextBuilder;

impl KbContextBuilder {
    pub fn new() -> Self {
        Self
    }

    /// 根据 KB 命中结果决策上下文模式 (对标 alpha9 L61-93)
    pub fn build(matches: Vec<KbMatchResult>) -> KbContext {
        if matches.is_empty() {
            return KbContext::empty();
        }
        let best = &matches[0];

        // 高分命中 → 直接用 KB 答案
        if best.score >= DIRECT_THRESHOLD {
            return KbContext {
                mode: KbMode::Direct,
                direct_answer: Some(best.entry.answer.clone()),
                prompt_block: None,
                top_match: Some(best.clone()),
            };
        }

        // 中分命中 → 拼到 prompt
        if best.score >= PROMPT_THRESHOLD {
            return KbContext {
                mode: KbMode::InPrompt,
                direct_answer: None,
                prompt_block: Some(Self::build_prompt_block(&matches)),
                top_match: Some(best.clone()),
            };
        }

        KbContext::empty()
    }

    /// 构建拼到 system prompt 的 KB 块 (对标 alpha9 L99-124)
    /// 格式: "知识库参考(可借鉴,不必照搬):\n1. Q: ... | 关键词: ...\n   A: ...\n"
    fn build_prompt_block(matches: &[KbMatchResult]) -> String {
        let mut sb = String::new();
        sb.push_str("知识库参考(可借鉴,不必照搬,按需改写):\n");
        let mut n = 0;
        for m in matches {
            if n >= MAX_PROMPT_ITEMS {
                break;
            }
            if m.entry.answer.is_empty() && m.entry.question.is_empty() {
                continue;
            }

            // 截断过长字段, 避免 prompt 爆炸 (对标 alpha9 L114-115)
            let mut q = m.entry.question.clone();
            if q.chars().count() > Q_TRUNC {
                q = q.chars().take(Q_TRUNC).collect::<String>() + "…";
            }
            let mut a = m.entry.answer.clone();
            if a.chars().count() > A_TRUNC {
                a = a.chars().take(A_TRUNC).collect::<String>() + "…";
            }
            let kw = m.entry.keywords.clone();

            n += 1;
            sb.push_str(&format!(
                "{}. [命中:{} 分数:{:.2}] Q: {}\n",
                n,
                Self::get_reason_name(m.reason),
                m.score,
                q
            ));
            if !kw.is_empty() {
                sb.push_str(&format!("   关键词: {}\n", kw));
            }
            sb.push_str(&format!("   参考回答: {}\n", a));
        }
        sb.trim_end().to_string()
    }

    fn get_reason_name(r: KbMatchReason) -> &'static str {
        match r {
            KbMatchReason::KeywordHit => "关键词",
            KbMatchReason::ExactMatch => "精确",
            KbMatchReason::FuzzyMatch => "模糊",
        }
    }
}

impl Default for KbContextBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kb_matcher::{KbEntry, KbMatchReason, KbMatchResult};

    fn entry(id: i64, q: &str, a: &str, kw: &str) -> KbEntry {
        KbEntry {
            id,
            question: q.to_string(),
            answer: a.to_string(),
            keywords: kw.to_string(),
            hit_count: 0,
        }
    }

    fn match_at(score: f64, e: KbEntry, reason: KbMatchReason) -> KbMatchResult {
        KbMatchResult {
            entry: e,
            score,
            reason,
            matched_keyword: None,
        }
    }

    #[test]
    fn test_empty_matches() {
        let ctx = KbContextBuilder::build(vec![]);
        assert_eq!(ctx.mode, KbMode::None);
        assert!(!ctx.has_answer());
        assert!(!ctx.has_prompt_context());
    }

    #[test]
    fn test_direct_mode_high_score() {
        // 关键词命中 (score=0.9) → Direct
        let e = entry(1, "多少钱", "99元", "价格");
        let m = match_at(0.9, e.clone(), KbMatchReason::KeywordHit);
        let ctx = KbContextBuilder::build(vec![m]);
        assert_eq!(ctx.mode, KbMode::Direct);
        assert!(ctx.has_answer());
        assert_eq!(ctx.direct_answer.unwrap(), "99元");
    }

    #[test]
    fn test_in_prompt_mode_mid_score() {
        // 模糊命中 (score=0.6) → InPrompt
        let e = entry(1, "你们的发货", "3天内", "");
        let m = match_at(0.6, e, KbMatchReason::FuzzyMatch);
        let ctx = KbContextBuilder::build(vec![m]);
        assert_eq!(ctx.mode, KbMode::InPrompt);
        assert!(!ctx.has_answer());
        assert!(ctx.has_prompt_context());
        assert!(ctx.prompt_block.unwrap().contains("知识库参考"));
    }

    #[test]
    fn test_none_mode_low_score() {
        // score=0.4 → None
        let e = entry(1, "test", "ans", "");
        let m = match_at(0.4, e, KbMatchReason::FuzzyMatch);
        let ctx = KbContextBuilder::build(vec![m]);
        assert_eq!(ctx.mode, KbMode::None);
    }

    #[test]
    fn test_prompt_block_truncate() {
        let long_q = "Q".repeat(150);
        let long_a = "A".repeat(250);
        let e = entry(1, &long_q, &long_a, "");
        let m = match_at(0.6, e, KbMatchReason::FuzzyMatch);
        let ctx = KbContextBuilder::build(vec![m]);
        let block = ctx.prompt_block.unwrap();
        // Q 截断到 100 + …
        assert!(block.contains(&"Q".repeat(100)));
        // A 截断到 200 + …
        assert!(block.contains(&"A".repeat(200)));
    }

    #[test]
    fn test_max_prompt_items_limit() {
        let entries: Vec<KbMatchResult> = (0..5)
            .map(|i| {
                match_at(
                    0.6,
                    entry(i, &format!("q{}", i), &format!("a{}", i), ""),
                    KbMatchReason::FuzzyMatch,
                )
            })
            .collect();
        let ctx = KbContextBuilder::build(entries);
        let block = ctx.prompt_block.unwrap();
        // MAX_PROMPT_ITEMS = 3 → 只拼 3 条
        assert!(block.contains("1. "));
        assert!(block.contains("2. "));
        assert!(block.contains("3. "));
        assert!(!block.contains("4. "));
    }
}
