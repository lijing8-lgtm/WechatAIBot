// H18-22: 业务逻辑 - 白名单匹配
// 24h WechatAIBot-Rust - 老板 8/15 02:59+ 拍板 SaaS 架构 + 8/15 13:33+ AI 误发白名单
// AutoReplyList=["李女士","李先生"], 模糊匹配 Contains+OrdinalIgnoreCase
// 批 D3: 加 wl_save 写回 data/whitelist.json
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WhitelistConfig {
    #[serde(default)]
    pub auto_reply: Vec<String>,
    #[serde(default)]
    pub persona: String,
}

static WHITELIST: once_cell::sync::Lazy<Arc<RwLock<WhitelistConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(WhitelistConfig { auto_reply: Vec::new(), persona: String::new() })));

pub fn wl_load(path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    let parsed: WhitelistConfig = serde_json::from_str(&data).map_err(|e| format!("parse: {}", e))?;
    let mut w = WHITELIST.write();
    *w = parsed;
    Ok(())
}

pub fn is_in_whitelist(chat_title: &str) -> bool {
    let w = WHITELIST.read();
    let ct = chat_title.to_lowercase();
    for keyword in &w.auto_reply {
        let kw = keyword.to_lowercase();
        if ct.contains(&kw) {
            return true;
        }
    }
    false
}

pub fn get_persona() -> String {
    WHITELIST.read().persona.clone()
}

pub fn get_whitelist() -> Vec<String> {
    WHITELIST.read().auto_reply.clone()
}

/// 批 D3: 写回 data/whitelist.json
pub fn wl_save(path: String, list: Vec<String>) -> Result<(), String> {
    let cfg = WhitelistConfig {
        auto_reply: list,
        persona: WHITELIST.read().persona.clone(),
    };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    std::fs::write(&path, s).map_err(|e| format!("write {}: {}", path, e))?;
    let mut w = WHITELIST.write();
    *w = cfg;
    Ok(())
}
