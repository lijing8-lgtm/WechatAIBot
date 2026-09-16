// cropper.rs - v5.2 Phase 1
// 对标旧版 alpha9 ChatAreaCropper.cs
// 8/15 02:12+ 老板拍板: 绿框 (v11 算的 ROI) 准确, 按绿框截图
// 8/15 00:20+ 老板拍板: scale=0.8 resize (OCR 2.4s 最快)
// v11 ChatAreaAutoDetector (8/15 02:00+) 找 ROI: 顶栏底 + chat list 接缝 + input box 底 - 138 + W-2
// 100% 合规: 纯 C# OpenCV 图像处理, 不动微信进程

use std::path::Path;

use image::GenericImageView;

use crate::roi_cache::RoiCache;

/// resize 缩放因子 (老板 8/15 00:20+ 拍板 scale=0.8 OCR 2.4s 最快)
pub const RESIZE_SCALE: f64 = 0.8;

/// 裁剪+resize 微信截图
/// 对标 alpha9 ChatAreaCropper.CropAndResize
///
/// src_png_path: PrintWindow 截的微信整图路径
/// out_png_path: 输出裁剪+resize 后的图路径 (None 用 temp)
/// roi_cache: 复用 caller 的 ROI session 缓存
///
/// 返回: 输出图路径
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn crop_and_resize(
    src_png_path: &str,
    out_png_path: Option<&str>,
    roi_cache: &RoiCache,
    hwnd: i64,
) -> Result<String, String> {
    let src = image::open(src_png_path).map_err(|e| format!("open src: {}", e))?;
    let (_w, _h) = src.dimensions();

    // 转灰度给 RoiCache 用 (灰度就够 detect, 节省一次转换)
    let gray = src.to_luma8();
    let roi = roi_cache.get_or_detect(&gray, hwnd)?;

    // 按 ROI 裁剪原图 (BGR/RGB 都行, image 用 RGB)
    let cropped = src.crop_imm(
        roi.rect.0 as u32,         // x
        roi.rect.1 as u32,         // y
        roi.rect.2 as u32,         // width
        roi.rect.3 as u32,         // height
    );

    // resize 0.8 (老板拍板)
    let new_w = ((roi.rect.2 as f64) * RESIZE_SCALE) as u32;
    let new_h = ((roi.rect.3 as f64) * RESIZE_SCALE) as u32;
    let resized = cropped.resize_exact(new_w, new_h, image::imageops::Triangle);

    let out = out_png_path
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            std::env::temp_dir()
                .join(format!("wechat_chat_{}.png", uuid_like()))
                .to_string_lossy()
                .into_owned()
        });

    if let Some(parent) = Path::new(&out).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    resized.save(&out).map_err(|e| format!("save: {}", e))?;
    Ok(out)
}

/// UUID-like (避免引入 uuid crate)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn uuid_like() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:x}", nanos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_scale_constant_0_8() {
        // 老板 8/15 00:20+ 拍板
        assert!((RESIZE_SCALE - 0.8).abs() < f64::EPSILON);
    }
}