// reply_pipeline.rs - Phase 3-4 (老板 8/25 09:13+ 拍"Phase 3-4 一气呵成")
// 对标旧版 alpha9 WechatAIBot.Core/Pipeline/ReplyPipeline.cs (L1-295)
// 老板 8/25 08:54+ 调整: 删除 intent.rs (转人工/敏感词/价格意图) + safety.rs
//   微信不是电商平台, 本来就是模仿人, 不需要这些硬规则
// 保留链路 (9 步, 对标 alpha9):
//   0. 名单检查 (LookupAutoReply → 不在名单 skip)
//   0.5 dedup (md5 整段去重 60s + 买家冷却 30s + 短确认<8字放行)
//   1. KB 三档 (score>=0.85 Direct 直接用 KB 答案跳 LLM / 0.5-0.85 InPrompt 拼 prompt / None)
//   2. RAG 历史相似 (SearchSimilar topK=5)
//   3. build prompt (persona + KB context + RAG)
//   4. LLM 调用 (maxTokens 256)
//   5. 300 字符截断
//   6. dead-loop 检测 (10 条相同回复暂停)
//   7. 存 history + dedup mark
// Fallback: AI 401/network → mock reply, don't throw (对标 alpha9 L214-217)

use crate::ai::{self, AiReply};
use crate::dedup::{DedupFilter, DedupResult};
use crate::history_store::{HistoryItem, HistoryStore};
use crate::kb_context_builder::{KbContext, KbContextBuilder, KbMode};
use crate::kb_matcher::{KbEntry, KbMatcher, KbMatchResult};

/// LLM 最大 token (对标 alpha9 L209 maxTokens: 256)
const MAX_TOKENS: usize = 256;
/// 回复最大字符数 (对标 alpha9 L229-232)
const MAX_REPLY_CHARS: usize = 300;
/// dead-loop 窗口 (对标 alpha9 L33)
const DEAD_LOOP_WINDOW: usize = 10;

/// 回复结果 (对标 alpha9 ReplyResult)
#[derive(Clone, Debug)]
pub struct ReplyResult {
    /// "reply" | "kb_direct" | "skip" | "block" | "dead_loop"
    pub action: String,
    pub reply: Option<String>,
    pub reason: String,
    pub confidence: f64,
    pub latency_ms: u64,
}

impl ReplyResult {
    fn new() -> Self {
        Self {
            action: "reply".to_string(),
            reply: None,
            reason: String::new(),
            confidence: 0.0,
            latency_ms: 0,
        }
    }
}

/// 自动回复名单条目 (对标 alpha9 AutoReplyEntry: name + persona)
#[derive(Clone, Debug)]
pub struct AutoReplyEntry {
    pub name: String,
    pub persona: String,
}

/// 回复流水线 (对标 alpha9 ReplyPipeline)
pub struct ReplyPipeline {
    kb_matcher: KbMatcher,
    kb_ctx_builder: KbContextBuilder,
    dedup: DedupFilter,
    history: HistoryStore,
    /// 自动回复名单 (name + persona)
    auto_reply_list: Vec<AutoReplyEntry>,
    /// dead-loop 检测: 最近 N 条回复
    recent_replies: Vec<String>,
    /// 是否为 KB Direct 命中 (用于后续计数)
    pub last_kb_direct: bool,
}

impl ReplyPipeline {
    pub fn new(history: HistoryStore, auto_reply_list: Vec<AutoReplyEntry>) -> Self {
        Self {
            kb_matcher: KbMatcher::new(),
            kb_ctx_builder: KbContextBuilder::new(),
            dedup: DedupFilter::new(),
            history,
            auto_reply_list,
            recent_replies: Vec::new(),
            last_kb_direct: false,
        }
    }

    /// 兼容旧 List<String> 白名单 → AutoReplyList (Persona 空)
    /// 对标 alpha9 ConvertWhitelistToList (L64-67)
    pub fn from_whitelist(history: HistoryStore, whitelist: Vec<String>) -> Self {
        let entries = whitelist
            .into_iter()
            .map(|w| AutoReplyEntry { name: w, persona: String::new() })
            .collect();
        Self::new(history, entries)
    }

    /// 主处理: 对标 alpha9 ProcessAsync (L69-264)
    /// 输入: chat_title (OCR 顶部) + user_text (对方最新一条) + 可选图片路径
    /// 输出: ReplyResult
    pub fn process(
        &mut self,
        chat_title: &str,
        user_text: &str,
        image_path: Option<&str>,
    ) -> ReplyResult {
        let sw = std::time::Instant::now();
        let mut result = ReplyResult::new();
        crate::runtime_log::info(&format!(
            "[pipeline] process START chat='{}' user='{}'",
            chat_title, user_text
        ));

        // 0. 名单检查 (对标 alpha9 L77-90) — 空名单最严模式, 全部 skip
        let (in_list, persona) = self.lookup_auto_reply(chat_title);
        if !in_list {
            let mode = if self.auto_reply_list.is_empty() {
                "empty (most strict, v2.2.2 boss)"
            } else {
                &format!("in {} chats", self.auto_reply_list.len())
            };
            result.action = "skip".to_string();
            result.reason = format!(
                "whitelist: chat='{}' not in auto-reply list ({})",
                if chat_title.is_empty() { "?" } else { chat_title },
                mode
            );
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::info(&format!("[pipeline] 步骤0 SKIP: {}", result.reason));
            return result;
        }
        crate::runtime_log::info(&format!("[pipeline] 步骤0 OK: 名单命中, persona='{}'", persona));

        // 0.5 dedup + cooldown (对标 alpha9 L118-126)
        let dedup_result = self.dedup.check("wechat_user", user_text);
        if dedup_result == DedupResult::SkipDuplicate || dedup_result == DedupResult::SkipCooldown {
            result.action = "block".to_string();
            result.reason = format!("dedup_{:?}", dedup_result);
            result.latency_ms = sw.elapsed().as_millis() as u64;
            crate::runtime_log::info(&format!("[pipeline] 步骤0.5 BLOCK: {}", result.reason));
            return result;
        }
        crate::runtime_log::info("[pipeline] 步骤0.5 OK: 通过 dedup");

        // 1. KB 三档 (对标 alpha9 L160-197)
        // 老板 8/15 02:56+ 拍板: 关键词命中优先; 8/15 03:00+ 拍板: Direct 直接采用跳 LLM
        let mut kb_prompt_context: Option<String> = None;
        let kb_entries = self.load_kb_entries();
        let kb_matches = KbMatcher::search(&kb_entries, user_text, 3);
        let kb_ctx = KbContextBuilder::build(kb_matches);
        crate::runtime_log::info(&format!(
            "[pipeline] 步骤1 KB: {} entries 总, mode={:?}, top_score={:.2}",
            kb_entries.len(),
            kb_ctx.mode,
            kb_ctx.top_match.as_ref().map(|m| m.score).unwrap_or(0.0)
        ));

        if kb_ctx.mode == KbMode::Direct {
            if let Some(answer) = &kb_ctx.direct_answer {
                result.reply = Some(answer.clone());
                result.action = "kb_direct".to_string();
                result.reason = format!(
                    "kb_direct:{}({:.2})",
                    kb_reason_name(&kb_ctx),
                    kb_ctx.top_match.as_ref().map(|m| m.score).unwrap_or(0.0)
                );
                result.confidence = kb_ctx.top_match.as_ref().map(|m| m.score).unwrap_or(1.0);
                result.latency_ms = sw.elapsed().as_millis() as u64;
                self.last_kb_direct = true;
                self.dedup.mark_replied("wechat_user", Some(user_text));
                crate::runtime_log::info(&format!(
                    "[pipeline] 步骤1 KB Direct: '{}' (跳过 LLM)",
                    answer
                ));
                return result;
            }
        }
        if kb_ctx.mode == KbMode::InPrompt {
            kb_prompt_context = kb_ctx.prompt_block.clone();
            result.reason = format!(
                "kb_inprompt:{}({:.2})",
                kb_reason_name(&kb_ctx),
                kb_ctx.top_match.as_ref().map(|m| m.score).unwrap_or(0.0)
            );
            crate::runtime_log::info(&format!("[pipeline] 步骤1 KB InPrompt: 拼 prompt, {}", result.reason));
        }

        // 2. RAG 历史相似 (对标 alpha9 L200, topK=5)
        let rag_items = self
            .history
            .search_similar(user_text, 5)
            .unwrap_or_default();
        crate::runtime_log::info(&format!("[pipeline] 步骤2 RAG: 拿到 {} 条历史相似", rag_items.len()));

        // 3. build prompt (persona + KB context + RAG, 对标 alpha9 L203)
        let (system_prompt, user_prompt) = ai::build_prompt_v2(
            if persona.is_empty() { "你是微信 AI 助手, 模仿真人语气, 简短回复" } else { &persona },
            user_text,
            &kb_ctx,
            &rag_items,
        );
        crate::runtime_log::debug(&format!("[pipeline] 步骤3: system_prompt.len={}, user_prompt.len={}", system_prompt.len(), user_prompt.len()));

        // 4. LLM 调用 (对标 alpha9 L206-217, maxTokens 256)
        crate::runtime_log::info("[pipeline] 步骤4: LLM 调用开始");
        let llm_resp = self.call_llm(&system_prompt, &user_prompt);
        crate::runtime_log::info(&format!(
            "[pipeline] 步骤4: LLM 返回 {}",
            if llm_resp.is_some() { "OK" } else { "FAIL → mock fallback" }
        ));

        let llm_resp = match llm_resp {
            Some(text) => text,
            None => {
                // LLM 失败 → mock reply (对标 alpha9 L214-217)
                result.reason = if result.reason.is_empty() {
                    "llm_fallback_mock".to_string()
                } else {
                    format!("{}+llm_fallback_mock", result.reason)
                };
                "好的, 收到您的消息~".to_string()
            }
        };

        // 5. 300 字符截断 (对标 alpha9 L229-232)
        let reply_text = truncate_chars(&llm_resp, MAX_REPLY_CHARS);
        crate::runtime_log::info(&format!("[pipeline] 步骤5: 截断后 {} 字符", reply_text.chars().count()));

        result.reply = Some(reply_text.clone());
        result.confidence = 0.8;
        result.latency_ms = sw.elapsed().as_millis() as u64;

        // 6. dead-loop 检测 (对标 alpha9 L238-247)
        self.recent_replies.push(reply_text.clone());
        self.trim_recent();
        if self.detect_dead_loop() {
            result.action = "dead_loop".to_string();
            result.reason = "dead_loop_detected".to_string();
            result.reply = Some("自动回复已暂停, 请稍后再试~".to_string());
            crate::runtime_log::warn("[pipeline] 步骤6: DEAD LOOP 检测, 暂停");
            return result;
        }
        crate::runtime_log::info("[pipeline] 步骤6: 无 dead_loop");

        // 7. 存 history + dedup mark (对标 alpha9 L250-251)
        if let Err(e) = self.history.save(user_text, &reply_text, "auto") {
            crate::runtime_log::warn(&format!("[pipeline] 步骤7: history.save 失败: {}", e));
        }
        self.dedup.mark_replied("wechat_user", Some(user_text));
        crate::runtime_log::info("[pipeline] 步骤7: 存 history + dedup mark OK");

        crate::runtime_log::info(&format!(
            "[pipeline] process DONE action={} latency={}ms reply='{}'",
            result.action,
            result.latency_ms,
            reply_text
        ));
        result
    }

    /// 查 AutoReply 名单 (对标 alpha9 LookupAutoReply L284-294)
    fn lookup_auto_reply(&self, chat_key: &str) -> (bool, String) {
        if chat_key.is_empty() {
            return (false, String::new());
        }
        let chat_lower = chat_key.to_lowercase();
        for entry in &self.auto_reply_list {
            if entry.name.trim().is_empty() {
                continue;
            }
            if chat_lower.contains(&entry.name.to_lowercase()) {
                return (true, entry.persona.clone());
            }
        }
        (false, String::new())
    }

    /// 加载 KB 条目 (从 kb.rs 的统一检索结果转成 KbEntry 数组)
    /// 对标 alpha9 KbStore.List()
    fn load_kb_entries(&self) -> Vec<KbEntry> {
        crate::kb::kb_entries_snapshot()
    }

    /// LLM 调用 (对标 alpha9 LlmClient.ChatAsync, 走现有 ai.rs AI_CLIENT)
    fn call_llm(&self, system_prompt: &str, user_prompt: &str) -> Option<String> {
        let request = ai::AiRequest {
            query: user_prompt.to_string(),
            kb_answer: None,
            persona: system_prompt.to_string(),
            chat_id: "wechat_main".to_string(),
            reply_style: "warm".to_string(),
            ai_name: "小智".to_string(),
        };
        // ai.rs 的 ai_call_media 接收 &str query, 返回 AiReply
        let reply: AiReply = match ai::AI_CLIENT.ai_call_media(request) {
            Ok(r) => {
                crate::runtime_log::debug(&format!("[pipeline] LLM 返回 {} 字符", r.text.len()));
                r
            }
            Err(e) => {
                crate::runtime_log::err(&format!("[pipeline] LLM FAIL: {}", e));
                return None;
            }
        };
        Some(reply.text)
    }

    fn trim_recent(&mut self) {
        if self.recent_replies.len() > DEAD_LOOP_WINDOW {
            self.recent_replies.remove(0);
        }
    }

    fn detect_dead_loop(&self) -> bool {
        if self.recent_replies.len() < DEAD_LOOP_WINDOW {
            return false;
        }
        let first = &self.recent_replies[0];
        self.recent_replies.iter().all(|r| r == first)
    }
}

/// 截断到 max_chars 字符 (对标 alpha9 L229-232: llmResp[..300])
fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() > max_chars {
        s.chars().take(max_chars).collect()
    } else {
        s.to_string()
    }
}

/// KB 命中原因名 (用于 reason 输出)
fn kb_reason_name(ctx: &KbContext) -> String {
    match ctx.top_match.as_ref() {
        Some(m) => match m.reason {
            crate::kb_matcher::KbMatchReason::KeywordHit => "关键词".to_string(),
            crate::kb_matcher::KbMatchReason::ExactMatch => "精确".to_string(),
            crate::kb_matcher::KbMatchReason::FuzzyMatch => "模糊".to_string(),
        },
        None => "无".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_history() -> HistoryStore {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "pipeline_test_{}.db",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        HistoryStore::new(p).unwrap()
    }

    #[test]
    fn test_empty_whitelist_most_strict() {
        // 空名单 → 最严模式 (v2.2.2 老板拍板), 全 skip
        let h = temp_history();
        let mut p = ReplyPipeline::new(h, vec![]);
        let r = p.process("李女士", "你好", None);
        assert_eq!(r.action, "skip");
        assert!(r.reason.contains("empty"));
    }

    #[test]
    fn test_not_in_whitelist_skip() {
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "李女士".into(), persona: "温柔".into() }];
        let mut p = ReplyPipeline::new(h, list);
        let r = p.process("张三", "你好", None);
        assert_eq!(r.action, "skip");
    }

    #[test]
    fn test_in_whitelist_passes() {
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "李女士".into(), persona: "温柔".into() }];
        let mut p = ReplyPipeline::new(h, list);
        // 在名单 → 不 skip; 走 KB (无匹配) → RAG (空) → LLM (mock fallback)
        let r = p.process("李女士", "你好呀", None);
        assert_ne!(r.action, "skip");
        // LLM 失败 → mock reply
        assert!(r.reply.is_some());
    }

    #[test]
    fn test_kb_direct_hit() {
        // 关键词命中 (score>=0.85) → 直接用 KB 答案
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "李女士".into(), persona: "".into() }];
        let mut p = ReplyPipeline::new(h, list);
        // 直接调内部 KB 匹配逻辑验证 (不依赖真实数据)
        let entries = vec![KbEntry {
            id: 1,
            question: "价格".into(),
            answer: "99元".into(),
            keywords: "价格,多少钱".into(),
            hit_count: 0,
        }];
        let matches = KbMatcher::search(&entries, "多少钱", 3);
        assert!(!matches.is_empty());
        let ctx = KbContextBuilder::build(matches);
        assert_eq!(ctx.mode, KbMode::Direct);
        assert_eq!(ctx.direct_answer.as_deref(), Some("99元"));
    }

    #[test]
    fn test_truncate_300() {
        let long = "长".repeat(500);
        let t = truncate_chars(&long, 300);
        assert_eq!(t.chars().count(), 300);
    }

    #[test]
    fn test_dead_loop_detection() {
        let h = temp_history();
        let list = vec![AutoReplyEntry { name: "李女士".into(), persona: "".into() }];
        let mut p = ReplyPipeline::new(h, list);
        // 模拟 10 条相同回复
        for _ in 0..DEAD_LOOP_WINDOW {
            p.recent_replies.push("相同回复".to_string());
        }
        assert!(p.detect_dead_loop());
    }

    #[test]
    fn test_history_save_and_rag() {
        let h = temp_history();
        h.save("发货时间", "3天内", "auto").unwrap();
        let items = h.search_similar("发货", 5).unwrap();
        assert!(!items.is_empty());
        assert_eq!(items[0].bot_reply, "3天内");
    }
}
