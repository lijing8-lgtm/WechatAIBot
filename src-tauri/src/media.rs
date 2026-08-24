// 媒体素材库 - 老板 8/24 21:36+ 拍"图片-OCR-LLM 总结为结构化 KB" + 文件素材库
// 流程: 用户上传文件 → 复制到 data/media/{images|files}/ → OCR/extract 文本 →
//       LLM 总结为 KbEntry (auto KB) → 写素材索引 index.json
// 数据布局:
//   data/media/images/        - 图片素材 (.png/.jpg/.jpeg/.bmp/.webp)
//   data/media/files/         - 文件素材 (.txt/.md/.pdf)
//   data/media/index.json     - 素材索引 {items: [{source_ref, kind, hash, kb_q, kb_a, ...}]}
//
// AI 发文件/图片触发: Phase D 解析 AI 回复中的 [SEND_FILE:相对路径] 标记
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
    /// SHA1, 防重复
    pub hash: String,
    #[serde(default)]
    pub kb_q: String,
    #[serde(default)]
    pub kb_a: String,
    #[serde(default)]
    pub kb_keywords: Vec<String>,
    pub uploaded_at: i64,
    pub size: u64,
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
    MEDIA_INDEX.read().items.clone()
}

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
    let (kind, subdir, src_prefix) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "webp" => ("image", "images", "image"),
        "txt" | "md" => ("txt", "files", "doc"),
        "pdf" => ("pdf", "files", "doc"),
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

    // OCR/extract 文本
    let text = match kind {
        "image" => ocr_image(&target_path)?,
        "txt" => std::fs::read_to_string(&target_path).map_err(|e| format!("read txt: {}", e))?,
        "pdf" => extract_pdf_text(&target_path)?,
        _ => unreachable!(),
    };

    // LLM 总结 → auto KB
    let source_kind = match kind {
        "image" => "auto_image",
        _ => "auto_doc",
    };
    let entry = crate::ai::llm_summarize_to_kb(&text, source_kind, &source_ref)?;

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
    };
    MEDIA_INDEX.write().items.push(item.clone());
    media_save()?;
    Ok(item)
}

/// 删除素材 (文件 + 索引 + auto KB)
pub fn media_delete(source_ref: &str) -> Result<(), String> {
    let item = media_get(source_ref).ok_or_else(|| format!("not found: {}", source_ref))?;

    // 删文件
    if let Some(rel) = source_ref.splitn(2, ':').nth(1) {
        let path = crate::screenshot::data_path(rel);
        let _ = std::fs::remove_file(&path);
    }

    // 从索引删
    MEDIA_INDEX.write().items.retain(|i| i.source_ref != source_ref);
    media_save()?;

    // 删 auto KB
    let _ = crate::kb::kb_auto_remove(source_ref);

    Ok(())
}

// ====== 工具 ======

fn sha1_hash(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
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
        };
        let json = serde_json::to_string(&item).unwrap();
        let item2: MediaItem = serde_json::from_str(&json).unwrap();
        assert_eq!(item.source_ref, item2.source_ref);
        assert_eq!(item.kb_keywords, item2.kb_keywords);
    }
}
