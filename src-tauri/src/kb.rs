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
    /// v5.9.92: 手导/他机拷来的 JSON 漏写 keywords 不再整库拒 (与 priority 12-02 容错同口径);
    ///   匹配降级为 q/a 关键词扫描, 行为与 ai.rs 兜底一致
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub category: String,
    /// 12-02 本机测试实修: 客户机 kb_general.json 有外部导入脚本写出的 `"priority": ""`
    ///   (5.9.71 同现场, 50 条整库 parse FAIL → 手动知识库全丢)。数字照收;
    ///   字符串能 parse 就用, 空串/乱码落 0; null 落 0。绝不因脏字段拒绝整库。
    #[serde(default, deserialize_with = "deserialize_priority_lenient")]
    pub priority: i32,
    /// 来源: "manual" (通用 KB 手动) / "auto_image" (LLM 总结图片) / "auto_doc" (LLM 总结文档) / "auto_text" (LLM 总结长文本)
    #[serde(default)]
    pub source: String,
    /// 创建时间 (unix epoch seconds), 0 表示未知
    #[serde(default)]
    pub created_at: i64,
    /// F2: 最近一次商家核对时间 (unix epoch seconds), 0=从未核对
    /// 时效判定用 effective = checked_at>0 ? checked_at : created_at
    #[serde(default)]
    pub checked_at: i64,
    /// 来源引用 (旧: "kb_seed.json"; 新: "image:data/media/images/foo.png" / "doc:data/media/files/bar.pdf")
    #[serde(default)]
    pub source_ref: String,
    /// 12-01 双端: 适用线 — "shared"(通用, 默认) / "weixin"(仅个微) / "wecom"(仅企微)。
    ///   检索时按当轮归属过滤 (shared 两端都命中), 存量条目无此字段 = shared (零破坏)。
    #[serde(default = "default_scope")]
    pub scope: String,
}

/// KB 适用线缺省值: 通用 (两端共用) —— 存量库无 scope 字段时按它反序列化。
pub fn default_scope() -> String {
    "shared".to_string()
}

/// `priority` 容错反序列化 (12-02 本机测试实修): 见 KbEntry.priority 注释。
///   脏数据 (`""` / `"高"` / `null`) 一律落 0, 数字/数字串照收 —— 绝不让一条脏字段
///   把整库打回 (serde 默认行为是整文件 Err, 手动 KB 就此全丢)。
fn deserialize_priority_lenient<'de, D>(de: D) -> Result<i32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(de)?;
    Ok(match v {
        serde_json::Value::Number(n) => n.as_i64().and_then(|x| i32::try_from(x).ok()).unwrap_or(0),
        serde_json::Value::String(s) => s.trim().parse::<i32>().unwrap_or(0),
        _ => 0,
    })
}

/// 归一化用户写入的 scope; 非法值一律落回 shared (防手工 JSON 写错把知识"藏起来")。
pub fn normalize_scope(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "weixin" | "wechat" => "weixin".to_string(),
        "wecom" | "wxwork" => "wecom".to_string(),
        _ => "shared".to_string(),
    }
}

/// 该 scope 的条目能否被 target 端使用 (纯函数, 可单测)。
pub fn scope_allows(scope: &str, target: crate::target::Target) -> bool {
    match normalize_scope(scope).as_str() {
        "shared" => true,
        "weixin" => target == crate::target::Target::Weixin,
        "wecom" => target == crate::target::Target::WeCom,
        _ => true,
    }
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
    // v5.8.8 (9/13 P2): 原子写
    crate::atomic_write::write_atomic(&path, json.as_bytes())
        .map_err(|e| format!("write {}: {}", path.display(), e))
}

/// 手动添加一条结构化 KB (q + a), 持久化 + 返回新条目
pub fn kb_general_add(q: String, a: String) -> Result<KbEntry, String> {
    kb_general_add_scoped(q, a, None)
}

/// 12-01 双端: 带适用线的添加 (None/非法值 → shared)。同 q 覆盖时一并更新适用线。
pub fn kb_general_add_scoped(q: String, a: String, scope: Option<String>) -> Result<KbEntry, String> {
    if q.trim().is_empty() || a.trim().is_empty() {
        return Err("问题和答案都不能为空".into());
    }
    let scope = scope
        .map(|s| normalize_scope(&s))
        .unwrap_or_else(default_scope);
    let entry = KbEntry {
        q: q.trim().to_string(),
        a: a.trim().to_string(),
        keywords: Vec::new(),
        category: String::new(),
        priority: 0,
        source: "manual".into(),
        created_at: crate::auth::now_unix_pub(),
        checked_at: 0,
        source_ref: String::new(),
        scope,
    };
    let mut k = KB_GENERAL.write();
    // 同 q 覆盖更新
    if let Some(old) = k.entries.iter_mut().find(|e| e.q == entry.q) {
        old.a = entry.a.clone();
        old.scope = entry.scope.clone();
    } else {
        k.entries.push(entry.clone());
    }
    drop(k);
    kb_general_save()?;
    // F4: 写入成功后做冲突检测 (零 LLM 成本, 任何失败静默跳过)
    conflict_check_and_record(&entry.q, &entry.a, "general", "");
    Ok(entry)
}

/// v5.9.6 (老板 9/17 反馈"知识库条目不能编辑"): 修改一条**手写**条目的答案。
///   按 q 定位 (手写库 q 唯一, 与 kb_general_add 的"同 q 覆盖"语义一致)。
///   只改答案: 问题变了就是另一条知识, 让用户删了重加更清晰。
///   改完刷新 checked_at —— 改过的内容视为"刚核对过", 从 30 天过期清单里消失。
pub fn kb_general_update(q: &str, new_a: &str) -> Result<usize, String> {
    let new_a = new_a.trim();
    if new_a.is_empty() {
        return Err("答案不能为空".into());
    }
    let mut k = KB_GENERAL.write();
    let mut changed = 0;
    for e in k.entries.iter_mut() {
        if e.q == q {
            e.a = new_a.to_string();
            e.checked_at = now();
            changed = 1;
            break;
        }
    }
    drop(k);
    if changed > 0 {
        kb_general_save()?;
    }
    Ok(changed)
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
        drop(k);
        // F4: 同卡更新 (改价场景) — source_ref 相同会被 conflict_check 自剔除, 不记冲突
        conflict_check_and_record(&entry.q, &entry.a, "auto", &entry.source_ref);
        return Ok(());
    }
    // 同 q (无 source_ref) 视为更新, 删除旧的
    k.entries.retain(|e| !(e.q == entry.q && e.source_ref.is_empty() && entry.source_ref.is_empty()));
    k.entries.push(entry.clone());
    k.last_updated = now();
    drop(k);
    // F4: 写入成功后做冲突检测 (零 LLM 成本, 覆盖 ai 总结/事实卡盖章/建议采纳全部入口)
    conflict_check_and_record(&entry.q, &entry.a, "auto", &entry.source_ref);
    Ok(())
}

/// v5.9.6 (老板 9/17 反馈"学到的条目既不能删也不能改"): 删除一条**学到**的条目。
///   精确定位用 (q + source_ref): 学到的条目 q 可能重复 (不同资料里都有"价格"),
///   只按 q 删会把另一个文件学到的同名知识一起误删。
///   source_ref 为空的旧条目 → 退化为按 q 删 (兼容老数据)。
pub fn kb_auto_remove_entry(q: &str, source_ref: &str) -> Result<usize, String> {
    let mut k = KB_AUTO.write();
    let before = k.entries.len();
    k.entries.retain(|e| {
        if source_ref.is_empty() {
            !(e.q == q && e.source_ref.is_empty())
        } else {
            !(e.q == q && e.source_ref == source_ref)
        }
    });
    let removed = before - k.entries.len();
    if removed > 0 {
        k.last_updated = now();
    }
    drop(k);
    if removed > 0 {
        // 与全库其余写点 (ai.rs/kb_suggest.rs/fact_card.rs) 一致: data/kb_auto.json
        let path = crate::screenshot::data_path("kb_auto.json");
        kb_auto_save(&path.to_string_lossy())?;
    }
    Ok(removed)
}

/// v5.9.6: 修改一条**学到**的条目的答案 (同上按 q+source_ref 精确定位)。
///   改完刷新 checked_at (视为刚核对过)。
pub fn kb_auto_update(q: &str, source_ref: &str, new_a: &str) -> Result<usize, String> {
    let new_a = new_a.trim();
    if new_a.is_empty() {
        return Err("答案不能为空".into());
    }
    let mut k = KB_AUTO.write();
    let mut changed = 0;
    for e in k.entries.iter_mut() {
        let hit = if source_ref.is_empty() {
            e.q == q && e.source_ref.is_empty()
        } else {
            e.q == q && e.source_ref == source_ref
        };
        if hit {
            e.a = new_a.to_string();
            e.checked_at = now();
            changed = 1;
            break;
        }
    }
    if changed > 0 {
        k.last_updated = now();
    }
    drop(k);
    if changed > 0 {
        let path = crate::screenshot::data_path("kb_auto.json");
        kb_auto_save(&path.to_string_lossy())?;
    }
    Ok(changed)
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

// ====== F2: KB 时效提醒 (老板 9/8 拍板) ======

/// 时效窗口: 30 天 (2592000 秒)
const STALE_WINDOW_SECS: i64 = 30 * 24 * 3600;

/// 条目是否过期: created_at>0 且 (checked_at>0 ? checked_at : created_at) 距今超 30 天
/// 行业包 packs 只读, 不参与时效检查 (只查 general + auto)
fn is_stale_entry(e: &KbEntry, now_secs: i64) -> bool {
    if e.created_at <= 0 {
        return false;
    }
    let effective = if e.checked_at > 0 { e.checked_at } else { e.created_at };
    now_secs - effective > STALE_WINDOW_SECS
}

/// 过期条目数 (kb_general + kb_auto, 手动 + 自动)
pub fn kb_stale_count() -> u64 {
    let now_secs = now();
    let mut n = 0u64;
    {
        let k = KB_GENERAL.read();
        for e in &k.entries {
            if is_stale_entry(e, now_secs) { n += 1; }
        }
    }
    let k = KB_AUTO.read();
    for e in &k.entries {
        if is_stale_entry(e, now_secs) { n += 1; }
    }
    n
}

/// 一键核对全部过期条目: checked_at=now 并写回对应 JSON 文件, 返回处理条数
pub fn kb_stale_ack_all() -> usize {
    let now_secs = now();
    let mut n = 0usize;
    {
        let mut k = KB_GENERAL.write();
        for e in k.entries.iter_mut() {
            if is_stale_entry(e, now_secs) {
                e.checked_at = now_secs;
                n += 1;
            }
        }
    }
    if n > 0 {
        if let Err(e) = kb_general_save() {
            crate::runtime_log::warn(&format!("[kb] stale_ack 写回 kb_general.json 失败: {}", e));
        }
    }
    {
        let mut k = KB_AUTO.write();
        for e in k.entries.iter_mut() {
            if is_stale_entry(e, now_secs) {
                e.checked_at = now_secs;
                n += 1;
            }
        }
        k.last_updated = now_secs;
    }
    let auto_path = crate::screenshot::data_path("kb_auto.json");
    if let Err(e) = kb_auto_save(&auto_path.to_string_lossy()) {
        crate::runtime_log::warn(&format!("[kb] stale_ack 写回 kb_auto.json 失败: {}", e));
    }
    if n > 0 {
        crate::runtime_log::info(&format!("[kb] stale_ack: 已核对 {} 条过期 KB", n));
    }
    n
}

// ====== F4: KB 冲突检测 (零 LLM 成本, 纯向量) ======

const KB_CONFLICT_FILE: &str = "kb_conflicts.json";
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
const KB_CONFLICT_SIM_MIN: f64 = 0.85; // cosine 0~1 口径, Top1 ≥ 0.85 视为同题

/// 冲突文件读写锁 (串行化 load-modify-write)
static CONFLICT_LOCK: once_cell::sync::Lazy<parking_lot::Mutex<()>> =
    once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(()));

/// 答案归一化: 去空白/标点 (含全角→半角后过滤)/大小写, 用于"新旧答案是否真不同"
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn normalize_answer(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',                          // 全角空格
            '\u{FF01}'..='\u{FF5E}' =>                  // 全角 ASCII 区 → 半角
                ((c as u32 - 0xFEE0) as u8) as char,
            _ => c,
        })
        .filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
        .collect::<String>()
        .to_lowercase()
}

fn kb_conflicts_path() -> std::path::PathBuf {
    crate::screenshot::data_path(KB_CONFLICT_FILE)
}

fn load_conflicts() -> Vec<serde_json::Value> {
    std::fs::read_to_string(kb_conflicts_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_conflicts(list: &[serde_json::Value]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(list).map_err(|e| format!("serialize conflicts: {}", e))?;
    // v5.8.8 (9/13 P2): 原子写
    crate::atomic_write::write_atomic(&kb_conflicts_path(), json.as_bytes())
        .map_err(|e| format!("write {}: {}", KB_CONFLICT_FILE, e))
}

/// 定位 Top1 旧条目所在 store (仅 general / auto 参与冲突解决; packs 只读不参与)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn find_entry_store(q: &str) -> Option<&'static str> {
    if KB_GENERAL.read().entries.iter().any(|e| e.q == q) {
        return Some("general");
    }
    if KB_AUTO.read().entries.iter().any(|e| e.q == q) {
        return Some("auto");
    }
    None
}

/// F4: 写入成功后调用 — 向量检索 Top1 同题不同答案 → 记入 kb_conflicts.json
/// 任何失败 (向量库未初始化/远程失败/文件 IO) log warn 静默返回, 绝不影响原写入流程 (A9 铁令)
/// store: 新条目落库位置 ("general"/"auto"); new_source_ref: 新条目 source_ref (用于剔除自身/同卡更新)
#[cfg(not(test))]
pub(crate) fn conflict_check_and_record(new_q: &str, new_a: &str, store: &str, new_source_ref: &str) {
    if let Err(e) = conflict_check_inner(new_q, new_a, store, new_source_ref) {
        crate::runtime_log::warn(&format!(
            "[kb] conflict_check 静默跳过 (不影响写入): q='{}' err={}",
            new_q.chars().take(30).collect::<String>(), e
        ));
    }
}

/// 测试环境空实现: 单测不发起远程 embed 调用
#[cfg(test)]
pub(crate) fn conflict_check_and_record(_new_q: &str, _new_a: &str, _store: &str, _new_source_ref: &str) {}

#[cfg(not(test))]
fn conflict_check_inner(new_q: &str, new_a: &str, store: &str, new_source_ref: &str) -> Result<(), String> {
    if new_q.trim().is_empty() {
        return Ok(());
    }
    // 索引为空 → 不打远程 embed, 直接跳过 (省一次网络调用)
    if crate::kb_embedding::count_indexed() == 0 {
        return Ok(());
    }
    let matches = crate::kb_embedding::search(new_q);
    let top = match matches.into_iter().next() {
        Some(m) => m,
        None => return Ok(()), // 无 Top1 或远程失败静默返空
    };
    if top.score < KB_CONFLICT_SIM_MIN {
        return Ok(());
    }
    // 自身/同卡更新 (改价清缓存场景): source_ref 相同 → 不算冲突
    if !new_source_ref.is_empty() && top.source_ref == new_source_ref {
        return Ok(());
    }
    // 归一化后答案相同 → 只是表述差异, 不算冲突
    if normalize_answer(&top.a) == normalize_answer(new_a) {
        return Ok(());
    }
    // 旧条目必须真实存在于 general/auto (packs 只读不参与, 索引残留行跳过)
    let store_old = match find_entry_store(&top.q) {
        Some(s) => s,
        None => return Ok(()),
    };
    let _g = CONFLICT_LOCK.lock();
    let mut list = load_conflicts();
    // 去重: 同一 (旧条目, 新条目) 组合已记录过则跳过
    let dup = list.iter().any(|r| {
        r.get("old_q").and_then(|v| v.as_str()) == Some(top.q.as_str())
            && r.get("old_a").and_then(|v| v.as_str()) == Some(top.a.as_str())
            && r.get("new_q").and_then(|v| v.as_str()) == Some(new_q)
            && r.get("new_a").and_then(|v| v.as_str()) == Some(new_a)
    });
    if dup {
        return Ok(());
    }
    let id = format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let record = serde_json::json!({
        "id": id,
        "ts": now(),
        "store_old": store_old,
        "old_q": top.q,
        "old_a": top.a,
        "new_q": new_q,
        "new_a": new_a,
        "store_new": store,
        "sim": (top.score * 1000.0).round() / 1000.0,
    });
    list.push(record);
    save_conflicts(&list)?;
    crate::runtime_log::warn(&format!(
        "[kb] KB 冲突已记录: sim={:.2} old_q='{}' new_q='{}'",
        top.score,
        top.q.chars().take(30).collect::<String>(),
        new_q.chars().take(30).collect::<String>()
    ));
    Ok(())
}

/// 冲突列表 (ts 降序)
pub fn kb_conflict_list() -> Vec<serde_json::Value> {
    let _g = CONFLICT_LOCK.lock();
    let mut list = load_conflicts();
    list.sort_by(|a, b| {
        let ta = a.get("ts").and_then(|v| v.as_i64()).unwrap_or(0);
        let tb = b.get("ts").and_then(|v| v.as_i64()).unwrap_or(0);
        tb.cmp(&ta)
    });
    list
}

/// 冲突解决: keep_new=删旧条目 / keep_old=删本次新增 / keep_both=仅删冲突记录
/// 返回剩余冲突数
pub fn kb_conflict_resolve(id: &str, action: &str) -> Result<usize, String> {
    let _g = CONFLICT_LOCK.lock();
    let mut list = load_conflicts();
    let pos = list
        .iter()
        .position(|r| r.get("id").and_then(|v| v.as_str()) == Some(id))
        .ok_or(format!("冲突记录不存在: {}", id))?;
    let rec = list.remove(pos);
    match action {
        "keep_new" => {
            // 删旧条目: 从 store_old 按 q 匹配移除
            let old_q = rec.get("old_q").and_then(|v| v.as_str()).unwrap_or("");
            let store_old = rec.get("store_old").and_then(|v| v.as_str()).unwrap_or("");
            remove_entry_by_q(store_old, old_q)?;
        }
        "keep_old" => {
            // 删本次新增: 按 new_q+new_a 从对应 store 移除
            let new_q = rec.get("new_q").and_then(|v| v.as_str()).unwrap_or("");
            let new_a = rec.get("new_a").and_then(|v| v.as_str()).unwrap_or("");
            let store_new = rec.get("store_new").and_then(|v| v.as_str()).unwrap_or("auto");
            remove_entry_by_qa(store_new, new_q, new_a)?;
        }
        "keep_both" => {}
        _ => return Err(format!("未知 action: {} (可选 keep_new/keep_old/keep_both)", action)),
    }
    save_conflicts(&list)?;
    Ok(list.len())
}

/// 按 q 从指定 store 移除条目并落盘 (resolve keep_new 用)
fn remove_entry_by_q(store: &str, q: &str) -> Result<(), String> {
    if q.is_empty() {
        return Ok(());
    }
    if store == "general" {
        kb_general_remove(q)?;
    } else {
        let mut k = KB_AUTO.write();
        k.entries.retain(|e| e.q != q);
        k.last_updated = now();
        drop(k);
        let auto_path = crate::screenshot::data_path("kb_auto.json");
        kb_auto_save(&auto_path.to_string_lossy())?;
    }
    Ok(())
}

/// 按 q+a 从指定 store 移除条目并落盘 (resolve keep_old 用)
fn remove_entry_by_qa(store: &str, q: &str, a: &str) -> Result<(), String> {
    if q.is_empty() {
        return Ok(());
    }
    if store == "general" {
        let mut k = KB_GENERAL.write();
        k.entries.retain(|e| !(e.q == q && e.a == a));
        drop(k);
        kb_general_save()?;
    } else {
        let mut k = KB_AUTO.write();
        k.entries.retain(|e| !(e.q == q && e.a == a));
        k.last_updated = now();
        drop(k);
        let auto_path = crate::screenshot::data_path("kb_auto.json");
        kb_auto_save(&auto_path.to_string_lossy())?;
    }
    Ok(())
}

// ====== v5.9.92 行业套包挂载业务知识库 (老板 12-10 拍板: A 套包=A 人设+A 知识库) ======
//   每个行业套包挂一个独立业务知识库文件 data/packs/kb_industry_{industry}.json,
//   激活套包时才进检索 (id 段 60000+, 与 general/auto/pack_industry/pack_base 正交);
//   切走/卸载后其条目不再命中。文件只经 kb_pack apply/unload 与业务 KB 命令读写,
//   条目 q 在业务库内唯一 (同 q 覆盖, 与 manual 库同语义)。

/// 业务 KB 文件 (与 KbGeneralFile 同形状, 独立类型防误当通用库导入)
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub struct KbBusinessFile {
    pub entries: Vec<KbEntry>,
    #[serde(default)]
    pub last_updated: i64,
}

/// 当前激活套包的业务 KB 条目 (apply/unload 时整体装载/清空, 启动 apply_inner 同路径)
static KB_BUSINESS: once_cell::sync::Lazy<RwLock<Vec<KbEntry>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(Vec::new()));

/// 业务 KB 文件路径: data/packs/kb_industry_{industry}.json (与 industry_x.json 同目录)
pub fn business_kb_path(industry: &str) -> std::path::PathBuf {
    crate::kb_pack::packs_dir().join(format!("kb_industry_{}.json", industry))
}

/// 业务 KB 条目的向量索引键 — 问题在业务库内是稳定身份 (同 q 覆盖, 库内唯一),
///   键 = packbusiness:{industry}::{q}。天然按行业隔离: 切 A→B 后 A 的行不会被
///   回填误刷, 且与既有 kb:/suggest:/pack: 键段不撞车。
pub fn business_emb_key(industry: &str, q: &str) -> String {
    format!("packbusiness:{}::{}", industry, q)
}

/// 加载某套包业务 KB 进内存 (文件不存在 = 空库, 不是错误 — 套包可以没有业务知识)
pub fn business_load(industry: &str) -> usize {
    let path = business_kb_path(industry);
    let mut loaded = Vec::new();
    if let Ok(data) = std::fs::read_to_string(&path) {
        match serde_json::from_str::<KbBusinessFile>(&data) {
            Ok(f) => loaded = f.entries,
            Err(e) => {
                // 脏文件不丢: 备份 .kbcorrupt-<ts> 后按空库继续 (与 kb_pack read_pack_recover 同思路)
                crate::runtime_log::warn(&format!("[kb] 业务KB {} parse 失败, 备份后按空库: {}", path.display(), e));
                let bak = path.with_extension(format!("json.kbcorrupt-{}", now()));
                let _ = std::fs::rename(&path, &bak);
            }
        }
    }
    let n = loaded.len();
    *KB_BUSINESS.write() = loaded;
    n
}

/// 清空当前业务 KB 内存 (套包切走/卸载时)
pub fn business_clear() {
    KB_BUSINESS.write().clear();
}

/// 当前激活套包的业务 KB 条目快照 (kb_entries_snapshot 挂载用)
pub fn business_entries_active() -> Vec<KbEntry> {
    KB_BUSINESS.read().clone()
}

/// 某套包业务 KB 条目数 (前端方案卡/条目管理用, 直接读文件不依赖激活态)
pub fn business_count(industry: &str) -> usize {
    let path = business_kb_path(industry);
    match std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<KbBusinessFile>(&s).ok()) {
        Some(f) => f.entries.len(),
        None => 0,
    }
}

/// 某套包业务 KB 全量条目 (条目管理弹窗用)
pub fn business_list(industry: &str) -> Vec<KbEntry> {
    let path = business_kb_path(industry);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<KbBusinessFile>(&s).ok())
        .map(|f| f.entries)
        .unwrap_or_default()
}

/// 写入业务 KB 文件 (原子写, 与 kb_general_save 同口径); entries 为空也写 (允许清空)
pub fn business_save(industry: &str, entries: &[KbEntry]) -> Result<(), String> {
    if !crate::kb_pack::industry_valid(industry) {
        return Err("非法套包代号".into());
    }
    let file = KbBusinessFile { entries: entries.to_vec(), last_updated: now() };
    let json = serde_json::to_string_pretty(&file).map_err(|e| format!("serialize: {}", e))?;
    let path = business_kb_path(industry);
    crate::atomic_write::write_atomic(&path, json.as_bytes())
        .map_err(|e| format!("write {}: {}", path.display(), e))?;
    // 激活中的套包 → 内存同步刷新 (立即生效, 不依赖重新 apply)
    if crate::kb_pack::active_industry().as_deref() == Some(industry) {
        *KB_BUSINESS.write() = entries.to_vec();
    }
    Ok(())
}

/// 添加/覆盖一条业务知识 (同 q 覆盖, 与 kb_general_add_scoped 同语义)。
///   scope 与手教通用库同口径: 默认 shared (两端共用), 业务条目也可以标 weixin/wecom。
///   返回条目向量键 — 调用方据此 upsert 向量。
pub fn business_add(industry: String, q: String, a: String, scope: Option<String>) -> Result<(KbEntry, String), String> {
    if q.trim().is_empty() || a.trim().is_empty() {
        return Err("问题和答案都不能为空".into());
    }
    if !crate::kb_pack::industry_valid(&industry) {
        return Err("非法套包代号".into());
    }
    let scope = scope.map(|s| normalize_scope(&s)).unwrap_or_else(default_scope);
    let q_trim = q.trim().to_string();
    // 条目的 source_ref 标 packbusiness:{industry}::{q} — 与向量键同源,
    // scope_for_source_ref 据此反查条目归属 (kb_matcher 向量命中复核用)
    let key = business_emb_key(&industry, &q_trim);
    let mut entries = business_list(&industry);
    let entry = KbEntry {
        q: q_trim,
        a: a.trim().to_string(),
        keywords: Vec::new(),
        category: String::new(),
        priority: 0,
        source: "bizpack".into(),
        created_at: crate::auth::now_unix_pub(),
        checked_at: 0,
        source_ref: key.clone(),
        scope,
    };
    if let Some(old) = entries.iter_mut().find(|e| e.q == entry.q) {
        old.a = entry.a.clone();
        old.scope = entry.scope.clone();
        old.source_ref = key.clone();
        old.checked_at = 0;
    } else {
        entries.push(entry.clone());
    }
    business_save(&industry, &entries)?;
    Ok((entry, key))
}

/// 修改一条业务知识的答案 (按 q 定位; 改完刷新 checked_at = 视为刚核对过)
pub fn business_update(industry: &str, q: &str, new_a: &str) -> Result<usize, String> {
    let new_a = new_a.trim();
    if new_a.is_empty() {
        return Err("答案不能为空".into());
    }
    let mut entries = business_list(industry);
    let mut changed = 0;
    for e in entries.iter_mut() {
        if e.q == q {
            e.a = new_a.to_string();
            e.checked_at = now();
            changed = 1;
            break;
        }
    }
    if changed > 0 {
        business_save(industry, &entries)?;
    }
    Ok(changed)
}

/// 删除一条业务知识 (按 q 定位), 返回向量键供调用方删向量 (空串 = 删了旧无键条目)
pub fn business_remove(industry: &str, q: &str) -> Result<(usize, String), String> {
    let mut entries = business_list(industry);
    let before = entries.len();
    let key = entries.iter().find(|e| e.q == q).map(|e| e.source_ref.clone()).unwrap_or_default();
    entries.retain(|e| e.q != q);
    let removed = before - entries.len();
    if removed > 0 {
        business_save(industry, &entries)?;
    }
    Ok((removed, key))
}

/// 导入业务 KB 的纯解析层 (单测友好, 不碰磁盘): 接受 {entries:[...]} 或裸 [...] 两种格式
///   (与 kb_import_json 同宽容度 — 老板会从别的机器/别的套包拷 JSON 过来)。
///   同 q 去重 (后出现的赢) + source_ref 一律重写为当前套包键 (跨库拷贝防串键)。
pub fn business_parse_import(industry: &str, json_str: &str) -> Result<Vec<KbEntry>, String> {
    if !crate::kb_pack::industry_valid(industry) {
        return Err("非法套包代号".into());
    }
    let parsed: Vec<KbEntry> = if let Ok(f) = serde_json::from_str::<KbBusinessFile>(json_str) {
        f.entries
    } else if let Ok(arr) = serde_json::from_str::<Vec<KbEntry>>(json_str) {
        arr
    } else {
        return Err("JSON 需为 {\"entries\":[...]} 或 [...]".into());
    };
    // 同 q 后出现的赢（覆盖），与 manual 库同语义；idx 记 q→out 位置
    let mut idx: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for mut e in parsed {
        e.q = e.q.trim().to_string();
        if e.q.is_empty() { continue; }
        e.source_ref = business_emb_key(industry, &e.q);
        e.source = "bizpack".into();
        match idx.get(&e.q).copied() {
            Some(i) => out[i] = e,
            None => { idx.insert(e.q.clone(), out.len()); out.push(e); }
        }
    }
    Ok(out)
}

/// 导入业务 KB (整库替换, 文件层)
pub fn business_import(industry: &str, json_str: &str) -> Result<(usize, Vec<String>), String> {
    let entries = business_parse_import(industry, json_str)?;
    business_save(industry, &entries)?;
    let keys: Vec<String> = entries.iter().map(|e| e.source_ref.clone()).collect();
    Ok((entries.len(), keys))
}

/// 导出业务 KB (整库 JSON 字符串, 供拷走/分享/备份)
pub fn business_export(industry: &str) -> Result<String, String> {
    if !crate::kb_pack::industry_valid(industry) {
        return Err("非法套包代号".into());
    }
    let entries = business_list(industry);
    serde_json::to_string_pretty(&KbBusinessFile { last_updated: 0, entries })
        .map_err(|e| format!("serialize: {}", e))
}

// ====== 统一检索 (Phase A 新) ======

/// Phase 3: 全部 KB 条目快照 (通用 + 自动 + 行业套包 + 业务KB), 供 reply_pipeline 的 KbMatcher 使用
/// 转换: kb.rs KbEntry (q/a/keywords: Vec<String>) → kb_matcher::KbEntry (question/answer/keywords: String)
/// 对标 alpha9 KbStore.List() — pipeline 转换层, 不替代 kb.rs 现有 API
/// A16(老板 9/3): goutoujunshi (id 20000+) 和 business_builtin (id 30000+) 两个内置源已移除
pub fn kb_entries_snapshot() -> Vec<crate::kb_matcher::KbEntry> {
    kb_entries_snapshot_for(None)
}

/// 12-01 双端: 按归属线过滤的 KB 快照 (reply_pipeline 每轮调用)。
///   Some(t) → 只留 shared + 该线专属条目; None → 不过滤 (UI 列表/向量回填要全量)。
pub fn kb_entries_snapshot_for(target: Option<crate::target::Target>) -> Vec<crate::kb_matcher::KbEntry> {
    let mut out = Vec::new();
    let allow = |e: &KbEntry| match target {
        Some(t) => scope_allows(&e.scope, t),
        None => true,
    };
    {
        let k = KB_GENERAL.read();
        for (i, e) in k.entries.iter().enumerate() {
            if !allow(e) {
                continue;
            }
            out.push(to_matcher_entry(i as i64 + 1, e, "general"));
        }
    }
    {
        let k = KB_AUTO.read();
        for (i, e) in k.entries.iter().enumerate() {
            if !allow(e) {
                continue;
            }
            out.push(to_matcher_entry(10000 + i as i64 + 1, e, "auto"));
        }
    }
    // A13(老板 9/2 拍板 A): 行业套包 — 稳定排序, 插入序即同分优先级
    // 顺序敏感: 行业包在 base 包之前 (同分时行业包 override 条目赢 base, 与 tools/sim_packs.py 验证语义一致);
    // 两者都在用户 manual/auto 之后, 用户数据永远赢
    { let k = crate::kb_pack::pack_entries_industry();
      for (i, e) in k.iter().enumerate() {
          if !allow(e) { continue; }
          out.push(to_matcher_entry(40000 + i as i64 + 1, e, "pack_industry"));
      } }
    { let k = crate::kb_pack::pack_entries_base();
      for (i, e) in k.iter().enumerate() {
          if !allow(e) { continue; }
          out.push(to_matcher_entry(50000 + i as i64 + 1, e, "pack_base"));
      } }
    // v5.9.92: 当前激活套包的业务知识库 (老板 12-10 拍板 A 套包=A 人设+A 知识库)。
    //   id 段 60000+ (在 base 之后: 业务手教知识不应压 base 通用话术 — 但业务问题特异性
    //   高, 关键词分通常自然胜出); 未激活套包时内存为空 = 不进快照 = 不命中, 天然隔离。
    { let k = business_entries_active();
      for (i, e) in k.iter().enumerate() {
          if !allow(e) { continue; }
          out.push(to_matcher_entry(60000 + i as i64 + 1, e, "business"));
      } }
    out
}

pub(crate) fn to_matcher_entry(id: i64, e: &KbEntry, source: &str) -> crate::kb_matcher::KbEntry {    // A29-D11(老板 9/3 拍板): upload 来源的价格/库存类卡超 14 天 → 注入侧追加"先确认"降级提示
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
        scope: normalize_scope(&e.scope),
    }
}

/// 12-01 双端: 按 source_ref 反查条目适用线 (语义缓存/向量检索命中时用)。
///   用户条目按自身 scope; 找不到 (套包/建议/AI 生成) 或无来源 → shared。
pub fn scope_for_source_ref(sr: &str) -> String {
    if !sr.is_empty() {
        {
            let k = KB_GENERAL.read();
            if let Some(e) = k.entries.iter().find(|e| e.source_ref == sr) {
                return normalize_scope(&e.scope);
            }
        }
        {
            let k = KB_AUTO.read();
            if let Some(e) = k.entries.iter().find(|e| e.source_ref == sr) {
                return normalize_scope(&e.scope);
            }
        }
        // v5.9.92: 业务 KB 条目 (key = packbusiness:{industry}::{q}, 与向量键同源)
        if let Some(rest) = sr.strip_prefix("packbusiness:") {
            if let Some(ind) = rest.split("::").next() {
                if let Some(e) = business_list(ind).iter().find(|e| e.source_ref == sr) {
                    return normalize_scope(&e.scope);
                }
            }
        }
    }
    default_scope()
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

    // 12-02 本机测试实修: 客户机 kb_general.json 里 `"priority": ""` (外部导入脚本写出),
    //   旧版 serde 严格 i32 → 整库 parse Err → 手动知识库 50 条全丢。容错反序列化必须:
    //   脏字段落 0, 数字/数字串照收, 绝不让一条脏字段打回整库。
    #[test]
    fn priority_lenient_deserialization_survives_dirty_data() {
        // 空串 / 乱码串 / null → 0
        for dirty in ["\"\"", "\"高\"", "null"] {
            let json = format!(
                "{{\"q\":\"问\",\"a\":\"答\",\"keywords\":[],\"priority\":{}}}",
                dirty
            );
            let e: KbEntry = serde_json::from_str(&json)
                .unwrap_or_else(|err| panic!("脏 priority {} 不得让整条 Err: {}", dirty, err));
            assert_eq!(e.priority, 0, "脏值 {} 应落 0", dirty);
        }
        // 数字照收
        let e: KbEntry =
            serde_json::from_str("{\"q\":\"问\",\"a\":\"答\",\"keywords\":[],\"priority\":5}")
                .unwrap();
        assert_eq!(e.priority, 5);
        // 数字串解析
        let e: KbEntry =
            serde_json::from_str("{\"q\":\"问\",\"a\":\"答\",\"keywords\":[],\"priority\":\"3\"}")
                .unwrap();
        assert_eq!(e.priority, 3);
        // 缺字段 → 默认 0
        let e: KbEntry =
            serde_json::from_str("{\"q\":\"问\",\"a\":\"答\",\"keywords\":[]}").unwrap();
        assert_eq!(e.priority, 0);
    }

    // R3 (9/29): 5 个测试并行共享全局 KB_AUTO/KB_GENERAL (clear+add 互踩) — 实测随机红:
    //   auto_entry 断言撞上 dedup 测试写入的 image:foo.png ("1.pdf 在"/left=doc:2.pdf right=image:foo.png)。
    //   一把测试锁串行化 (into_inner 防某个测试 panic 后 poison 锁卡死全组)。
    static KB_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn mk(q: &str, kw: &[&str], a: &str, src: &str) -> KbEntry {
        KbEntry {
            q: q.into(),
            a: a.into(),
            keywords: kw.iter().map(|s| s.to_string()).collect(),
            category: "".into(),
            priority: 5,
            source: src.into(),
            created_at: 0,
            checked_at: 0,
            source_ref: "".into(),
            scope: default_scope(),
        }
    }

    #[test]
    fn auto_kb_dedup_by_q_and_source_ref() {
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        KB_GENERAL.write().entries.clear();
        KB_GENERAL.write().entries.push(mk("在吗", &["在吗"], "在的", "manual"));
        let hit = kb_search("在吗");
        assert!(hit.is_some());
        assert_eq!(hit.unwrap().a, "在的");
    }

    // ══ v5.9.6 (老板 9/17 "知识库条目不能编辑/删除") ══
    #[test]
    fn general_update_changes_answer_and_marks_checked() {
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        KB_GENERAL.write().entries.clear();
        kb_general_add("退货政策".into(), "7天无理由".into()).unwrap();
        // 改答案
        let n = kb_general_update("退货政策", "15天无理由, 需保持包装完好").unwrap();
        assert_eq!(n, 1, "应命中 1 条");
        let e = kb_search("退货政策").expect("条目应在");
        assert_eq!(e.a, "15天无理由, 需保持包装完好");
        assert!(e.checked_at > 0, "改过 = 视为刚核对过 (脱离 30 天过期清单)");
        // 空答案拒绝
        assert!(kb_general_update("退货政策", "   ").is_err());
        // 不存在的问题 → 0 条 (不报错, 前端可提示)
        assert_eq!(kb_general_update("不存在的问题", "x").unwrap(), 0);
    }

    #[test]
    fn auto_entry_remove_and_update_are_precise() {
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        KB_AUTO.write().entries.clear();
        // 两份不同资料学出同名知识: 只删/改目标那份, 另一份必须原样保留
        let mut a = mk("价格", &["价格"], "199元", "auto_doc");
        a.source_ref = "doc:1.pdf".into();
        let mut b = mk("价格", &["价格"], "299元", "auto_doc");
        b.source_ref = "doc:2.pdf".into();
        kb_auto_add(a).unwrap();
        kb_auto_add(b).unwrap();
        assert_eq!(kb_auto_count(), 2);

        // 改 doc:1.pdf 的答案 → 2.pdf 不受影响
        let n = kb_auto_update("价格", "doc:1.pdf", "189元(活动价)").unwrap();
        assert_eq!(n, 1);
        let list = kb_auto_list();
        let one = list.iter().find(|e| e.source_ref == "doc:1.pdf").expect("1.pdf 在");
        let two = list.iter().find(|e| e.source_ref == "doc:2.pdf").expect("2.pdf 在");
        assert_eq!(one.a, "189元(活动价)");
        assert_eq!(two.a, "299元", "另一份资料的条目不能被牵连");

        // 删 doc:1.pdf → 只剩 2.pdf
        let _ = kb_auto_remove_entry("价格", "doc:1.pdf");
        let left = kb_auto_list();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].source_ref, "doc:2.pdf");

        // 空答案拒绝
        assert!(kb_auto_update("价格", "doc:2.pdf", "").is_err());
    }

    #[test]
    fn kb_import_json_accepts_both_formats() {
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        KB_GENERAL.write().entries.clear();
        let n1 = kb_import_json(r#"{"entries":[{"q":"x","a":"y","keywords":["k"]}]}"#.into()).unwrap();
        assert_eq!(n1, 1);
        let n2 = kb_import_json(r#"[{"q":"a","a":"b","keywords":["k"]}]"#.into()).unwrap();
        assert_eq!(n2, 1);
        assert_eq!(kb_count(), 1);
    }

    // ===== 12-01 双端: KB 适用线 (shared / weixin / wecom) =====

    /// 合法性: 通用两端都命中, 专属只命中本线; 非法值归一成 shared (不把知识藏起来)。
    #[test]
    fn scope_allows_matches_line_and_defaults_to_shared() {
        use crate::target::Target;
        assert!(scope_allows("shared", Target::Weixin));
        assert!(scope_allows("shared", Target::WeCom));
        assert!(scope_allows("weixin", Target::Weixin));
        assert!(!scope_allows("weixin", Target::WeCom));
        assert!(scope_allows("wecom", Target::WeCom));
        assert!(!scope_allows("wecom", Target::Weixin));
        // 非法/大小写/别名统一归一
        assert_eq!(normalize_scope(" WECOM "), "wecom");
        assert_eq!(normalize_scope("wxwork"), "wecom");
        assert_eq!(normalize_scope("wechat"), "weixin");
        assert_eq!(normalize_scope("乱写"), "shared");
        assert!(scope_allows("乱写", Target::WeCom), "非法值不得让条目消失");
    }

    /// 检索快照: 按端过滤, shared 始终在; None = 全量 (UI 列表/向量回填用)。
    #[test]
    fn snapshot_for_filters_by_scope_without_losing_shared() {
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        KB_GENERAL.write().entries.clear();
        KB_AUTO.write().entries.clear();
        KB_GENERAL.write().entries.push(KbEntry { scope: "shared".into(), ..mk("通用问", &["通用"], "通用答", "manual") });
        KB_GENERAL.write().entries.push(KbEntry { scope: "weixin".into(), ..mk("个微问", &["个微"], "个微答", "manual") });
        KB_GENERAL.write().entries.push(KbEntry { scope: "wecom".into(), ..mk("企微问", &["企微"], "企微答", "manual") });

        let all = kb_entries_snapshot_for(None);
        assert!(all.iter().any(|e| e.question == "通用问"));
        assert!(all.iter().any(|e| e.question == "个微问"));
        assert!(all.iter().any(|e| e.question == "企微问"));

        let wx = kb_entries_snapshot_for(Some(crate::target::Target::Weixin));
        assert!(wx.iter().any(|e| e.question == "通用问"));
        assert!(wx.iter().any(|e| e.question == "个微问"));
        assert!(!wx.iter().any(|e| e.question == "企微问"), "个微轮不能用企微专属知识");

        let wc = kb_entries_snapshot_for(Some(crate::target::Target::WeCom));
        assert!(wc.iter().any(|e| e.question == "通用问"));
        assert!(wc.iter().any(|e| e.question == "企微问"));
        assert!(!wc.iter().any(|e| e.question == "个微问"));
    }

    // ===== v5.9.92 行业套包挂载业务知识库 =====

    /// 向量键格式钉死: packbusiness:{industry}::{q} — 行业间不撞车, 与 kb:/suggest:/pack: 键段正交
    #[test]
    fn business_emb_key_is_industry_scoped() {
        assert_eq!(business_emb_key("b2b", "价格"), "packbusiness:b2b::价格");
        assert_ne!(business_emb_key("b2b", "价格"), business_emb_key("hr", "价格"), "不同行业同题必须不同键");
    }

    /// 导入解析: {entries:[...]} 与裸 [...] 都收; 同 q 去重; 空 q 丢弃; 跨库拷贝的旧 source_ref 一律重写
    #[test]
    fn business_parse_import_both_formats_dedup_and_rewrite_keys() {
        let wrapped = r#"{"entries":[{"q":"价格","a":"199元"},{"q":"发货","a":"48小时"}]}"#;
        let v1 = business_parse_import("b2b", wrapped).unwrap();
        assert_eq!(v1.len(), 2);
        assert!(v1.iter().all(|e| e.source_ref.starts_with("packbusiness:b2b::")), "键必须重写为目标行业");

        // 跨库拷贝: 条目里带 hr 行业的旧键 → 必须重写 (防 A 库拷进 B 后串键)
        let foreign = r#"[{"q":"价格","a":"199元","source_ref":"packbusiness:hr::价格","source":"bizpack"},{"q":"价格","a":"299元"},{"q":"  ","a":"空q丢弃"},{"q":"发货","a":"48小时"}]"#;
        let v2 = business_parse_import("b2b", foreign).unwrap();
        assert_eq!(v2.len(), 2, "同 q 去重 + 空 q 丢弃");
        let price = v2.iter().find(|e| e.q == "价格").unwrap();
        assert_eq!(price.a, "299元", "同 q 后出现的赢");
        assert_eq!(price.source_ref, "packbusiness:b2b::价格", "旧行业键必须重写");

        // 非法 industry 拒
        assert!(business_parse_import("UPPER!!", wrapped).is_err());
        // 垃圾 JSON 拒
        assert!(business_parse_import("b2b", "not json").is_err());
        // v5.9.92: 手导 JSON 漏写 keywords 不得整库拒 (脏数据容错, 与 priority 同口径)
        let v3 = business_parse_import("b2b", r#"[{"q":"无kw","a":"x"}]"#).unwrap();
        assert_eq!(v3.len(), 1);
        assert!(v3[0].keywords.is_empty(), "缺 keywords 落空列表, 匹配降级 q/a 扫描");
    }

    /// 快照挂载: 激活业务库进检索 (id 段 60000+); 未激活 (内存空) 不进快照 = 不命中
    #[test]
    fn business_entries_mount_into_snapshot_only_when_active() {
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        KB_BUSINESS.write().clear();
        // 未激活: 快照里没有业务条目
        let before = kb_entries_snapshot();
        assert!(!before.iter().any(|e| e.question == "业务问"), "未激活业务库不得进检索");
        // 激活 (测试直接灌内存, 不碰文件)
        let biz = KbEntry {
            q: "业务问".into(),
            a: "业务答".into(),
            keywords: vec!["业务".into()],
            category: String::new(),
            priority: 0,
            source: "bizpack".into(),
            created_at: 0,
            checked_at: 0,
            source_ref: business_emb_key("b2b", "业务问"),
            scope: "wecom".into(), // 企微专属: 个微轮不得命中
        };
        KB_BUSINESS.write().push(biz);
        let all = kb_entries_snapshot_for(None);
        assert!(all.iter().any(|e| e.question == "业务问"));
        let wc = kb_entries_snapshot_for(Some(crate::target::Target::WeCom));
        assert!(wc.iter().any(|e| e.question == "业务问"), "企微轮应命中企微专属业务条目");
        let wx = kb_entries_snapshot_for(Some(crate::target::Target::Weixin));
        assert!(!wx.iter().any(|e| e.question == "业务问"), "个微轮不得命中企微专属业务条目");
        KB_BUSINESS.write().clear();
    }

    /// 新增条目: 不传 scope = shared; 传 wecom 就只给企微; 同 q 覆盖会连同适用线一起更新。
    #[test]
    fn manual_add_respects_scope_and_updates_on_overwrite() {
        let _kb_guard = KB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        KB_GENERAL.write().entries.clear();
        let e1 = kb_general_add_scoped("退货运费谁出".into(), "我们承担".into(), None).unwrap();
        assert_eq!(e1.scope, "shared");
        let e2 = kb_general_add_scoped("企业开票怎么开".into(), "联系财务".into(), Some("wecom".into())).unwrap();
        assert_eq!(e2.scope, "wecom");
        let e3 = kb_general_add_scoped("企业开票怎么开".into(), "联系财务开专票".into(), Some("shared".into())).unwrap();
        assert_eq!(e3.scope, "shared");
        let list = kb_list();
        assert_eq!(list.len(), 2, "同 q 覆盖, 不新增行");
        let one = list.iter().find(|e| e.q == "企业开票怎么开").expect("覆盖后的条目在");
        assert_eq!(one.a, "联系财务开专票");
        assert_eq!(one.scope, "shared", "覆盖时适用线跟着更新");
    }
}
