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
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

/// 绿圆在窗口内的固定坐标 (老板 8/25 18:30+ 拍板: 截图实测 + 窗口放大 26% 验证不变)
/// = sidebar 顶部 chat tab 按钮中心 (DPI 100% 物理像素)
const GREEN_CIRCLE_DX: i32 = 31;
const GREEN_CIRCLE_DY: i32 = 60;

/// row1 在窗口内的固定坐标 (老板 8/25 18:30+ 拍板: 截图实测 + 窗口放大 26% 验证不变)
/// = sidebar chat list 第一行头像/名字中心 (DPI 100% 物理像素)
const ROW1_DX: i32 = 84;
const ROW1_DY: i32 = 236;

/// 绿圆无角标检查 ROI (对标 .NET L214: ROI=(23,96) 30x30, 模板 24x24, 阈值 0.95)
const BADGE_ROI: (i32, i32, i32, i32) = (23, 96, 30, 30);
/// 角标检查像素平均差阈值 (0-255, 每像素平均差 < 此值 = 匹配 = 角标消失)
const BADGE_MATCH_TOLERANCE: f64 = 12.0;

/// 切换结果
#[derive(Debug, PartialEq)]
pub enum SwitchResult {
    /// 切到了未读会话 (caller 继续 OCR + 回复)
    Switched,
    /// 绿圆角标消失 = 已在最新消息 (caller 结束多轮循环, 老板 8/21 16:55+ 拍板)
    NoBadge,
}

/// 模板路径 (data/templates/) — v11 干掉 find_contacts_anchor 后只剩角标模板用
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
    crate::runtime_log::info(&format!("[jumper] 硬编码双击绿圆 屏幕 ({},{})", tab_x, tab_y));
    crate::input::double_click_at(tab_x, tab_y)?;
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
    let row_x = win_left + ROW1_DX;
    let row_y = win_top + ROW1_DY;
    crate::runtime_log::info(&format!("[jumper] 硬编码点 row1 屏幕 ({},{})", row_x, row_y));
    crate::input::click_at(row_x, row_y)?;
    std::thread::sleep(std::time::Duration::from_millis(200));

    crate::runtime_log::info("[jumper] switch_to_unread OK (v11 硬编码坐标版)");
    Ok(SwitchResult::Switched)
}

/// 绿圆角标检查 (对标 .NET L211-224: ROI (23,96) 30x30 + wechat_tab_no_badge.png)
/// true = 无角标 (角标消失, 已在最新消息)
fn check_no_badge(cap: &crate::capture::WindowCapture) -> bool {
    let tpl_path = tpl_path("wechat_tab_no_badge.png");
    let tpl = match image::open(&tpl_path) {
        Ok(t) => t.to_luma8(),
        Err(e) => {
            crate::runtime_log::warn(&format!("[jumper] 角标模板加载失败: {}", e));
            return false; // 模板缺失 → 认为有角标 (走步骤 4)
        }
    };

    let (rx, ry, rw, rh) = BADGE_ROI;
    let w = cap.width as i32;
    let h = cap.height as i32;

    // ROI 越界检查
    if rx + rw > w || ry + rh > h || rx < 0 || ry < 0 {
        return false;
    }

    // 逐像素对比 (模板居中放 ROI: 模板 24x24 放在 30x30 ROI 中央)
    let (tw, th) = (tpl.width() as i32, tpl.height() as i32);
    let off_x = (rw - tw) / 2;
    let off_y = (rh - th) / 2;

    let mut total_diff = 0.0f64;
    let mut count = 0usize;
    for ty in 0..th {
        for tx in 0..tw {
            let cap_x = rx + off_x + tx;
            let cap_y = ry + off_y + ty;
            let cap_idx = (cap_y * w + cap_x) as usize;
            let cap_v = cap.gray[cap_idx] as f64;
            let tpl_v = tpl.get_pixel(tx as u32, ty as u32).0[0] as f64;
            total_diff += (cap_v - tpl_v).abs();
            count += 1;
        }
    }
    if count == 0 {
        return false;
    }
    let avg_diff = total_diff / count as f64;
    let matched = avg_diff < BADGE_MATCH_TOLERANCE;
    crate::runtime_log::info(&format!(
        "[jumper] 角标检查: avg_diff={:.1} (阈值 {:.1}) → {}",
        avg_diff,
        BADGE_MATCH_TOLERANCE,
        if matched { "无角标" } else { "有角标" }
    ));
    matched
}

/// row1 区域截图 hash (对标 .NET IsRow1Repeated L310-330: (200,120) 60x60 SHA256)
/// 多轮循环退出判定: 跟历史任一 hash 一样 = 双击循环回起点 = 全部未读处理完
pub fn row1_hash(cap: &crate::capture::WindowCapture) -> Option<String> {
    let (x, y, w, h) = (200i32, 120i32, 60i32, 60i32);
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
    fn green_circle_matches_dotnet() {
        // 老板 8/25 15:36+ 拍板: 绿圆位置 = anchor(38,163) + ANCHOR_TO_CHAT_TAB_DY(-50) = (38, 113)
        assert_eq!(GREEN_CIRCLE_DX, 38);
        assert_eq!(GREEN_CIRCLE_DY, 113);
    }

    #[test]
    fn row1_matches_dotnet() {
        // 老板 8/25 15:36+ 拍板: row1 位置 = anchor(38,163) + (162, -41) = (200, 122)
        assert_eq!(ROW1_DX, 200);
        assert_eq!(ROW1_DY, 122);
    }

    #[test]
    fn badge_roi_matches_dotnet() {
        // 对标 .NET L214: ROI=(23,96) 30x30
        assert_eq!(BADGE_ROI, (23, 96, 30, 30));
    }
}
