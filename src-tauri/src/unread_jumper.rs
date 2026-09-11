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
use image::{GrayImage, RgbImage};
// P2 老板 8/29 23:47+ 拍板 A: 灰度 match_template 路径已废弃, 改走 taskbar_actuator::color_ccoeff_normed (彩色)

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

/// 绿圆无角标检查 ROI (老板 8/28 01:06+ 拍板"改": (0,85,60,45) → (0,70,60,60))
/// 旧 y=85 切掉红点上半 (红点 y≈76-88, 框 y 从 85 起 → maxVal=1.0 永远判无角标)
/// 新 y=70: 上扩 15px 完整盖住红点, 下边 130 不变 (70+60=130), 左右不变 x 0→60
/// 逻辑不变: 永远双击 → 双击后检查 → 有角标点 row1 → 无角标结束
const BADGE_ROI: (i32, i32, i32, i32) = (0, 70, 60, 60);
/// 角标匹配阈值 (老板 8/28 02:03 拍板 0.99, 8/29 23:57+ 老板拍板改 0.9, P2 改走彩色 CCOEFF_NORMED 后红点差异放大):
///   灰度版实测 (PrintWindow + Rec.709):
///     - 无角标 maxVal = 1.0000, 有角标 '1' maxVal = 0.9865 (差 0.0135)
///     - 灰度版 Rec.709 红色权重只 0.2126, 红点信息被灰度均值"拉平" → 区分度极小
///     - 阈值必须 0.99 严卡才能区分
///   彩色版 (P2 老板 8/29 23:47+ 拍板 A):
///     - 模板纯绿圆 R≈0; ROI 有角标 R=R_Red 显著非零 → R 通道 CCOEFF 贡献大差异
///     - B/G 通道红点覆盖也贡献负相关, 三通道 avg 后区分度自然放大
///     - 阈值改 0.9 即可, 跟 taskbar P1 一致 (老板原话: "建议改0.9左右")
///   实测预期: 无角标 maxVal≈1.0, 有角标 maxVal∈[0.7, 0.85], 阈值 0.9 中间安全
const BADGE_MATCH_THRESHOLD: f32 = 0.9;

/// v5.39.2 (老板 9/11 早"角标判断失灵, 都会去点 row1"): 陈旧角标比对。
///   实证: 图标模板检查本身是准的 (干净态彩色 NCC=0.9999; 角标在场时正确判"有角标"),
///   真正的坑 = 未读不在 row1 (置顶聊天压顶/陈旧未读) → 点 row1 消不掉角标 →
///   下次触发又判"有角标"又点 row1 (08:01-08:14 实测 46 次) → 抢前台风暴,
///   WER 实锤 ZCode AppHang ×2 (08:06:27 / 08:15:30) 与风暴窗口完全重合。
///   老板提示"角标的数字每次会变化" → 裁角标外观与上次 NCC 比对:
///   未变 = 陈旧角标 (不是本轮新消息) → 按无未读走; 变了 = 新未读 → 点 row1。
///   不依赖具体数字, 任意位数自适应; 仍是模板匹配 (NCC), 未换方法。
const BADGE_APPEARANCE_ROI: (i32, i32, i32, i32) = (32, 92, 28, 24);
/// 两次角标外观 NCC ≥ 此阈值 = 数字未变 (陈旧角标)
const BADGE_SAME_NCC: f32 = 0.85;
/// 上次角标外观 (灰度裁剪), 仅内存; 重启后首次见到时学一次
static LAST_BADGE: std::sync::Mutex<Option<(Vec<u8>, i32, i32)>> = std::sync::Mutex::new(None);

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
    crate::runtime_log::info("[jumper] switch_to_unread START (v11 硬编码坐标 + v3.1.2 taskbar_actuator)");

    // 0) v5.4.4 (老板 8/29 15:30+ 拍板最优方案): 统一门卫 prepare_wechat_foreground
    //    替换旧 click_wechat_taskbar_icon 调用 (消除双重激活竞态: 第二次任务栏点击会把刚弹前台的窗口再最小化)
    //    门卫保证: 到这里微信必定 前台+可见+非最小化, 后续窗口内点击 (绿圆/row1) 安全
    //    失败 → Err (caller 步骤2.5 已按"失败不 fallback, 流程继续"处理, 但点击绝不在错误状态下发生)
    crate::taskbar_actuator::prepare_wechat_foreground(hwnd)?;
    std::thread::sleep(std::time::Duration::from_millis(200));

    // 1) 窗口 rect (窗口坐标 → 屏幕坐标)
    //    v5.4.4 防线: 门卫已保证非最小化; 此处再验 rect 合理性 (双保险)
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.map_err(|e| format!("GetWindowRect: {}", e))?;
    if rect.top <= -16000 || rect.left <= -16000 {
        let msg = "微信窗口 rect 异常 (最小化标志位), 拒绝窗口内点击".to_string();
        crate::runtime_log::warn(&format!("[jumper] {}", msg));
        return Err(msg);
    }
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

    // 3) 角标检查 (恢复原状: 老板 8/25 拍板的 check_no_badge + 双模板路径)
    //    v5.38.6 (老板 9/10 三报①): "绿圆无角标仍点 row1 → 当前联系人最新消息被跳过"。
    //    一次截图判定易被瞬态污染 (红点渐隐动画 / hover 高亮 / 截图与双击竞态), 且 release
    //    日志 info 级被静默无证据。修法: 判"有角标"后等 350ms 重截图重判, **两次都判有角标
    //    才点 row1**; 灰区分数 (0.70~0.95) 走 WARN 留证据 (release 可见)。
    let cap = crate::capture::capture_window(hwnd)?;
    if check_no_badge(&cap) {
        crate::runtime_log::info("[jumper] 角标消失 (无未读), 等 500ms 让 caller 直接 OCR");
        std::thread::sleep(std::time::Duration::from_millis(500));
        return Ok(SwitchResult::NoBadge);
    }
    // 第一次判"有角标" → 二次确认 (瞬态污染在这里被过滤)
    std::thread::sleep(std::time::Duration::from_millis(350));
    let cap2 = crate::capture::capture_window(hwnd)?;
    if check_no_badge(&cap2) {
        crate::runtime_log::warn(
            "[jumper] 二次确认翻案: 首判有角标, 350ms 后复查无角标 → 按无未读处理 (不点 row1)",
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
        return Ok(SwitchResult::NoBadge);
    }
    crate::runtime_log::warn("[jumper] 两次判定均有角标 (确有未读), 进入角标变化比对");

    // 3.5) v5.39.2 陈旧角标闸: 角标外观与上次一致 = 陈旧角标 (老未读, 点 row1 也消不掉) → 不点
    if let Some(cur) = crop_gray(&cap2, BADGE_APPEARANCE_ROI) {
        // 证据落盘: 每次比对覆盖写一张, 远程取证用
        if let Some(img) = GrayImage::from_raw(cur.1 as u32, cur.2 as u32, cur.0.clone()) {
            let p = crate::screenshot::data_path("debug_badge_appearance.png");
            let _ = img.save(p);
        }
        let mut last = LAST_BADGE.lock().unwrap();
        match last.as_ref() {
            Some((prev, pw, ph)) if *pw == cur.1 && *ph == cur.2 => match ncc_u8(prev, &cur.0) {
                Some(s) if s >= BADGE_SAME_NCC => {
                    crate::runtime_log::warn(&format!(
                        "[jumper] 角标未变 (陈旧角标, NCC={:.3} ≥ {:.2}) → 不点 row1, 按无新未读处理",
                        s, BADGE_SAME_NCC
                    ));
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    return Ok(SwitchResult::NoBadge);
                }
                Some(s) => {
                    crate::runtime_log::warn(&format!(
                        "[jumper] 角标变了 (NCC={:.3} < {:.2}) = 有新未读 → 点 row1",
                        s, BADGE_SAME_NCC
                    ));
                    *last = Some(cur);
                }
                None => {
                    crate::runtime_log::warn("[jumper] 角标区纯色 (外观退化) → 保守点 row1");
                    *last = Some(cur);
                }
            },
            _ => {
                crate::runtime_log::warn("[jumper] 首次记录角标外观 → 点 row1");
                *last = Some(cur);
            }
        }
    } else {
        crate::runtime_log::warn("[jumper] 角标裁剪越界 → 保守点 row1");
    }

    // 4) 点 row1 (硬编码坐标)
    crate::runtime_log::info(&format!("[jumper] 硬编码点 row1 屏幕 ({},{})", row_x, row_y));
    crate::input::click_at(row_x, row_y)?;
    std::thread::sleep(std::time::Duration::from_millis(200));

    crate::runtime_log::info("[jumper] switch_to_unread OK (v11 硬编码坐标 + 待测真因)");
    Ok(SwitchResult::Switched)
}

/// 裁灰度子图 (窗口相对 ROI); 越界返 None
fn crop_gray(
    cap: &crate::capture::WindowCapture,
    roi: (i32, i32, i32, i32),
) -> Option<(Vec<u8>, i32, i32)> {
    let (rx, ry, rw, rh) = roi;
    let w = cap.width as i32;
    let h = cap.height as i32;
    if rx < 0 || ry < 0 || rx + rw > w || ry + rh > h {
        return None;
    }
    let mut buf = Vec::with_capacity((rw * rh) as usize);
    for yy in ry..(ry + rh) {
        let off = (yy * w + rx) as usize;
        buf.extend_from_slice(&cap.gray[off..off + rw as usize]);
    }
    Some((buf, rw, rh))
}

/// 灰度 NCC (归一化互相关, -1~1); 任一侧纯色 (方差 0) 返 None。
/// 对整体亮度平移/缩放不敏感 (归一化), 所以侧栏底色轻微漂移不影响"数字没变"的判定。
fn ncc_u8(a: &[u8], b: &[u8]) -> Option<f32> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let n = a.len() as f64;
    let (mut ma, mut mb) = (0f64, 0f64);
    for i in 0..a.len() {
        ma += a[i] as f64;
        mb += b[i] as f64;
    }
    ma /= n;
    mb /= n;
    let (mut va, mut vb, mut cross) = (0f64, 0f64, 0f64);
    for i in 0..a.len() {
        let da = a[i] as f64 - ma;
        let db = b[i] as f64 - mb;
        va += da * da;
        vb += db * db;
        cross += da * db;
    }
    let den = va.sqrt() * vb.sqrt();
    if den <= 0.0 {
        None
    } else {
        Some((cross / den) as f32)
    }
}

/// 绿圆角标检查 (老板 8/27 23:58+ 拍板: ROI=(60,85,50,45) 老板亲自画框)
/// 老板原理: "在我划定的方框范围里面绿圆模板匹配, 最好最快最稳定"
///   - 无角标 → 绿圆 tab 图标完整 → maxVal 接近 1.0
///   - 有角标 → 红角标覆盖绿圆右上角 → maxVal 下降 (~0.7)
/// 阈值 0.9 (老板 8/27 23:49+ 拍板)
/// 旧 ROI (15,95,30,30) 错位 (落在紫色 sidebar, 老板 8/27 23:54+ 截图实测证伪)
fn check_no_badge(cap: &crate::capture::WindowCapture) -> bool {
    let (rx, ry, rw, rh) = BADGE_ROI;
    let w = cap.width as i32;
    let h = cap.height as i32;

    // 老板 8/28 01:28+ "你检查": 每次检查存整张灰度图, 定位红点真实坐标用
    // v5.38.6: 交替写 _0/_1 两张 (单张覆盖 = 误判现场被下一次检查冲掉, 证据没了)
    {
        static DBG_FLIP: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
        let slot = DBG_FLIP.fetch_xor(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(full) = GrayImage::from_raw(w as u32, h as u32, cap.gray.to_vec()) {
            let p = crate::screenshot::data_path(if slot == 0 { "debug_badge_full_0.png" } else { "debug_badge_full_1.png" });
            let _ = full.save(p);
        }
    }

    if rx + rw > w || ry + rh > h || rx < 0 || ry < 0 {
        crate::runtime_log::warn(&format!("[jumper] 角标 ROI 越界 ({} {} {} {}), cap {}x{}", rx, ry, rw, rh, w, h));
        return false; // 越界 → 保守按有角标 (走 row1 click)
    }

    // 裁 ROI 子图 (P2: 改用 RgbImage, 走彩色 CCOEFF_NORMED, 复用 P1 算法)
    let mut roi_buf = Vec::with_capacity((rw * rh * 3) as usize);
    for yy in ry..(ry + rh) {
        for xx in rx..(rx + rw) {
            let o = ((yy * w + xx) as usize) * 3;
            // bgr → rgb
            roi_buf.push(cap.bgr[o + 2]); // R
            roi_buf.push(cap.bgr[o + 1]); // G
            roi_buf.push(cap.bgr[o]);     // B
        }
    }
    let roi_img = match RgbImage::from_vec(rw as u32, rh as u32, roi_buf) {
        Some(img) => img,
        None => {
            crate::runtime_log::warn("[jumper] ROI RgbImage 构造失败 (P2 彩色版)");
            return false;
        }
    };

    // 单模板: 绿圆头像 (无角标版本) 匹配分数
    // P2: 模板转 RgbImage 走彩色 CCOEFF_NORMED (跟 .NET ImRead(Color) 算法对齐)
    let score = |path: &str| -> f32 {
        match image::open(path) {
            Ok(t) => {
                let tpl_rgb = t.to_rgb8();
                let (best, _, _) = crate::taskbar_actuator::color_ccoeff_normed(&roi_img, &tpl_rgb);
                best
            }
            Err(_) => 0.0,
        }
    };

    let no_badge_path = tpl_path("wechat_chat_tab_circle.png");
    let score_no = score(no_badge_path.to_str().unwrap_or(""));

    let no_badge = score_no >= BADGE_MATCH_THRESHOLD;
    // v5.38.6: 灰区证据日志 (release 只见 WARN; 低于阈值+0.05 = 判定不稳, 留分数供老板对图)
    if score_no < BADGE_MATCH_THRESHOLD + 0.05 {
        crate::runtime_log::warn(&format!(
            "[jumper] 角标灰区: score={:.4} (阈值 {:.3}) → 判{}",
            score_no,
            BADGE_MATCH_THRESHOLD,
            if no_badge { "无角标" } else { "有角标" }
        ));
    }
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
        // 老板 8/28 01:06+ 拍板"改": (0,85,60,45) → (0,70,60,60)
        // 旧框切掉红点上半 (红点 y≈76-88), 上扩到 y=70 完整盖住
        assert_eq!(BADGE_ROI, (0, 70, 60, 60));
    }

    #[test]
    fn ncc_u8_identical_pattern_is_one() {
        // 同一数字两次渲染 = 完全一致 → NCC=1 (陈旧角标判定基础)
        let a: Vec<u8> = (0..=255u8).collect();
        let s = ncc_u8(&a, &a).unwrap();
        assert!((s - 1.0).abs() < 1e-4, "NCC={}", s);
    }

    #[test]
    fn ncc_u8_survives_uniform_brightness_shift() {
        // 侧栏底色整体变亮/变暗 (191↔220 场景) 不应把"数字没变"误判成变
        let a: Vec<u8> = vec![100, 150, 200, 120, 180, 90, 160, 140];
        let b: Vec<u8> = a.iter().map(|v| v.saturating_add(30)).collect();
        let s = ncc_u8(&a, &b).unwrap();
        assert!(s > 0.99, "NCC={}", s);
    }

    #[test]
    fn ncc_u8_different_pattern_is_below_same_threshold() {
        // 数字 '1' 变 '2' 场景: 图案实质不同 → 低于 BADGE_SAME_NCC
        let a: Vec<u8> = vec![0, 255, 0, 255, 0, 255, 0, 255];
        let b: Vec<u8> = vec![255, 255, 0, 0, 255, 255, 0, 0];
        let s = ncc_u8(&a, &b).unwrap();
        assert!(s < BADGE_SAME_NCC, "NCC={}", s);
    }

    #[test]
    fn ncc_u8_uniform_input_returns_none() {
        // 纯色 (方差 0) 无法归一化 → None (调用方走保守路径)
        let a = vec![128u8; 64];
        assert!(ncc_u8(&a, &a).is_none());
    }

    #[test]
    fn ncc_u8_length_mismatch_returns_none() {
        let a = vec![1u8; 10];
        let b = vec![1u8; 11];
        assert!(ncc_u8(&a, &b).is_none());
    }

    #[test]
    fn badge_appearance_roi_inside_badge_roi() {
        // 角标外观裁剪必须完整落在绿圆 ROI (0,70,60,60) 内, 保证能取到角标数字区
        let (bx, by, bw, bh) = BADGE_APPEARANCE_ROI;
        let (x, y, w, h) = BADGE_ROI;
        assert!(bx >= x && by >= y && bx + bw <= x + w && by + bh <= y + h);
    }
}
