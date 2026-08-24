// H12-18: KB 引擎 - 简化 BM25 (关键词匹配)
// 24h WechatAIBot-Rust - 老板 8/17 22:14+ 拍 AI 客服 KB 制作方法论
// 8 步: 收真实聊天记录 / 标准化 Q+A+keywords+category+priority / LangGPT persona / Few-shot / 每周复盘
// 24h 简化: JSON 加载 + 关键词匹配, 不上 jieba
// 批 D2: 加 kb_import_json 接 JSON 字符串, 替换内存 KB
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KbEntry {
    pub q: String,
    pub a: String,
    pub keywords: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub priority: i32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KbFile {
    pub entries: Vec<KbEntry>,
}

static KB: once_cell::sync::Lazy<Arc<RwLock<KbFile>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(KbFile { entries: Vec::new() })));

pub fn kb_load(path: &str) -> Result<usize, String> {
    let data = std::fs::read_to_string(path)
        .map_err(|e| format!("read {}: {}", path, e))?;
    let parsed: KbFile = serde_json::from_str(&data)
        .map_err(|e| format!("parse {}: {}", path, e))?;
    let n = parsed.entries.len();
    let mut k = KB.write();
    k.entries = parsed.entries;
    Ok(n)
}

pub fn kb_search(query: &str) -> Option<KbEntry> {
    if query.is_empty() { return None; }
    let k = KB.read();
    if k.entries.is_empty() { return None; }
    let q = query.to_lowercase();
    let mut best: Option<(i32, KbEntry)> = None;
    for e in &k.entries {
        let mut score = 0;
        for kw in &e.keywords {
            if q.contains(&kw.to_lowercase()) {
                score += 10;
            }
        }
        if q.contains(&e.q.to_lowercase()) {
            score += 20;
        }
        if score > 0 {
            if best.is_none() || score > best.as_ref().unwrap().0 {
                best = Some((score, e.clone()));
            }
        }
    }
    best.map(|(_, e)| e)
}

pub fn kb_count() -> usize {
    KB.read().entries.len()
}

/// 批 D2: 接受 JSON 字符串, 替换内存 KB
/// 入参: 完整 KbFile JSON (含 entries[]) 或 仅 entries 数组
pub fn kb_import_json(json_str: String) -> Result<usize, String> {
    // 兼容两种格式: {entries:[...]} 或 [{...}, ...]
    let parsed: KbFile = if let Ok(f) = serde_json::from_str::<KbFile>(&json_str) {
        f
    } else if let Ok(arr) = serde_json::from_str::<Vec<KbEntry>>(&json_str) {
        KbFile { entries: arr }
    } else {
        return Err("JSON 必须为 {entries:[...]} 或 [...] 格式".into());
    };
    let n = parsed.entries.len();
    let mut k = KB.write();
    k.entries = parsed.entries;
    Ok(n)
}

/// 列出所有 KB entries (UI 显示)
pub fn kb_list() -> Vec<KbEntry> {
    KB.read().entries.clone()
}
