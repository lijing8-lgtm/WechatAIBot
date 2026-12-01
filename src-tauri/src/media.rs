// 媒体素材库 - 老板 8/24 21:36+ 拍"图片-OCR-LLM 总结为结构化 KB" + 文件素材库
// 流程: 用户上传文件 → 复制到 data/media/{images|files}/ → OCR/extract 文本 →
//       LLM 总结为 KbEntry (auto KB) → 写素材索引 index.json
// 数据布局:
//   data/media/images/        - 图片素材 (.png/.jpg/.jpeg/.bmp/.webp)
//   data/media/files/         - 文件素材 (.txt/.md/.pdf)
//   data/media/index.json     - 素材索引 {items: [{source_ref, kind, hash, kb_q, kb_a, ...}]}
//
// AI 发文件/图片触发: Phase D 解析 AI 回复中的 [SEND_FILE:相对路径] 标记
//
// v5.14 (老板 8/31 16:56+ 拍板, 老板原话 "上传过的素材不见了"):
//   现象: data/media/ 整个目录被某次清理/部署误删, 但 kb_auto.json 里的 KB 残留还在
//   修法: media_list 取 index.json ∪ kb_auto.json 并集 (缺失文件项标 file_missing=true)
//         media_delete 兼容 file_missing (无文件可删, 仅删索引/KB)
//   副作用: 即便以后 index.json 又丢, 素材列表仍能显示所有学过的素材
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MEDIA_ROOT: &str = "data/media";
const MEDIA_INDEX_PATH: &str = "data/media/index.json";

/// 素材库相对路径 ("data/media_send/images/x.png") → 绝对路径 = <exe>/<rel>。
///   v5.38.8 (老板 9/10 拍板 A): 素材只有一个根, 绝不能再拼第二层 "data"。
///   旧版对素材用 data_path(SEND_ROOT), 而 SEND_ROOT 本身已含 "data/" → 实际写进
///   <exe>/data/data/media_send/..., 人在 <exe>/data/media_send/ 放的素材 bot 永远看不见
///   (9/10 "还是不能发图片"取证: 测试图片.png 就在那一层, 发送库对它一无所知)。
pub fn media_abs(rel: &str) -> PathBuf {
    crate::screenshot::rel_path(rel)
}

/// source_ref → **可安全删除**的绝对路径 (必须在安装根目录内, 且不含 `..`)。
///
/// v5.8.8 (9/13 P1-14 修复): `media_delete` 原实现直接把 source_ref 派生的相对路径交给
///   `media_abs` → `exe_dir().join(rel)` 然后 `remove_file`, **没有做任何 `..` 或绝对路径校验**,
///   而同一个文件里的 `is_sendable_ref` 反而是有 `rel.contains("..")` 这道闸的
///   (同一个不变量, 一处有一处没有)。
///   素材索引 (index.json) 是明文可编辑的, 一条构造出来的 `source_ref` (形如
///   `image:data/media_send/../../../../Users/x/Desktop/a.txt`) 就能删掉安装盘上任意用户可写文件。
///   另: Rust 的 `Path::join` 遇到**绝对路径**会整段替换基路径 ——
///   所以绝对路径必须在校验阶段就拒掉, 不能指望 join 之后再检查。
fn safe_media_abs(rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains("..") {
        return None;
    }
    let p = std::path::Path::new(rel);
    if p.is_absolute() || rel.starts_with('/') || rel.starts_with('\\') {
        return None;
    }
    let abs = media_abs(rel);
    let root = crate::screenshot::exe_dir();
    // 规范化后仍须落在程序目录内 (相对段/大小写/软链在这步统一归一)。
    //   两侧都走 norm_for_compare (含去 Windows verbatim 前缀), 形式一致才可比。
    let n_abs = crate::screenshot::norm_for_compare(&abs);
    let n_root = crate::screenshot::norm_for_compare(&root);
    if !n_abs.starts_with(&n_root) {
        return None;
    }
    Some(abs)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaItem {
    /// "image:data/media/images/foo.png" / "doc:data/media/files/bar.pdf"
    pub source_ref: String,
    /// "image" / "txt" / "pdf"
    pub kind: String,
    pub filename: String,
    /// SHA1, 防重复 (从 kb_auto 推导时为空)
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub kb_q: String,
    #[serde(default)]
    pub kb_a: String,
    #[serde(default)]
    pub kb_keywords: Vec<String>,
    /// v5.38.8 (老板 9/10 拍板 A): 泛化索要 ("发个图片看看") 时的兜底素材 — 每类只允许一个默认
    #[serde(default)]
    pub is_default: bool,
    pub uploaded_at: i64,
    pub size: u64,
    /// v5.14: 源文件是否还在 (从 kb_auto 推导时, 源文件被删 → true)
    #[serde(default)]
    pub file_missing: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MediaIndex {
    pub items: Vec<MediaItem>,
}

static MEDIA_INDEX: once_cell::sync::Lazy<RwLock<MediaIndex>> =
    once_cell::sync::Lazy::new(|| RwLock::new(MediaIndex::default()));

/// 加载素材索引 (启动时调)
pub fn media_load() -> Result<usize, String> {
    let path = media_abs(MEDIA_INDEX_PATH);
    match std::fs::read_to_string(&path) {
        Ok(s) => {
            let parsed: MediaIndex = serde_json::from_str(&s)
                .map_err(|e| format!("parse media index: {}", e))?;
            let n = parsed.items.len();
            *MEDIA_INDEX.write() = parsed;
            Ok(n)
        }
        Err(_) => {
            *MEDIA_INDEX.write() = MediaIndex::default();
            Ok(0)
        }
    }
}

pub fn media_save() -> Result<(), String> {
    let idx = MEDIA_INDEX.read();
    let json = serde_json::to_string_pretty(&*idx)
        .map_err(|e| format!("serialize: {}", e))?;
    let path = media_abs(MEDIA_INDEX_PATH);
    std::fs::write(&path, json)
        .map_err(|e| format!("write media index: {}", e))?;
    Ok(())
}

pub fn media_list() -> Vec<MediaItem> {
    let mut items = MEDIA_INDEX.read().items.clone();

    // v5.14 (老板 8/31 16:56+ 拍板): 并集模式 — index.json 丢了也能显示所有学过的素材
    // 从 data/kb_auto.json 推导, 凡是 source 以 auto_ 开头且 source_ref 不在已有列表里的
    let existing_refs: std::collections::HashSet<String> =
        items.iter().map(|i| i.source_ref.clone()).collect();

    let kb_path = crate::screenshot::data_path("kb_auto.json");
    if let Ok(s) = std::fs::read_to_string(&kb_path) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if let Some(entries) = v.get("entries").and_then(|e| e.as_array()) {
                for entry in entries {
                    let source = entry.get("source").and_then(|s| s.as_str()).unwrap_or("");
                    // 只取 auto_image / auto_doc (其他是聊天历史生成, 不算素材)
                    if source != "auto_image" && source != "auto_doc" { continue; }
                    let source_ref = entry.get("source_ref").and_then(|s| s.as_str()).unwrap_or("");
                    if source_ref.is_empty() { continue; }
                    if existing_refs.contains(source_ref) { continue; }

                    // 推导 MediaItem 字段
                    let rel_path = source_ref.splitn(2, ':').nth(1).unwrap_or("");
                    let abs_path = media_abs(rel_path);
                    let file_missing = !Path::new(&abs_path).exists();
                    let filename = Path::new(rel_path).file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| rel_path.to_string());
                    let size = if file_missing { 0 }
                        else { std::fs::metadata(&abs_path).map(|m| m.len()).unwrap_or(0) };
                    let kind = if source == "auto_image" { "image".to_string() }
                        else { Path::new(rel_path).extension()
                            .and_then(|e| e.to_str()).unwrap_or("txt").to_lowercase() };
                    let kb_q = entry.get("q").and_then(|s| s.as_str()).unwrap_or("").to_string();
                    let kb_a = entry.get("a").and_then(|s| s.as_str()).unwrap_or("").to_string();
                    let kb_keywords = entry.get("keywords").and_then(|k| k.as_array())
                        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    let uploaded_at = entry.get("created_at").and_then(|v| v.as_i64()).unwrap_or(0);

                    items.push(MediaItem {
                        source_ref: source_ref.to_string(),
                        kind,
                        filename,
                        hash: String::new(),
                        kb_q,
                        kb_a,
                        kb_keywords,
                        is_default: false,
                        uploaded_at,
                        size,
                        file_missing,
                    });
                }
            }
        }
    }

    items
}

// ====== A33 发送资料库 (老板 9/4 拍板双库分离: 物理隔绝"学习素材误发客户") ======
// 学习库 = data/media/ (本文件原有全部逻辑, 永不外发)
// 发送库 = data/media_send/ (独立目录+独立索引, 只登记不学习, 供 [SEND_FILE] 外发)
// 三层隔绝: ①目录/索引物理分开 ②AI 提示词只注入发送库 (ai.rs media_hint 换源)
//           ③watcher 步骤9.5 发送前 is_sendable_ref 末闸, 学习库路径一律拦截
const SEND_ROOT: &str = "data/media_send";
const SEND_INDEX_PATH: &str = "data/media_send/index.json";

static SEND_INDEX: once_cell::sync::Lazy<RwLock<MediaIndex>> =
    once_cell::sync::Lazy::new(|| RwLock::new(MediaIndex::default()));

pub fn media_send_load() -> Result<usize, String> {
    let path = media_abs(SEND_INDEX_PATH);
    match std::fs::read_to_string(&path) {
        Ok(s) => {
            let parsed: MediaIndex =
                serde_json::from_str(&s).map_err(|e| format!("parse send index: {}", e))?;
            let n = parsed.items.len();
            *SEND_INDEX.write() = parsed;
            Ok(n)
        }
        Err(_) => {
            *SEND_INDEX.write() = MediaIndex::default();
            Ok(0)
        }
    }
}

fn media_send_save() -> Result<(), String> {
    let idx = SEND_INDEX.read();
    let json = serde_json::to_string_pretty(&*idx).map_err(|e| format!("serialize: {}", e))?;
    let path = media_abs(SEND_INDEX_PATH);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, json).map_err(|e| format!("write send index: {}", e))?;
    Ok(())
}

/// 上传发送素材: 只登记不学习 (老板 9/4: "发送的材料内容不需要学习, 只需要匹配好发送场景")
/// desc = 场景说明 (空则用文件名), 复用 kb_q 字段存
pub fn media_upload_send(src_path: &str, desc: &str) -> Result<MediaItem, String> {
    // v5.6.0 (老板 9/6 参照微泡素材库拍板): 发送库配额 — 单文件上限 50MB
    // v5.9.24 (老板 9/22 晚拍板 "限制10份"): 份数 100→10 — 清单过长会稀释小模型对发送规则的
    //   注意力 (每份一行进 system prompt) 且放大"选错同名资料"概率; 现全服最大真实清单=4 份,
    //   10 = 2.5 倍余量。云端 brain.js DECIDE_MAX_MEDIA=10 同口径兜底 (老客户端截前 10)。
    const SEND_MAX_FILES: usize = 10;
    const SEND_MAX_BYTES: u64 = 50 * 1024 * 1024;
    let src = Path::new(src_path);
    if !src.exists() {
        return Err(format!("file not found: {}", src_path));
    }
    let file_len = std::fs::metadata(src).map_err(|e| format!("stat {}: {}", src_path, e))?.len();
    if file_len > SEND_MAX_BYTES {
        return Err(format!("单文件上限 50MB, 这个文件 {:.0}MB, 请压缩或拆分后再传", file_len as f64 / 1048576.0));
    }
    let bytes = std::fs::read(src).map_err(|e| format!("read {}: {}", src_path, e))?;
    let hash = sha1_hash(&bytes);
    let size = bytes.len() as u64;
    let filename = src
        .file_name()
        .ok_or("invalid filename")?
        .to_string_lossy()
        .to_string();
    let ext = src
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let (kind, subdir, src_prefix) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" => ("image", "images", "image"),
        "txt" | "md" => ("txt", "files", "doc"),
        "pdf" => ("pdf", "files", "doc"),
        "docx" => ("docx", "files", "doc"),
        "xlsx" => ("xlsx", "files", "doc"),
        "pptx" => ("pptx", "files", "doc"),
        "mp4" | "mov" | "avi" | "mkv" => ("video", "videos", "video"),
        _ => return Err(format!("unsupported extension: .{}", ext)),
    };
    // 去重 (发送库内独立, 与学习库互不影响)
    {
        let idx = SEND_INDEX.read();
        if let Some(existing) = idx.items.iter().find(|i| i.hash == hash && i.kind == kind) {
            return Ok(existing.clone());
        }
        if idx.items.len() >= SEND_MAX_FILES {
            return Err(format!("发送素材库已满 (最多 {} 个文件), 请删除一些再上传", SEND_MAX_FILES));
        }
    }
    let target_dir = media_abs(&format!("{}/{}", SEND_ROOT, subdir));
    std::fs::create_dir_all(&target_dir).map_err(|e| format!("create dir: {}", e))?;
    let target_path = target_dir.join(&filename);
    std::fs::copy(src, &target_path).map_err(|e| format!("copy: {}", e))?;
    let rel_path = format!("{}/{}/{}", SEND_ROOT, subdir, filename);
    let source_ref = format!("{}:{}", src_prefix, rel_path);
    let desc_clean = desc.trim();
    let item = MediaItem {
        source_ref,
        kind: kind.into(),
        filename: filename.clone(),
        hash,
        kb_q: if desc_clean.is_empty() {
            filename
        } else {
            desc_clean.chars().take(60).collect()
        },
        kb_a: "(发送库素材, 不参与学习)".into(),
        kb_keywords: vec![],
        is_default: false,
        uploaded_at: now_unix(),
        size,
        file_missing: false,
    };
    SEND_INDEX.write().items.push(item.clone());
    media_send_save()?;
    Ok(item)
}

pub fn media_list_send() -> Vec<MediaItem> {
    SEND_INDEX.read().items.clone()
}

/// 改发送素材的场景说明 (复用 kb_q 字段)
pub fn media_send_set_desc(source_ref: &str, desc: &str) -> Result<(), String> {
    let d = desc.trim().chars().take(60).collect::<String>();
    {
        let mut idx = SEND_INDEX.write();
        let item = idx
            .items
            .iter_mut()
            .find(|i| i.source_ref == source_ref)
            .ok_or_else(|| format!("not found: {}", source_ref))?;
        item.kb_q = d;
    }
    media_send_save()
}

/// v5.38.8 (老板 9/10 拍板 A): 设置"泛化索要兜底素材" — 客户只说"发个图片看看"没点名时,
///   同类型素材只有 1 个就直接发; 多个则发这里标了默认的那个 (每类只保留一个)。
///   source_ref 空串 = 清除全部默认。
pub fn media_set_default(source_ref: &str) -> Result<(), String> {
    {
        let mut idx = SEND_INDEX.write();
        if !source_ref.is_empty() && !idx.items.iter().any(|i| i.source_ref == source_ref) {
            return Err(format!("not found: {}", source_ref));
        }
        for it in idx.items.iter_mut() {
            it.is_default = !source_ref.is_empty() && it.source_ref == source_ref;
        }
    }
    media_send_save()
}

/// v5.38.8 (老板 9/10 拍板 A): 素材库对账 — 每个素材的名字 + 绝对路径 + 文件在不在。
///   老板一眼能看出"库里有几张图、叫什么、文件是不是真在", 杜绝"UI 看着有、bot 那边没有"。
pub fn media_reconcile_report() -> Vec<String> {
    let mut out = Vec::new();
    for (lib, root, items) in [
        ("发送库", SEND_ROOT, media_list_send()),
        ("学习库", MEDIA_ROOT, media_list()),
    ] {
        out.push(format!(
            "[media] {} 共 {} 个素材 (UI 与 bot 同一目录: {})",
            lib,
            items.len(),
            media_abs(root).display()
        ));
        for it in items {
            let rel = it.source_ref.splitn(2, ':').nth(1).unwrap_or("");
            let abs = media_abs(rel);
            let exists = abs.exists();
            out.push(format!(
                "[media]   - {} ({}) 默认={} 文件{}: {}",
                it.filename,
                it.kind,
                if it.is_default { "是" } else { "否" },
                if exists { "在位" } else { "缺失" },
                abs.display()
            ));
        }
    }
    out
}

/// v5.38.8 (老板 9/10 拍板 A): 素材库路径单一真源迁移 (幂等)。
///   历史包袱: 素材常量 SEND_ROOT/MEDIA_ROOT 自带 "data/" 前缀, 又被 data_path 拼了一层,
///   于是素材实际落在 <exe>/data/data/media{,_send}/, 而人/脚本/历史验收物把素材放在
///   <exe>/data/media{,_send}/ → bot 永远看不见 (9/10 老板"还是不能发图片"的直接成因之一)。
///   迁移: 双层目录里的文件搬到单层 (同名同 hash 去重), 索引按 hash 合并, 旧目录整体
///   挪到 data/backup/legacy-<ts>/ 而不是删除 (可回滚)。
pub fn media_migrate_layout() -> Vec<String> {
    match migrate_layout_at(&crate::screenshot::exe_dir()) {
        Ok(lines) => lines,
        Err(e) => vec![format!("[media] 路径迁移失败 (不影响启动): {}", e)],
    }
}

fn migrate_layout_at(base: &Path) -> Result<Vec<String>, String> {
    let mut log = Vec::new();
    for logical in ["media", "media_send"] {
        let old = base.join("data").join("data").join(logical);
        let new = base.join("data").join(logical);
        if !old.exists() {
            continue;
        }
        std::fs::create_dir_all(&new).map_err(|e| format!("create {}: {}", new.display(), e))?;
        // 顺序铁律: 先合并索引再搬文件。copy_tree_merge 会把旧目录里的 index.json 也一起搬走,
        //   先搬后合并 → 读不到旧索引, 合并静默变成"只用新索引" (单测踩过)。
        let old_idx = old.join("index.json");
        let new_idx = new.join("index.json");
        if old_idx.exists() {
            let merged = merge_index_files(&new_idx, &old_idx)?;
            if let Some(dir) = new_idx.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            std::fs::write(&new_idx, merged).map_err(|e| format!("write merged index: {}", e))?;
        }
        let mut moved = 0usize;
        let mut skipped = 0usize;
        copy_tree_merge(&old, &new, &mut moved, &mut skipped)?;
        // 旧目录整体归档 (不删, 可回滚)
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let arch = base.join("data").join("backup").join(format!("legacy-data-{}", ts)).join(logical);
        if let Some(p) = arch.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let archived = std::fs::rename(&old, &arch).is_ok();
        log.push(format!(
            "[media] 路径迁移 {}: 搬入 {} 个, 同 hash 跳过 {} 个, 旧目录{}",
            logical,
            moved,
            skipped,
            if archived { format!("已归档到 {}", arch.display()) } else { "归档失败(文件已合并, 可手工删)".to_string() }
        ));
    }
    Ok(log)
}

/// v5.8.13 收尾: 双层 data/data 路径收敛 — 第二批 (profiles + quota_state)。
///   v5.38.8 只迁了素材目录; profile/limits 的常量当时仍带 "data/" 前缀且走 data_path()
///   (再拼一层 data), 实际落在 <exe>/data/data/{profiles, quota_state.json}。
///   装机实证 (9/14 夜): 那一层**至今是现行活跃路径** (profiles 当晚仍有写入), 不是遗留孤儿;
///   本次两常量改走 rel_path (与素材同款), 数据在启动期一次性搬回 <exe>/data/ 单层, 旧层归档可回滚。
pub fn migrate_legacy_data_layer() -> Vec<String> {
    match migrate_data_layer_at(&crate::screenshot::exe_dir()) {
        Ok(lines) => lines,
        Err(e) => vec![format!("[legacy] data 层迁移失败 (不影响启动): {}", e)],
    }
}

fn migrate_data_layer_at(base: &Path) -> Result<Vec<String>, String> {
    let mut log = Vec::new();
    let legacy_root = base.join("data").join("data");
    if !legacy_root.exists() {
        return Ok(log); // 无旧层 → 零动作 (幂等)
    }
    // ① profiles (目录): 客户画像, 丢了不可再生 → 合并迁移, 同名以新层为准
    let old_dir = legacy_root.join("profiles");
    if old_dir.exists() {
        let new_dir = base.join("data").join("profiles");
        std::fs::create_dir_all(&new_dir)
            .map_err(|e| format!("create {}: {}", new_dir.display(), e))?;
        let mut moved = 0usize;
        let mut skipped = 0usize;
        copy_tree_merge(&old_dir, &new_dir, &mut moved, &mut skipped)?;
        let arch = archive_legacy_entry(base, &old_dir, "profiles")?;
        log.push(format!(
            "[legacy] profiles 迁移: 搬入 {} 个, 同名保留新层跳过 {} 个, 旧目录归档到 {}",
            moved, skipped, arch.display()
        ));
    }
    // ② quota_state.json (文件): 额度本地缓存 (云端硬闸兜底)。
    //    新层不存在 → 原样搬入 (保留水位/计数, 升级连续性); 新层已有 → 以新层为准, 旧档归档。
    let old_q = legacy_root.join("quota_state.json");
    if old_q.exists() {
        let new_q = base.join("data").join("quota_state.json");
        if !new_q.exists() {
            if let Some(p) = new_q.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::rename(&old_q, &new_q).map_err(|e| format!("rename quota: {}", e))?;
            log.push("[legacy] quota_state.json 迁移: 旧层原样搬入新层".to_string());
        } else {
            let arch = archive_legacy_entry(base, &old_q, "quota_state.json")?;
            log.push(format!("[legacy] quota_state.json: 新层已存在, 旧层归档到 {} (以新层为准)", arch.display()));
        }
    }
    Ok(log)
}

/// 旧层条目归档到 data/backup/legacy-data-<ts>/<name> (不删除, 可回滚)
fn archive_legacy_entry(base: &Path, old: &Path, name: &str) -> Result<PathBuf, String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let arch = base
        .join("data")
        .join("backup")
        .join(format!("legacy-data-{}", ts))
        .join(name);
    if let Some(p) = arch.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    std::fs::rename(old, &arch).map_err(|e| format!("archive {}: {}", old.display(), e))?;
    Ok(arch)
}

fn copy_tree_merge(src: &Path, dst: &Path, moved: &mut usize, skipped: &mut usize) -> Result<(), String> {
    let rd = std::fs::read_dir(src).map_err(|e| format!("read {}: {}", src.display(), e))?;
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name();
        let target = dst.join(&name);
        // 索引由 merge_index_files 单独合并 (它比"同名文件"更懂去重), 这里不碰
        if name.to_string_lossy().eq_ignore_ascii_case("index.json") {
            continue;
        }
        if p.is_dir() {
            std::fs::create_dir_all(&target).ok();
            copy_tree_merge(&p, &target, moved, skipped)?;
        } else if target.exists() {
            // 同名已存在: 内容一致就跳过, 不一致则保留新目录那份, 旧份改名留存
            let same = match (std::fs::read(&p), std::fs::read(&target)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            };
            if same {
                *skipped += 1;
            } else {
                let alt = target.with_extension(format!(
                    "{}old",
                    target.extension().and_then(|e| e.to_str()).map(|e| format!("{}.", e)).unwrap_or_default()
                ));
                let _ = std::fs::rename(&p, &alt);
                *moved += 1;
            }
        } else if std::fs::rename(&p, &target).is_err() {
            std::fs::copy(&p, &target).map_err(|e| format!("copy {}: {}", p.display(), e))?;
            let _ = std::fs::remove_file(&p);
            *moved += 1;
        } else {
            *moved += 1;
        }
    }
    Ok(())
}

/// 合并两个索引文件 (按 hash 去重): primary 优先, secondary 里 hash 不重复的追加。
/// 任一侧缺失/损坏 → 返回另一侧原样内容。
fn merge_index_files(primary: &Path, secondary: &Path) -> Result<String, String> {
    let load = |p: &Path| -> MediaIndex {
        std::fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str::<MediaIndex>(&s).ok())
            .unwrap_or_default()
    };
    let mut merged = load(primary);
    let sec = load(secondary);
    let mut seen: std::collections::HashSet<String> = merged
        .items
        .iter()
        .map(|i| if i.hash.is_empty() { i.source_ref.clone() } else { i.hash.clone() })
        .collect();
    for it in sec.items {
        let key = if it.hash.is_empty() { it.source_ref.clone() } else { it.hash.clone() };
        if seen.insert(key) {
            merged.items.push(it);
        }
    }
    serde_json::to_string_pretty(&merged).map_err(|e| format!("serialize merged index: {}", e))
}

/// v5.6.1 (老板 9/7 ② "上传的发送素材, 能否让 AI 总结是什么素材, 什么场景发送, 给用户弹窗核实修改确认"):
///   读素材内容 → LLM 一句话总结场景说明 → 前端弹窗预填, 用户核实/修改后经 media_send_set_desc 落盘。
///   用户自己一般不知道怎么填, AI 代笔 + 人把关。
pub fn media_send_suggest_desc(source_ref: &str) -> Result<String, String> {
    let item = {
        let idx = SEND_INDEX.read();
        idx.items
            .iter()
            .find(|i| i.source_ref == source_ref)
            .cloned()
    }
    .ok_or_else(|| format!("not found: {}", source_ref))?;
    let rel = source_ref.splitn(2, ':').nth(1).unwrap_or("");
    if rel.is_empty() {
        return Err("素材路径为空".into());
    }
    let abs = media_abs(rel);
    if !abs.exists() {
        return Err("素材文件已丢失, 请重新上传".into());
    }
    let text = match item.kind.as_str() {
        "image" => image_to_text(&abs)?,
        "txt" => std::fs::read_to_string(&abs).map_err(|e| format!("read: {}", e))?,
        "pdf" => extract_pdf_text(&abs)?,
        "docx" => extract_docx_text(&abs).unwrap_or_default(),
        "xlsx" => extract_xlsx_text(&abs).unwrap_or_default(),
        "pptx" => extract_pptx_text(&abs).unwrap_or_default(),
        "video" => extract_video_meta(&abs),
        _ => return Err(format!("不支持的类型: {}", item.kind)),
    };
    let text: String = text.chars().take(1200).collect();
    if text.trim().is_empty() {
        return Err("资料读不出内容, 请自己填一句场景说明".into());
    }
    let prompt = format!(
        "你是客服素材库管理员。根据资料内容写一句\"场景说明\": 这是什么资料 + 客户问什么时把它发给客户。\n\
         要求: 不超过30个字; 直接输出说明本身, 不要引号、不要解释、不要分点、不要markdown。\n\
         资料文件名: {}\n资料内容:\n{}",
        item.filename, text
    );
    let reply = crate::ai::AI_CLIENT.ai_call(crate::ai::AiRequest {
        query: prompt,
        kb_answer: None,
        persona: "default".into(),
        chat_id: format!("send_desc:{}", source_ref),
        reply_style: "default".into(),
        ai_name: "KB".into(),
        images: vec![],
        context_user_text: None,
    })?;
    // 多行输出合一行, 截 60 字 (与 media_send_set_desc 的落盘上限一致)
    let one_line: String = reply
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("；")
        .chars()
        .take(60)
        .collect();
    if one_line.is_empty() {
        return Err("AI 没总结出来, 请自己填一句".into());
    }
    crate::runtime_log::info(&format!(
        "[media] send_desc suggest OK '{}' → '{}'",
        item.filename, one_line
    ));
    Ok(one_line)
}

/// A33 发送末闸: watcher 步骤9.5 发送前强制校验 — 相对路径必须是发送库在册素材。
/// 学习库 data/media/ 的任何路径在这里都过不去 (物理隔绝的最后一道)。
pub fn is_sendable_ref(rel: &str) -> bool {
    // 9/10 老板拍板删除表情包功能 → 撤掉原来对 data/media/stickers/ 的放行例外。
    //   原因: 那个"表情包"是 1x1 占位 png (70 字节), 且在**学习库**下 ——
    //   放行它等于给"学习库素材绝不进客户窗口"这条 9/4 铁律开了个口子。
    //   现在 stickers/ 与其它学习库路径一样: 一律拦截。
    if rel.starts_with("data/media/stickers/") {
        return false;
    }
    if !rel.starts_with(SEND_ROOT) {
        return false;
    }
    if rel.contains("..") {
        return false; // 防路径穿越
    }
    let idx = SEND_INDEX.read();
    idx.items
        .iter()
        .any(|i| i.source_ref.splitn(2, ':').nth(1) == Some(rel))
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn media_get(source_ref: &str) -> Option<MediaItem> {
    MEDIA_INDEX.read().items.iter().find(|i| i.source_ref == source_ref).cloned()
}

/// 上传素材: 复制 + OCR/extract + LLM 总结 → auto KB
pub fn media_upload(src_path: &str) -> Result<MediaItem, String> {
    let src = Path::new(src_path);
    if !src.exists() { return Err(format!("file not found: {}", src_path)); }

    let bytes = std::fs::read(src).map_err(|e| format!("read {}: {}", src_path, e))?;
    let hash = sha1_hash(&bytes);
    let size = bytes.len() as u64;
    let filename = src.file_name().ok_or("invalid filename")?.to_string_lossy().to_string();

    let ext = src.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    // v3.1 老板 8/28 拍"完整全部执行并检验": 扩 docx/xlsx/pptx/mp4 等文件类型
    // v5.7.6 老板 9/11 拍板: 视频不进学习库 (只抽文件名语义学不到内容, 徒增困惑) —
    //   视频只走"发送资料" (media_upload_send), 在那边以文件形式外发。
    let (kind, subdir, src_prefix) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" => ("image", "images", "image"),
        "txt" | "md" => ("txt", "files", "doc"),
        "pdf" => ("pdf", "files", "doc"),
        "docx" => ("docx", "files", "doc"),
        "xlsx" => ("xlsx", "files", "doc"),
        "pptx" => ("pptx", "files", "doc"),
        "mp4" | "mov" | "avi" | "mkv" => {
            return Err("学习资料不支持视频 (视频请上传到\"发送资料\", 用于外发给客户)".into())
        }
        _ => return Err(format!("unsupported extension: .{}", ext)),
    };

    // 去重
    {
        let idx = MEDIA_INDEX.read();
        if let Some(existing) = idx.items.iter().find(|i| i.hash == hash && i.kind == kind) {
            return Ok(existing.clone());
        }
    }

    // 复制到 data/media/{subdir}/
    let target_dir = media_abs(&format!("{}/{}", MEDIA_ROOT, subdir));
    std::fs::create_dir_all(&target_dir).map_err(|e| format!("create dir: {}", e))?;
    let target_path = target_dir.join(&filename);
    std::fs::copy(src, &target_path).map_err(|e| format!("copy: {}", e))?;
    // v5.8.8 (9/13 审计 P2): 副本先落地, 之后才做文本抽取 + 学习额度闸 ——
    //   中间任何 `?` 提前返回 (额度超限 / 抽取失败 / 卡暂存失败) 都会留下一个
    //   **没有索引条目**的孤儿文件, 反复失败就无限占盘且用户永远看不到它。
    //   RAII 守卫: 只有真正入册(索引落盘成功)才放行, 否则 Drop 时删掉这份副本。
    let mut copy_guard = PendingCopyGuard::new(target_path.clone());
    let rel_path = format!("data/media/{}/{}", subdir, filename);
    let source_ref = format!("{}:{}", src_prefix, rel_path);

    // OCR/extract 文本
    let text = match kind {
        "image" => image_to_text(&target_path)?,
        "txt" => std::fs::read_to_string(&target_path).map_err(|e| format!("read txt: {}", e))?,
        "pdf" => extract_pdf_text(&target_path)?,
        "docx" => extract_docx_text(&target_path).unwrap_or_else(|e| format!("[docx 无文本: {}]", e)),
        "xlsx" => extract_xlsx_text(&target_path).unwrap_or_else(|e| format!("[xlsx 无文本: {}]", e)),
        "pptx" => extract_pptx_text(&target_path).unwrap_or_else(|e| format!("[pptx 无文本: {}]", e)),
        "video" => extract_video_meta(&target_path),
        _ => unreachable!(),
    };

    // M2 学习额度闸 (标准 2 万字+15 图/月, 专业 8 万字+50 图/月): 超限不烧 token, 报错带升级出口
    crate::limits::gate_learn(kind == "image", text.chars().count() as u64)?;

    // LLM 结构化 → pending 事实卡 (A29 老板 9/3 拍板: 摘要直入库升级为原子卡+数字回比+商家核对)
    //   卡暂存 kb_pending.json, 资料页核对向导逐条 [对/改/删], 盖章后才进 kb_auto
    //   索引 kb_q/kb_a 降级为显示辅助: 填文档标题 + 卡数摘要
    let source_kind = match kind {
        "image" => "auto_image",
        _ => "auto_doc",
    };
    let staged = crate::fact_card::extract_and_stage(&text, &filename, &source_ref)?;
    // M2: 抽取成功才计入本月学习额度
    crate::limits::record_learn(kind == "image", text.chars().count() as u64);
    let entry = crate::kb::KbEntry {
        q: filename.clone(),
        a: format!("(已提取 {} 条事实卡, 待核对)", staged.len()),
        keywords: vec![],
        category: String::new(),
        priority: 0,
        source: source_kind.to_string(),
        created_at: now_unix(),
        checked_at: 0,
        source_ref: source_ref.clone(),
        scope: crate::kb::default_scope(),
    };

    let item = MediaItem {
        source_ref: source_ref.clone(),
        kind: kind.into(),
        filename,
        hash,
        kb_q: entry.q.clone(),
        kb_a: entry.a.clone(),
        kb_keywords: entry.keywords.clone(),
        is_default: false,
        uploaded_at: now_unix(),
        size,
        file_missing: false,
    };
    MEDIA_INDEX.write().items.push(item.clone());
    media_save()?;
    copy_guard.disarm(); // 已入册 → 副本保留 (上面任何一步失败都会自动删掉这份副本)
    Ok(item)
}

/// "复制了但没入册"的兜底清理守卫 (v5.8.8, 9/13 审计 P2)。
///   素材流程是「先复制进 data/media/ → 再抽取文本 → 再过学习额度闸 → 再入册」,
///   中途提前返回会留下无索引的孤儿文件。入册成功时 `disarm()`, 否则 Drop 删除。
struct PendingCopyGuard {
    path: std::path::PathBuf,
    armed: bool,
}

impl PendingCopyGuard {
    fn new(path: std::path::PathBuf) -> Self {
        Self { path, armed: true }
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PendingCopyGuard {
    fn drop(&mut self) {
        if self.armed {
            if std::fs::remove_file(&self.path).is_ok() {
                crate::runtime_log::warn(&format!(
                    "[media] 上传未入册, 已清理孤儿副本: {}",
                    self.path.display()
                ));
            }
        }
    }
}

/// 删除素材 (文件 + 索引 + auto KB)
/// v5.14: 兼容 file_missing — 没文件可删直接跳过, 仅清理 KB / 索引
pub fn media_delete(source_ref: &str) -> Result<(), String> {
    // A33 双库: 发送库素材分流 — 只删文件+索引, 无 KB/事实卡/缓存联动 (发送库不参与学习)
    if source_ref.contains("/media_send/") {
        let rel = source_ref.splitn(2, ':').nth(1).unwrap_or("").to_string();
        SEND_INDEX.write().items.retain(|i| i.source_ref != source_ref);
        media_send_save()?;
        if !rel.is_empty() {
            // v5.8.8 (9/13 P1-14): 走带穿越校验的解析 — 原为裸 media_abs + remove_file
            match safe_media_abs(&rel) {
                Some(abs) => {
                    if abs.exists() {
                        let _ = std::fs::remove_file(abs);
                    }
                }
                None => crate::runtime_log::warn(&format!(
                    "[media] 拒绝删除 (发送库): source_ref 越界或含 .. — {}",
                    source_ref
                )),
            }
        }
        return Ok(());
    }
    // 先在 index.json 里找, 找不到再去 kb_auto 推导列表里找 (file_missing 项)
    let in_index = MEDIA_INDEX.read().items.iter().any(|i| i.source_ref == source_ref);
    if !in_index {
        // 校验是否真的在 kb_auto 里有 (防止误删)
        let list = media_list();
        if !list.iter().any(|i| i.source_ref == source_ref) {
            return Err(format!("not found: {}", source_ref));
        }
    }

    // 删文件 (有就删, 没有就跳过 — 不报错)
    // v5.8.8 (9/13 P1-14): 同发送库分支, 补路径穿越校验
    if let Some(rel) = source_ref.splitn(2, ':').nth(1) {
        match safe_media_abs(rel) {
            Some(path) => {
                let _ = std::fs::remove_file(&path);
            }
            None => crate::runtime_log::warn(&format!(
                "[media] 拒绝删除 (学习库): source_ref 越界或含 .. — {}",
                source_ref
            )),
        }
    }

    // 从索引删 (如果有)
    MEDIA_INDEX.write().items.retain(|i| i.source_ref != source_ref);
    media_save()?;

    // 删 auto KB
    let _ = crate::kb::kb_auto_remove(source_ref);
    // A29: 联动丢弃该文档未核对的 pending 事实卡
    let _ = crate::fact_card::discard_doc(source_ref);
    // A30-D12: 联动清该素材派生的语义缓存 (资料删了, 基于它盖章的答案不能再直返)
    let _ = crate::semantic_cache::purge_by_source_ref(source_ref);

    Ok(())
}

// ====== 工具 ======

fn sha1_hash(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// A31(老板 9/4 拍板): 图片素材视觉直读 — qwen3.7-flash 多模态抄图 (实测 3s, 保表格版式,
///   数字-价格对应关系不乱), 失败/空结果回退本地 PaddleOCR。
///   未激活套餐不调云端, 直接走本地 OCR (同 8/26 "未激活不调云端 AI" 铁令)。
fn image_to_text(path: &Path) -> Result<String, String> {
    if crate::auth::license_active_cached() {
        match crate::vision::transcribe_document_image(path) {
            Ok(t) if t.chars().count() >= 8 => {
                crate::runtime_log::info("[media] 图片走视觉直读");
                return Ok(t);
            }
            Ok(t) => {
                crate::runtime_log::warn(&format!(
                    "[media] 视觉直读结果过短({} 字), 回退本地 OCR", t.chars().count()
                ));
            }
            Err(e) => {
                crate::runtime_log::warn(&format!("[media] 视觉直读失败: {}, 回退本地 OCR", e));
            }
        }
    }
    ocr_image(path)
}

fn ocr_image(path: &Path) -> Result<String, String> {
    let img = image::open(path).map_err(|e| format!("open image: {}", e))?.to_rgb8();
    let w = img.width() as i32;
    let h = img.height() as i32;
    // RGB → BGR (交换 R/B 通道)
    let mut bgr = img.into_raw();
    for chunk in bgr.chunks_exact_mut(3) {
        chunk.swap(0, 2);
    }
    crate::ocr::ocr_run(&bgr, w, h)
        .map(|lines| lines.into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n"))
}

fn extract_pdf_text(path: &Path) -> Result<String, String> {
    pdf_extract::extract_text(path).map_err(|e| format!("pdf extract: {}", e))
}

// v3.1 老板 8/28 拍"完整全部执行并检验": docx/xlsx/pptx/video 文本提取
// docx/xlsx/pptx 是 zip+xml, 自己解压读 document.xml 文本部分
fn extract_docx_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read docx: {}", e))?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|e| format!("open docx zip: {}", e))?;
    let mut doc = zip.by_name("word/document.xml")
        .map_err(|e| format!("read document.xml: {}", e))?;
    let mut xml = String::new();
    use std::io::Read;
    doc.read_to_string(&mut xml).map_err(|e| format!("read xml: {}", e))?;
    // 简单去标签: 提取 <w:t> 之间的文本
    let mut out = String::new();
    let mut in_tag = false;
    let mut current = String::new();
    for c in xml.chars() {
        match c {
            '<' => { if !current.is_empty() { out.push_str(&current); out.push('\n'); current.clear(); } in_tag = true; }
            '>' => { in_tag = false; }
            _ if !in_tag => current.push(c),
            _ => {}
        }
    }
    if !current.is_empty() { out.push_str(&current); }
    Ok(out.trim().chars().take(3000).collect())
}

fn extract_xlsx_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read xlsx: {}", e))?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|e| format!("open xlsx zip: {}", e))?;
    use std::io::Read;

    // v5.9.39 (客户实报 9/27 "Excel 识别不出文字" 根修): 旧实现只在 sheet*.xml 里
    //   行级 grep "<t", 但现代 Excel/WPS 把**所有文本**存 xl/sharedStrings.xml,
    //   单元格只放索引 <c t="s"><v>3</v></c> — 真机那份 WPS 表 sheet1.xml 零文本,
    //   提取恒为空 → fact_card 报"文档无可用文本"。现在按 OOXML 结构正经解析:
    //   ① 先读 sharedStrings.xml 建 <si> 字符串表 (富文本多段 <r><t> 合并);
    //   ② 逐 sheet 按 <row>/<c> 单元格解析: t="s" 查表 / t="inlineStr" 读 <is><t> /
    //      其他读 <v> (数字), 同行单元格空格分隔, 行末换行 — 保留问答对齐。
    fn xml_unescape(s: &str) -> String {
        s.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&")
    }
    /// 取下一个 `<open>...</open>` 的内部文本, 返回 (文本, 闭合标签之后的游标)
    fn tag_text(xml: &str, from: usize, open: &str, close: &str) -> Option<(String, usize)> {
        let start = xml[from..].find(open)? + from;
        let body_at = start + open.len();
        let end_rel = xml[body_at..].find(close)? + body_at;
        Some((xml_unescape(&xml[body_at..end_rel]), end_rel + close.len()))
    }

    // ① sharedStrings 表
    let mut sst: Vec<String> = Vec::new();
    if let Ok(mut f) = zip.by_name("xl/sharedStrings.xml") {
        let mut xml = String::new();
        let _ = f.read_to_string(&mut xml);
        let mut cur = 0usize;
        while let Some(si_open) = xml[cur..].find("<si>") {
            let si_start = cur + si_open + 4;
            let si_end_rel = match xml[si_start..].find("</si>") {
                Some(e) => si_start + e,
                None => break,
            };
            let si_body = &xml[si_start..si_end_rel];
            // <si><t>纯文本</t></si> 或富文本 <si><r><t>a</t></r><r><t>b</t></r></si>: 合并全部 <t>
            let mut merged = String::new();
            let mut p = 0usize;
            while let Some((t, next)) = tag_text(si_body, p, "<t>", "</t>") {
                merged.push_str(&t);
                p = next;
            }
            sst.push(merged);
            cur = si_end_rel + 5;
        }
    }

    // ② 逐 sheet 解析单元格 (排序保证 sheet1 → sheet2 顺序稳定)
    let mut sheet_names: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        let name = zip.by_index(i).map_err(|e| format!("xlsx file: {}", e))?.name().to_string();
        if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
            sheet_names.push(name);
        }
    }
    sheet_names.sort();
    let mut out = String::new();
    for sname in &sheet_names {
        let mut f = zip.by_name(sname).map_err(|e| format!("read sheet: {}", e))?;
        let mut xml = String::new();
        f.read_to_string(&mut xml).map_err(|e| format!("read xml: {}", e))?;
        let mut rp = 0usize;
        while let Some(row_open_rel) = xml[rp..].find("<row ") {
            let row_body_at = rp + row_open_rel;
            let row_end_rel = match xml[row_body_at..].find("</row>") {
                Some(e) => row_body_at + e,
                None => break,
            };
            let row_body = &xml[row_body_at..row_end_rel];
            let mut line = String::new();
            let mut cp = 0usize;
            while let Some(c_open_rel) = row_body[cp..].find("<c ") {
                let c_at = cp + c_open_rel;
                let c_end_rel = match row_body[c_at..].find("</c>") {
                    Some(e) => c_at + e,
                    None => break,
                };
                let c_body = &row_body[c_at..c_end_rel];
                let is_shared = c_body.contains(r#"t="s""#);
                let is_inline = c_body.contains(r#"t="inlineStr""#);
                let cell_text = if is_inline {
                    let mut merged = String::new();
                    let mut p = 0usize;
                    while let Some((t, next)) = tag_text(c_body, p, "<t>", "</t>") {
                        merged.push_str(&t);
                        p = next;
                    }
                    Some(merged)
                } else if let Some((v, _)) = tag_text(c_body, 0, "<v>", "</v>") {
                    if is_shared {
                        v.trim().parse::<usize>().ok().and_then(|ix| sst.get(ix).cloned())
                    } else {
                        Some(v) // 数字/公式缓存值
                    }
                } else {
                    None
                };
                if let Some(t) = cell_text {
                    let t = t.trim().to_string();
                    if !t.is_empty() {
                        if !line.is_empty() {
                            line.push(' ');
                        }
                        line.push_str(&t);
                    }
                }
                cp = c_end_rel + 4;
            }
            if !line.is_empty() {
                out.push_str(&line);
                out.push('\n');
            }
            rp = row_end_rel + 6;
        }
    }
    Ok(out.trim().chars().take(3000).collect())
}

fn extract_pptx_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read pptx: {}", e))?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes))
        .map_err(|e| format!("open pptx zip: {}", e))?;
    let mut out = String::new();
    use std::io::Read;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| format!("pptx file: {}", e))?;
        if f.name().starts_with("ppt/slides/slide") && f.name().ends_with(".xml") {
            let mut xml = String::new();
            f.read_to_string(&mut xml).map_err(|e| format!("read slide: {}", e))?;
            for line in xml.lines() {
                if line.contains("<a:t") {
                    let s: String = line.chars().filter(|c| !c.is_whitespace() && *c != '<').collect();
                    out.push_str(&s);
                    out.push('\n');
                }
            }
        }
    }
    Ok(out.trim().chars().take(3000).collect())
}

fn extract_video_meta(path: &Path) -> String {
    // 视频文件二进制大, 不抽帧; 只返回文件名 + 大小, LLM 总结时会用
    let meta = std::fs::metadata(path).ok();
    let size_kb = meta.as_ref().map(|m| m.len() / 1024).unwrap_or(0);
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    format!("视频文件: {} ({} KB) — 内容无法直接提取, 凭文件名语义识别", name, size_kb)
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_xlsx_reads_sharedstrings_real_customer_file() {
        // v5.9.39 回归 (客户实报 9/27 "Excel 识别不出文字"): 旧实现只 grep sheet*.xml 的
        //   "<t", 而真实 Excel/WPS 文本全在 xl/sharedStrings.xml (单元格 t="s" 存索引)。
        //   用客户真实上传的 WPS 问答表 (fixture) 钉死: 必须提取出问答文本。
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample_wps_qa.xlsx");
        let text = extract_xlsx_text(&p).expect("提取不应失败");
        assert!(!text.trim().is_empty(), "共享字符串形态的表不能提取为空 (旧 bug)");
        assert!(text.contains("问："), "应含 sharedStrings 里的 '问：': {text}");
        assert!(text.contains("S180"), "应含 'S180' (型号): {text}");
        assert!(text.contains("指纹"), "应含开锁方式内容: {text}");
        // 行结构保留: 问答两列同行
        let has_qa_line = text.lines().any(|l| l.contains("问：") && l.contains("型号"));
        assert!(has_qa_line, "问/答应同行保留 (单元格空格分隔): {text}");
    }

    #[test]
    fn extract_xlsx_handles_inline_str_and_numbers() {
        // 合成样本: inlineStr + 数字单元格 + 富文本 si, 三形态都要读出
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample_mixed.xlsx");
        let text = extract_xlsx_text(&p).expect("提取不应失败");
        assert!(text.contains("内联"), "inlineStr 单元格必须读出: {text}");
        assert!(text.contains("128"), "数字单元格必须读出: {text}");
        assert!(text.contains("富文本A富文本B"), "富文本 <r><t> 多段必须合并: {text}");
    }

    #[test]
    fn safe_media_abs_rejects_traversal_and_absolute() {
        // P1-14 回归: 删除路径必须被收口 —— 原实现把 source_ref 派生的相对路径
        //   直接 join 到安装目录后 remove_file, 没有 `..` / 绝对路径校验,
        //   明文可改的 index.json 里一条构造值就能删掉任意可写文件。
        assert!(safe_media_abs("../../../../Users/x/Desktop/a.txt").is_none(), ".. 必须拒");
        assert!(safe_media_abs("data/media_send/../../../a.txt").is_none(), "中间 .. 必须拒");
        // Rust 的 Path::join 遇绝对路径会**整段替换**基路径 → 绝对路径必须在校验阶段就拒
        assert!(safe_media_abs("C:\\Windows\\System32\\drivers\\etc\\hosts").is_none(), "绝对路径必须拒");
        assert!(safe_media_abs("/etc/passwd").is_none(), "根路径必须拒");
        assert!(safe_media_abs("\\\\server\\share\\x.txt").is_none(), "UNC 必须拒");
        assert!(safe_media_abs("").is_none(), "空路径必须拒");
        // 正常相对路径放行 (父目录须在程序目录内 → 不存在的多级目录会因规范化兜底而失败,
        //   这里只断言"不因穿越规则被拒"即可)
        assert!(safe_media_abs("data/media_send/ok.png").is_some(), "正常相对路径应放行");
    }

    #[test]
    fn test_learn_rejects_video() {
        // v5.7.6 老板拍板: 视频不进学习库, media_upload(learn) 必须早拒 (不读 LLM/不写索引)
        let dir = std::env::temp_dir().join(format!("wk_video_learn_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.mp4");
        std::fs::write(&p, b"not-a-real-video").unwrap();
        let r = media_upload(p.to_str().unwrap());
        assert!(r.is_err(), "视频学习应被拒");
        let e = r.unwrap_err();
        assert!(e.contains("不支持视频"), "错误文案应说明视频不支持学习, 实际: {}", e);
        std::fs::remove_file(&p).ok();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_media_abs_never_doubles_data_dir() {
        let p = media_abs("data/media_send/images/x.png")
            .to_string_lossy()
            .replace('/', "\\");
        assert!(p.ends_with("data\\media_send\\images\\x.png"), "{}", p);
        assert!(!p.contains("data\\data\\"), "素材路径不能再出现双层 data: {}", p);
    }

    #[test]
    fn test_migrate_layout_merges_double_data_tree() {
        let base = std::env::temp_dir().join(format!("wk_mig_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        // 旧(双层 data)树: bot 历史写入的素材 + 索引
        let old_img = base.join("data/data/media_send/images");
        std::fs::create_dir_all(&old_img).unwrap();
        std::fs::write(old_img.join("自拍照.jpeg"), b"AAA").unwrap();
        std::fs::write(
            base.join("data/data/media_send/index.json"),
            r#"{"items":[{"source_ref":"image:data/media_send/images/自拍照.jpeg","kind":"image","filename":"自拍照.jpeg","hash":"h1","uploaded_at":1,"size":3}]}"#,
        )
        .unwrap();
        // 新(单层 data)树: 人在正确目录放的素材 + 索引
        let new_img = base.join("data/media_send/images");
        std::fs::create_dir_all(&new_img).unwrap();
        std::fs::write(new_img.join("测试图片.png"), b"BBB").unwrap();
        std::fs::write(
            base.join("data/media_send/index.json"),
            r#"{"items":[{"source_ref":"image:data/media_send/images/测试图片.png","kind":"image","filename":"测试图片.png","hash":"h2","uploaded_at":2,"size":3}]}"#,
        )
        .unwrap();

        let log = migrate_layout_at(&base).unwrap();
        assert!(!log.is_empty(), "迁移必须留日志");
        assert!(base.join("data/media_send/images/自拍照.jpeg").exists());
        assert!(base.join("data/media_send/images/测试图片.png").exists());
        let merged: MediaIndex = serde_json::from_str(
            &std::fs::read_to_string(base.join("data/media_send/index.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(merged.items.len(), 2, "索引按 hash 合并, 一个都不能丢");
        assert!(!base.join("data/data/media_send").exists(), "旧双层目录必须让位");

        // 幂等: 再跑一次无迁移动作, 索引不变
        assert!(migrate_layout_at(&base).unwrap().is_empty());
        let again: MediaIndex = serde_json::from_str(
            &std::fs::read_to_string(base.join("data/media_send/index.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(again.items.len(), 2);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ===== v5.8.13 收尾: 双层 data/data 收敛第二批 (profiles + quota_state) =====

    #[test]
    fn test_migrate_data_layer_moves_profiles_and_quota() {
        let base = std::env::temp_dir().join(format!("wk_leg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        // 旧双层层: 装机实证的活跃路径 (9/14 夜)
        let old_profiles = base.join("data/data/profiles");
        std::fs::create_dir_all(&old_profiles).unwrap();
        let _ = std::fs::write(old_profiles.join("wechat_a.json"), b"{\"ledger\":[]}");
        std::fs::write(
            base.join("data/data/quota_state.json"),
            r#"{"week_used":3}"#,
        )
        .unwrap();

        let log = migrate_data_layer_at(&base).unwrap();
        assert_eq!(log.len(), 2, "两条迁移都应留日志: {:?}", log);
        // 画像: 进新层且内容一致
        assert_eq!(
            std::fs::read(base.join("data/profiles/wechat_a.json")).unwrap(),
            b"{\"ledger\":[]}"
        );
        // 额度: 新层原本不存在 → 原样搬入 (保留水位)
        assert_eq!(
            std::fs::read_to_string(base.join("data/quota_state.json")).unwrap(),
            r#"{"week_used":3}"#
        );
        // 旧层条目已归档 (backup/legacy-data-*/), data/data 本身清空
        assert!(!base.join("data/data/profiles").exists());
        assert!(!base.join("data/data/quota_state.json").exists());
        assert!(base.join("data/backup").read_dir().unwrap().next().is_some(), "归档目录必须有内容");

        // 幂等: 再跑一次零动作
        assert!(migrate_data_layer_at(&base).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_migrate_data_layer_keeps_new_quota_over_legacy() {
        let base = std::env::temp_dir().join(format!("wk_leg2_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("data/data")).unwrap();
        // 新旧都存在: 新层是活跃真相, 必须以新层为准 (旧档归档不覆盖)
        std::fs::write(base.join("data/data/quota_state.json"), r#"{"week_used":99}"#).unwrap();
        std::fs::write(base.join("data/quota_state.json"), r#"{"week_used":5}"#).unwrap();

        let log = migrate_data_layer_at(&base).unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(
            std::fs::read_to_string(base.join("data/quota_state.json")).unwrap(),
            r#"{"week_used":5}"#,
            "新层已有 quota 时绝不能被旧层覆盖"
        );
        assert!(!base.join("data/data/quota_state.json").exists(), "旧档归档让位");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sha1_known() {
        assert_eq!(sha1_hash(b"hello"), "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d");
    }

    #[test]
    fn sha1_empty() {
        assert_eq!(sha1_hash(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn media_index_serialize_roundtrip() {
        let idx = MediaIndex::default();
        let json = serde_json::to_string(&idx).unwrap();
        let idx2: MediaIndex = serde_json::from_str(&json).unwrap();
        assert_eq!(idx.items.len(), idx2.items.len());
    }

    #[test]
    fn media_item_serialize_with_all_fields() {
        let item = MediaItem {
            source_ref: "image:data/media/images/foo.png".into(),
            kind: "image".into(),
            filename: "foo.png".into(),
            hash: "abc123".into(),
            kb_q: "q".into(),
            kb_a: "a".into(),
            kb_keywords: vec!["k1".into()],
            is_default: false,
            uploaded_at: 1234567890,
            size: 1024,
            file_missing: false,
        };
        let json = serde_json::to_string(&item).unwrap();
        let item2: MediaItem = serde_json::from_str(&json).unwrap();
        assert_eq!(item.source_ref, item2.source_ref);
        assert_eq!(item.kb_keywords, item2.kb_keywords);
    }
}
