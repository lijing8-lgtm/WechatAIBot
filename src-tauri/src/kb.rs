// H12-18: KB 引擎 - 简化 BM25 (关键词匹配)
// 24h WechatAIBot-Rust - 老板 8/17 22:14+ 拍 AI 客服 KB 制作方法论
// 8 步: 收真实聊天记录 / 标准化 Q+A+keywords+category+priority / LangGPT persona / Few-shot / 每周复盘
// 24h 简化: JSON 加载 + 关键词匹配, 不上 jieba
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::OnceLock;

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

static KB: OnceLock<KbFile> = OnceLock::new();

pub fn kb_load(path: &str) -> Result<usize, String> {
    let data = std::fs::read_to_string(path)
        .map_err(|e| format!("read {}: {}", path, e))?;
    let parsed: KbFile = serde_json::from_str(&data)
        .map_err(|e| format!("parse {}: {}", path, e))?;
    let n = parsed.entries.len();
    KB.set(parsed).map_err(|_| "kb set twice")?;
    Ok(n)
}

pub fn kb_search(query: &str) -> Option<KbEntry> {
    let kb = KB.get()?;
    if query.is_empty() { return None; }
    let q = query.to_lowercase();
    let mut best: Option<(i32, &KbEntry)> = None;
    for e in &kb.entries {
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
            if best.is_none() || score > best.unwrap().0 {
                best = Some((score, e));
            }
        }
    }
    best.map(|(_, e)| e.clone())
}

pub fn kb_count() -> usize {
    KB.get().map(|f| f.entries.len()).unwrap_or(0)
}
