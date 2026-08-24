// 批 A v3: AI 端点接通 (走 wechatbot 自建云端, 跟 dingdong 解耦)
// 老板 8/24 14:22+ 拍: 走 /license-server/api/llm/chat (WechatAIBot.Server :5000, systemd weikeai-llm-proxy)
// 老板 8/18 13:33+ 拍"自建 LLM key 池" 真实是这: ECS :5000 appsettings.json 配 5 智谱 key (bb888dcc/85ddfee5/93509eb6/22d9fd33/eed1dc17)
// 路径: POST https://dingdang.asia/license-server/api/llm/chat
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
        // 1. 构造 messages (persona system + context history + user)
        let persona = self.active_persona();
        let messages = crate::context::CONTEXT.build_messages(
            &req.chat_id,
            &persona.system_prompt,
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
        let url = format!("{}/api/llm/chat", endpoint.trim_end_matches('/'));

        // 4. 调
        let resp = self.http.post(&url)
            .json(&body)
            .send()
            .map_err(|e| format!("ai send: {}", e))?;
        let status = resp.status();
        let text = resp.text().map_err(|e| format!("ai read: {}", e))?;
        if !status.is_success() {
            return Err(format!("ai HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
        }
        self.parse_and_fallback(text, &req)
    }

    fn parse_and_fallback(&self, body: String, req: &AiRequest) -> Result<String, String> {
        let parsed: OpenAiResp = serde_json::from_str(&body)
            .map_err(|e| format!("ai parse: {} body={}", e, &body.chars().take(200).collect::<String>()))?;
        if let Some(err) = parsed.error {
            eprintln!("[WechatAIBot-Rust] ai biz error: {:?}", err);
            return Ok(req.kb_answer.clone().unwrap_or_else(|| {
                format!("[AI 暂不可用, 已切换本地知识库] {}", req.query)
            }));
        }
        let content = parsed.choices.into_iter().flatten()
            .filter_map(|c| c.message)
            .filter_map(|m| m.content)
            .next()
            .unwrap_or_default();
        let reply = content.trim().to_string();
        if reply.is_empty() {
            return Ok(req.kb_answer.clone().unwrap_or_else(|| "亲, 我先帮您看一下~".to_string()));
        }
        // 5. 写入上下文 (user + assistant 两条)
        let chat_id = req.chat_id.clone();
        let user_msg = crate::context::ChatMessage { role: "user".into(), content: req.query.clone() };
        let asst_msg = crate::context::ChatMessage { role: "assistant".into(), content: reply.clone() };
        crate::context::CONTEXT.push(&chat_id, user_msg);
        crate::context::CONTEXT.push(&chat_id, asst_msg);
        Ok(reply)
    }
}

/// 读 config.json 的 ai.endpoint (跟 v3 铁律"用户自填 endpoint")
fn read_config_endpoint() -> Option<String> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).ok()?;
    let v: Value = serde_json::from_str(&s).ok()?;
    v.get("ai")?.get("endpoint")?.as_str().map(|s| s.to_string())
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
