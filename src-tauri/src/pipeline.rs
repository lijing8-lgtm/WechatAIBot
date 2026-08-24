// H18-22: 业务逻辑 - 语音转文字 (alpha22 简化版)
// 24h WechatAIBot-Rust - 老板 8/23 23:20+ 拍板整图倒序扫声波图标
// 用 imageproc 的 match_template (CCoeffNormed)
use imageproc::template_matching::{match_template, MatchTemplateMethod};
use image::{GrayImage, GenericImageView};

pub fn find_voice_icon(template: &GrayImage, full_img: &GrayImage) -> Option<(i32, i32)> {
    if template.width() > full_img.width() || template.height() > full_img.height() {
        return None;
    }
    let result = match_template(full_img, template, MatchTemplateMethod::CrossCorrelationNormalized);
    let mut best = (0f32, 0u32, 0u32);
    for y in 0..result.height() {
        for x in 0..result.width() {
            let v = result.get_pixel(x, y)[0];
            if v > best.0 {
                best = (v, x, y);
            }
        }
    }
    if best.0 < 0.9 {
        return None;
    }
    let cx = best.1 as i32 + (template.width() / 2) as i32;
    let cy = best.2 as i32 + (template.height() / 2) as i32;
    Some((cx, cy))
}

// 8/24 D4 v2 老板 P0 拍: 整图倒序 Y 扫描, 找最下面一个声波图标
// 8/23 23:20+ 老板拍板 alpha22: 纯模板匹配, 不用 OCR 配对 (转过的没图标, 不会误命中)
// 8/17 18:27+ 老板拍板 B: 倒序 Y 扫描, 第一命中 = 最下面未转的
//   之前 v2.5.7.22 整图找 maxVal=1.0000 命中已转的 (367, 493)
//   之前 v2.5.7.23 错误 ROI 限制 (200,120,60,60) 0.16-0.27 不匹配
// stepY=30 像素/行, templateBuffer=50 像素 (模板 30x34 + buffer)
// 阈值 0.9 (老板 8/17 18:27+ 拍板: 跟锚点/菜单一致, 不允许改)
// 输入: gray bytes + w/h (screenshot.rs 一次性算好缓存)
// 返回: Some((cx, cy)) = 声波图标中心在全屏坐标空间 (跟 capture_primary() 同坐标系)
pub fn find_voice_icon_inverted_y(
    template: &GrayImage,
    gray: &[u8], w: u32, h: u32,
) -> Option<(i32, i32)> {
    if template.width() > w || template.height() > h {
        return None;
    }
    if gray.len() < (w * h) as usize {
        return None;
    }
    // 一次 wrap, 后面按行索引裁 ROI
    let full = GrayImage::from_vec(w, h, gray.to_vec())
        .or_else(|| {
            // gray bytes 来自 cap.gray, 长度一定 = w*h, 兜底兜底
            let mut buf = gray.to_vec();
            buf.resize((w * h) as usize, 0);
            GrayImage::from_vec(w, h, buf)
        })?;
    const STEP_Y: u32 = 30;
    const TEMPLATE_BUFFER: u32 = 50;
    const THRESHOLD: f32 = 0.9;
    let mut y: i32 = h as i32 - TEMPLATE_BUFFER as i32;
    while y >= 0 {
        let roi_y = y.max(0) as u32;
        let roi_h = (TEMPLATE_BUFFER).min(h - roi_y);
        if roi_h < template.height() {
            y -= STEP_Y as i32;
            continue;
        }
        // 裁出 ROI 子图 (0, roi_y, full_w, roi_h)
        let sub = full.view(0, roi_y, w, roi_h).to_image();
        let result = match_template(&sub, template, MatchTemplateMethod::CrossCorrelationNormalized);
        let mut best = (0f32, 0u32, 0u32);
        for sy in 0..result.height() {
            for sx in 0..result.width() {
                let v = result.get_pixel(sx, sy)[0];
                if v > best.0 {
                    best = (v, sx, sy);
                }
            }
        }
        if best.0 >= THRESHOLD {
            // 转回全屏坐标: 模板中心 + ROI 起点 Y
            let cx = best.1 as i32 + (template.width() / 2) as i32;
            let cy = best.2 as i32 + roi_y as i32 + (template.height() / 2) as i32;
            eprintln!("[pipeline] find_voice_icon_inverted_y: y={} maxVal={:.4} 全屏坐标 ({},{})",
                roi_y, best.0, cx, cy);
            return Some((cx, cy));
        }
        y -= STEP_Y as i32;
    }
    eprintln!("[pipeline] find_voice_icon_inverted_y: 倒序扫描没找到声波图标");
    None
}
