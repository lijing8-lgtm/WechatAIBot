// H18-22: 业务逻辑 - 白名单匹配
// 24h WechatAIBot-Rust - 老板 8/15 02:59+ 拍板 SaaS 架构 + 8/15 13:33+ AI 误发白名单
// AutoReplyList=["李女士","李先生"], 模糊匹配 Contains+OrdinalIgnoreCase
use std::sync::OnceLock;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WhitelistConfig {
    #[serde(default)]
    pub auto_reply: Vec<String>,
    #[serde(default)]
    pub persona: String,
}

static WHITELIST: OnceLock<WhitelistConfig> = OnceLock::new();

pub fn wl_load(path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    let parsed: WhitelistConfig = serde_json::from_str(&data).map_err(|e| format!("parse: {}", e))?;
    WHITELIST.set(parsed).map_err(|_| "wl set twice")?;
    Ok(())
}

pub fn is_in_whitelist(chat_title: &str) -> bool {
    let wl = match WHITELIST.get() {
        Some(w) => w,
        None => return false,  // 未加载白名单, 默认不回复 (安全)
    };
    let ct = chat_title.to_lowercase();
    for keyword in &wl.auto_reply {
        let kw = keyword.to_lowercase();
        if ct.contains(&kw) {
            return true;
        }
    }
    false
}

pub fn get_persona() -> String {
    WHITELIST.get().map(|w| w.persona.clone()).unwrap_or_default()
}
