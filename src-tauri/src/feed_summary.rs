//! 11/29 (老板令「可以帮用户总结, 可以一键汇总比如低置信度的信息, 便于用户修改知识入库」):
//! 消息处理记录的一键汇总 —— 把当天**置信度低**的 AI 回答 (模型临场生成、没有知识库依据)
//! 归纳成可以直接入库的知识条目建议。
//!
//! 边界:
//!   - 只产出**建议文本**给老板看, 绝不自动写知识库 (写库仍走 feed_save_kb, 老板逐条改完才存);
//!   - 调 LLM 是秒级阻塞, 调用方必须放线程 (参照 profile::profile_generate_draft);
//!   - 置信度档位由回复路径决定 (1.0 知识库/关键词、0.9 缓存、0.8 模型), 所以"低"= 0.8 那批。

use crate::history_store::{FeedEntry, HISTORY};

/// 一次最多喂给模型的问答条数 (省 token; 更早的老板自己滚动回看)
const MAX_ITEMS: usize = 20;
const MAX_Q_CHARS: usize = 120;
const MAX_A_CHARS: usize = 200;
/// 建议文本上限 (防模型啰嗦)
const MAX_OUT_CHARS: usize = 1200;

fn build_prompt(items: &[FeedEntry]) -> String {
    let mut body = String::new();
    for (i, e) in items.iter().enumerate() {
        body.push_str(&format!(
            "{}. 客户问: {}\n   AI 答: {}\n",
            i + 1,
            e.q.chars().take(MAX_Q_CHARS).collect::<String>(),
            e.a.chars().take(MAX_A_CHARS).collect::<String>(),
        ));
    }
    format!(
        "你是客服知识库整理助手。下面是今天 AI 自动回复里置信度低的问答 (靠模型临场生成, 没有知识库依据, 最可能答不准)。\
请帮店老板归纳成可以直接入库的知识条目:\n\
1) 先用一句话说明这些提问集中在哪些话题;\n\
2) 然后每条知识一行, 格式「问题: … | 建议答案: …」。\n\
要求: 只依据下面的问答归纳, 不要编造价格/政策/库存等具体数字, 原问答里没有的信息写「需老板确认」;\
最多 6 行, 中文, 不要 JSON, 不要客套话。\n\n{}",
        body
    )
}

/// 汇总当天待确认 (置信度低) 的回答。返回 (建议文本, 参与归纳的条数)。
pub fn summarize_today() -> Result<(String, usize), String> {
    let pending = HISTORY.pending_entries(300)?;
    if pending.is_empty() {
        return Err("今天没有待确认的回答 (知识库/关键词直答的置信度高, 不用汇总)".into());
    }
    let items: Vec<FeedEntry> = pending.into_iter().take(MAX_ITEMS).collect();
    let n = items.len();
    let prompt = build_prompt(&items);

    let reply = crate::ai::AI_CLIENT
        .ai_call(crate::ai::AiRequest {
            query: prompt,
            kb_answer: None,
            persona: "default".into(),
            chat_id: format!("feed-summary:{}", chrono::Utc::now().timestamp()),
            reply_style: "concise".into(),
            ai_name: "知识库助手".into(),
            images: vec![],
            context_user_text: None,
        })
        .map_err(|e| format!("AI 调用失败: {}", e))?;

    let text: String = reply.trim().chars().take(MAX_OUT_CHARS).collect();
    if text.is_empty() {
        return Err("AI 没返回内容, 请重试".into());
    }
    crate::runtime_log::info(&format!(
        "[feed] 一键汇总: 归纳 {} 条待确认回答, 输出 {} 字",
        n,
        text.chars().count()
    ));
    Ok((text, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(q: &str, a: &str) -> FeedEntry {
        FeedEntry {
            id: 1,
            chat: "张女士".into(),
            preview: String::new(),
            q: q.into(),
            a: a.into(),
            source: "auto".into(),
            confidence: 0.8,
            edited: false,
            outcome: "ok".into(),
            reason: String::new(),
            latency_ms: 0,
            created_at: "2026-11-29T09:00:00+00:00".into(),
            target: "weixin".into(),
        }
    }

    // 提示词必须带上问答原文、必须禁止编造具体数字 (否则模型会替老板编价格)
    #[test]
    fn prompt_carries_qa_and_no_fabrication_rule() {
        let p = build_prompt(&[mk("你们几点关门", "大概晚上十点吧")]);
        assert!(p.contains("你们几点关门"));
        assert!(p.contains("大概晚上十点吧"));
        assert!(p.contains("需老板确认"), "缺信息必须让模型写需老板确认");
        assert!(p.contains("问题"), "要求按「问题 | 建议答案」格式输出");
    }

    // 超长问答按字符截断, 不会把整段历史灌进模型
    #[test]
    fn prompt_truncates_long_qa() {
        let long_q: String = "问".repeat(MAX_Q_CHARS + 50);
        let long_a: String = "答".repeat(MAX_A_CHARS + 50);
        let p = build_prompt(&[mk(&long_q, &long_a)]);
        assert!(!p.contains(&long_q), "超长问题应被截断");
        assert!(!p.contains(&long_a), "超长回答应被截断");
    }
}