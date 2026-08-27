// H12-18: KB 引擎 - 简化 BM25 (关键词匹配)
// 24h WechatAIBot-Rust - 老板 8/17 22:14+ 拍 AI 客服 KB 制作方法论
// 8 步: 收真实聊天记录 / 标准化 Q+A+keywords+category+priority / LangGPT persona / Few-shot / 每周复盘
// 24h 简化: JSON 加载 + 关键词匹配, 不上 jieba
// 批 D2: 加 kb_import_json 接 JSON 字符串, 替换内存 KB
// Phase A (8/24 21:36+ 老板拍全部执行): 双 KB 架构
//   - 通用 KB (data/kb_general.json) - 手动录入, 老 v2.5.7 风格
//   - 自动 KB (data/kb_auto.json) - LLM 总结图片/文档, 老板 P0 拍
//   - 统一检索接口 kb_search_unified, 返回合并结果 + 来源标注
//   - 保留旧函数语义 (kb_load/search/count/list/import_json) 操作通用 KB, 向后兼容
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// KB 条目 - 通用 + 自动 KB 共用
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KbEntry {
    pub q: String,
    pub a: String,
    pub keywords: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub priority: i32,
    /// 来源: "manual" (通用 KB 手动) / "auto_image" (LLM 总结图片) / "auto_doc" (LLM 总结文档) / "auto_text" (LLM 总结长文本)
    #[serde(default)]
    pub source: String,
    /// 创建时间 (unix epoch seconds), 0 表示未知
    #[serde(default)]
    pub created_at: i64,
    /// 来源引用 (旧: "kb_seed.json"; 新: "image:data/media/images/foo.png" / "doc:data/media/files/bar.pdf")
    #[serde(default)]
    pub source_ref: String,
}

/// 通用 KB 文件 (手动录入, 旧 kb_seed.json 风格)
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub struct KbGeneralFile {
    pub entries: Vec<KbEntry>,
}

/// 自动 KB 文件 (LLM 总结入库)
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub struct KbAutoFile {
    pub entries: Vec<KbEntry>,
    #[serde(default)]
    pub last_updated: i64,
}

/// 统一检索结果 (Phase A 新)
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UnifiedKbHit {
    pub entry: KbEntry,
    /// "general" / "auto"
    pub source: String,
    pub score: i32,
}

// ====== 内存实例 ======
static KB_GENERAL: once_cell::sync::Lazy<Arc<RwLock<KbGeneralFile>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(KbGeneralFile::default())));

static KB_AUTO: once_cell::sync::Lazy<Arc<RwLock<KbAutoFile>>> =
    once_cell::sync::Lazy::new(|| Arc::new(RwLock::new(KbAutoFile::default())));

// ====== 通用 KB (向后兼容旧接口) ======

/// 从文件加载通用 KB, 替换内存
pub fn kb_load(path: &str) -> Result<usize, String> {
    let data = std::fs::read_to_string(path)
        .map_err(|e| format!("read {}: {}", path, e))?;
    let parsed: KbGeneralFile = serde_json::from_str(&data)
        .map_err(|e| format!("parse {}: {}", path, e))?;
    let n = parsed.entries.len();
    let mut k = KB_GENERAL.write();
    k.entries = parsed.entries;
    Ok(n)
}

/// 简化 BM25 检索 (仅通用 KB, 向后兼容)
pub fn kb_search(query: &str) -> Option<KbEntry> {
    let hits = search_general(query);
    hits.into_iter().next().map(|h| h.entry)
}

/// 通用 KB 条目数
pub fn kb_count() -> usize {
    KB_GENERAL.read().entries.len()
}

/// 列出所有通用 KB 条目 (UI 显示)
pub fn kb_list() -> Vec<KbEntry> {
    KB_GENERAL.read().entries.clone()
}

/// 接受 JSON 字符串, 替换通用 KB
pub fn kb_import_json(json_str: String) -> Result<usize, String> {
    let parsed: KbGeneralFile = if let Ok(f) = serde_json::from_str::<KbGeneralFile>(&json_str) {
        f
    } else if let Ok(arr) = serde_json::from_str::<Vec<KbEntry>>(&json_str) {
        KbGeneralFile { entries: arr }
    } else {
        return Err("JSON must be {entries:[...]} or [...]".into());
    };
    let n = parsed.entries.len();
    let mut k = KB_GENERAL.write();
    k.entries = parsed.entries;
    Ok(n)
}

// ====== 资料页手动 KB (老板 8/27 17:14+ 拍板: 资料 = 知识库, 保存结构化文字 KB) ======

const KB_GENERAL_FILE: &str = "kb_general.json";

/// 通用 KB 持久化到 data/kb_general.json
pub fn kb_general_save() -> Result<(), String> {
    let path = crate::screenshot::data_path(KB_GENERAL_FILE);
    let k = KB_GENERAL.read();
    let file = KbGeneralFile { entries: k.entries.clone() };
    let json = serde_json::to_string_pretty(&file).map_err(|e| format!("serialize: {}", e))?;
    std::fs::write(&path, json).map_err(|e| format!("write {}: {}", path.display(), e))
}

/// 手动添加一条结构化 KB (q + a), 持久化 + 返回新条目
pub fn kb_general_add(q: String, a: String) -> Result<KbEntry, String> {
    if q.trim().is_empty() || a.trim().is_empty() {
        return Err("问题和答案都不能为空".into());
    }
    let entry = KbEntry {
        q: q.trim().to_string(),
        a: a.trim().to_string(),
        keywords: Vec::new(),
        category: String::new(),
        priority: 0,
        source: "manual".into(),
        created_at: crate::auth::now_unix_pub(),
        source_ref: String::new(),
    };
    let mut k = KB_GENERAL.write();
    // 同 q 覆盖更新
    if let Some(old) = k.entries.iter_mut().find(|e| e.q == entry.q) {
        old.a = entry.a.clone();
    } else {
        k.entries.push(entry.clone());
    }
    drop(k);
    kb_general_save()?;
    Ok(entry)
}

/// 手动删除一条通用 KB (按 q 匹配), 持久化
pub fn kb_general_remove(q: &str) -> Result<usize, String> {
    let mut k = KB_GENERAL.write();
    let before = k.entries.len();
    k.entries.retain(|e| e.q != q);
    let removed = before - k.entries.len();
    drop(k);
    if removed > 0 {
        kb_general_save()?;
    }
    Ok(removed)
}

// ====== 自动 KB (Phase A 新) ======

/// 添加自动 KB 条目 (LLM 总结后调用)
pub fn kb_auto_add(entry: KbEntry) -> Result<(), String> {
    let mut k = KB_AUTO.write();
    // 去重: 同 q + 同 source_ref 的不重复加
    if k.entries.iter().any(|e| e.q == entry.q && e.source_ref == entry.source_ref && !e.source_ref.is_empty()) {
        return Ok(());
    }
    // 同 q (无 source_ref) 视为更新, 删除旧的
    k.entries.retain(|e| !(e.q == entry.q && e.source_ref.is_empty() && entry.source_ref.is_empty()));
    k.entries.push(entry);
    k.last_updated = now();
    Ok(())
}

/// 列出所有自动 KB 条目
pub fn kb_auto_list() -> Vec<KbEntry> {
    KB_AUTO.read().entries.clone()
}

/// 自动 KB 条目数
pub fn kb_auto_count() -> usize {
    KB_AUTO.read().entries.len()
}

/// 从文件加载自动 KB (启动时)
pub fn kb_auto_load(path: &str) -> Result<usize, String> {
    let data = std::fs::read_to_string(path)
        .map_err(|e| format!("read {}: {}", path, e))?;
    let parsed: KbAutoFile = serde_json::from_str(&data)
        .map_err(|e| format!("parse {}: {}", path, e))?;
    let n = parsed.entries.len();
    let mut k = KB_AUTO.write();
    k.entries = parsed.entries;
    Ok(n)
}

/// 保存自动 KB 到文件
pub fn kb_auto_save(path: &str) -> Result<(), String> {
    let k = KB_AUTO.read();
    let json = serde_json::to_string_pretty(&*k)
        .map_err(|e| format!("serialize: {}", e))?;
    std::fs::write(path, json)
        .map_err(|e| format!("write {}: {}", path, e))?;
    Ok(())
}

/// 删除自动 KB 条目 (按 source_ref)
pub fn kb_auto_remove(source_ref: &str) -> Result<usize, String> {
    let mut k = KB_AUTO.write();
    let before = k.entries.len();
    k.entries.retain(|e| e.source_ref != source_ref);
    let removed = before - k.entries.len();
    k.last_updated = now();
    Ok(removed)
}

/// 清空自动 KB (UI 操作)
pub fn kb_auto_clear() -> Result<usize, String> {
    let mut k = KB_AUTO.write();
    let n = k.entries.len();
    k.entries.clear();
    k.last_updated = now();
    Ok(n)
}

// ====== 统一检索 (Phase A 新) ======

/// Phase 3: 全部 KB 条目快照 (通用 + 自动), 供 reply_pipeline 的 KbMatcher 使用
/// 转换: kb.rs KbEntry (q/a/keywords: Vec<String>) → kb_matcher::KbEntry (question/answer/keywords: String)
/// 对标 alpha9 KbStore.List() — pipeline 转换层, 不替代 kb.rs 现有 API
pub fn kb_entries_snapshot() -> Vec<crate::kb_matcher::KbEntry> {
    let mut out = Vec::new();
    {
        let k = KB_GENERAL.read();
        for (i, e) in k.entries.iter().enumerate() {
            out.push(to_matcher_entry(i as i64 + 1, e, "general"));
        }
    }
    {
        let k = KB_AUTO.read();
        for (i, e) in k.entries.iter().enumerate() {
            out.push(to_matcher_entry(10000 + i as i64 + 1, e, "auto"));
        }
    }
    out
}

fn to_matcher_entry(id: i64, e: &KbEntry, source: &str) -> crate::kb_matcher::KbEntry {
    crate::kb_matcher::KbEntry {
        id,
        question: e.q.clone(),
        answer: e.a.clone(),
        keywords: e.keywords.join(","),
        hit_count: 0,
    }
}

/// 统一检索通用 + 自动 KB, 按 score 排序, 返回前 max_results 条
pub fn kb_search_unified(query: &str, max_results: usize) -> Vec<UnifiedKbHit> {
    let mut hits = Vec::new();
    hits.extend(search_general(query));
    hits.extend(search_auto(query));
    hits.sort_by(|a, b| b.score.cmp(&a.score));
    hits.truncate(max_results);
    hits
}

fn search_general(query: &str) -> Vec<UnifiedKbHit> {
    if query.is_empty() {
        // 空 query: 返回全部 (UI 列表)
        let k = KB_GENERAL.read();
        return k.entries.iter().map(|e| UnifiedKbHit {
            entry: e.clone(),
            source: "general".into(),
            score: 0,
        }).collect();
    }
    let q = query.to_lowercase();
    let k = KB_GENERAL.read();
    let mut hits = Vec::new();
    for e in &k.entries {
        let mut score = 0;
        for kw in &e.keywords {
            if q.contains(&kw.to_lowercase()) { score += 10; }
        }
        if q.contains(&e.q.to_lowercase()) { score += 20; }
        if score > 0 {
            hits.push(UnifiedKbHit { entry: e.clone(), source: "general".into(), score });
        }
    }
    hits
}

fn search_auto(query: &str) -> Vec<UnifiedKbHit> {
    if query.is_empty() {
        let k = KB_AUTO.read();
        return k.entries.iter().map(|e| UnifiedKbHit {
            entry: e.clone(),
            source: "auto".into(),
            score: 0,
        }).collect();
    }
    let q = query.to_lowercase();
    let k = KB_AUTO.read();
    let mut hits = Vec::new();
    for e in &k.entries {
        let mut score = 0;
        // 自动 KB 关键词权重更高 (因为是 LLM 总结的, 更精炼)
        for kw in &e.keywords {
            if q.contains(&kw.to_lowercase()) { score += 12; }
        }
        if q.contains(&e.q.to_lowercase()) { score += 25; }
        if score > 0 {
            hits.push(UnifiedKbHit { entry: e.clone(), source: "auto".into(), score });
        }
    }
    hits
}

// ====== 工具 ======

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(q: &str, kw: &[&str], a: &str, src: &str) -> KbEntry {
        KbEntry {
            q: q.into(),
            a: a.into(),
            keywords: kw.iter().map(|s| s.to_string()).collect(),
            category: "".into(),
            priority: 5,
            source: src.into(),
            created_at: 0,
            source_ref: "".into(),
        }
    }

    #[test]
    fn unified_search_merges_general_and_auto() {
        // 清空状态
        KB_GENERAL.write().entries.clear();
        KB_AUTO.write().entries.clear();

        KB_GENERAL.write().entries.push(mk("价格多少", &["价格"], "价格表已发", "manual"));
        KB_AUTO.write().entries.push(mk("Model 3 续航", &["model3", "续航"], "约 600km", "auto_image"));

        let hits = kb_search_unified("model3 续航", 5);
        assert!(!hits.is_empty());
        assert!(hits[0].entry.q.contains("Model 3"));
    }

    #[test]
    fn auto_kb_dedup_by_q_and_source_ref() {
        KB_AUTO.write().entries.clear();
        let mut e1 = mk("测试", &["t"], "a1", "auto_image");
        e1.source_ref = "image:foo.png".into();
        let mut e2 = mk("测试", &["t"], "a2", "auto_image");
        e2.source_ref = "image:foo.png".into();
        kb_auto_add(e1).unwrap();
        kb_auto_add(e2).unwrap();
        assert_eq!(kb_auto_count(), 1);
    }

    #[test]
    fn backward_compat_kb_search_returns_first_hit() {
        KB_GENERAL.write().entries.clear();
        KB_GENERAL.write().entries.push(mk("在吗", &["在吗"], "在的", "manual"));
        let hit = kb_search("在吗");
        assert!(hit.is_some());
        assert_eq!(hit.unwrap().a, "在的");
    }

    #[test]
    fn kb_import_json_accepts_both_formats() {
        KB_GENERAL.write().entries.clear();
        let n1 = kb_import_json(r#"{"entries":[{"q":"x","a":"y","keywords":["k"]}]}"#.into()).unwrap();
        assert_eq!(n1, 1);
        let n2 = kb_import_json(r#"[{"q":"a","a":"b","keywords":["k"]}]"#.into()).unwrap();
        assert_eq!(n2, 1);
        assert_eq!(kb_count(), 1);
    }
}
