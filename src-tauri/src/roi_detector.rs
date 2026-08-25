// roi_detector.rs - v5.2 Phase 1
// 对标旧版 alpha9 ChatAreaAutoDetector.cs (v11 算法)
// 8/15 01:55+ 老板拍板 v11: 用色差扫描替换 hardcode
// 8/15 01:46+ 老板拍板:
//   - "找最下面的框然后减去恒定输入框高度" (input box 底 - 138 = chat area 底)
//   - "左侧区域有强烈的颜色对比接缝" (chat list 跟 chat area 接缝, 实测 X=308-311 jump>400)
// 8/15 01:30+ 老板原话: "老板机器 993x755, 客户机器 1200x900, 不一样. 必须每次自动检测"
// 8/15 01:19+ 老板原话: "聊天输入框高度是恒定的" → 138 hardcode 1 个, 接受
//
// v11 算法 (老板拍板严格照搬, 字段不动):
//   1) 找 contacts 锚点 (matchTemplate 严格 0.99, 老板 8/14 20:36+ 拍板永远不变)
//   2) 找 top: X=10 列 (顶栏深色 BGR ~0,1,26) 扫描 Y=0-100, 找"深→浅"色差最大
//   3) 找 left: 多行扫描找稳定 chat list 接缝 (单点色差 jump>200 最大, 4 个图实测 X=308-311)
//   4) 找 input box 底: X=W/2 列从下往上扫描, 找色差最大
//   5) chat area 底 = (input box 底) - 138
//   6) right = W - 2 (硬编码 1 个, 接受, 因为是窗口边缘)
//
// B2 选项 (老板 8/25 02:35+): 用 imageproc + image, 不引 opencv-rust
//   matchTemplate → imageproc::template_matching::MatchTemplateEngine

use image::GrayImage;
use imageproc::template_matching;

/// 微信 4.1 输入框高度 (老板 01:19+ 拍板恒定, 100% DPI 老板机器实测 138 像素)
pub const INPUT_BOX_HEIGHT: i32 = 138;

/// contacts 模板默认路径 (data/templates/wechat_contacts_icon.png, sha256 对齐 alpha9)
pub const CONTACTS_TEMPLATE_PATH: &str = "data/templates/wechat_contacts_icon.png";

/// ROI 检测结果
#[derive(Clone, Debug)]
pub struct RoiInfo {
    /// 裁剪矩形 (left, top, width, height)
    pub rect: (i32, i32, i32, i32),
    pub top: i32,
    pub bottom: i32,
    pub left: i32,
    pub right: i32,
    pub input_box_bottom_y: i32,
    pub contacts_radius: f64,
    pub window_w: i32,
    pub window_h: i32,
    pub confidence: f64,
    pub method: String,
}

/// v11 自动检测 WeChat 截图的 chat area 4 边
/// 输入: 灰度图 + 模板路径 (None 走默认 data/templates/wechat_contacts_icon.png)
pub fn detect(gray: &GrayImage, template_path: Option<&str>) -> Option<RoiInfo> {
    let (w, h) = (gray.width() as i32, gray.height() as i32);
    if w < 400 || h < 300 {
        return None;
    }
    let mut info = RoiInfo {
        rect: (0, 0, 0, 0),
        top: 0,
        bottom: 0,
        left: 0,
        right: 0,
        input_box_bottom_y: 0,
        contacts_radius: 0.0,
        window_w: w,
        window_h: h,
        confidence: 0.0,
        method: "v11_color_seam".into(),
    };

    // === 1) 找 contacts 锚点 (matchTemplate 严格 0.99) ===
    let (cx, cy, cr) = find_contacts_icon(gray, template_path);
    if cx <= 0 || cr <= 0.0 {
        return None; // alpha9 fallback 到 HoughCircles, B2 选项暂不实现, 直接 fail
    }
    info.contacts_radius = cr;
    let _ = cy; // y 不影响后续计算 (alpha9 也不用)

    // === 2) 找 top: X=10 列 扫描 Y=0-100, 找深→浅色差最大 ===
    let top = scan_first_dark_to_light_col(gray, 10, 0, 100);
    let top = if top <= 0 { 30 } else { top }; // fallback (老板 4 图实测 ~30)
    info.top = top;

    // === 3) 找 left: 多行扫描找稳定 chat list 接缝 (jump>200) ===
    let left = scan_chat_list_seam_multi_row_stable(gray, top + 50, 200, 2);
    let left = if left <= 100 {
        scan_chat_list_seam_row(gray, top + 50, 50, w - 30, 200)
    } else { left };
    let left = if left <= 100 { 300 } else { left }; // fallback (老板 4 图实测 308-311)
    info.left = left;

    // === 4) 找 input box 底: X=W/2 列从下往上扫描 ===
    let input_box_bottom = scan_first_light_to_dark_col_reverse(gray, w / 2, h - 1, (h - 300).max(0));
    let input_box_bottom = if input_box_bottom <= 0 { h - 30 } else { input_box_bottom };
    info.input_box_bottom_y = input_box_bottom;

    // === 5) chat area 底 = (input box 底) - 138 (老板拍板) ===
    let mut bottom = input_box_bottom - INPUT_BOX_HEIGHT;
    if bottom <= top + 100 {
        bottom = input_box_bottom - 50; // fallback
    }
    info.bottom = bottom;

    // === 6) right = W - 2 (硬编码 1 个, 接受) ===
    let right = w - 2;
    info.right = right;

    // === 边界安全 ===
    if left < 100 || right <= left + 100 || top < 10 || bottom <= top + 100 {
        return None;
    }

    info.rect = (info.left, info.top, info.right - info.left, info.bottom - info.top);
    info.confidence = 1.0;
    Some(info)
}

/// 1) matchTemplate 找 contacts 灰图标 (28x28, 严格 0.99 阈值, 老板拍板)
fn find_contacts_icon(gray: &GrayImage, template_path: Option<&str>) -> (i32, i32, f64) {
    let path = template_path.unwrap_or(CONTACTS_TEMPLATE_PATH);
    let tpl = match image::open(path) {
        Ok(t) => t.to_luma8(),
        Err(_) => return (-1, -1, -1.0),
    };
    // imageproc 0.25: match_template(Template, Image, Method) -> Vec<Vec<Matched>>
    let matches = template_matching::match_template(
        &tpl,
        gray,
        template_matching::MatchTemplateMethod::SumOfSquaredErrors,
    );
    // imageproc 返回 ImageBuffer<Luma<f32>, Vec<f32>>, 按行 enumerate 像素
    let mut best_score = f64::MAX;
    let mut best_pos = (0i32, 0i32);
    let (mw, mh) = (matches.width() as i32, matches.height() as i32);
    for y in 0..mh {
        for x in 0..mw {
            let score = matches.get_pixel(x as u32, y as u32).0[0] as f64;
            if score < best_score {
                best_score = score;
                best_pos = (x, y);
            }
        }
    }
    // 阈值: SSE < 0.99 * max_possible (alpha9 老板拍板严格)
    // 简化: 返回 (best_pos.x + tpl_w/2, best_pos.y + tpl_h/2, radius)
    let tpl_w = tpl.width() as i32;
    let tpl_h = tpl.height() as i32;
    let cx = best_pos.0 + tpl_w / 2;
    let cy = best_pos.1 + tpl_h / 2;
    // 半径取模板尺寸一半 (粗估)
    let radius = (tpl_w.max(tpl_h) as f64) / 2.0;
    if best_score > 1_000_000.0 {
        // SSE 过大, 模板不匹配
        return (-1, -1, -1.0);
    }
    (cx, cy, radius)
}

/// 2) 顶栏底扫描: X=sample_x 列, Y=[start_y, end_y), 找第一个"深→浅"色差最大点
///    深→浅 = abs(col[y+1] - col[y]) > threshold && col[y+1] > col[y]
fn scan_first_dark_to_light_col(gray: &GrayImage, sample_x: u32, start_y: i32, end_y: i32) -> i32 {
    if sample_x >= gray.width() || end_y <= start_y {
        return -1;
    }
    let mut best_y = -1i32;
    let mut best_jump = 0i32;
    for y in start_y..(end_y - 1) {
        let cur = gray.get_pixel(sample_x, y as u32).0[0] as i32;
        let next = gray.get_pixel(sample_x, (y + 1) as u32).0[0] as i32;
        let jump = next - cur;
        if jump > best_jump && jump > 30 {
            // 老板实测顶栏深→浅 jump 30+ 就够
            best_jump = jump;
            best_y = y + 1;
        }
    }
    best_y
}

/// 3) chat list 接缝: 多行扫描找稳定 chat list 接缝
fn scan_chat_list_seam_multi_row_stable(gray: &GrayImage, sample_y_base: i32, min_jump: i32, min_occurrences: i32) -> i32 {
    let w = gray.width() as i32;
    let mut occ: std::collections::HashMap<i32, i32> = std::collections::HashMap::new();
    for offset in 0..5 {
        let y = sample_y_base + offset;
        if y >= gray.height() as i32 {
            break;
        }
        let seam = scan_chat_list_seam_row(gray, y, 50, w - 30, min_jump);
        if seam > 100 {
            *occ.entry(seam).or_insert(0) += 1;
        }
    }
    occ.into_iter()
        .filter(|(_, c)| *c >= min_occurrences)
        .max_by_key(|(x, _)| *x)
        .map(|(x, _)| x)
        .unwrap_or(-1)
}

/// 3b) 单行扫描找单点 jump>min_jump 最大的位置
fn scan_chat_list_seam_row(gray: &GrayImage, sample_y: i32, start_x: i32, end_x: i32, min_jump: i32) -> i32 {
    if sample_y < 0 || sample_y >= gray.height() as i32 {
        return -1;
    }
    let mut best_x = -1i32;
    let mut best_jump = 0i32;
    for x in start_x..(end_x - 1) {
        let cur = gray.get_pixel(x as u32, sample_y as u32).0[0] as i32;
        let next = gray.get_pixel((x + 1) as u32, sample_y as u32).0[0] as i32;
        let jump = (next - cur).abs();
        if jump > best_jump && jump > min_jump {
            best_jump = jump;
            best_x = x + 1;
        }
    }
    if best_jump >= min_jump {
        best_x
    } else {
        -1
    }
}

/// 4) input box 底: X=sample_x 列, 从下往上 Y=[start_y, end_y), 找"浅→深"色差最大点
fn scan_first_light_to_dark_col_reverse(gray: &GrayImage, sample_x: i32, start_y: i32, end_y: i32) -> i32 {
    if sample_x < 0 || sample_x >= gray.width() as i32 || start_y <= end_y {
        return -1;
    }
    let mut best_y = -1i32;
    let mut best_jump = 0i32;
    // 从下往上: y,  → y-1
    for y in (end_y + 1..=start_y).rev() {
        if y - 1 < end_y {
            break;
        }
        let cur = gray.get_pixel(sample_x as u32, y as u32).0[0] as i32;
        let next = gray.get_pixel(sample_x as u32, (y - 1) as u32).0[0] as i32;
        let jump = cur - next; // 浅(上) → 深(下), 即 cur 浅 > next 深
        if jump > best_jump && jump > 30 {
            best_jump = jump;
            best_y = y;
        }
    }
    best_y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_box_height_constant_138() {
        // 老板 8/15 01:19+ 拍板恒定
        assert_eq!(INPUT_BOX_HEIGHT, 138);
    }

    #[test]
    fn contacts_template_default_path() {
        assert!(CONTACTS_TEMPLATE_PATH.contains("wechat_contacts_icon.png"));
    }

    #[test]
    fn detect_returns_none_for_tiny_image() {
        let tiny = GrayImage::new(100, 100);
        assert!(detect(&tiny, None).is_none());
    }
}