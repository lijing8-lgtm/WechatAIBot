// H18-22: 业务逻辑 - 白名单匹配
// 24h WechatAIBot-Rust - 老板 8/15 02:59+ 拍板 SaaS 架构 + 8/15 13:33+ AI 误发白名单
// 8/25 老板拍 A: 数据结构改 v2.5.18 真跑通格式 autoReplyList: [{name, persona}]
// 模糊匹配 Contains+OrdinalIgnoreCase
// 批 D3: 加 wl_save 写回 data/whitelist.json
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// 自动回复条目 (v2.5.18 老板真跑通的数据结构: name + persona 一一对应)
/// 老板 v2.5.18 config.json 样例:
/// "autoReplyList": [
///   { "name": "李沐恬", "persona": "家人, 温柔语气" },
///   { "name": "李泊成", "persona": "工作同事, 简洁专业" }
/// ]
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AutoReplyEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub persona: String,
}

/// 白名单配置 (v2.5.18 真跑通格式)
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WhitelistConfig {
    #[serde(default)]
    pub auto_reply: Vec<AutoReplyEntry>,
}

impl Default for WhitelistConfig {
    fn default() -> Self {
        Self { auto_reply: Vec::new() }
    }
}

static WHITELIST: once_cell::sync::Lazy<Arc<RwLock<WhitelistConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(WhitelistConfig { auto_reply: Vec::new() })));

/// v5.8.4 (老板 9/12 "锁的问题一并解决"): 白名单代际号
///   每次名单被写入 (wl_load / wl_save / wl_save_entries) 自增。
///   消费方 (ReplyPipeline) 记着自己上次同步的代际号, 只在变过时重读一次 ——
///   这样"保存名单"不必再去抢回复轮次那把锁 (旧写法正是 wl_save 卡死界面的根因)。
static WHITELIST_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn generation() -> u64 {
    WHITELIST_GEN.load(std::sync::atomic::Ordering::Relaxed)
}

fn bump_generation() {
    WHITELIST_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn wl_load(path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    // 兼容旧格式: Vec<String> → 转换为 [{name, persona: ""}]
    let parsed: WhitelistConfig = match serde_json::from_str(&data) {
        Ok(c) => c,
        Err(_) => {
            // 旧格式 {auto_reply: [name1, name2, ...]}
            #[derive(Deserialize)]
            struct OldFormat {
                auto_reply: Vec<String>,
            }
            let old: OldFormat = serde_json::from_str(&data)
                .map_err(|e| format!("parse: {}", e))?;
            WhitelistConfig {
                auto_reply: old.auto_reply.into_iter().map(|n| AutoReplyEntry {
                    name: n,
                    persona: String::new(),
                }).collect(),
            }
        }
    };
    let mut w = WHITELIST.write();
    *w = parsed;
    drop(w);
    bump_generation();
    Ok(())
}

/// 检查 chat_title 是否在白名单 (模糊 Contains+OrdinalIgnoreCase)
pub fn is_in_whitelist(chat_title: &str) -> bool {
    let w = WHITELIST.read();
    let ct = chat_title.to_lowercase();
    for entry in &w.auto_reply {
        if entry.name.is_empty() { continue; }
        let kw = entry.name.to_lowercase();
        if ct.contains(&kw) {
            return true;
        }
    }
    false
}

/// 查 AutoReply 名单, 返回 (是否在名单, 对应 persona) — 对标 alpha9 LookupAutoReply
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn lookup_auto_reply(chat_title: &str) -> (bool, String) {
    let w = WHITELIST.read();
    if chat_title.is_empty() {
        return (false, String::new());
    }
    let ct = chat_title.to_lowercase();
    for entry in &w.auto_reply {
        if entry.name.is_empty() { continue; }
        let kw = entry.name.to_lowercase();
        if ct.contains(&kw) {
            return (true, entry.persona.clone());
        }
    }
    (false, String::new())
}

/// 取第一个匹配的 persona (兼容旧 API)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn get_persona() -> String {
    let w = WHITELIST.read();
    w.auto_reply.first().map(|e| e.persona.clone()).unwrap_or_default()
}

/// 取所有 name 列表 (兼容旧 API)
pub fn get_whitelist() -> Vec<String> {
    let w = WHITELIST.read();
    w.auto_reply.iter().map(|e| e.name.clone()).collect()
}

/// 取 AutoReplyEntry 列表 (新 API, 给 reply_pipeline 用)
pub fn get_auto_reply_list() -> Vec<AutoReplyEntry> {
    WHITELIST.read().auto_reply.clone()
}

/// A12-2A(老板 9/2 18:13 拍板): OCR 标题杂质归一化
/// runtime.log 17:01:10 实锤: OCR 标题 '李女士目、' (比真名多 2 个杂质字符)。
/// contains 匹配让白名单/KB 侥幸通过, 但 history(profile/last_ocr/last_reply)/context
/// 5 个持久化 key 全用原始标题 → 画像断层 + TextDiffer 失效 + v5.17 死循环防线减弱。
/// 规则: 标题 contains 某白名单名 (取最长匹配) 且杂质 (多出字符数) <= 2 → 归一为名单名。
/// 护栏: 只处理"标题比名单名长"(杂质=多出的字); OCR 漏字 (标题比名单名短) 不碰, 保持现状。
pub fn canonical_chat_title(chat_title: &str) -> String {
    if chat_title.is_empty() {
        return chat_title.to_string();
    }
    let w = WHITELIST.read();
    let ct = chat_title.to_lowercase();
    // 取最长匹配的名单名 (防 'XX群2' → 'XX群' 误映射: 若 'XX群2' 本身在名单则匹配更长的)
    let mut best: Option<(usize, String)> = None; // (名单名 char 长度, 名单名)
    for entry in &w.auto_reply {
        let name = entry.name.trim();
        if name.is_empty() {
            continue;
        }
        let kw = name.to_lowercase();
        if ct.contains(&kw) {
            let n = name.chars().count();
            if best.as_ref().map_or(true, |(bn, _)| n > *bn) {
                best = Some((n, name.to_string()));
            }
        }
    }
    if let Some((name_len, name)) = best {
        let title_len = chat_title.chars().count();
        let extra = title_len.saturating_sub(name_len);
        if extra > 0 && extra <= 2 {
            return name;
        }
    }
    chat_title.to_string()
}

/// 批 D3: 写回 data/whitelist.json
pub fn wl_save(path: String, list: Vec<String>) -> Result<(), String> {
    let cfg = WhitelistConfig {
        auto_reply: list.into_iter().map(|n| AutoReplyEntry {
            name: n,
            persona: String::new(),
        }).collect(),
    };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(std::path::Path::new(&path), s.as_bytes())
        .map_err(|e| format!("write {}: {}", path, e))?;
    let mut w = WHITELIST.write();
    *w = cfg;
    drop(w);
    bump_generation();
    Ok(())
}

/// 写回 v2.5.18 完整格式 (含 persona)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn wl_save_entries(path: String, entries: Vec<AutoReplyEntry>) -> Result<(), String> {
    let cfg = WhitelistConfig { auto_reply: entries };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(std::path::Path::new(&path), s.as_bytes())
        .map_err(|e| format!("write {}: {}", path, e))?;
    let mut w = WHITELIST.write();
    *w = cfg;
    drop(w);
    bump_generation();
    Ok(())
}

// ============ 黑名单 (老板 8/25 17:45+ 拍板 v5.3 功能) ============
// 互斥白名单: 命中黑名单直接 skip, 不走 AI 回复
// 跟白名单用相同数据结构（{name, persona}）方便前端复用 UI, persona 字段留空即可
// 文件: data/blacklist.json
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BlacklistConfig {
    #[serde(default)]
    pub blocked: Vec<AutoReplyEntry>,
}

impl Default for BlacklistConfig {
    fn default() -> Self {
        Self { blocked: Vec::new() }
    }
}

static BLACKLIST: once_cell::sync::Lazy<Arc<RwLock<BlacklistConfig>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(BlacklistConfig { blocked: Vec::new() })));

pub fn bl_load(path: &str) -> Result<(), String> {
    let data = std::fs::read_to_string(path).map_err(|e| format!("read: {}", e))?;
    // 兼容两种格式: {blocked: [{name}]} 或 {blocked: ["name1"]}
    let parsed: BlacklistConfig = match serde_json::from_str(&data) {
        Ok(c) => c,
        Err(_) => {
            #[derive(Deserialize)]
            struct OldFormat {
                blocked: Vec<String>,
            }
            let old: OldFormat = serde_json::from_str(&data)
                .map_err(|e| format!("parse: {}", e))?;
            BlacklistConfig {
                blocked: old.blocked.into_iter().map(|n| AutoReplyEntry {
                    name: n,
                    persona: String::new(),
                }).collect(),
            }
        }
    };
    let mut b = BLACKLIST.write();
    *b = parsed;
    Ok(())
}

pub fn is_in_blacklist(chat_title: &str) -> bool {
    let b = BLACKLIST.read();
    let ct = chat_title.to_lowercase();
    for entry in &b.blocked {
        if entry.name.is_empty() { continue; }
        let kw = entry.name.to_lowercase();
        if ct.contains(&kw) {
            return true;
        }
    }
    false
}

pub fn bl_get() -> Vec<String> {
    let b = BLACKLIST.read();
    b.blocked.iter().map(|e| e.name.clone()).collect()
}

pub fn bl_save(path: String, list: Vec<String>) -> Result<(), String> {
    let cfg = BlacklistConfig {
        blocked: list.into_iter().map(|n| AutoReplyEntry {
            name: n,
            persona: String::new(),
        }).collect(),
    };
    let s = serde_json::to_string_pretty(&cfg).map_err(|e| format!("serialize: {}", e))?;
    crate::atomic_write::write_atomic(std::path::Path::new(&path), s.as_bytes())
        .map_err(|e| format!("write {}: {}", path, e))?;
    let mut b = BLACKLIST.write();
    *b = cfg;
    Ok(())
}

// ============ v5.3 (老板 8/25 17:45+ 拍板): 我的昵称 (群聊@检测用) ============
static MY_NICKNAME: once_cell::sync::Lazy<Arc<RwLock<String>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(String::new())));

pub fn set_my_nickname(nick: String) {
    let mut n = MY_NICKNAME.write();
    *n = nick;
}

pub fn get_my_nickname() -> String {
    MY_NICKNAME.read().clone()
}
