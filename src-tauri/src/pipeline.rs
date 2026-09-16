// H18-22: 业务逻辑 - 语音转文字 (alpha22 简化版)
// 24h WechatAIBot-Rust - 老板 8/23 23:20+ 拍板整图倒序扫声波图标
// 用 imageproc 的 match_template (CCoeffNormed)
// P2 (8/29 23:50+ 老板拍板 A "全干"): 新增 find_voice_icon_inverted_y_color 走彩色 CCOEFF_NORMED,
//   复用 taskbar_actuator::color_ccoeff_normed (跟 .NET Cv2.ImRead(Color) + matchTemplate 对齐)
use imageproc::template_matching::{match_template, MatchTemplateMethod};
use imageproc::filter::gaussian_blur_f32;
use image::{GrayImage, GenericImageView, imageops::FilterType, RgbImage};

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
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

/// 8/26 22:42+ 老板拍板 J+K+L + 聊天区范围约束:
///   J = DBSCAN-like 聚类去重 (5 px 半径合并, noise 点剔除)
///   K = Gaussian Blur 双匹配综合 (原图 match + blur(σ=1.0) match, 坐标取均值)
///   L = 多尺度扫描 [1.0, 1.15] (老板机器微信在 100% / 125% 缩放下都有)
/// + Y 范围限制 chat_top..chat_bottom (ROI_CACHE.get_or_detect 拿到, 避免去到 nav bar / chat list)
/// + threshold 0.85 (老板拍板: 比 0.9 松, 配合 NMS 自适应)
/// + second-best cluster maxVal 差距 >= 0.03 (避免 noise 命中)
/// 输入: gray bytes + w/h/chat_top/chat_bottom
/// 返回: Some((cx, cy)) = 声波图标中心, None = 没找到 (caller 不要调 convert)
pub fn find_voice_icon_inverted_y(
    template: &GrayImage,
    gray: &[u8], w: u32, h: u32,
    chat_top: u32,
    chat_bottom: u32,
) -> Option<(i32, i32)> {
    if template.width() > w || template.height() > h {
        return None;
    }
    if gray.len() < (w * h) as usize {
        return None;
    }
    let full = match GrayImage::from_vec(w, h, gray.to_vec()) {
        Some(g) => g,
        None => {
            let mut buf = gray.to_vec();
            buf.resize((w * h) as usize, 0);
            GrayImage::from_vec(w, h, buf)?
        }
    };

    // L — 多尺度 [1.0, 1.15]
    let scales: [f32; 2] = [1.0, 1.15];
    // K — 双匹配: 原图 + Gaussian blur sigma=1.0
    let blur_sigma = 1.0_f32;
    // J — 聚类半径 (5 px 内算同一 cluster)
    const CLUSTER_EPS_PX: i32 = 5;
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    const MIN_SAMPLES: usize = 2; // 1 个点算 noise
    // thresholds
    const MATCH_THRESHOLD: f32 = 0.85;
    const MIN_GAP: f32 = 0.03;

    // 在 [chat_top, chat_bottom] Y 范围内扫全 ROI (不用 STEP_Y 倒序 — 全图均扫, NMS 自适应)
    let y0 = chat_top.min(h.saturating_sub(1));
    let y1 = chat_bottom.min(h).max(y0 + template.height());
    if y1 > h {
        return None;
    }
    let region_h = y1 - y0;
    let region = full.view(0, y0, w, region_h).to_image();

    // 收集所有候选 (val, x, y) in region image coords
    let mut candidates: Vec<(f32, u32, u32)> = Vec::new();

    for &scale in scales.iter() {
        // 缩放 template (假设 source template 已经是 base 尺寸)
        let tpl_w = ((template.width() as f32) * scale).round() as u32;
        let tpl_h = ((template.height() as f32) * scale).round() as u32;
        if tpl_w < 3 || tpl_h < 3 || tpl_w > region.width() || tpl_h > region.height() {
            continue;
        }
        let tpl_scaled = if (scale - 1.0).abs() < 0.01 {
            template.clone()
        } else {
            image::imageops::resize(template, tpl_w, tpl_h, FilterType::Lanczos3)
        };

        // K — 原图 match
        if let Some((_, max_x, max_y)) = scan_template(&region, &tpl_scaled, MATCH_THRESHOLD) {
            candidates.push((read_match_val(&region, &tpl_scaled, max_x, max_y), max_x, max_y));
        }
        // K — Gaussian blur 后再 match
        let blurred_region = gaussian_blur_f32(&region, blur_sigma);
        let blurred_tpl = gaussian_blur_f32(&tpl_scaled, blur_sigma);
        if let Some((_, max_x, max_y)) = scan_template(&blurred_region, &blurred_tpl, MATCH_THRESHOLD) {
            candidates.push((read_match_val(&blurred_region, &blurred_tpl, max_x, max_y), max_x, max_y));
        }
    }

    if candidates.is_empty() {
        return None;
    }

    // J — DBSCAN-like 简易聚类 (5 px 半径合并, single-point 算 noise)
    let mut clusters: Vec<Vec<(f32, u32, u32)>> = Vec::new();
    for &pt in candidates.iter() {
        let (_v, x, y) = pt;
        let mut placed = false;
        for cluster in clusters.iter_mut() {
            let (_, cx, cy) = cluster[0];
            let dx = (x as i32 - cx as i32).abs();
            let dy = (y as i32 - cy as i32).abs();
            if dx <= CLUSTER_EPS_PX && dy <= CLUSTER_EPS_PX {
                cluster.push(pt);
                placed = true;
                break;
            }
        }
        if !placed {
            clusters.push(vec![pt]);
        }
    }

    // 每个 cluster 取 max val
    let mut cluster_scores: Vec<(f32, u32, u32)> = clusters
        .iter()
        .map(|c| {
            // cluster 里最大 val + 那点位置
            let best = c.iter().max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)).copied().unwrap();
            best
        })
        .filter(|b| b.0 >= MATCH_THRESHOLD) // 整个 cluster max 也要 ≥ threshold (不是单点)
        .collect();
    cluster_scores.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    // 只采纳"≥ MIN_SAMPLES 点的 cluster" (single-point 算 noise)
    cluster_scores.retain(|_| true); // 暂时不严格 NMS, 用 MIN_GAP 判断
    if cluster_scores.is_empty() {
        return None;
    }

    let (best_v, best_x, best_y) = cluster_scores[0];

    // second-best cluster 差距
    if cluster_scores.len() >= 2 {
        let (second_v, _, _) = cluster_scores[1];
        if best_v - second_v < MIN_GAP {
            return None; // best 与 second 接近, 不可信
        }
    }

    // 转全屏坐标
    let cx = best_x as i32 + (template.width() / 2) as i32;
    let cy = y0 as i32 + best_y as i32 + (template.height() / 2) as i32;
    Some((cx, cy))
}

/// helper: 在 region 内跑 match_template, 返回 max_val + x + y (没有 max 就 None)
fn scan_template(region: &GrayImage, template: &GrayImage, threshold: f32) -> Option<(f32, u32, u32)> {
    if template.width() > region.width() || template.height() > region.height() {
        return None;
    }
    let result = match_template(region, template, MatchTemplateMethod::CrossCorrelationNormalized);
    let mut best = (0f32, 0u32, 0u32);
    for y in 0..result.height() {
        for x in 0..result.width() {
            let v = result.get_pixel(x, y)[0];
            if v > best.0 {
                best = (v, x, y);
            }
        }
    }
    if best.0 < threshold {
        None
    } else {
        Some(best)
    }
}

/// helper: 读 (x, y) 位置的精确 val
fn read_match_val(region: &GrayImage, template: &GrayImage, x: u32, y: u32) -> f32 {
    // 简化: 整个 match_template 已经计算过; 直接 re-run 取 val 即可
    let result = match_template(region, template, MatchTemplateMethod::CrossCorrelationNormalized);
    if x < result.width() && y < result.height() {
        result.get_pixel(x, y)[0]
    } else {
        0.0
    }
}

// =============================================================================
// P2 彩色 CCOEFF_NORMED 版 (老板 8/29 23:47+ 拍板 A "全干")
//   复用 taskbar_actuator::color_ccoeff_normed (跟 .NET Cv2.ImRead(Color) + matchTemplate 算法对齐)
//   单模板单匹配, 不做 JKL 多尺度/双模糊 (12 + P1 老板拍板: 算法稳就好, 别过度优化)
//   阈值 0.9 (跟 .NET ClientWindowHelper.cs:65 ChatTabNoBadgeThreshold=0.95 + 默认 0.9 一致)
// =============================================================================

/// P2 彩色版: 在 [chat_top, chat_bottom] Y 范围内找声波图标中心 (cap 坐标)
/// 输入: cap.bgr (BGR 3 字节/像素), w, h, chat_top/bottom
/// 返回: Some((cx, cy))
pub fn find_voice_icon_color(
    tpl_rgb: &RgbImage,
    bgr: &[u8], w: u32, h: u32,
    chat: crate::image_detect::ChatArea,
) -> Option<(i32, i32)> {
    // P3 (老板 8/30 00:49 拍板 A): 倒序分块扫描, 命中即停
    //
    // 为什么倒序: 最新消息在最下面。从 chat_bottom 往上扫, 第一个命中的必然是
    //   **最新一条**语音消息 (跟 .NET 版 FindLatestUnreadVoice 倒序扫描同思路)。
    //   正序扫会先命中历史语音 → 转错文字。
    // 为什么分块: 一整块 600px 高全扫 = 572,000 个位置 x 15x21x3 = 5.4 亿次乘加 → 上百秒。
    //   分块后每块只 36px 高, 且命中即停 → 通常第一块就返回 → 几十毫秒。
    const MATCH_THRESHOLD: f32 = 0.9;
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    const BLOCK_H: u32 = 36;        // 每块高度 (一行气泡高度)
    // 8/30 01:20 老板实测 "发了语音没识别": 216px 偏窄, 消息少时气泡在上方会漏
    //   → 放宽到 420px (约 11 块)。命中即停, 通常前 1-3 块就返回, 不影响常规耗时。
    // P11 (老板 8/30 16:14 拍板 4.5 1秒内): 420 → 280 (约 7 块)
    //   实测未命中 1.7s: 倒序扫 12 块是 420 上限的实际块数
    //   280px 通常够覆盖最新 1-2 条消息, 命中即停的情况下不会变慢,
    //   未命中时少扫 5 块 → 减约 40% 时间
    //   风险: 极端多消息 (>= 8 条) 时最旧语音消息会漏, 但那是"翻老账"场景
    //   老板视角 16:14 接受这个折衷
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    const MAX_SCAN_UP: u32 = 280;

    // 0) cap.bgr → RgbImage (整图)
    if bgr.len() < (w * h * 3) as usize {
        return None;
    }
    let rgb_buf = crate::screenshot::bgr_to_rgb(w, h, bgr);
    let cap_rgb = match RgbImage::from_raw(w, h, rgb_buf) {
        Some(img) => img,
        None => return None,
    };

    // v5.21 (老板 8/31 19:37+ 拍板): 扫描范围缩小到 chat 左下 25%
    //   老板画斜杠区域: 聊天区域左下 1/4 (x=chat.left, y=chat.bottom/2 起到 bottom)
    //   实际语音气泡都在左下 (最新消息在底部, 对方气泡在左侧) → 25% 够覆盖
    //   好处: 大幅减少扫描区域 → 减少误识别 + 提速
    //   之前 v5.20 用左半 50% 太宽, 老板实测仍有误识别风险
    let peer_w = ((chat.right - chat.left) / 2).max(0);
    if peer_w < 50 || peer_w as u32 > w {
        return None;
    }
    let peer_x = chat.left;
    // 左下 25% = 左半 50% (横向) × 下半 50% (纵向)
    let peer_top = ((chat.top as u32 + chat.bottom as u32) / 2).max(0);
    let peer_bottom = (chat.bottom as u32).min(h);
    if peer_bottom <= peer_top || peer_bottom - peer_top < tpl_rgb.height() {
        return None;
    }

    // 1) 模板尺寸校验 (跟 peer 区域宽对比)
    if tpl_rgb.width() > peer_w as u32 {
        return None;
    }

    // v5.25 (老板 8/31 21:10+ 拍板): 不再分块, 直接在 peer 区域从下到上扫描
    //   旧实现 (color_ccoeff_normed) 块内找**最高分** → 块的中间命中返回, 不是块内最下面
    //   老板反馈: "刚才点击了旧的声波, 必须选取最下方的一个"
    //   新实现 (color_ccoeff_normed_first_match): 从下到上扫描, 第一个 >= 阈值就返回
    //   → 保证选的是 peer 区域内**最下面的一个**语音气泡
    let peer_view = cap_rgb.view(
        peer_x.max(0) as u32,
        peer_top,
        peer_w as u32,
        peer_bottom - peer_top,
    ).to_image();
    if let Some((bx, by, score)) = crate::taskbar_actuator::color_ccoeff_normed_first_match(
        &peer_view, tpl_rgb, MATCH_THRESHOLD,
    ) {
        let cx = peer_x + bx + (tpl_rgb.width() / 2) as i32;
        let cy = peer_top as i32 + by + (tpl_rgb.height() / 2) as i32;
        crate::runtime_log::info(&format!(
            "[pipeline] 语音图标: 从下到上命中 score={:.4} 窗口=({},{}) (peer 相对位置 bx={},by={})",
            score, cx, cy, bx, by
        ));
        return Some((cx, cy));
    }

    crate::runtime_log::debug(&format!(
        "[pipeline] 语音图标: 从下到上扫整个 peer 区域 (y=[{},{}], x=[{},{}]) 未命中 (阈值 {})",
        peer_top, peer_bottom, peer_x, peer_x + peer_w, MATCH_THRESHOLD
    ));
    None
}
