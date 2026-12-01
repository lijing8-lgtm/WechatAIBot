// KB 上下文构建器 - 严格对标 alpha9 WechatAIBot.Kb/KbContextBuilder.cs
// 8/15 02:56+ 老板拍板: KB 命中, 提示词 + KB 一起给 AI 作为上下文
// 8/15 02:59+ 老板拍板: KB 存本地, 不外传
// A10(老板 9/2 14:42 拍板 "不直出KB"): 废除 Direct 模式 —
//   KB 内容本身有问题 (63/63 条带双引号污染 + 方法论笔记文体), 原文照发 = 客户看到杂文
//   所有命中 (score >= 0.35) 一律 InPrompt, 作为参考资料喂 LLM 总结改写成自然回复
//   实测病灶: vision 图片描述被 KB"客户发图片不说话"(0.90) Direct 劫持原文照发
// 命中分支:
//   - Score >= 0.35 → Mode=InPrompt, 拼到 system prompt 让 AI 参照改写
//   - Score < 0.35 → Mode=None, 不拼

use crate::kb_matcher::{KbMatchReason, KbMatchResult};

/// 拼到 prompt 的分数阈值
/// A7-1(老板 9/2 拍板): 0.5 → 0.35, 让覆盖度匹配 (最低 0.47) 也能进 prompt
pub const PROMPT_THRESHOLD: f64 = 0.35;

/// 拼到 prompt 时的最大条目数 (避免 prompt 过长)
pub const MAX_PROMPT_ITEMS: usize = 3;

/// 问题截断长度
pub const Q_TRUNC: usize = 100;

/// 答案截断长度
pub const A_TRUNC: usize = 200;

/// KB 命中模式
/// A10(老板 9/2 14:42 拍板): Direct 变体已删除 — KB 一律不直出, 全部喂 LLM 总结
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KbMode {
    /// 无 KB 命中 (score < 0.35 或没条目)
    None = 0,
    /// KB 命中 (>= 0.35), 拼到 prompt 给 AI 参照改写
    InPrompt = 2,
}

/// KB 上下文 (从 KbMatcher 命中 → 决策模式 + Prompt 块)
#[derive(Debug, Clone)]
pub struct KbContext {
    pub mode: KbMode,
    pub prompt_block: Option<String>,
    pub top_match: Option<KbMatchResult>,
}

impl KbContext {
    pub const fn empty() -> Self {
        Self {
            mode: KbMode::None,
            prompt_block: None,
            top_match: None,
        }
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

    /// 根据 KB 命中结果决策上下文模式
    /// A10(老板 9/2 14:42 拍板 "不直出KB"): 只剩 InPrompt / None 两档 —
    ///   任何命中都作为参考资料拼进 prompt, 由 LLM 总结改写成自然话术
    pub fn build(matches: Vec<KbMatchResult>) -> KbContext {
        if matches.is_empty() {
            return KbContext::empty();
        }
        let best = &matches[0];

        // 命中 → 拼到 prompt (A10: 不再有 Direct 原文照发分支)
        // A7-1(老板 9/2 拍板): 阈值 0.5 → 0.35 — 覆盖度匹配 (0.3+0.5*coverage, 最低 0.47)
        //   必须能进 prompt, 否则上传文档知识永远用不上
        if best.score >= PROMPT_THRESHOLD {
            return KbContext {
                mode: KbMode::InPrompt,
                prompt_block: Some(Self::build_prompt_block(&matches)),
                top_match: Some(best.clone()),
            };
        }

        KbContext::empty()
    }

    /// 构建拼到 system prompt 的 KB 块
    /// A28(老板拍板): KB 头注改"事实表纪律" — KB 是商家录入的事实清单,
    /// 数字必须与表一致, 表里没有的不说出口, 拿不准就稳一句"我确认下回您准信"
    fn build_prompt_block(matches: &[KbMatchResult]) -> String {
        let mut sb = String::new();
        sb.push_str("知识库参考(商家录入的事实清单):\n\
- 下面是商家登记的业务事实, 回复里的价格、时长、范围等数字必须和表里写的一致\n\
- 先判断相关: 只参考和客户当前问题对得上的条目; 对不上的条目一律无视, 不要硬套到人家的问题上\n\
- 一般闲聊话题 (天气/时间/问候/闲聊) 直接自然回答, 知识库没写也能答, 不用\"确认一下\"\n\
- 生意相关但表里没有的信息不要编, 稳一句\"我确认一下, 回头给您准信\"\n\
- 用你自己的口吻组织成自然的话\n\
- 资料里的占位符 (比如 X 小时) 不要写进回复, 改成模糊说法或按上下文补全\n");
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

    /// A41: 公开给 dry-run / 热力图复用 (命中原因中文名)
    pub fn get_reason_name(r: KbMatchReason) -> &'static str {
        match r {
            KbMatchReason::KeywordHit => "关键词",
            KbMatchReason::ExactMatch => "精确",
            KbMatchReason::FuzzyMatch => "模糊",
            KbMatchReason::CoverageMatch => "覆盖度",
            KbMatchReason::EmbeddingHit => "语义",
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
            ref_text: String::new(),
            stamped: false,
            kb_source_ref: String::new(),
            scope: "shared".to_string(),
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
        assert!(!ctx.has_prompt_context());
    }

    #[test]
    fn test_high_score_no_longer_direct() {
        // A10(老板 9/2 14:42): 关键词高分命中 (0.9) 也不直出 — 走 InPrompt 喂 LLM 总结
        let e = entry(1, "多少钱", "99元", "价格");
        let m = match_at(0.9, e, KbMatchReason::KeywordHit);
        let ctx = KbContextBuilder::build(vec![m]);
        assert_eq!(ctx.mode, KbMode::InPrompt);
        assert!(ctx.has_prompt_context());
        let block = ctx.prompt_block.unwrap();
        assert!(block.contains("99元"));
        assert!(block.contains("事实清单"));
        assert!(block.contains("我确认一下"));
    }

    #[test]
    fn test_in_prompt_mode_mid_score() {
        // 模糊命中 (score=0.6) → InPrompt
        let e = entry(1, "你们的发货", "3天内", "");
        let m = match_at(0.6, e, KbMatchReason::FuzzyMatch);
        let ctx = KbContextBuilder::build(vec![m]);
        assert_eq!(ctx.mode, KbMode::InPrompt);
        assert!(ctx.has_prompt_context());
        assert!(ctx.prompt_block.unwrap().contains("知识库参考"));
    }

    #[test]
    fn test_none_mode_low_score() {
        // score=0.2 < PROMPT_THRESHOLD 0.35 → None
        let e = entry(1, "test", "ans", "");
        let m = match_at(0.2, e, KbMatchReason::FuzzyMatch);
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
