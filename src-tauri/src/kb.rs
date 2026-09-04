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

// 2026-08-31: goutoujunshi/business 内置 KB 已随 A16(老板 9/3 拍板) 完全移除,
//   通用骨架由 kb_pack 的 base_common 常驻包承担, 资料页只剩 手动 KB + 自动 KB + 行业套包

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
    // A30 修(老板 9/3): 旧行为是"提前返回丢弃新值" → 同卡改价重新盖章时新价格
    //   根本进不了库 (fact_card 注释声称"覆盖刷新", 实际没覆盖)。改为原地覆盖,
    //   新值/新时间戳生效 — 这是"改价清缓存"链路能成立的前提
    let mut replaced = false;
    for e in k.entries.iter_mut() {
        if !entry.source_ref.is_empty() && e.q == entry.q && e.source_ref == entry.source_ref {
            *e = entry.clone();
            replaced = true;
            break;
        }
    }
    if replaced {
        k.last_updated = now();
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

// ====== 2026-08-31: 合并版内置 KB (goutoujunshi 38 + business 25 → 1 份 kb_unified.json) ======
// A16(老板 9/3 拍板): 内置 KB 整体移除, 以下加载/禁用/列表/编辑函数已删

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

/// Phase 3: 全部 KB 条目快照 (通用 + 自动 + 行业套包), 供 reply_pipeline 的 KbMatcher 使用
/// 转换: kb.rs KbEntry (q/a/keywords: Vec<String>) → kb_matcher::KbEntry (question/answer/keywords: String)
/// 对标 alpha9 KbStore.List() — pipeline 转换层, 不替代 kb.rs 现有 API
/// A16(老板 9/3): goutoujunshi (id 20000+) 和 business_builtin (id 30000+) 两个内置源已移除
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
    // A13(老板 9/2 拍板 A): 行业套包 — 稳定排序, 插入序即同分优先级
    // 顺序敏感: 行业包在 base 包之前 (同分时行业包 override 条目赢 base, 与 tools/sim_packs.py 验证语义一致);
    // 两者都在用户 manual/auto 之后, 用户数据永远赢
    { let k = crate::kb_pack::pack_entries_industry();
      for (i, e) in k.iter().enumerate() { out.push(to_matcher_entry(40000 + i as i64 + 1, e, "pack_industry")); } }
    { let k = crate::kb_pack::pack_entries_base();
      for (i, e) in k.iter().enumerate() { out.push(to_matcher_entry(50000 + i as i64 + 1, e, "pack_base")); } }
    out
}

pub(crate) fn to_matcher_entry(id: i64, e: &KbEntry, source: &str) -> crate::kb_matcher::KbEntry {
    // A29-D11(老板 9/3 拍板): upload 来源的价格/库存类卡超 14 天 → 注入侧追加"先确认"降级提示
    //   只改 answer (注入可见), 不动 question/keywords/ref_text (匹配面不变)
    let stale_hint = crate::fact_card::stale_hint_for(e);
    let answer = match &stale_hint {
        Some(hint) => format!("{} {}", e.a, hint),
        None => e.a.clone(),
    };
    // A30-D12(老板 9/3 拍板): 盖章资格 = 商家核对过的事实卡且未过时效 —
    //   upload 事实卡 (fact_card.confirm 入库) 或 采纳建议 (kb_suggest.adopt, source_ref="suggest:")
    //   D11 stale 降级中的卡不算 (答案本身要"先口头确认", 不能直返缓存)
    let stamped = stale_hint.is_none()
        && (source == "upload" || e.source == "upload" || e.source_ref.starts_with("suggest:"));
    crate::kb_matcher::KbEntry {
        id,
        question: e.q.clone(),
        answer,
        keywords: e.keywords.join(","),
        hit_count: 0,
        // A7-1(老板 9/2): source_ref ("doc:data/media/files/智谱5.3flash.txt") 的文件名
        //   进覆盖度检索 — 客户说"智谱5.3"能桥接到上传文档 KB
        ref_text: e.source_ref.rsplit('/').next().unwrap_or("").to_string(),
        stamped,
        kb_source_ref: e.source_ref.clone(),
    }
}

// A16(老板 9/3): kb_search_unified 及 goutoujunshi/business_builtin 检索已删
//   (HANDOVER §5.2 认定的死代码, 前端零调用; 真实链路走 kb_entries_snapshot + KbMatcher)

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
