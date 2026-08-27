// 批 A v4: AI 端点切到 6000 wechatbot-ai (老板 8/25 21:01+ 拍)
// 老板 8/25 20:58+ wechatbot-ai v1.1.0 上线 (5 key 池轮询 + cooldown 30s, Desktop/glm-4.txt)
// 路径: POST https://dingdang.asia/ai-proxy/v1/chat/completions
//   鉴权: Authorization: Bearer <wechatbot-auth JWT>(HS256, 24h)
//   请求: {model, messages, max_tokens}  (OpenAI 兼容)
//   响应: {choices:[{message:{content:"..."}},...]}  (OpenAI 兼容)
// 后端: 5 智谱 key 池 round-robin, 失败/429 切下一个 cooldown 30s, vision 自动 (body 含 image_url → glm-4v-flash, 否则 glm-4-flash)
// 鉴权: 客户端零 key (老板 8/18 13:33+ 拍) — license 走 JwtAddon 6001 (license_key + hwid → JWT), 但 ai_call 端点本身不要 JWT
// 错误 fallback: 网络/超时/限流 → 返 KB answer 或本地默认 (不抛)
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Serialize)]
pub struct AiRequest {
    pub query: String,
    pub kb_answer: Option<String>,
    pub persona: String,
    pub chat_id: String,
    pub reply_style: String,
    pub ai_name: String,
}

/// Phase D: AI 回复 + 要发送的文件/图片列表
#[derive(Clone, Debug, Default, Serialize)]
pub struct AiReply {
    pub text: String,
    /// 相对 data/ 的路径, 如 "data/media/images/foo.png"
    pub media_refs: Vec<String>,
}

/// 解析 AI 回复中的 [SEND_FILE:path] / [SEND_IMAGE:path] 标记, 从文本剥离
/// 返回 (干净文本, media_refs)
/// 老板 8/27 17:14+ P0: watcher 发送链路调用 (素材发送之前无人执行, 素材功能瘫痪根因)
pub fn extract_media_refs(reply: &str) -> (String, Vec<String>) {
    let mut refs = Vec::new();
    let mut clean_lines = Vec::new();
    for line in reply.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("[SEND_FILE:") {
            let path = rest.trim_end_matches(']').trim();
            if !path.is_empty() {
                refs.push(path.to_string());
                continue;
            }
        }
        if let Some(rest) = trimmed.strip_prefix("[SEND_IMAGE:") {
            let path = rest.trim_end_matches(']').trim();
            if !path.is_empty() {
                refs.push(path.to_string());
                continue;
            }
        }
        clean_lines.push(line.to_string());
    }
    (clean_lines.join("\n").trim().to_string(), refs)
}

#[derive(Clone, Debug, Deserialize)]
struct OpenAiChoice {
    message: Option<OpenAiMessage>,
}
#[derive(Clone, Debug, Deserialize)]
struct OpenAiMessage {
    content: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
struct OpenAiResp {
    choices: Option<Vec<OpenAiChoice>>,
    #[serde(default)]
    error: Option<serde_json::Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersonaPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub description: String,
    pub system_prompt: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersonaStore {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub presets: Vec<PersonaPreset>,
}

impl PersonaStore {
    pub fn load() -> Self {
        let path = crate::screenshot::data_path("persona.json");
        match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }
    pub fn get_active(&self) -> Option<&PersonaPreset> {
        self.presets.iter().find(|p| p.id == self.active)
    }
    pub fn get_by_id(&self, id: &str) -> Option<&PersonaPreset> {
        self.presets.iter().find(|p| p.id == id)
    }
}

#[derive(Default)]
struct AiState {
    personas: Option<PersonaStore>,
}

#[derive(Clone)]
pub struct AiClient {
    state: Arc<Mutex<AiState>>,
    http: reqwest::blocking::Client,
}

impl AiClient {
    pub fn new() -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("ai http client build");
        Self { state: Arc::new(Mutex::new(AiState::default())), http }
    }

    pub fn load_personas(&self) {
        let p = PersonaStore::load();
        let mut s = self.state.lock();
        s.personas = Some(p);
    }

    pub fn list_presets(&self) -> Vec<PersonaPreset> {
        let s = self.state.lock();
        s.personas.as_ref().map(|p| p.presets.clone()).unwrap_or_default()
    }

    pub fn active_persona(&self) -> PersonaPreset {
        let s = self.state.lock();
        s.personas.as_ref()
            .and_then(|p| p.get_active().cloned())
            .unwrap_or_else(|| PersonaPreset {
                id: "default".into(),
                name: "默认客服".into(),
                scene: "客服".into(),
                icon: "💬".into(),
                description: "fallback".into(),
                system_prompt: "你是微信 AI 客服。短句 1-2 句, 偶尔 emoji, 温度 0.7。".into(),
            })
    }

    pub fn set_active(&self, id: &str) {
        let mut s = self.state.lock();
        if let Some(p) = s.personas.as_mut() {
            p.active = id.to_string();
            let path = crate::screenshot::data_path("persona.json");
            if let Ok(s_json) = serde_json::to_string_pretty(p) {
                let _ = std::fs::write(path, s_json);
            }
        }
    }

    /// 调 /license-server/api/llm/chat (OpenAI 兼容), 失败 fallback KB answer
    /// 老板 8/19 10:38+ 拍 vision 自动: body 含 image_url → glm-4v-flash, 否则 glm-4-flash (后端自动检测)
    pub fn ai_call(&self, req: AiRequest) -> Result<String, String> {
        Ok(self.ai_call_media(req)?.text)
    }

    /// Phase D: 返回 text + media_refs (AI 按联系人要求发文件/图片)
    /// 解析 AI 回复中的 [SEND_FILE:相对路径] / [SEND_IMAGE:相对路径] 标记
    pub fn ai_call_media(&self, req: AiRequest) -> Result<AiReply, String> {
        // 老板 8/26 12:59 拍板: 套餐未激活 → 所有回复走兜底, 不调云端 AI
        // UI 会提示 "未激活状态, 回复均为兜底回复"
        if !crate::auth::license_active_cached() {
            let _ = &req; // 未激活不消耗上下文
            return Ok(AiReply {
                text: crate::auth::fallback_reply().to_string(),
                media_refs: vec![],
            });
        }

        // 1. 构造 messages (persona system + context history + user + media 可用清单)
        let persona = self.active_persona();
        let mut system = persona.system_prompt.clone();

        // 1.1 附加素材库清单 (Phase D: AI 知道有哪些文件/图片可发)
        let media_hint = crate::media::media_list();
        if !media_hint.is_empty() {
            let mut hint = String::from("\n\n[可用素材库, 客户要求发资料时按需选择]:\n");
            for m in media_hint {
                hint.push_str(&format!("- {} ({}): {}\n", m.filename, m.kind, m.kb_q));
            }
            hint.push_str("[发送规则]: 若客户明确要求发送文件/图片/资料, 且素材库有匹配,\n\
                           回复末尾追加标记 [SEND_FILE:data/media/files/文件名] 或 [SEND_IMAGE:data/media/images/文件名]。\n\
                           若没找到匹配, 回复: 目前没有这份资料, 我让老板补上。不追加标记。\n\
                           标记一行一个, 不要写在正文里。");
            system.push_str(&hint);
        }

        let messages = crate::context::CONTEXT.build_messages(
            &req.chat_id,
            &system,
            &req.query,
        );

        // 2. 构造 OpenAI 兼容 req
        let body = serde_json::json!({
            "model": "glm-4-flash",  // 后端 vision 自动切换 glm-4v-flash
            "messages": messages,
            "max_tokens": 256,
            "temperature": 0.7,
        });

        // 3. 拿 endpoint (从 config.json, 走 license-server)
        let endpoint = read_config_endpoint()
            .ok_or("config.json ai.endpoint missing")?;
        let url = format!("{}/v1/chat/completions", endpoint.trim_end_matches('/'));

        // 4. 调 (带 Authorization: Bearer <JWT>, 6000 wechatbot-ai 验签 HS256)
        let token = crate::auth::AUTH_CLIENT.ensure_token()
            .map_err(|e| format!("ai no token: {}", e))?;
        let resp = self.http.post(&url)
            .json(&body)
            .bearer_auth(&token)
            .send()
            .map_err(|e| format!("ai send: {}", e))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("ai read: {}", e))?;
        if !status.is_success() {
            return Err(format!("ai HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
        }
        self.parse_and_fallback_media(text, &req)
    }

    fn parse_and_fallback_media(&self, body: String, req: &AiRequest) -> Result<AiReply, String> {
        let parsed: OpenAiResp = serde_json::from_str(&body)
            .map_err(|e| format!("ai parse: {} body={}", e, &body.chars().take(200).collect::<String>()))?;
        if let Some(err) = parsed.error {
            eprintln!("[WechatAIBot-Rust] ai biz error: {:?}", err);
            let text = req.kb_answer.clone().unwrap_or_else(|| {
                format!("[AI 暂不可用, 已切换本地知识库] {}", req.query)
            });
            return Ok(AiReply { text, media_refs: vec![] });
        }
        let content = parsed.choices.into_iter().flatten()
            .filter_map(|c| c.message)
            .filter_map(|m| m.content)
            .next()
            .unwrap_or_default();
        let raw = content.trim().to_string();
        if raw.is_empty() {
            let text = req.kb_answer.clone().unwrap_or_else(|| "亲, 我先帮您看一下~".to_string());
            return Ok(AiReply { text, media_refs: vec![] });
        }

        // 解析 [SEND_FILE:path] / [SEND_IMAGE:path] 标记, 从回复中剥离
        let (text, media_refs) = extract_media_refs(&raw);

        // 5. 写入上下文 (user + assistant 两条, 不含标记)
        let chat_id = req.chat_id.clone();
        let user_msg = crate::context::ChatMessage { role: "user".into(), content: req.query.clone() };
        let asst_msg = crate::context::ChatMessage { role: "assistant".into(), content: text.clone() };
        crate::context::CONTEXT.push(&chat_id, user_msg);
        crate::context::CONTEXT.push(&chat_id, asst_msg);
        Ok(AiReply { text, media_refs })
    }
}

/// 读 config.json 的 ai.endpoint (跟 v3 铁律"用户自填 endpoint")
/// 8/25 老板拍板: 默认 https://dingdang.asia/ai-proxy (走 6000 wechatbot-ai + 5 key 池)
fn read_config_endpoint() -> Option<String> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).ok()?;
    let v: Value = serde_json::from_str(&s).ok()?;
    if let Some(ep) = v.get("ai").and_then(|a| a.get("endpoint")).and_then(|e| e.as_str()) {
        return Some(ep.to_string());
    }
    // 默认值: wechatbot-ai 通过 dingdang.asia/ai-proxy 443 subpath 暴露
    Some("https://dingdang.asia/ai-proxy".to_string())
}

pub static AI_CLIENT: once_cell::sync::Lazy<AiClient> =
    once_cell::sync::Lazy::new(|| {
        let c = AiClient::new();
        c.load_personas();
        c
    });

// ====== Phase B: LLM 总结为结构化 KB ======
// 老板 8/24 21:36+ 拍"图片 OCR LLM 总结为结构化 KB"
// 输入: OCR 文本 / 文档段落 / 长文本 (≤ 2000 字)
// 输出: KbEntry { q, a, keywords, category, priority }
// 失败 fallback: q/a 用原文前 30/200 字, keywords 留空

/// 从 LLM 回复解析为 KbEntry (纯函数, 可单测)
pub fn parse_llm_kb_reply(reply: &str, fallback_text: &str) -> Result<crate::kb::KbEntry, String> {
    let cleaned = strip_markdown_fence(reply);

    // 尝试解析严格 JSON
    let parsed: Result<crate::kb::KbEntry, _> = serde_json::from_str(&cleaned);
    let mut entry = match parsed {
        Ok(e) => e,
        Err(e) => {
            // 失败: 用原文前 30/200 字作为 q/a
            let q: String = fallback_text.chars().take(30).collect();
            let a: String = fallback_text.chars().take(200).collect();
            crate::kb::KbEntry {
                q: if q.is_empty() { "(无内容)".into() } else { q },
                a: if a.is_empty() { fallback_text.to_string() } else { a },
                keywords: vec![],
                category: "未分类".into(),
                priority: 3,
                source: "auto_raw".into(),
                created_at: now_unix(),
                source_ref: "".into(),
            }
        }
    };

    // 兜底: q/a/keywords/category/priority 缺失/越界
    if entry.q.trim().is_empty() {
        entry.q = fallback_text.chars().take(30).collect::<String>().trim().to_string();
        if entry.q.is_empty() { entry.q = "(无问题)".into(); }
    }
    if entry.a.trim().is_empty() {
        entry.a = fallback_text.chars().take(200).collect::<String>().trim().to_string();
    }
    if entry.keywords.is_empty() {
        entry.keywords = extract_keywords_fallback(fallback_text);
    }
    if entry.category.is_empty() { entry.category = "未分类".into(); }
    if !(1..=5).contains(&entry.priority) { entry.priority = 3; }

    Ok(entry)
}

fn strip_markdown_fence(s: &str) -> String {
    let s = s.trim();
    if s.starts_with("```") {
        // 去掉 ```json ... ``` 包裹
        let body = s.trim_start_matches("```").trim_start_matches("json").trim_start_matches("JSON");
        body.trim_end_matches("```").trim().to_string()
    } else {
        s.to_string()
    }
}

fn extract_keywords_fallback(text: &str) -> Vec<String> {
    // 简化: 提取前 5 个 >= 2 字的独特词
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if w.chars().count() >= 2 && !seen.contains(w) {
            seen.insert(w.to_string());
            out.push(w.to_string());
            if out.len() >= 5 { break; }
        }
    }
    out
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 调 LLM 总结文本为 KbEntry, 并写入自动 KB
/// source: "auto_image" / "auto_doc" / "auto_text"
/// source_ref: "image:相对路径" / "doc:相对路径" 等
pub fn llm_summarize_to_kb(text: &str, source: &str, source_ref: &str) -> Result<crate::kb::KbEntry, String> {
    if text.trim().is_empty() {
        return Err("empty text".into());
    }

    // 1. 限 2000 字 (LLM context)
    let text_trim = text.chars().take(2000).collect::<String>();

    // 2. Prompt (中文, 要求严格 JSON)
    let prompt = format!(
        "你是知识库提取专家。从以下文本提取 1 条结构化 KB 条目。\n\
         必须返回严格 JSON (不要 markdown 代码块):\n\
         {{\n\
           \"q\": \"客户可能问的问题 (10-30 字)\",\n\
           \"a\": \"答案 (50-200 字, 直接准确)\",\n\
           \"keywords\": [\"关键词1\", \"关键词2\", \"关键词3\"],\n\
           \"category\": \"产品|价格|服务|政策|其他\",\n\
           \"priority\": 1-5\n\
         }}\n\
         \n文本:\n{}",
        text_trim
    );

    // 3. 调 AI (复用 AI_CLIENT)
    let reply = AI_CLIENT.ai_call(AiRequest {
        query: prompt,
        kb_answer: None,
        persona: "default".into(),
        chat_id: format!("kb_summarize:{}", now_unix()),
        reply_style: "json".into(),
        ai_name: "KB".into(),
    })?;

    // 4. 解析
    let mut entry = parse_llm_kb_reply(&reply, &text_trim)?;

    // 5. 填入 source/source_ref/created_at
    entry.source = source.to_string();
    entry.source_ref = source_ref.to_string();
    entry.created_at = now_unix();

    // 6. 写入自动 KB
    crate::kb::kb_auto_add(entry.clone())?;

    // 7. 自动保存 (防止 EXE 退出丢失)
    let save_path = crate::screenshot::data_path("kb_auto.json");
    let _ = crate::kb::kb_auto_save(&save_path.to_string_lossy());

    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kb::KbEntry;

    #[test]
    fn parse_strict_json() {
        let reply = r#"{"q":"Model 3 续航","a":"约 600km","keywords":["model3","续航"],"category":"产品","priority":4}"#;
        let e = parse_llm_kb_reply(reply, "fallback").unwrap();
        assert_eq!(e.q, "Model 3 续航");
        assert_eq!(e.a, "约 600km");
        assert_eq!(e.keywords, vec!["model3", "续航"]);
        assert_eq!(e.category, "产品");
        assert_eq!(e.priority, 4);
    }

    #[test]
    fn parse_markdown_fenced_json() {
        let reply = "```json\n{\"q\":\"价格\",\"a\":\"面议\",\"keywords\":[\"价格\"],\"category\":\"价格\",\"priority\":3}\n```";
        let e = parse_llm_kb_reply(reply, "fallback").unwrap();
        assert_eq!(e.q, "价格");
        assert_eq!(e.priority, 3);
    }

    #[test]
    fn parse_invalid_json_uses_fallback() {
        let reply = "not json at all";
        let fb = "这是 fallback 文本, 用于兜底";
        let e = parse_llm_kb_reply(reply, fb).unwrap();
        assert_eq!(e.source, "auto_raw");
        assert!(e.q.contains("fallback"));
        assert!(e.a.contains("fallback"));
    }

    #[test]
    fn parse_priority_out_of_range_clamped() {
        let reply = r#"{"q":"x","a":"y","keywords":[],"category":"","priority":99}"#;
        let e = parse_llm_kb_reply(reply, "fb").unwrap();
        assert_eq!(e.priority, 3);
    }

    #[test]
    fn parse_empty_fields_filled() {
        let reply = r#"{"q":"","a":"","keywords":[],"category":"","priority":0}"#;
        let e = parse_llm_kb_reply(reply, "fb text 内容").unwrap();
        assert!(!e.q.is_empty());
        assert!(!e.a.is_empty());
        assert!(!e.keywords.is_empty());
    }

    #[test]
    fn kb_entry_serialization() {
        let e = KbEntry {
            q: "test".into(), a: "test a".into(),
            keywords: vec!["k1".into()],
            category: "test".into(),
            priority: 3,
            source: "auto_image".into(),
            created_at: 1234567890,
            source_ref: "image:foo.png".into(),
        };
        let json = serde_json::to_string(&e).unwrap();
        let e2: KbEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(e.q, e2.q);
        assert_eq!(e.source, e2.source);
        assert_eq!(e.source_ref, e2.source_ref);
    }

    #[test]
    fn extract_media_refs_parses_file_and_image() {
        let reply = "好的，这是资料\n[SEND_FILE:data/media/files/价格表.pdf]\n[SEND_IMAGE:data/media/images/model4.png]";
        let (text, refs) = extract_media_refs(reply);
        assert_eq!(text, "好的，这是资料");
        assert_eq!(refs, vec!["data/media/files/价格表.pdf", "data/media/images/model4.png"]);
    }

    #[test]
    fn extract_media_refs_keeps_plain_reply() {
        let (text, refs) = extract_media_refs("普通回复");
        assert_eq!(text, "普通回复");
        assert!(refs.is_empty());
    }

    #[test]
    fn extract_media_refs_handles_inline_bracket() {
        // 标记独立一行是规范 (AI prompt 已要求), inline 场景剥离后正文保留
        let (text, refs) = extract_media_refs("[SEND_FILE:data/a.txt]\n正文继续");
        assert_eq!(text, "正文继续");
        assert_eq!(refs, vec!["data/a.txt"]);
    }
}

// 保留旧 build_prompt 兼容 (主循环可能还在用)
pub fn build_prompt(query: &str, kb_answer: Option<&str>) -> String {
    let mut p = String::from("你是微信 AI 客服。短句 1-2 句, 偶尔 emoji, 温度 0.7。\n");
    p.push_str(&format!("用户: {}\n", query));
    if let Some(a) = kb_answer {
        p.push_str(&format!("参考知识: {}\n", a));
    }
    p.push_str("回复:");
    p
}

// ────────────────────────────────────────────────────────────────────
// Phase 2: 新版 build_prompt_v2 - 严格对标 alpha9 WechatAIBot.AI/PromptBuilder.cs
// 8/15 02:56+ 老板拍板: KB 命中, 提示词 + KB 一起给 AI 作为上下文
// 8/15 03:00+ 老板拍板: KB Direct 模式直接用 KB 答案, 不调 LLM
// 8/15 03:00+ 老板拍板: RAG 历史相似条拼到 user message 后面
// ────────────────────────────────────────────────────────────────────

use crate::history_store::HistoryItem;
use crate::kb_context_builder::KbContext;

/// 单条 RAG 历史格式化（对齐 alpha9 PromptBuilder L72-77）
fn format_rag_item(idx: usize, item: &HistoryItem) -> String {
    let mut s = format!(
        "{}. 用户: {}\n   我曾回复: {}",
        idx,
        item.user_msg,
        item.bot_reply
    );
    if !item.source.is_empty() && item.source != "auto" {
        s.push_str(&format!(" [来源:{}]", item.source));
    }
    s.push('\n');
    s
}

/// Phase 2 新版 prompt 构建（对齐 alpha9 PromptBuilder.BuildAsync L48-81）
/// 输入: persona (人设) + 用户消息 + KB 上下文 (Direct/InPrompt/None) + RAG 历史
/// 输出: (system_prompt, user_prompt)
/// 注意: Direct 模式 caller 应该不调 LLM, 直接用 kb_ctx.direct_answer
pub fn build_prompt_v2(
    persona: &str,
    user_msg: &str,
    kb_ctx: &KbContext,
    rag_items: &[HistoryItem],
) -> (String, String) {
    // system prompt: 人设 + (可选) KB InPrompt 块
    let mut sys = String::from(persona);
    if kb_ctx.has_prompt_context() {
        sys.push_str("\n\n");
        sys.push_str(kb_ctx.prompt_block.as_deref().unwrap_or(""));
    }

    // user prompt: 用户消息 + (可选) RAG 历史
    let mut user = format!("用户: {}\n", user_msg);
    if !rag_items.is_empty() {
        user.push_str("\n以下是我过去回答过的相似对话, 可参考语气和风格:\n");
        for (i, item) in rag_items.iter().take(3).enumerate() {
            user.push_str(&format_rag_item(i + 1, item));
        }
    }
    user.push_str("\n回复:");

    (sys, user)
}

/// Phase 2 helper: 根据 KB 模式决定是否需要调 LLM
/// Direct 模式 → false (直接用 kb_ctx.direct_answer)
/// InPrompt/None 模式 → true (调 LLM)
pub fn kb_mode_skips_llm(kb_ctx: &KbContext) -> bool {
    kb_ctx.mode == crate::kb_context_builder::KbMode::Direct
        && kb_ctx.direct_answer.is_some()
}

#[cfg(test)]
mod phase2_tests {
    use super::*;
    use crate::kb_context_builder::{KbContext, KbMode};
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

    #[test]
    fn test_build_prompt_v2_no_kb_no_rag() {
        let kb_ctx = KbContext::empty();
        let (sys, user) = build_prompt_v2("你是小助手", "你好", &kb_ctx, &[]);
        assert_eq!(sys, "你是小助手");
        assert!(user.contains("用户: 你好"));
        assert!(user.contains("回复:"));
        assert!(!user.contains("以下是我过去"));
    }

    #[test]
    fn test_build_prompt_v2_with_kb_in_prompt() {
        let mut kb_ctx = KbContext::empty();
        kb_ctx.mode = KbMode::InPrompt;
        kb_ctx.prompt_block = Some("知识库参考:\n1. Q: 价格\n   参考回答: 99元".to_string());
        let (sys, _) = build_prompt_v2("你是小助手", "多少钱", &kb_ctx, &[]);
        assert!(sys.contains("知识库参考"));
        assert!(sys.contains("99元"));
    }

    #[test]
    fn test_build_prompt_v2_with_rag() {
        let kb_ctx = KbContext::empty();
        let rag = vec![HistoryItem {
            id: 1,
            user_msg: "发货时间?".to_string(),
            bot_reply: "3天内".to_string(),
            source: "manual".to_string(),
            created_at: "2026-08-25T00:00:00Z".to_string(),
        }];
        let (_, user) = build_prompt_v2("你是小助手", "什么时候发货", &kb_ctx, &rag);
        assert!(user.contains("以下是我过去"));
        assert!(user.contains("发货时间"));
        assert!(user.contains("3天内"));
        assert!(user.contains("来源:manual"));
    }

    #[test]
    fn test_kb_mode_skips_llm_direct() {
        let mut kb_ctx = KbContext::empty();
        kb_ctx.mode = KbMode::Direct;
        kb_ctx.direct_answer = Some("99元".to_string());
        assert!(kb_mode_skips_llm(&kb_ctx));
    }

    #[test]
    fn test_kb_mode_skips_llm_inprompt() {
        let mut kb_ctx = KbContext::empty();
        kb_ctx.mode = KbMode::InPrompt;
        kb_ctx.prompt_block = Some("block".to_string());
        assert!(!kb_mode_skips_llm(&kb_ctx));
    }

    #[test]
    fn test_kb_mode_skips_llm_none() {
        let kb_ctx = KbContext::empty();
        assert!(!kb_mode_skips_llm(&kb_ctx));
    }

    #[test]
    fn test_direct_no_direct_answer() {
        // Direct mode 但没有 direct_answer → 不能 skip
        let mut kb_ctx = KbContext::empty();
        kb_ctx.mode = KbMode::Direct;
        // direct_answer is None
        assert!(!kb_mode_skips_llm(&kb_ctx));
    }
}
