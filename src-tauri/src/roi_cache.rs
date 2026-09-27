// roi_cache.rs - v5.2 Phase 1
// 对标旧版 alpha9 ChatAreaSessionCache.cs
// 8/15 02:14+ 老板拍板 SessionCache:
//   - 启动后调一次 v11 ChatAreaAutoDetector.Detect() 缓存 ROI
//   - session 内复用, 不每次都跑 v11 (v11 平均 50-100ms/次, 缓存后 <1ms/次)
//   - 窗口移动/缩放后失效, 自动重跑 v11
//
// 失效条件 (任一触发自动重跑 v11) - 老板拍板照搬:
//   - 窗口 hwnd 变化 (移动/缩放)
//   - 窗口宽高变化 (用户缩窗口)
//   - 上次 v11 Detect 失败
//   - 距离上次 v11 Detect 超过 30 分钟 (兜底)

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use image::GrayImage;

use crate::roi_detector::{detect, RoiInfo};
use windows::Win32::Foundation::HWND;

/// 30 分钟兜底失效 (老板拍板照搬 alpha9)
const MAX_AGE_SECS: u64 = 30 * 60;

/// Chat area ROI session 缓存
pub struct RoiCache {
    lock: Mutex<Option<RoiEntry>>,
    contacts_template: Option<String>,
}

struct RoiEntry {
    info: RoiInfo,
    hwnd: i64,
    w: i32,
    h: i32,
    cached_at_secs: u64,
}

impl RoiCache {
    pub fn new(contacts_template: Option<String>) -> Self {
        Self {
            lock: Mutex::new(None),
            contacts_template,
        }
    }

    /// 拿 ROI — 命中缓存直接返回, 否则跑 v11 detect
    /// 对标 alpha9 ChatAreaSessionCache.GetOrDetect
    pub fn get_or_detect(&self, gray: &GrayImage, hwnd: i64) -> Result<RoiInfo, String> {
        let now = now_secs();
        let mut guard = self.lock.lock().map_err(|e| format!("lock: {}", e))?;

        if let Some(entry) = guard.as_ref() {
            if self.is_valid(entry, gray.width() as i32, gray.height() as i32, hwnd, now) {
                // v5.9.41 (老板 9/28 拍板): 拖动会话列表分隔线不改变 hwnd/宽高 → 三个旧失效
                //   条件都感知不到。垂直度量照用缓存; 左边界每帧重扫 (亚毫秒) 并回写缓存,
                //   置信度不足则保留上一次的 left (与 detect() 的降级链一致)。
                let dpi_scale = entry.info.dpi_scale;
                if let Some((bx, conf)) =
                    crate::roi_detector::detect_chat_list_boundary(gray, dpi_scale)
                {
                    if conf >= crate::roi_detector::BOUNDARY_MIN_CONF {
                        crate::roi_detector::set_current_list_boundary(bx);
                        let e = guard.as_mut().unwrap();
                        e.info.left = bx;
                        e.info.rect.0 = bx;
                        e.info.rect.2 = e.info.right - bx;
                        e.info.confidence = conf;
                        e.info.method = "v41_dynamic_hit".to_string();
                    }
                }
                return Ok(guard.as_ref().unwrap().info.clone());
            }
        }

        // 缓存失效 / 第一次 — 跑 v11 detect
        // v5.8.9: 把窗口 DPI 缩放系数注入 (96 DPI = 1.0 → 与修复前完全一致;
        //   125%/150% 时那组 100% DPI 实测常量才按比例放大, 根治硬编码 DPI 的错位)
        let dpi_scale = crate::capture::dpi_scale_for_window(HWND(hwnd as *mut _));
        let info = detect(gray, self.contacts_template.as_deref(), dpi_scale)
            .ok_or_else(|| "v11 ChatAreaAutoDetector.Detect 失败".to_string())?;

        *guard = Some(RoiEntry {
            info: info.clone(),
            hwnd,
            w: gray.width() as i32,
            h: gray.height() as i32,
            cached_at_secs: now,
        });
        Ok(info)
    }

    /// 强制失效 (校准后重新检测, 或窗口大改)
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
    pub fn invalidate(&self) {
        if let Ok(mut g) = self.lock.lock() {
            *g = None;
        }
    }

    fn is_valid(&self, entry: &RoiEntry, w: i32, h: i32, hwnd: i64, now_secs: u64) -> bool {
        if entry.w != w || entry.h != h {
            return false; // 窗口大小变了
        }
        if hwnd != 0 && entry.hwnd != hwnd {
            return false; // hwnd 变了 (重新打开微信)
        }
        if now_secs.saturating_sub(entry.cached_at_secs) > MAX_AGE_SECS {
            return false; // 30 分钟兜底
        }
        true
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 全局 ROI 缓存实例 (watcher/sender 共享, 对标 alpha9 ChatAreaSessionCache 单例)
pub static ROI_CACHE: once_cell::sync::Lazy<RoiCache> =
    once_cell::sync::Lazy::new(|| {
        RoiCache::new(Some(crate::roi_detector::CONTACTS_TEMPLATE_PATH.to_string()))
    });

#[cfg(test)]
mod tests {
    use super::*;
    use image::GrayImage;

    fn fake_gray(w: u32, h: u32) -> GrayImage {
        // 模拟: W=600, H=500 > 阈值 (400/300), 但没有 contacts 图标 → detect 返回 None
        GrayImage::new(w, h)
    }

    #[test]
    fn cache_returns_err_when_no_contacts_template() {
        // 用极大图 (400x300) 但没 contacts → → cache 拿不到
        let cache = RoiCache::new(None);
        let gray = fake_gray(600, 500);
        let result = cache.get_or_detect(&gray, 12345);
        // 没有 contacts 图标会返回 Err (跟 alpha9 一致)
        assert!(result.is_err());
    }

    #[test]
    fn invalidate_clears_cache() {
        let cache = RoiCache::new(None);
        cache.invalidate();
        // 不 panic 即可
    }

    #[test]
    fn max_age_constant() {
        // 老板拍板 30 分钟
        assert_eq!(MAX_AGE_SECS, 1800);
    }
}