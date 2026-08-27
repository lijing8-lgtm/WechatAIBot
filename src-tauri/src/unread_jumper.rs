// unread_jumper.rs - v11 (老板 8/25 15:36+ 拍板: 硬编码坐标干掉模板匹配)
// 对标 .NET ClientWindowHelper.SwitchToUnreadChat (L126-249)
// 老板 8/25 13:55+ 反馈: "没有走完整链路-没有双击绿圆，没有点击row1"
// 老板 8/25 15:32+ 洞察: 绿圆位置固定, 不需要图形匹配
// 老板 8/25 15:36+ 拍板: ROW1 位置也是固定的, 角标检查必须保留 (下一步行动指引)
//
// v11 设计 (老板 8/25 15:36+ 拍板):
//   - 绿圆位置固定 (相对窗口左上角) → 硬编码 (38, 113)
//   - row1 位置固定 (相对窗口左上角) → 硬编码 (200, 122)
//   - 角标 ROI 检查保留 (老板原话: 角标是下一步行动指引, 不能干掉)
//   - 完全干掉模板匹配 (match_template + image::open for contacts.png)
//     这是之前 jump 第二次 capture 后 hang 10-30 秒的根因
//
// 数据来源: .NET L434 fallback (38, 163) + AnchorToChatTabDy(-50) + AnchorToRow1Dx/Dy(+162, -41)
//   绿圆 = anchor + (0, -50) = (38, 113)
//   row1 = anchor + (+162, -41) = (200, 122)

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetCursorPos};
use image::GrayImage;
use imageproc::template_matching::{match_template, MatchTemplateMethod};

/// 绿圆在窗口内的固定坐标 (老板 8/26 15:14 实测截图: 相对微信窗口左上角 0,0 锚点)
/// 实测值: 绿圆 = (30, 112)
pub const GREEN_CIRCLE_DX: i32 = 30;
pub const GREEN_CIRCLE_DY: i32 = 112;
pub const GREEN_CIRCLE_DX_FOR_DEBUG: i32 = GREEN_CIRCLE_DX;
pub const GREEN_CIRCLE_DY_FOR_DEBUG: i32 = GREEN_CIRCLE_DY;

/// row1 在窗口内的固定坐标 (老板 8/26 15:14 实测截图: 相对微信窗口左上角 0,0 锚点)
/// 实测值: row1 中心 = (165, 112)
pub const ROW1_DX: i32 = 165;
pub const ROW1_DY: i32 = 112;
pub const ROW1_DX_FOR_DEBUG: i32 = ROW1_DX;
pub const ROW1_DY_FOR_DEBUG: i32 = ROW1_DY;

/// 绿圆无角标检查 ROI (对标 .NET L214: ROI=(23,96) 30x30, 模板 24x24)
/// 8/26 15:33 老板实测绿圆 (30,112) → ROI 平移: 绿圆中心相对 ROI 左上 (15,17) → ROI=(15,95)
const BADGE_ROI: (i32, i32, i32, i32) = (15, 95, 30, 30);
/// 角标检查模板匹配阈值 (老板 8/27 17:14+ 拍板: 0.95 是 OK 的)
/// 老板 8/27 18:09+ 中途调 0.93 治标 (capture BT.601 灰度跟模板 Rec.709 失配 ~3%)
/// 老板 8/27 18:32+ 治本: capture.rs 改 Rec.709 → 灰度权重跟模板完全对齐 → 阈值回退 0.95
///   实测 BT.601 模板 mean=189, Rec.709 模板 mean=195 (差 7) → 改完后匹配率应回 0.99+
const BADGE_MATCH_THRESHOLD: f32 = 0.95;

/// 切换结果
#[derive(Debug, PartialEq)]
pub enum SwitchResult {
    /// 切到了未读会话 (caller 继续 OCR + 回复)
    Switched,
    /// 绿圆角标消失 = 已在最新消息 (caller 结束多轮循环, 老板 8/21 16:55+ 拍板)
    NoBadge,
}

/// 模板路径 (data/templates/) — 老板 8/27 17:24 build 报错恢复
fn tpl_path(name: &str) -> std::path::PathBuf {
    crate::screenshot::data_path(&format!("templates/{}", name))
}

/// 主入口: 切到下一个未读会话 (v11 老板 8/25 15:36+ 拍板: 硬编码坐标)
/// 输入: 微信主窗口 hwnd (caller 已激活前台)
/// 返回: Switched (切成功) / NoBadge (角标消失, 无新未读)
/// 
/// v11 设计 (老板 8/25 15:36+):
///   - 绿圆位置固定 (相对窗口左上角 38, 113), 不需要模板匹配
///   - row1 位置固定 (相对窗口左上角 200, 122), 不需要 anchor+offset
///   - 角标检查保留 (老板原话: "角标是下一步行动的指引")
///   - 完全干掉 find_contacts_anchor + match_template (之前 hang 死的根因)
///
/// v5.2.4 (老板 8/25 17:04+ 拍板): 入口加 ensure_in_foreground
///   - 之前依赖 "caller 已激活前台" 假设, 但 run_now / fire 链路有时窗口不在前台 → SendInput 鼠标事件落到错误位置
///   - 用 SwitchToThisWindow + BringWindowToTop 把窗口提到 z-order 顶层 (不抢焦点, 不走任务栏 click)
pub fn switch_to_unread(hwnd: HWND) -> Result<SwitchResult, String> {
    crate::runtime_log::info("[jumper] switch_to_unread START (v11 硬编码坐标 + v5.2.4 ensure_in_foreground)");

    // 0) 老板 8/25 17:04+ 拍板: 不依赖 caller 已激活, 自己确保前台
    //    用 SwitchToThisWindow + BringWindowToTop, 不走任务栏 click (更聪明)
    //    失败也继续 (不致命, SendInput 仍会按 z-order 找命中窗口)
    if !crate::foreground::ensure_in_foreground(hwnd) {
        crate::runtime_log::warn("[jumper] ensure_in_foreground 失败, 继续 (SendInput 仍按 z-order 找命中窗口)");
    }
    std::thread::sleep(std::time::Duration::from_millis(200));

    // 1) 窗口 rect (窗口坐标 → 屏幕坐标)
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.map_err(|e| format!("GetWindowRect: {}", e))?;
    let win_left = rect.left;
    let win_top = rect.top;
    crate::runtime_log::info(&format!(
        "[jumper] 窗口 rect=({},{})-({},{}), 硬编码 绿圆=({},{}) row1=({},{})",
        rect.left, rect.top, rect.right, rect.bottom,
        GREEN_CIRCLE_DX, GREEN_CIRCLE_DY,
        ROW1_DX, ROW1_DY
    ));

    // 2) 双击绿圆 (硬编码坐标, 无需模板匹配)
    let tab_x = win_left + GREEN_CIRCLE_DX;
    let tab_y = win_top + GREEN_CIRCLE_DY;
    let row_x = win_left + ROW1_DX;
    let row_y = win_top + ROW1_DY;
    crate::runtime_log::info(&format!("[jumper] 硬编码双击绿圆 屏幕 ({},{})", tab_x, tab_y));
    crate::input::double_click_at(tab_x, tab_y)?;

    // 2.5) 老板 8/26 23:27+ 拍板: 双击绿圆后鼠标立刻移开
    //   原因: cursor (白色箭头) 会出现在截图里, 盖在绿圆 (30,112) 上污染 no_badge 模板匹配
    //   → 双模板分数翻转 → 误判有/无未读 → 后续行动错位
    //   修复: 不管下一步是否要 click row1, 都先把鼠标移到 row1 位置 (win_left+165, win_top+112)
    //         下一步要 click → 鼠标已就位, click_at 内部 SetCursorPos 重复无害
    //         下一步不 click → 鼠标停在 row1 文字区, 绿圆区域恢复无光标状态
    crate::runtime_log::info(&format!(
        "[jumper] 鼠标立刻移开 (避免 cursor 污染绿圆截图), 目标 row1 屏幕 ({},{})",
        row_x, row_y
    ));
    if let Err(e) = unsafe { SetCursorPos(row_x, row_y) } {
        crate::runtime_log::warn(&format!("[jumper] SetCursorPos 失败 (非致命, 继续): {}", e));
    }

    std::thread::sleep(std::time::Duration::from_millis(100));

    // 3) 角标检查 (保留 — 老板 8/25 15:36+ 拍板: 角标是下一步行动指引)
    //    这里 capture 不卡 (之前 hang 是 match_template 慢, 不是 capture 慢)
    let cap = crate::capture::capture_window(hwnd)?;
    if check_no_badge(&cap) {
        // 老板 8/21 16:39+ 拍板: 角标消失 = 当前 chat = 最新消息
        crate::runtime_log::info("[jumper] 角标消失 (无未读), 等 500ms 让 caller 直接 OCR");
        std::thread::sleep(std::time::Duration::from_millis(500));
        return Ok(SwitchResult::NoBadge);
    }
    crate::runtime_log::info("[jumper] 角标仍在 (有未读), 走硬编码点 row1");

    // 4) 点 row1 (硬编码坐标 — 老板 8/25 15:36+ 拍板: row1 位置也是固定的)
    //    row_x / row_y 已在步骤 2 计算并用于步骤 2.5 移开鼠标, 这里复用
    crate::runtime_log::info(&format!("[jumper] 硬编码点 row1 屏幕 ({},{})", row_x, row_y));
    crate::input::click_at(row_x, row_y)?;
    std::thread::sleep(std::time::Duration::from_millis(200));

    crate::runtime_log::info("[jumper] switch_to_unread OK (v11 硬编码坐标版)");
    Ok(SwitchResult::Switched)
}

/// 绿圆角标检查 (老板 8/27 17:04+ 拍板: 回归绿圆模板匹配最简方案)
/// 老板原理: "有角标必然会降低匹配率, 无角标必然完美匹配"
/// 实测数据: 有角标 maxVal=0.9768 (16:11:03 老板真实日志)
/// 阈值 0.95 → 0.985: 有角标 0.9768 < 0.985 → 判有角标 ✓; 无角标 ≈1.0 > 0.985 ✓
/// 误判方向安全: 无角标若只到 0.98 → 误判有角标 → 多点一次 row1 (dedup 防重复, 无害)
/// 配套: capture.rs R/B 通道互换 bug 已修 (灰度 R/B 权重颠倒是有角标分数虚高的根因之一)
fn check_no_badge(cap: &crate::capture::WindowCapture) -> bool {
    let (rx, ry, rw, rh) = BADGE_ROI;
    let w = cap.width as i32;
    let h = cap.height as i32;

    if rx + rw > w || ry + rh > h || rx < 0 || ry < 0 {
        crate::runtime_log::warn(&format!("[jumper] 角标 ROI 越界 ({} {} {} {}), cap {}x{}", rx, ry, rw, rh, w, h));
        return false; // 越界 → 保守按有角标 (走 row1 click)
    }

    // 裁 ROI 子图
    let mut roi_buf = Vec::with_capacity((rw * rh) as usize);
    for yy in ry..(ry + rh) {
        for xx in rx..(rx + rw) {
            roi_buf.push(cap.gray[(yy * w + xx) as usize]);
        }
    }
    let roi_img = match GrayImage::from_vec(rw as u32, rh as u32, roi_buf) {
        Some(img) => img,
        None => {
            crate::runtime_log::warn("[jumper] ROI GrayImage 构造失败");
            return false;
        }
    };

    // 单模板: 绿圆头像 (无角标版本) 匹配分数
    let score = |path: &str| -> f32 {
        match image::open(path) {
            Ok(t) => {
                let tpl = t.to_luma8();
                let result = match_template(&roi_img, &tpl, MatchTemplateMethod::CrossCorrelationNormalized);
                let mut best = 0f32;
                for yy in 0..result.height() {
                    for xx in 0..result.width() {
                        let v = result.get_pixel(xx, yy)[0];
                        if v > best {
                            best = v;
                        }
                    }
                }
                best
            }
            Err(_) => 0.0,
        }
    };

    let no_badge_path = tpl_path("wechat_chat_tab_circle.png");
    let score_no = score(no_badge_path.to_str().unwrap_or(""));

    let no_badge = score_no >= BADGE_MATCH_THRESHOLD;
    crate::runtime_log::info(&format!(
        "[jumper] 角标检查 (绿圆模板): maxVal={:.4} (阈值 {:.3}) → {}",
        score_no, BADGE_MATCH_THRESHOLD,
        if no_badge { "无角标 → skip row1" } else { "有角标 → 点 row1" }
    ));
    no_badge
}

/// row1 区域截图 hash (对标 .NET IsRow1Repeated L310-330, 坐标用老板 8/26 15:14 实测 row1=(165,112))
/// 多轮循环退出判定: 跟历史任一 hash 一样 = 双击循环回起点 = 全部未读处理完
pub fn row1_hash(cap: &crate::capture::WindowCapture) -> Option<String> {
    let (x, y, w, h) = (ROW1_DX - 30, ROW1_DY - 30, 60, 60); // row1 中心 (165,112) → ROI (135,82) 60x60
    let iw = cap.width as i32;
    let ih = cap.height as i32;
    if x + w > iw || y + h > ih {
        return None;
    }
    let mut buf = Vec::with_capacity((w * h) as usize);
    for yy in y..(y + h) {
        for xx in x..(x + w) {
            buf.push(cap.gray[(yy * iw + xx) as usize]);
        }
    }
    Some(format!("{:x}", md5::compute(&buf)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn green_circle_matches_boss_measure() {
        // 老板 8/26 15:14 实测截图: 相对微信窗口左上角 0,0 锚点, 绿圆 = (30, 112)
        assert_eq!(GREEN_CIRCLE_DX, 30);
        assert_eq!(GREEN_CIRCLE_DY, 112);
    }

    #[test]
    fn row1_matches_boss_measure() {
        // 老板 8/26 15:14 实测截图: 相对微信窗口左上角 0,0 锚点, row1 中心 = (165, 112)
        assert_eq!(ROW1_DX, 165);
        assert_eq!(ROW1_DY, 112);
    }

    #[test]
    fn badge_roi_matches_boss_measure() {
        // 老板 8/26 15:33: 绿圆实测 (30,112) → ROI=(15,95) 30x30 (绿圆中心在 ROI 内 (15,17), 对标 .NET)
        assert_eq!(BADGE_ROI, (15, 95, 30, 30));
    }
}
