// 批 A v2: AI 端点接通
// 老板 8/24 P0: 走 dingdong-server 真实 AI 5 key 池, 不要 mock
// 路径: POST {endpoint}/ai/reply
//   请求: {buyer_msg, kb_context, reply_style, ai_name, is_new_buyer, ...}
//   响应: {code, message, data: {reply, blocked, blocked_reason, from_kb, from_fallback, ...}}
// 后端: Qwen 优先 3s 超时切 GLM, 5 key 池自动轮询
// 鉴权: Bearer JWT (从 auth.rs 拿, 过期自动重登)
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

#[derive(Clone, Debug, Deserialize)]
struct ApiReply {
    code: i32,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    data: Option<ApiReplyData>,
}

#[derive(Clone, Debug, Deserialize)]
struct ApiReplyData {
    #[serde(default)]
    reply: String,
    #[serde(default)]
    blocked: bool,
    #[serde(default)]
    blocked_reason: String,
    #[serde(default)]
    from_kb: bool,
    #[serde(default)]
    from_fallback: bool,
    #[serde(default)]
    welcome_added: bool,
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
            // 写回 persona.json
            let path = crate::screenshot::data_path("persona.json");
            if let Ok(s_json) = serde_json::to_string_pretty(p) {
                let _ = std::fs::write(path, s_json);
            }
        }
    }

    /// 调 /cs-api/ai/reply, 失败 fallback KB answer
    pub fn ai_call(&self, req: AiRequest) -> Result<String, String> {
        // 1. 拿 JWT (过期自动重登)
        let token = crate::auth::AUTH_CLIENT.ensure_token()?;

        // 2. 构造 persona + context messages
        let persona = self.active_persona();
        let kb = req.kb_answer.clone().unwrap_or_default();
        let messages = crate::context::CONTEXT.build_messages(
            &req.chat_id,
            &persona.system_prompt,
            &req.query,
        );

        // 3. 构造后端请求 (注意: 后端 ai_reply 期望 buyer_msg + kb_context + reply_style + ai_name)
        //    我们把 messages 拼成 buyer_msg (含 system + history), kb_context 单独传
        let _buyer_msg = messages.iter()
            .filter_map(|m| {
                let role = m.get("role")?.as_str()?;
                let content = m.get("content")?.as_str()?;
                if role == "system" {
                    Some(format!("[SYSTEM]\n{}\n", content))
                } else if role == "user" {
                    Some(format!("[USER]\n{}\n", content))
                } else if role == "assistant" {
                    Some(format!("[ASSISTANT]\n{}\n", content))
                } else { None }
            })
            .collect::<Vec<_>>()
            .join("\n");
        // 末条 user 单独提取 (后端期望纯 user msg)
        let last_user = messages.iter().rev()
            .find(|m| m.get("role").and_then(|r| r.as_str()) == Some("user"))
            .and_then(|m| m.get("content")?.as_str())
            .unwrap_or(&req.query)
            .to_string();

        let body = serde_json::json!({
            "buyer_msg": last_user,
            "kb_context": if kb.is_empty() { Value::String(String::new()) } else { Value::String(kb.clone()) },
            "reply_style": req.reply_style,
            "ai_name": req.ai_name,
            "assist_reply": true,         // 老板 demo 模式: 跳过进线提示
            "first_message_enabled": false,
            "is_new_buyer": false,
        });

        // 4. 拿 endpoint
        let endpoint = crate::auth::AuthConfig::from_config_json()
            .map(|c| c.endpoint)
            .ok_or("config.json ai.endpoint missing")?;
        let url = format!("{}/ai/reply", endpoint.trim_end_matches('/'));

        // 5. 调
        let resp = self.http.post(&url)
            .header("Authorization", format!("Bearer {}", token))
            .json(&body)
            .send()
            .map_err(|e| format!("ai send: {}", e))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("ai read: {}", e))?;
        if status.as_u16() == 401 {
            // JWT 失效, 重登重试一次
            crate::auth::AUTH_CLIENT.invalidate();
            let token2 = crate::auth::AUTH_CLIENT.ensure_token()?;
            let resp2 = self.http.post(&url)
                .header("Authorization", format!("Bearer {}", token2))
                .json(&body)
                .send()
                .map_err(|e| format!("ai retry send: {}", e))?;
            let status2 = resp2.status();
            let text2 = resp2.text().map_err(|e| format!("ai retry read: {}", e))?;
            if !status2.is_success() {
                return Err(format!("ai HTTP {} (after re-login): {}", status2.as_u16(),
                    &text2.chars().take(200).collect::<String>()));
            }
            return self.parse_and_fallback(text2, &req, &persona, &messages);
        }
        if !status.is_success() {
            return Err(format!("ai HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
        }
        self.parse_and_fallback(text, &req, &persona, &messages)
    }

    fn parse_and_fallback(&self, body: String, req: &AiRequest, _persona: &PersonaPreset, _messages: &[Value]) -> Result<String, String> {
        let parsed: ApiReply = serde_json::from_str(&body)
            .map_err(|e| format!("ai parse: {} body={}", e, &body.chars().take(200).collect::<String>()))?;
        if parsed.code != 0 {
            // 后端业务错误, fallback KB
            eprintln!("[WechatAIBot-Rust] ai biz code {} msg={:?}, fallback KB", parsed.code, parsed.message);
            return Ok(req.kb_answer.clone().unwrap_or_else(|| {
                format!("[AI 暂不可用, 已切换本地知识库] {}", req.query)
            }));
        }
        let data = parsed.data.ok_or("ai no data")?;
        if data.blocked {
            // 风控拦截, 也算 OK (后端已经返 fallback 文本)
            eprintln!("[WechatAIBot-Rust] ai blocked: {}", data.blocked_reason);
        }
        let reply = data.reply;
        if reply.is_empty() {
            return Ok(req.kb_answer.clone().unwrap_or_else(|| "亲, 我先帮您看一下~".to_string()));
        }
        // 6. 写入上下文 (user + assistant 两条)
        let chat_id = req.chat_id.clone();
        let user_msg = crate::context::ChatMessage { role: "user".into(), content: req.query.clone() };
        let asst_msg = crate::context::ChatMessage { role: "assistant".into(), content: reply.clone() };
        crate::context::CONTEXT.push(&chat_id, user_msg);
        crate::context::CONTEXT.push(&chat_id, asst_msg);
        Ok(reply)
    }
}

pub static AI_CLIENT: once_cell::sync::Lazy<AiClient> =
    once_cell::sync::Lazy::new(|| {
        let c = AiClient::new();
        c.load_personas();
        c
    });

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
