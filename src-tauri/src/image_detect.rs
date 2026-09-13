// v5.12 (老板 8/31 15:48+ 拍板): 图片气泡轮廓识别
// 来源: .NET WechatAIBot.ClientWatcher.cs:934 DetectPeerImageBubble (8/19 11:05+ 老板拍板)
// 算法:
//   1) 裁对方区域 (X in [LeftX, LeftX + Width/2]) → 灰度
//   2) Canny(50, 150) 边缘检测
//   3) 简化 FindContours: 二值边缘图 + 4-邻域 flood fill 找连通区域
//      (Rust 没 opencv crate, 用 imageproc::canny + 自实现连通域)
//   4) 过滤候选: area >= 80*80 && w>=60 && h>=60 && aspect<=4
//   5) 在原图灰度上算内部 stddev, stddev >= 18 (图片内部纹理不均匀) → 保留
//   6) 选 Y 最大 (聊天最下面 = 最新一条)
//   7) 截 ROI + 编码为 PNG bytes (vision 喂图用)
// 老板反馈"需要改 RGB 颜色"—— .NET 版实际用灰度, 不是 RGB (8/19 老板拍板原话:
//   "图片肯定是一个规则的四边形", 后续 8/19 11:09+ 改用 BoundingRect + innerStd 替代 approxPolyDP)
// 如需改 RGB 通道: canny 改在 R 或 HSV-V 通道跑, 阈值 (50, 150) 不变
//
// v5.12b (老板 8/31 16:00+ 拍板): 不用灰度, 改 RGB 三通道
//   老板论点: 透明背景图叠在聊天背景上 → 灰度简化看不出边缘
//   → 必须用 RGB 颜色: 三通道分别 Canny, OR 合并
//   → 内部 stddev 改用 RGB 向量长度方差 (颜色多样性)
// 用法: detect_peer_image_bubble(&cap.bgr, w, h, chat_area) -> Option<ImageBubbleRoi>

use imageproc::edges::canny;
use image::{GrayImage, Luma};

/// 图片气泡 ROI (在原图坐标系)
#[derive(Debug, Clone)]
pub struct ImageBubbleRoi {
    /// 气泡在原图中的 bounding rect (x, y, w, h)
    pub rect: (i32, i32, i32, i32),
    /// ROI 编码为 PNG (用于 vision 喂图)
    pub png_bytes: Vec<u8>,
}

/// chat area 边界 (像素坐标, 原图坐标系)
#[derive(Debug, Clone, Copy)]
pub struct ChatArea {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

/// 在对方区域找图片气泡
/// bgr: BGRA 字节 (cap.bgr), w/h: 图像尺寸
/// 返回: 选中的最新一条气泡 (Y 最大) + PNG 编码
pub fn detect_peer_image_bubble(
    bgr: &[u8],
    w: i32,
    h: i32,
    chat: ChatArea,
) -> Option<ImageBubbleRoi> {
    // v5.8.13 收尾 (panic=abort 加固): 旧代码 chat.left 为负时, 下方 bgr[idx] 的
    //   idx = (roi_top+y)*w + (peer_x+x) 可为负, i32 负数 as usize = 天文数字下标 →
    //   越界 panic = 进程直接消失。合法输入 (left>=0) 不受影响。
    if chat.left < 0 || w <= 0 || h <= 0 {
        return None;
    }
    // capture 契约 (bgr.len() == w*h*3) 被破坏时同样拒绝, 不给裸索引任何越界机会。
    if (bgr.len() as i64) < (w as i64) * (h as i64) * 3 {
        return None;
    }
    // 1) 裁对方区域: X in [chat.left, chat.left + (chat.right - chat.left) / 2]
    let peer_w = (chat.right - chat.left) / 2;
    if peer_w < 50 {
        return None;
    }
    let peer_x = chat.left;
    let roi_top = chat.top.max(0);
    let roi_bot = chat.bottom.min(h);
    let roi_h = roi_bot - roi_top;
    let roi_w = peer_w.min(w - peer_x);
    if roi_h <= 0 || roi_w <= 0 {
        return None;
    }
    crate::runtime_log::info(&format!(
        "[image_detect] 找对方图片气泡: peer 区域 ({},{}) {}x{}, 原图 {}x{}",
        peer_x, roi_top, roi_w, roi_h, w, h
    ));

    // 2) v5.12b: 不转灰度! 直接拆 BGR → 三通道 [B, G, R] 各自 GrayImage
    //    (BGR 字节序: src[0]=B, src[1]=G, src[2]=R)
    let n = (roi_w * roi_h) as usize;
    let mut b_ch: Vec<u8> = Vec::with_capacity(n);
    let mut g_ch: Vec<u8> = Vec::with_capacity(n);
    let mut r_ch: Vec<u8> = Vec::with_capacity(n);
    for y in 0..roi_h {
        for x in 0..roi_w {
            let idx = ((roi_top + y) * w + (peer_x + x)) as usize * 3;
            b_ch.push(bgr[idx]);       // B
            g_ch.push(bgr[idx + 1]);   // G
            r_ch.push(bgr[idx + 2]);   // R
        }
    }
    let gray_b = GrayImage::from_raw(roi_w as u32, roi_h as u32, b_ch).unwrap();
    let gray_g = GrayImage::from_raw(roi_w as u32, roi_h as u32, g_ch).unwrap();
    let gray_r = GrayImage::from_raw(roi_w as u32, roi_h as u32, r_ch).unwrap();

    // 3) v5.12b: 三通道分别 Canny (8/19 老板拍板阈值 50/150) → OR 合并边缘
    //    透明背景图在某一通道上可能边缘弱, 但其他通道仍可见 → OR 兜底
    let edges_b = canny(&gray_b, 50.0, 150.0);
    let edges_g = canny(&gray_g, 50.0, 150.0);
    let edges_r = canny(&gray_r, 50.0, 150.0);
    let mut edges = GrayImage::new(roi_w as u32, roi_h as u32);
    for y in 0..roi_h {
        for x in 0..roi_w {
            let v_b = edges_b.get_pixel(x as u32, y as u32).0[0];
            let v_g = edges_g.get_pixel(x as u32, y as u32).0[0];
            let v_r = edges_r.get_pixel(x as u32, y as u32).0[0];
            // OR 合并 (任一通道检测到边缘 → 算边缘)
            let v = v_b.max(v_g).max(v_r);
            edges.put_pixel(x as u32, y as u32, Luma([v]));
        }
    }

    // 4) 简化 FindContours: 4-邻域连通域扫描
    //    标记 visited, 4-邻域 flood fill 找连通区域 + BoundingRect
    let mut visited = vec![false; (roi_w * roi_h) as usize];
    let mut candidates: Vec<(i32, i32, i32, i32)> = Vec::new(); // (x_min, y_min, x_max, y_max) in peer region coords
    let mut stack: Vec<(i32, i32)> = Vec::new();
    for y0 in 0..roi_h {
        for x0 in 0..roi_w {
            let idx = (y0 * roi_w + x0) as usize;
            if visited[idx] {
                continue;
            }
            // 仅边缘像素 (Luma > 128 当二值)
            if edges.get_pixel(x0 as u32, y0 as u32).0[0] < 128 {
                continue;
            }
            // BFS flood fill
            visited[idx] = true;
            stack.clear();
            stack.push((x0, y0));
            let (mut x_min, mut y_min, mut x_max, mut y_max) = (x0, y0, x0, y0);
            let mut count = 0i32;
            while let Some((cx, cy)) = stack.pop() {
                count += 1;
                if cx < x_min { x_min = cx; }
                if cx > x_max { x_max = cx; }
                if cy < y_min { y_min = cy; }
                if cy > y_max { y_max = cy; }
                // 4-邻域
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = cx + dx;
                    let ny = cy + dy;
                    if nx < 0 || nx >= roi_w || ny < 0 || ny >= roi_h {
                        continue;
                    }
                    let nidx = (ny * roi_w + nx) as usize;
                    if visited[nidx] {
                        continue;
                    }
                    if edges.get_pixel(nx as u32, ny as u32).0[0] < 128 {
                        continue;
                    }
                    visited[nidx] = true;
                    stack.push((nx, ny));
                }
            }
            let cw = x_max - x_min + 1;
            let ch = y_max - y_min + 1;
            let area = cw * ch;
            // v5.19 (老板 8/31 19:21+ 拍板): 阈值放宽 — 原 80*80/60/60 让表情包 (50-80 像素) 被过滤掉
            //   实测 19:19 李女士: 表情包 ~60x60 → area=3600 < 80*80=6400 → 被过滤 → 文本回复 "您好"
            //   改 50*50/40/40 兜底小表情包; 仍保留 aspect<=4 排除长条 UI 元素
            if area < 50 * 50 || cw < 40 || ch < 40 {
                continue;
            }
            let aspect = (cw.max(ch)) as f32 / (cw.min(ch)).max(1) as f32;
            if aspect > 4.0 {
                continue;
            }
            // 转全图坐标
            let abs_x = peer_x + x_min;
            let abs_y = roi_top + y_min;
            let abs_w = cw.min(w - abs_x);
            let abs_h = ch.min(h - abs_y);
            if abs_w < 30 || abs_h < 30 {
                continue;
            }
            candidates.push((abs_x, abs_y, abs_w, abs_h));
        }
    }
    crate::runtime_log::info(&format!(
        "[image_detect] Canny 4-邻域连通域候选 {} 个 (v5.19 阈值 area>=50x50, w/h>=40, aspect<=4)",
        candidates.len()
    ));
    if candidates.is_empty() {
        return None;
    }

    // 5) 对每个候选 ROI 在原图灰度上算 stddev, stddev >= 14 才算图片气泡
    //   v5.19 老板反馈 "发图片他看不懂": 19:19 黄色团子 (纯黄/白底) stddev < 18 → 被过滤
    //   阈值 18→14 让低对比度图片也能识别 (老板原话 "必须 RGB" 已 v5.12b 改 RGB 三通道 max)
    let mut valid: Vec<(i32, i32, i32, i32, f32)> = Vec::new();
    for (x, y, cw, ch) in &candidates {
        let stddev = compute_inner_stddev(bgr, w, h, *x, *y, *cw, *ch);
        if stddev >= 14.0 {
            valid.push((*x, *y, *cw, *ch, stddev));
        }
    }
    crate::runtime_log::info(&format!(
        "[image_detect] 内部 stddev>=18 通过 {} 个",
        valid.len()
    ));
    if valid.is_empty() {
        return None;
    }

    // 6) 选 Y 最大 (聊天最下面 = 最新一条)
    let latest = valid.iter().max_by_key(|c| c.1).copied()?;
    let (x, y, cw, ch, stddev) = latest;

    // 7) 截 ROI + 编码 PNG
    let roi_pixels = extract_roi_rgb(bgr, w, h, x, y, cw, ch);
    let png_bytes = encode_rgb_to_png(roi_pixels.0, roi_pixels.1, roi_pixels.2)?;

    crate::runtime_log::info(&format!(
        "[image_detect] ✓ 选中对方最新图片气泡: rect=({},{}) {}x{}, innerStd={:.1}, PNG={} bytes",
        x, y, cw, ch, stddev, png_bytes.len()
    ));
    Some(ImageBubbleRoi {
        rect: (x, y, cw, ch),
        png_bytes,
    })
}

/// v5.12b (老板 8/31 16:00+ 拍板): 改 RGB 三通道 stddev, 取最大
///   老板论点: 灰度简化丢失颜色信息 → 透明背景图颜色多样性测不出
///   改用三通道分别算 stddev, 取最大 (颜色多样性) → 更鲁棒
fn compute_inner_stddev(bgr: &[u8], w: i32, h: i32, x: i32, y: i32, cw: i32, ch: i32) -> f32 {
    let mut sums = [0.0f64; 3];
    let mut sum_sqs = [0.0f64; 3];
    let mut count = 0u32;
    let x2 = (x + cw).min(w);
    let y2 = (y + ch).min(h);
    for yy in y..y2 {
        for xx in x..x2 {
            let idx = (yy * w + xx) as usize * 3;
            // BGR 三通道
            for c in 0..3 {
                let v = bgr[idx + c] as f64;
                sums[c] += v;
                sum_sqs[c] += v * v;
            }
            count += 1;
        }
    }
    if count == 0 {
        return 0.0;
    }
    let mut max_std = 0.0f32;
    for c in 0..3 {
        let mean = sums[c] / count as f64;
        let variance = (sum_sqs[c] / count as f64) - mean * mean;
        let std = if variance < 0.0 { 0.0 } else { variance.sqrt() as f32 };
        if std > max_std { max_std = std; }
    }
    max_std
}

/// 从 BGR buffer 裁 RGB 区域 (用于 PNG 编码)
fn extract_roi_rgb(bgr: &[u8], w: i32, h: i32, x: i32, y: i32, cw: i32, ch: i32) -> (u32, u32, Vec<u8>) {
    let x2 = (x + cw).min(w);
    let y2 = (y + ch).min(h);
    let rw = (x2 - x).max(0) as u32;
    let rh = (y2 - y).max(0) as u32;
    let mut rgb = Vec::with_capacity((rw * rh * 3) as usize);
    for yy in y..y2 {
        for xx in x..x2 {
            let idx = (yy * w + xx) as usize * 3;
            // BGR → RGB (PNG 期望 RGB)
            rgb.push(bgr[idx + 2]); // R
            rgb.push(bgr[idx + 1]); // G
            rgb.push(bgr[idx]);     // B
        }
    }
    (rw, rh, rgb)
}

/// RGB 编码 PNG (用 image crate)
fn encode_rgb_to_png(rw: u32, rh: u32, rgb: Vec<u8>) -> Option<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let img = image::RgbImage::from_raw(rw, rh, rgb)?;
    img.write_to(&mut buf, image::ImageFormat::Png).ok()?;
    Some(buf.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inner_stddev_pure_color() {
        // 纯色块 (全白) → stddev 应该接近 0
        let mut bgr = vec![0u8; 100 * 100 * 3];
        for i in 0..bgr.len() { bgr[i] = 255; }
        let s = compute_inner_stddev(&bgr, 100, 100, 0, 0, 100, 100);
        assert!(s < 1.0, "纯色 stddev 应该接近 0, got {}", s);
    }

    #[test]
    fn test_inner_stddev_textured() {
        // 噪声纹理 → stddev 应该高
        let mut bgr = vec![0u8; 100 * 100 * 3];
        for i in 0..bgr.len() { bgr[i] = (i % 256) as u8; }
        let s = compute_inner_stddev(&bgr, 100, 100, 0, 0, 100, 100);
        assert!(s > 30.0, "纹理 stddev 应该 >30, got {}", s);
    }

    // v5.8.13 收尾: chat.left 为负 → 旧代码 bgr[负下标] 越界 panic=abort;
    //   加固后必须优雅返回 None (合法路径零变化)
    #[test]
    fn negative_chat_left_returns_none_instead_of_panic() {
        let (w, h) = (200i32, 200i32);
        let bgr = vec![128u8; (w * h * 3) as usize];
        let chat = ChatArea { left: -10, right: 180, top: 10, bottom: 190 };
        assert!(detect_peer_image_bubble(&bgr, w, h, chat).is_none());
    }

    // v5.8.13 收尾: 缓冲区短于 w*h*3 (capture 契约被破坏) → 拒绝而非越界 panic
    #[test]
    fn short_bgr_buffer_returns_none_instead_of_panic() {
        let (w, h) = (200i32, 200i32);
        let bgr = vec![128u8; 100];
        let chat = ChatArea { left: 10, right: 180, top: 10, bottom: 190 };
        assert!(detect_peer_image_bubble(&bgr, w, h, chat).is_none());
    }

    // 原有钳位行为保持: chat 区域越出图像边界 → None (不 panic)
    #[test]
    fn chat_beyond_image_bounds_returns_none() {
        let (w, h) = (200i32, 200i32);
        let bgr = vec![128u8; (w * h * 3) as usize];
        let chat = ChatArea { left: 10, right: 180, top: 150, bottom: 500 };
        assert!(detect_peer_image_bubble(&bgr, w, h, chat).is_none());
    }
}
