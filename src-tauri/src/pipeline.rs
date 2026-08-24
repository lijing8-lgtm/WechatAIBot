// H18-22: 业务逻辑 - 语音转文字 (alpha22 简化版)
// 24h WechatAIBot-Rust - 老板 8/23 23:20+ 拍板整图倒序扫声波图标
// 用 imageproc 的 match_template (CCoeffNormed)
use imageproc::template_matching::{match_template, MatchTemplateMethod};
use image::GrayImage;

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
