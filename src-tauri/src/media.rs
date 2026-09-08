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
    let path = crate::screenshot::data_path(MEDIA_INDEX_PATH);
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
    let path = crate::screenshot::data_path(MEDIA_INDEX_PATH);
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
                    let abs_path = crate::screenshot::data_path(rel_path);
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
    let path = crate::screenshot::data_path(SEND_INDEX_PATH);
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
    let path = crate::screenshot::data_path(SEND_INDEX_PATH);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, json).map_err(|e| format!("write send index: {}", e))?;
    Ok(())
}

/// 上传发送素材: 只登记不学习 (老板 9/4: "发送的材料内容不需要学习, 只需要匹配好发送场景")
/// desc = 场景说明 (空则用文件名), 复用 kb_q 字段存
pub fn media_upload_send(src_path: &str, desc: &str) -> Result<MediaItem, String> {
    // v5.6.0 (老板 9/6 参照微泡素材库拍板): 发送库配额 — 最多 100 个文件, 单文件上限 50MB
    const SEND_MAX_FILES: usize = 100;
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
    let target_dir = crate::screenshot::data_path(&format!("{}/{}", SEND_ROOT, subdir));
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
    let abs = crate::screenshot::data_path(rel);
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
    // 表情包放行 (老板 9/8 拍板): 仅放行 stickers/ 子目录下在册的 kind=sticker 条目;
    // A33 双库铁律不变 — 其它一切学习库路径 (资料/图片) 仍然一律拦截
    if rel.starts_with("data/media/stickers/") && !rel.contains("..") {
        let idx = MEDIA_INDEX.read();
        return idx.items.iter().any(|i| {
            i.kind == "sticker" && i.source_ref.splitn(2, ':').nth(1) == Some(rel)
        });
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

pub fn media_get(source_ref: &str) -> Option<MediaItem> {
    MEDIA_INDEX.read().items.iter().find(|i| i.source_ref == source_ref).cloned()
}

/// 上传素材: 复制 + OCR/extract + LLM 总结 → auto KB
/// as_sticker (老板 9/8 拍板): 图片扩展 + true → kind=sticker, 只登记一句使用场景, 不学习
pub fn media_upload(src_path: &str, as_sticker: bool) -> Result<MediaItem, String> {
    let src = Path::new(src_path);
    if !src.exists() { return Err(format!("file not found: {}", src_path)); }

    let bytes = std::fs::read(src).map_err(|e| format!("read {}: {}", src_path, e))?;
    let hash = sha1_hash(&bytes);
    let size = bytes.len() as u64;
    let filename = src.file_name().ok_or("invalid filename")?.to_string_lossy().to_string();

    let ext = src.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    // v3.1 老板 8/28 拍"完整全部执行并检验": 扩 docx/xlsx/pptx/mp4 等文件类型
    // 表情包 (老板 9/8 拍板): 图片扩展 + as_sticker=true → kind=sticker, 独立子目录/前缀
    let (kind, subdir, src_prefix) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" if as_sticker => ("sticker", "stickers", "sticker"),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" => ("image", "images", "image"),
        "txt" | "md" => ("txt", "files", "doc"),
        "pdf" => ("pdf", "files", "doc"),
        "docx" => ("docx", "files", "doc"),
        "xlsx" => ("xlsx", "files", "doc"),
        "pptx" => ("pptx", "files", "doc"),
        "mp4" | "mov" | "avi" | "mkv" => ("video", "videos", "video"),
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
    let target_dir = crate::screenshot::data_path(&format!("{}/{}", MEDIA_ROOT, subdir));
    std::fs::create_dir_all(&target_dir).map_err(|e| format!("create dir: {}", e))?;
    let target_path = target_dir.join(&filename);
    std::fs::copy(src, &target_path).map_err(|e| format!("copy: {}", e))?;
    let rel_path = format!("data/media/{}/{}", subdir, filename);
    let source_ref = format!("{}:{}", src_prefix, rel_path);

    // 表情包 (老板 9/8 拍板): 只登记 + 一句使用场景存 kb_q, 不学习/不抽卡/不占学习额度
    if kind == "sticker" {
        let fallback = Path::new(&filename).file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| filename.clone());
        let scene = match image_to_text(&target_path) {
            Ok(t) => {
                let one: String = t.lines()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty())
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(30)
                    .collect();
                if one.is_empty() { fallback } else { one }
            }
            Err(e) => {
                // A9 铁令精神: 场景识别失败静默降级, 文件名兜底, 不挡上传
                crate::runtime_log::warn(&format!("[media] sticker 场景识别失败, 文件名兜底: {}", e));
                fallback
            }
        };
        let item = MediaItem {
            source_ref: source_ref.clone(),
            kind: kind.into(),
            filename,
            hash,
            kb_q: scene.clone(),
            kb_a: String::new(),
            kb_keywords: vec![],
            uploaded_at: now_unix(),
            size,
            file_missing: false,
        };
        MEDIA_INDEX.write().items.push(item.clone());
        media_save()?;
        crate::runtime_log::info(&format!("[media] sticker 上传 OK: {} (场景: {})", item.filename, scene));
        return Ok(item);
    }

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
    };

    let item = MediaItem {
        source_ref: source_ref.clone(),
        kind: kind.into(),
        filename,
        hash,
        kb_q: entry.q.clone(),
        kb_a: entry.a.clone(),
        kb_keywords: entry.keywords.clone(),
        uploaded_at: now_unix(),
        size,
        file_missing: false,
    };
    MEDIA_INDEX.write().items.push(item.clone());
    media_save()?;
    Ok(item)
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
            let abs = crate::screenshot::data_path(&rel);
            if abs.exists() {
                let _ = std::fs::remove_file(abs);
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
    if let Some(rel) = source_ref.splitn(2, ':').nth(1) {
        let path = crate::screenshot::data_path(rel);
        let _ = std::fs::remove_file(&path);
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

// ====== 表情包拟人回复 (老板 9/8 拍板) ======
// kind=sticker 条目存学习库 stickers/ 子目录, 只登记不学习;
// 上传时 image_to_text 生成一句使用场景存 kb_q, 供 AI 挑选配发。

#[derive(Clone, Debug, Serialize)]
pub struct StickerInfo {
    pub name: String,
    pub scene: String,
    pub source_ref: String,
}

/// 全部表情包条目 (name=文件名, scene=使用场景)
pub fn media_list_stickers() -> Vec<StickerInfo> {
    MEDIA_INDEX.read().items.iter()
        .filter(|i| i.kind == "sticker")
        .map(|i| StickerInfo {
            name: i.filename.clone(),
            scene: i.kb_q.clone(),
            source_ref: i.source_ref.clone(),
        })
        .collect()
}

/// 表情包开关 (config.json sticker_enabled, 默认 false); 读失败 = 关
pub fn sticker_enabled() -> bool {
    let path = crate::screenshot::data_path("config.json");
    let s = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(_) => return false,
    };
    serde_json::from_str::<serde_json::Value>(&s).ok()
        .and_then(|v| v.get("sticker_enabled").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

/// 写开关 (拿 config_write_lock 读-改-写, 同 fav_card 模式, 防 resize debounce 覆盖)
pub fn set_sticker_enabled(enabled: bool) -> Result<(), String> {
    let _guard = crate::auth::config_write_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path = crate::screenshot::data_path("config.json");
    // 安全审计修复 (9/8): 读失败/解析失败一律中止写入, 防清空配置
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config: {} (拒绝写入防止丢配置)", e))?;
    v["sticker_enabled"] = serde_json::Value::Bool(enabled);
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config: {}", e))?;
    crate::runtime_log::info(&format!("[media] 表情包开关已保存: enabled={}", enabled));
    Ok(())
}

/// 按文件名 (或去扩展名) 找表情包的相对路径; 找不到 = None
pub fn sticker_rel_path_by_name(name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() { return None; }
    let idx = MEDIA_INDEX.read();
    let found = idx.items.iter().find(|i| i.kind == "sticker" && i.filename == n)
        .or_else(|| idx.items.iter().find(|i| {
            i.kind == "sticker"
                && Path::new(&i.filename).file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .as_deref() == Some(n)
        }))?;
    found.source_ref.splitn(2, ':').nth(1).map(|s| s.to_string())
}

/// AI prompt 注入块: 开关关 / 库为空 / 读失败 → None (完全不注入, 静默降级)
pub fn sticker_prompt_block() -> Option<String> {
    if !sticker_enabled() { return None; }
    let stickers = media_list_stickers();
    if stickers.is_empty() { return None; }
    let list = stickers.iter()
        .map(|s| format!("{}: {}", s.name, if s.scene.is_empty() { "(无说明)" } else { s.scene.as_str() }))
        .collect::<Vec<_>>()
        .join("; ");
    Some(format!(
        "\n\n[表情包] 你有这些表情包可用(名称: 使用场景): {}\n\
         若想配一张表情包, 在回复最后一行单独输出 [表情]文件名。最多一张; 多数回复不发; 对方明确开玩笑/感谢/夸你时可发。\n",
        list
    ))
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
    let mut out = String::new();
    use std::io::Read;
    // 简单遍历 sheet*.xml
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| format!("xlsx file: {}", e))?;
        if f.name().starts_with("xl/worksheets/sheet") {
            let mut xml = String::new();
            f.read_to_string(&mut xml).map_err(|e| format!("read sheet: {}", e))?;
            for line in xml.lines() {
                if line.contains("<t") {
                    let s: String = line.chars().filter(|c| !c.is_whitespace() && *c != '<').collect();
                    out.push_str(&s);
                    out.push('\n');
                }
            }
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
