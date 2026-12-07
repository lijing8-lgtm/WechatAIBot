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
use image::{GrayImage, RgbImage};
// MERGE-20261130 阶段1c: 几何常量改由 target.rs per-target 提供 (个微/企微两套),
//   本文件的运行时函数拆出 *_for(target) 变体, 旧签名保留为 Target::Weixin 包装 (零回归)。
use crate::target::Target;
use parking_lot::Mutex;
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

/// 绿圆无角标检查 ROI 现由 target.rs per-target 提供 (个微 (0,70,60,60) 老板 8/28 01:06 拍板 /
/// 企微 (5,114,55,60) 11-30 随图标位重锚), 见 Target::badge_roi()。原裸常量已移除。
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

// ============================================================
// 角标判据 (老板 9/11 下午钉死, 唯一判据):
//   "绿圆能完美匹配, 说明没有角标; 绿圆不能匹配, 说明有角标。
//    我们不直接解析角标。只需要判断没有角标的绿圆能否匹配。"
//   → 本文件只做这一件事: 用**无角标**的绿圆模板 (wechat_chat_tab_circle.png)
//     在 BADGE_ROI 内做彩色 CCOEFF_NORMED, 取最大分比阈值。
//   ⚠ 绝不解析角标本身 (不比对角标外观/数字/位数) —— v5.39.2 曾加"角标外观比对"
//     闸, 经真机像素复算证伪: ROI 672px 里真数字仅 9px, 数字 1→2 的 NCC 高达 0.9259
//     (理论上界 0.8974), 全部 ≥ 阈值 0.85 → 永远判"陈旧角标" → 再也不点 row1
//     (比误点更糟: 新消息落在非当前会话就永不打开)。已整体拆除。
//   真机像素实测 (9/11, 生产同款匹配, 阈值 0.9):
//     干净绿圆 (无角标) 最佳分 = 0.9998 → 判"无角标" ✓
//     有角标 "1"        最佳分 = 0.6661 → 判"有角标" ✓ (两边余量都很大)
// ============================================================

/// 切换结果
#[derive(Debug, PartialEq)]
pub enum SwitchResult {
    /// 切到了未读会话 (caller 继续 OCR + 回复)
    Switched,
    /// 绿圆角标消失 = 已在最新消息 (caller 结束多轮循环, 老板 8/21 16:55+ 拍板);
    /// 企微选靶扫不到任何行红点也归此值 —— 官方双击「消息」图标已替我们跳进真未读会话,
    /// 当前会话就是该处理的 (P2-13 12-04: 语义收窄为"无角标残留", caller 继续 OCR)
    NoBadge,
    /// P2-13 (12-04 盘查修复): 企微扫到角标但**全部在黑名单** (只剩云告警这类常驻角标)。
    ///   此时双击「消息」图标大概率刚把我们跳进那个常驻会话 —— 继续 OCR = 给告警机器人
    ///   回话。旧版混在 NoBadge 里"继续处理当前 chat"是双语义事故面; 拆出后 caller 中止本轮。
    AllBlacklisted,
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
///   - 用 SwitchToThisWindow + 旧置顶接口 把窗口提到 z-order 顶层 (不抢焦点, 不走任务栏 click)
///
/// MERGE-20261130 阶段2d: 旧个微包装 `switch_to_unread(hwnd)` 已删 —— watcher 消息链
///   统一改调 `switch_to_unread_for(hwnd, round_target())`, 单线转发入口再无调用方。
/// per-target 主入口 (MERGE-20261130 阶段1c): 绿圆/row1/badge ROI 全部取自 target.rs。
/// - Weixin: msg_icon_offset (30,112), badge (0,70,60,60), 模板 wechat_chat_tab_circle.png
/// - WeCom:  msg_icon_offset (30,144) ← 11-30 事故修正 (原 193 误点频道图标),
///           badge (5,114,55,60), 模板 wecom_msg_tab.png (B 仓 ef70f6d0 搬入)
/// 列表边界兜底也 per-target: 个微 280 / 企微 411 (动态边界没探到时不再用错列宽)。
pub fn switch_to_unread_for(hwnd: HWND, target: Target) -> Result<SwitchResult, String> {
    crate::runtime_log::info(&format!(
        "[jumper] switch_to_unread START target={} (v11 硬编码坐标 + v3.1.2 taskbar_actuator)",
        target.key()
    ));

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
    // v5.9.41 (老板 9/28 拍板): row1 点击 x 跟随动态列表宽度 — 新版微信会话列可拖宽/拖窄,
    //   固定 165 在拖窄后会落到头像上 (点开资料卡而不是切换会话); 边界-60 恒在文字区。
    // R2-P1-K5 (二轮审计 9/29): 60 的内缩与绿圆/row1 的 y 全部过 scaled_cur — 旧裸物理常量
    //   在 125%/150% 屏落到头像/搜索框边缘 = 未读切换整链失真 (与 watcher.rs:4606 同类漏网)。
    // MERGE-20261130 阶段1c: 动态边界没探到时的兜底列宽也 per-target (个微 280 / 企微 411),
    //   不再让企微帧回落到个微的 280 → row1 点进头像。
    // 阶段2d: 动态边界本身也改读 **target 分槽** —— 双端并发时个微轮的 switch_to_unread
    //   跑在 ROI detect 之前, 若还读全局单槽会吃到上一轮企微残留的 411 → row1 点偏。
    // 12-02 企微不回复根因修复 (本机探针实锤): row1 点击 x 必须钳制进列表内。
    //   企微兜底列宽 411 来自 11-30 那台宽列表机; 老板本机列表实际只有 299 宽 (动态扫描
    //   探得到, 但双端并发/首轮 detect 前读不到槽 → 吃兜底) → 411-60=351 越界点进聊天区
    //   → 没点到会话行 → 没触发「切换即聚焦输入框」(老板 12-02 实锤机制) → 回复发不出。
    //   修法: 探到边界 → 文字区 b-60 (钳进 [120, b-20]); 探不到 → 历史验证过的固定 x=165。
    let boundary_opt = crate::roi_detector::current_list_boundary_opt_for(target);
    let fallback_dx = crate::roi_detector::scaled_cur(target.row1_offset().0);
    let row1_dx = clamp_row1_dx(boundary_opt, fallback_dx);
    let (gdx, gdy) = target.msg_icon_offset();
    let green_dx = crate::roi_detector::scaled_cur(gdx);
    let green_dy = crate::roi_detector::scaled_cur(gdy);
    let row1_dy = crate::roi_detector::scaled_cur(target.row1_offset().1);
    crate::runtime_log::info(&format!(
        "[jumper] 窗口 rect=({},{})-({},{}), 绿圆=({},{}) row1=dx({},{} y)",
        rect.left, rect.top, rect.right, rect.bottom,
        green_dx, green_dy,
        row1_dx, row1_dy
    ));

    // 2) 双击绿圆 (硬编码坐标, 无需模板匹配)
    //    MERGE-20261130 回归修复 (企微线搬回): 坐标加**微幅拟人偏移** ——
    //    合并版每轮双击同一像素点 = 机器轨迹特征 (企微仓 unread_jumper.rs:136-139)。
    let tab_x = win_left + green_dx + (crate::input::jitter_ms(0, 6) as i32 - 3);
    let tab_y = win_top + green_dy + (crate::input::jitter_ms(0, 6) as i32 - 3);
    // row_x/row_y 移到步骤4 计算 (12-02 第二轮: 企微点未读角标行, 不再恒点 row1)
    crate::runtime_log::info(&format!("[jumper] 硬编码双击绿圆 屏幕 ({},{})", tab_x, tab_y));
    // v0.3.5 零注入改造 (老板 2026-12-01 C24 拍板 A): 真实鼠标双击 → PostMessage 直投。
    //   注入鼠标 (LLMHF_INJECTED) × 远控环境 = 12-01 企微风控确证触发源; PostMessage
    //   不进输入管线 (无注入标志)、不动真实光标、后台窗口照样生效。
    crate::zero_inject::post_double_click_at(hwnd, tab_x, tab_y)?;

    // 2.5) 12-03 hover 消噪 (B, 仅企微): PostMessage 双击会把虚拟悬停留在导航图标上
    //   (Qt 记住最后一条 MOUSEMOVE), 企微侧栏图标 hover 底色变化把绿圆模板匹配分从
    //   ~1.0 拖到 0.8939/0.8972 (阈值 0.900, 差 0.0028) → 连续误判「有角标」
    //   (13:41:20/13:41:32/13:42:03/13:43:57 四次实锤, 分数逐位相同 = 稳定态污染, 非瞬态)。
    //   修法: 把 hover 移到聊天区空白 (窗口 60% 宽 × 50% 高, 列表只占 ~35% 宽, 恒在
    //   聊天面板内; 避开底部输入框), 让导航图标恢复干净底色后再截图判定。
    //   个微不投: 个微链路日志 (13:50:06 0.5760→点row1→0.9991 干净) 证明无此污染,
    //   保持零改动铁律。
    if target == Target::WeCom {
        let cw = rect.right - rect.left;
        let ch = rect.bottom - rect.top;
        let blank_x = win_left + (cw as f32 * 0.6) as i32;
        let blank_y = win_top + (ch as f32 * 0.5) as i32;
        if crate::zero_inject::post_mouse_move_at(hwnd, blank_x, blank_y).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }

    std::thread::sleep(std::time::Duration::from_millis(100));

    // 3) 角标检查 (恢复原状: 老板 8/25 拍板的 check_no_badge + 双模板路径)
    //    v5.38.6 (老板 9/10 三报①): "绿圆无角标仍点 row1 → 当前联系人最新消息被跳过"。
    //    一次截图判定易被瞬态污染 (红点渐隐动画 / hover 高亮 / 截图与双击竞态), 且 release
    //    日志 info 级被静默无证据。修法: 判"有角标"后等 350ms 重截图重判, **两次都判有角标
    //    才点 row1**; 灰区分数 (0.70~0.95) 走 WARN 留证据 (release 可见)。
    let cap = crate::capture::capture_window(hwnd)?;
    if check_no_badge_for(&cap, target) {
        crate::runtime_log::info("[jumper] 角标消失 (无未读), 等 500ms 让 caller 直接 OCR");
        std::thread::sleep(std::time::Duration::from_millis(500));
        return Ok(SwitchResult::NoBadge);
    }
    // 第一次判"有角标" → 二次确认 (瞬态污染在这里被过滤)
    std::thread::sleep(std::time::Duration::from_millis(350));
    let cap2 = crate::capture::capture_window(hwnd)?;
    if check_no_badge_for(&cap2, target) {
        crate::runtime_log::warn(
            "[jumper] 二次确认翻案: 首判有角标, 350ms 后复查无角标 → 按无未读处理 (不点 row1)",
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
        return Ok(SwitchResult::NoBadge);
    }
    crate::runtime_log::warn("[jumper] 两次判定均有角标 (确有未读) → 选靶 (企微新增角标差分+黑名单 / 个微 row1)");

    // 4) 选靶 (12-03 老板回归「企微在前台来消息 → 点错行」根治, 三案对比后定版):
    //    失败模式 A (1022215 恒点 row1): 置顶会话 (云告警) 占 row1 → 连点数次全撞云告警,
    //      真客户被跳过, 角标消不掉 → 每 8s 重复触发重复点错 (12-03 11:36-11:37 日志实锤)。
    //    失败模式 B (88eb497 盲点最上角标): 云告警自带常驻红角标且在置顶区最上 → 还是它。
    //    失败模式 C (本文件 12-03 草稿 = B 的复刻): 同上, 挡不住常驻角标。
    //    → 根治 = 三层选靶 (只动企微, 个微恒点 row1 零改动):
    //      ① 新增角标提示: core_trigger 视觉轮询维护上一拍角标集合, 只把「新冒出来的 y」
    //        经 note_new_badges 递进来 → 常驻角标 (云告警) 天然被差掉, 新未读天然被点名。
    //      ② 常驻角标黑名单: 点过的角标若下一拍还在 (±8px), 120s 内不再选它
    //        (冷启动无提示 / 提示未命中时的兜底, 也挡住「点了没消」风暴)。
    //      ③ 无可点目标 (扫不到行红点 / 只剩黑名单角标) → 一律返回 NoBadge, **绝不点 row1**。
    //        12-03 官方文档+exe 资源实锤 (A 案定版): 双击导航「消息」图标本身就会
    //        「跳到下一个未读会话」并清掉行红点 (WXWork.exe: JumpToNextUnreadConversation /
    //        GetNextUnreadConversationIndex; 无未读时打 no unread conversations 只切页签)。
    //        所以「双击后扫不到行红点」的正常解释 = 企微已替我们跳进真未读会话 ——
    //        此时正确动作是**什么都不点, 直接 OCR 当前会话** (那正是该处理的会话)。
    //        旧「扫不到→row1 兜底」把刚跳对的会话切走撞置顶云告警 (13:41:20/13:41:32/
    //        13:42:03/13:43:57 四次实锤; row1 在企微 = 置顶会话代名词, 官方: 置顶恒钉最上)。
    //        扫描漏检时最坏 = 不回 (下轮视觉轮询补 fire), 严格优于点错串聊。
    let (click_dx, click_dy_phys, target_desc) = if target == Target::WeCom {
        let centers = find_unread_badge_centers(&cap2, target);
        let hints = live_new_badge_hints();
        let black = live_badge_blacklist(&centers);
        match pick_wecom_badge(&centers, &hints, &black) {
            Some((badge_y, why)) => {
                note_badge_click(badge_y);
                consume_new_badge_hint(badge_y);
                let row_dy = badge_y + crate::roi_detector::scaled_cur(BADGE_TO_ROW_DY);
                crate::runtime_log::warn(&format!(
                    "[jumper] 企微选靶: 角标 {:?} 提示 {:?} 黑名单 {:?} → 点 {} 角标 y={} (行 y={})",
                    centers, hints, black, why, badge_y, row_dy
                ));
                (row1_dx, row_dy, format!("未读行 y={}·{} ({})", badge_y, why, target.display_name()))
            }
            None if centers.is_empty() => {
                // P2-13 (12-04) 语义①: 扫不到任何行红点 = 双击已跳进真未读会话 (官方设计)
                //   → NoBadge, caller 继续 OCR 当前会话 (与旧行为一致)
                crate::runtime_log::warn(
                    "[jumper] 企微扫不到行红点 → 双击已跳进未读, 本轮按已在目标会话处理 (NoBadge)",
                );
                std::thread::sleep(std::time::Duration::from_millis(300));
                return Ok(SwitchResult::NoBadge);
            }
            None => {
                // P2-13 (12-04) 语义②: 扫到角标但全在黑名单 (只剩云告警这类常驻角标)
                //   → 双击大概率把我们跳进了那个常驻会话, 继续 OCR = 给告警机器人回话
                //   → AllBlacklisted, caller 中止本轮 (下轮视觉轮询有新差分再 fire)
                crate::runtime_log::warn(&format!(
                    "[jumper] 企微仅剩黑名单常驻角标 {:?} (扫到 {:?}) → 中止本轮, 不 OCR 当前会话",
                    black, centers
                ));
                return Ok(SwitchResult::AllBlacklisted);
            }
        }
    } else {
        (row1_dx, row1_dy, format!("row1 ({})", target.display_name()))
    };
    let row_x = win_left + click_dx + (crate::input::jitter_ms(0, 8) as i32 - 4);
    let row_y = win_top + click_dy_phys + (crate::input::jitter_ms(0, 8) as i32 - 4);
    crate::runtime_log::warn(&format!(
        "[jumper] 点击目标: {} → 屏幕 ({},{})",
        target_desc, row_x, row_y
    ));
    // v0.3.5 零注入改造: 真实鼠标单击 → PostMessage 直投 (同双击绿圆, 无注入签名)
    crate::zero_inject::post_click_at(hwnd, row_x, row_y)?;
    std::thread::sleep(std::time::Duration::from_millis(200));

    crate::runtime_log::info("[jumper] switch_to_unread OK (v11 硬编码坐标 + 待测真因)");
    Ok(SwitchResult::Switched)
}

/// 绿圆角标检查
/// 老板原理: "在我划定的方框范围里面绿圆模板匹配, 最好最快最稳定"
///   - 无角标 → 绿圆 tab 图标完整 → maxVal 接近 1.0
///   - 有角标 → 红角标覆盖绿圆右上角 → maxVal 下降 (~0.7)
/// 阈值 0.9 (老板 8/27 23:49+ 拍板)
/// 旧 ROI (15,95,30,30) 错位 (落在紫色 sidebar, 老板 8/27 23:54+ 截图实测证伪)
/// per-target 角标检查 (MERGE-20261130 阶段1c; 原 check_no_badge 的个微裸常量版
///   已并入本函数 —— 转发 Target::Weixin 后取值逐像素一致, 不留死代码):
///   ROI 取自 target.badge_roi() (个微 (0,70,60,60) / 企微 (5,114,55,60)),
///   模板取自 target.msg_tab_template() (个微 wechat_chat_tab_circle.png / 企微 wecom_msg_tab.png)。
///   ROI 过 scaled_cur (B 仓 v42 已对企微高 DPI 标定, 合并版两条线统一按 DPI 缩放)。
fn check_no_badge_for(cap: &crate::capture::WindowCapture, target: Target) -> bool {
    // R2-P1-K5 观测留痕: BADGE_ROI 与 24x24 模板都是 100% DPI 实拍几何, 高 DPI 下 ROI 与
    //   绿圆物理位置错位 → 匹配分不可信。本机无高 DPI 屏无法标定 (v5.39.2 教训: 敏感度判据
    //   必须真机像素), 先把风险显性化, 判定行为不变 — 拿到高 DPI 真机采帧后一并标定。
    let scale = crate::roi_detector::current_dpi_scale();
    if scale > 1.05 {
        crate::runtime_log::warn(&format!(
            "[jumper] DPI={:.2}: 角标 ROI/模板为 100% 实拍几何, 本次判定不可信 (待高 DPI 真机标定)",
            scale
        ));
    }
    let (rx0, ry0, rw0, rh0) = target.badge_roi();
    let rx = crate::roi_detector::scaled_cur(rx0);
    let ry = crate::roi_detector::scaled_cur(ry0);
    let rw = crate::roi_detector::scaled_cur(rw0).max(1);
    let rh = crate::roi_detector::scaled_cur(rh0).max(1);
    let w = cap.width as i32;
    let h = cap.height as i32;

    // 老板 8/28 01:28+ "你检查": 每次检查存整张灰度图, 定位红点真实坐标用
    // v5.38.6: 交替写 _0/_1 两张 (单张覆盖 = 误判现场被下一次检查冲掉, 证据没了)
    // v5.8.0: 只在判"有角标"(= 会点 row1 的那一侧) 时落盘 — 误判取证要的正是这一侧,
    //   干净侧不写盘 (每轮 4~8 次检查, 少写 90% 的 964x778 PNG, 少抢鉴盘/CPU)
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
    // MERGE-20261130 阶段1c: 模板名 per-target (个微 wechat_chat_tab_circle.png / 企微 wecom_msg_tab.png)
    let tpl_color = match image::open(tpl_path(target.msg_tab_template())) {
        Ok(t) => t.to_rgb8(),
        Err(e) => {
            crate::runtime_log::warn(&format!("[jumper] 绿圆模板读取失败: {} (保守判有角标)", e));
            return false;
        }
    };
    let (score_color, _, _) = crate::taskbar_actuator::color_ccoeff_normed_full(&roi_img, &tpl_color);
    // v5.8.0 (老板 9/12 "角标问题又复现" 根治): 彩色 + 灰度 双判据取最大
    //   9/12 09:04 真机铁证: 画面干净、绿圆完好, 彩色 CCOEFF_NORMED 只给 0.3363 → 判"有角标"
    //     → 每轮都点 row1, 会话乱跳 (老板可见症状)。
    //   离线复算同一帧: 灰度 NCC = 0.9999 (图标形状完好)。
    //   彩色塌掉机理: 模板底色 224 vs 当场侧栏 ~190 → 模板 G 通道对比度仅 29 级
    //     (绿 G=195 vs 底 224) 底色一暗, G 通道相关符号翻转 → (R +1 / G -1 / B +1)/3 ≈ 0.333
    //     —— 与日志 0.3363 精确吻合。侧栏是半透明(随窗口后方内容明暗), 固定底色比对靠不住。
    //   正确性依据 (仓库真机像素 fixture, 见本文件单测):
    //     干净绿圆 灰度最佳分 0.9998 ≥ 0.9 ✓ / 有角标 "1" 灰度最佳分 0.6661 < 0.9 ✓
    //   取 max 只会新增"无角标"结论(消除误判乱跳), 不会新增"有角标"结论 → 不会吞掉真未读。
    let (score_gray, _, _) = crate::taskbar_actuator::color_ccoeff_normed_full(
        &gray_as_rgb(&cap.gray, w, h, rx, ry, rw, rh),
        &gray_tpl_as_rgb_for(target),
    );
    let score_no = score_color.max(score_gray);

    let no_badge = score_no >= BADGE_MATCH_THRESHOLD;
    // v5.8.0: 双分数一律留 WARN 证据 (release 只见 WARN) — 两个域一起打, 现场一眼看出
    //   是"颜色态漂移"还是"真有角标", 不必再靠离线复算
    crate::runtime_log::warn(&format!(
        "[jumper] 角标判定: 彩色={:.4} 灰度={:.4} 取={:.4} (阈值 {:.3}) → {}",
        score_color,
        score_gray,
        score_no,
        BADGE_MATCH_THRESHOLD,
        if no_badge { "无角标 (skip row1)" } else { "有角标 (点 row1)" }
    ));
    if !no_badge {
        save_debug_badge(cap, rx, ry, rw, rh, w, h);
    }
    no_badge
}

/// v5.8.0: 判"有角标"(会点 row1) 时落盘取证 —
///   ① 整窗灰度图: 定位红点真实坐标 ② 角标 ROI **彩色**图: 看当场真实颜色态
///   (9/12 事故里只有灰度图, 颜色态只能靠离线推算; 以后一眼可判)
fn save_debug_badge(
    cap: &crate::capture::WindowCapture,
    rx: i32, ry: i32, rw: i32, rh: i32, w: i32, h: i32,
) {
    static DBG_FLIP: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let slot = DBG_FLIP.fetch_xor(1, std::sync::atomic::Ordering::Relaxed);

    if let Some(full) = GrayImage::from_raw(w as u32, h as u32, cap.gray.to_vec()) {
        let p = crate::screenshot::data_path(if slot == 0 {
            "debug_badge_full_0.png"
        } else {
            "debug_badge_full_1.png"
        });
        let _ = full.save(p);
    }

    let mut buf = Vec::with_capacity((rw * rh * 3) as usize);
    for yy in ry..(ry + rh) {
        for xx in rx..(rx + rw) {
            let o = ((yy * w + xx) as usize) * 3;
            buf.push(cap.bgr[o + 2]); // R
            buf.push(cap.bgr[o + 1]); // G
            buf.push(cap.bgr[o]);     // B
        }
    }
    if let Some(img) = RgbImage::from_vec(rw as u32, rh as u32, buf) {
        let p = crate::screenshot::data_path(if slot == 0 {
            "debug_badge_color_0.png"
        } else {
            "debug_badge_color_1.png"
        });
        let _ = img.save(p);
    }
}

/// v5.8.0: 灰度 ROI → RGB (三通道同值)。生产判据的灰度分支与单测 fixture 走同一条代码路径
///   (fixture 就是真机窗口的灰度 ROI), 保证真机实测数字 (0.9998 / 0.6661) 可迁移。
fn gray_as_rgb(gray: &[u8], w: i32, _h: i32, rx: i32, ry: i32, rw: i32, rh: i32) -> RgbImage {
    let mut buf = Vec::with_capacity((rw * rh * 3) as usize);
    for yy in ry..(ry + rh) {
        for xx in rx..(rx + rw) {
            let v = gray[((yy * w + xx) as usize).min(gray.len() - 1)];
            buf.push(v);
            buf.push(v);
            buf.push(v);
        }
    }
    // release 是 panic=abort: 这里宁可就地退化成全黑 ROI (判"有角标"保守侧), 绝不 panic
    RgbImage::from_vec(rw as u32, rh as u32, buf).unwrap_or_else(|| RgbImage::new(rw as u32, rh as u32))
}

/// v5.8.0: 绿圆模板的灰度版 (Rec.709, 与 capture.rs 的 gray 同权重) → RGB
/// MERGE-20261130 阶段1c: per-target 缓存 (个微 wechat_chat_tab_circle.png / 企微 wecom_msg_tab.png),
///   两槽独立 OnceLock, 各自只解码一次。
fn gray_tpl_as_rgb_for(target: Target) -> RgbImage {
    static TPL: [std::sync::OnceLock<RgbImage>; 2] = [std::sync::OnceLock::new(), std::sync::OnceLock::new()];
    let slot = if target == Target::Weixin { 0 } else { 1 };
    TPL[slot].get_or_init(|| {
        let luma = image::open(tpl_path(target.msg_tab_template()))
            .map(|t| t.to_luma8())
            .unwrap_or_else(|_| GrayImage::new(24, 24));
        let (tw, th) = (luma.width(), luma.height());
        let mut buf = Vec::with_capacity((tw * th * 3) as usize);
        for p in luma.pixels() {
            buf.push(p.0[0]);
            buf.push(p.0[0]);
            buf.push(p.0[0]);
        }
        RgbImage::from_vec(tw, th, buf).unwrap_or_else(|| RgbImage::new(tw, th))
    })
    .clone()
}

/// row1 点击 x 钳制 (12-02 企微不回复根因修复)。纯函数，便于单测覆盖。
///
/// 探针实锤 (C:\Users\Administrator\ego\wecom-probe-20261202, 老板本机企微):
///   - 列表实际只有 299 宽, 但双端并发/首轮 detect 前读不到边界槽 → 吃兜底列宽 411
///     → 411-60=351 越界点进聊天区 → 没点到会话行 → 没触发「切换即聚焦输入框」
///     (老板 12-02 实锤机制) → 回复发不出。
///
/// 规则:
///   - 探到边界 b → 点文字区 b-60, 钳进 [scaled(120), b-scaled(20)]
///     (120 避头像, b-20 不越右缘; b<180 的极窄列表钳到 120, b<140 也不 panic)
///   - 探不到 → 用历史验证过的固定兜底 x (v11 硬编码 row1=165, 在 299/411 两种列表里都安全),
///     绝不再用「兜底列宽-60」(=351 越界元凶)。
pub fn clamp_row1_dx(boundary_opt: Option<i32>, fallback_dx: i32) -> i32 {
    let min_x = crate::roi_detector::scaled_cur(120);
    match boundary_opt {
        Some(b) => {
            let raw = b - crate::roi_detector::scaled_cur(60);
            let max_x = b - crate::roi_detector::scaled_cur(20);
            if max_x < min_x {
                min_x // 极窄列表 (b<140): 退到头像右缘, 不 panic
            } else {
                raw.max(min_x).min(max_x)
            }
        }
        None => fallback_dx.max(min_x),
    }
}

// ============================================================
// 12-02 企微不回复根因修复·第二轮 (老板实发实锤 + 亲口定性):
//   老板原话: "企微和个微不一样, 它双击信息图标后, 最新信息往往不会到 row1,
//     因为有一些置顶的对话在上面。所以可能会在 row1-row10 都有可能。"
//   老板补充: "红点有个问题, 它可能是 1, 也可能显示 2, 也可能 3, 红点内部有数字会变化。"
//   → 盲点 row1 在企微根本不成立 (置顶把未读挤到任意行, 13:16 实锤: 点 row1 命中置顶
//     云告警, 真客户 crocodile tears 在 row2 被跳过、机器人把到期提醒发给了云告警)。
//   → 修法: 扫会话列表逐行**红角标**, 点真正带未读的那一行。判据只问「这一行有没有
//     一小块红色方块」, **绝不读红点里的数字** (v5.39.2 血泪: 数字 1→2 NCC 0.9259 分不开,
//     想读数字 = 永远误判 = 比盲点更糟)。红底白字, 白字写几, 那一小块红底都在。
//
//   真机像素验证 (C:\Users\Administrator\ego\wecom-probe-20261202, 老板本机企微 1175x836):
//     正样本 live-134013.png: crocodile tears 未读红「1」→ 严格红判据命中 1 块 16x16
//       @ 中心(114,139), 落在 row2 (行带 132..178, 中心 155, 角标比行中心高 16px)。
//     负样本 live-133434 / p2-row1-clamped / p4-crocodile-clean (全列表无未读) → 0 命中。
//     噪声样本: 某头像红衬衫 RGB(211,131,78) 被**宽松**判据 (R-G>60) 误伤 18px,
//       但**严格**判据 R-G>110 直接拒 (211-131=80<110) → 颜色即天然区分「角标红」与「头像红」。
//     角标红实测 RGB(252,90,78): R-G=162, 远过 110。
// ============================================================

/// 角标红判据 (企微未读红点专属色, 严格到能甩掉橙/红头像):
///   R>200 且 G<140 且 B<140 且 R-G>110。
///   实测角标 (252,90,78): 252>200 ✓ 90<140 ✓ 78<140 ✓ 162>110 ✓ → 命中。
///   实测红衬衫 (211,131,78): 211>200 ✓ 131<140 ✓ 78<140 ✓ 80>110 ✗ → 拒 (R-G 不够)。
///   数字 1/2/3/99 全免疫: 白字写在红底上, 只要那一小块红在, 判据就为真。
pub fn is_badge_red(r: u8, g: u8, b: u8) -> bool {
    (r as i32) > 200 && (g as i32) < 140 && (b as i32) < 140 && (r as i32 - g as i32) > 110
}

/// 角标在头像右上角, 头像左锚定 (相对窗口左边固定), 与列表宽度无关
/// (老板 C21: 窗口大小用户自己调 → 列表可拖宽拖窄, 但头像/角标 x 恒在左缘固定偏移)。
/// 实测 100% DPI: 角标 bbox x=106..121 → 扫描竖条取 x=[100,128] 带余量, 且左界 100
///   天然甩掉红衬衫噪声 (x=94..97)。y 从导航栏下 (50) 扫到窗底上方 (h-40)。
const BADGE_STRIP_X0: i32 = 100;
const BADGE_STRIP_X1: i32 = 128;
const BADGE_STRIP_Y0: i32 = 50;
const BADGE_STRIP_Y_BOTTOM_MARGIN: i32 = 40;

/// 角标方块尺寸窗口 (100% DPI 实测角标 16x16): 高 [8,28] 排掉整张红头像 (高≈48) 与
///   零星杂点 (高<8); 红像素总数 ≥40 (角标 173) 排掉小片红。全部过 scaled_cur。
const BADGE_MIN_H: i32 = 8;
const BADGE_MAX_H: i32 = 28;
const BADGE_MIN_PIXELS: i32 = 40;

// 12-07 免打扰实心点排除双闸 (老板截图实锤: 免打扰群头像右上仍挂**实心小红点**,
//   与未读数字角标同色同位, is_badge_red 纯颜色判据分不开 → AI 会跳进群把人工的红点
//   消掉 = 人机都看不好群; 但两者形态天然两分, 同截图量化):
//   数字角标 = 红底白字 (真机 100%DPI 红「1」16x16 white=31 / 客户机红「3」16x12 white=30)
//     且红块恒 16px 宽; 免打扰实心点 = 纯实心无字 (10x10, white=0)。
//   双闸 AND 才排除 (防误杀优先, 任一像数字角标就保留):
//     块内白像素 < min_white **且** 红块宽 < max_solid_w → 免打扰实心点, 丢弃。
/// 块内白像素闸 (100%DPI 实测字芯 30+/实心点 0, 6 = 5 倍余量; 白像素是面积量,
///   高 DPI 下只增不减, 不随 DPI 缩放 — 保守取小防误杀)。
pub const BADGE_MIN_WHITE: i32 = 6;
/// 红块宽度闸 (数字角标 16px / 实心点 10px, 13 = 16 的 80%; 长度量须过 scaled_cur)。
pub const BADGE_MAX_SOLID_W: i32 = 13;

/// 角标中心 → 会话行中心的垂直偏移 (实测: 角标中心 y=139, 所在行中心 y=155 → +16)。
///   点行中心最稳 (落在文字区, 触发老板 C18「点联系人行即聚焦发送框」)。
pub const BADGE_TO_ROW_DY: i32 = 16;

/// 纯函数 (可单测): 把角标竖条的红色命中网格按 y 聚成连续 run, 返回每个「够格角标」的
///   (y_start, y_end, 红像素总数)。连续 = 相邻行至少 1 个红像素; 断一行即封口。
///   过滤: run 高度 ∈ [min_h, max_h] 且红像素总数 ≥ min_count。
///   grid 行主序 (row-major), 宽 strip_w 高 strip_h。
pub fn red_runs_in_strip(
    grid: &[bool],
    strip_w: usize,
    strip_h: usize,
    min_h: i32,
    max_h: i32,
    min_count: i32,
) -> Vec<(i32, i32, i32)> {
    let mut out = Vec::new();
    let mut y = 0usize;
    while y < strip_h {
        let rc = (0..strip_w).filter(|&x| grid[y * strip_w + x]).count() as i32;
        if rc > 0 {
            let start = y;
            let mut count = rc;
            let mut end = y;
            y += 1;
            while y < strip_h {
                let rc2 = (0..strip_w).filter(|&x| grid[y * strip_w + x]).count() as i32;
                if rc2 > 0 {
                    count += rc2;
                    end = y;
                    y += 1;
                } else {
                    break;
                }
            }
            let h = (end - start + 1) as i32;
            if h >= min_h && h <= max_h && count >= min_count {
                out.push((start as i32, end as i32, count));
            }
        } else {
            y += 1;
        }
    }
    out
}

/// 纯函数 (可单测, 真机裁条直接喂): 扫描一条 x 固定的 BGR 竖条, 返回每个够格角标的
///   **中心 y (相对条顶, 升序)**。grid 判据 = is_badge_red; 连续 run 过滤走 red_runs_in_strip;
///   12-07 免打扰实心点排除: run 红块宽 < max_solid_w **且** 块内白像素 < min_white
///   → 纯实心无字 = 免打扰点, 丢弃 (数字角标红底白字两条件都过, 防误杀取 AND)。
///   min_h/max_h/min_count/max_solid_w 传**已 scaled** 值 (调用方按 DPI 缩放后传入,
///   本函数不再读全局); min_white 是面积量不缩放。
pub fn scan_badge_strip(
    bgr: &[u8],
    strip_w: usize,
    strip_h: usize,
    min_h: i32,
    max_h: i32,
    min_count: i32,
    min_white: i32,
    max_solid_w: i32,
) -> Vec<i32> {
    let mut grid = vec![false; strip_w * strip_h];
    for yy in 0..strip_h {
        let row_base = yy * strip_w * 3;
        for xx in 0..strip_w {
            let o = row_base + xx * 3;
            if o + 2 >= bgr.len() {
                break;
            }
            // 条内 bgr 顺序: [o]=B [o+1]=G [o+2]=R
            grid[yy * strip_w + xx] = is_badge_red(bgr[o + 2], bgr[o + 1], bgr[o]);
        }
    }
    red_runs_in_strip(&grid, strip_w, strip_h, min_h, max_h, min_count)
        .into_iter()
        .filter(|&(ys, ye, _)| {
            // run 的红块 x 范围 (逐行红像素 min/max x)
            let mut x_min = strip_w as i32;
            let mut x_max: i32 = -1;
            for yy in ys..=ye {
                let row = yy as usize * strip_w;
                for xx in 0..strip_w {
                    if grid[row + xx] {
                        if (xx as i32) < x_min {
                            x_min = xx as i32;
                        }
                        if (xx as i32) > x_max {
                            x_max = xx as i32;
                        }
                    }
                }
            }
            if x_max < x_min {
                return true; // 无红像素 (不应发生) → 不拦截
            }
            let w = x_max - x_min + 1;
            if w >= max_solid_w {
                return true; // 宽度已像数字角标 → 保留, 不用查白
            }
            // 窄块: 查 bbox 内白像素 (白字芯) — 有字 = 数字角标保留, 无字 = 免打扰实心点丢弃
            let mut white = 0i32;
            for yy in ys..=ye {
                let row_base = yy as usize * strip_w * 3;
                for xx in x_min..=x_max {
                    let o = row_base + xx as usize * 3;
                    if o + 2 < bgr.len() {
                        let (b8, g8, r8) = (bgr[o], bgr[o + 1], bgr[o + 2]);
                        if r8 > 230 && g8 > 230 && b8 > 230 {
                            white += 1;
                        }
                    }
                }
            }
            white >= min_white
        })
        .map(|(ys, ye, _)| (ys + ye) / 2)
        .collect()
}

/// 扫企微会话列表, 返回每个可见未读行的**角标中心 y** (窗口相对坐标, 升序 = 最上未读在前)。
/// 个微返回空 (零回归: 个微走既有 row1 路径, 老板定性此为企微差异)。
/// 判据 = is_badge_red 严格红 + 方块尺寸窗口; 数字变化免疫。
pub fn find_unread_badge_centers(cap: &crate::capture::WindowCapture, target: Target) -> Vec<i32> {
    if target != Target::WeCom {
        return Vec::new();
    }
    let w = cap.width as i32;
    let h = cap.height as i32;
    let x0 = crate::roi_detector::scaled_cur(BADGE_STRIP_X0);
    let x1 = crate::roi_detector::scaled_cur(BADGE_STRIP_X1);
    let y0 = crate::roi_detector::scaled_cur(BADGE_STRIP_Y0);
    let y1 = h - crate::roi_detector::scaled_cur(BADGE_STRIP_Y_BOTTOM_MARGIN);
    if x1 > w || y1 <= y0 {
        // 窗口太窄/太矮 (异常形态) → 不猜, 交回调用方兜底
        return Vec::new();
    }
    let strip_w = (x1 - x0) as usize;
    let strip_h = (y1 - y0) as usize;
    // 从整窗 BGR 抠出竖条 (逐行 memcpy 式拷贝)
    let mut strip = Vec::with_capacity(strip_w * strip_h * 3);
    for yy in 0..strip_h {
        let row_base = (((y0 + yy as i32) * w + x0) as usize) * 3;
        let end = (row_base + strip_w * 3).min(cap.bgr.len());
        strip.extend_from_slice(&cap.bgr[row_base..end]);
    }
    scan_badge_strip(
        &strip,
        strip_w,
        strip_h,
        crate::roi_detector::scaled_cur(BADGE_MIN_H),
        crate::roi_detector::scaled_cur(BADGE_MAX_H),
        crate::roi_detector::scaled_cur(BADGE_MIN_PIXELS),
        BADGE_MIN_WHITE,
        crate::roi_detector::scaled_cur(BADGE_MAX_SOLID_W),
    )
    .into_iter()
    .map(|rel| y0 + rel)
    .collect()
}

// ============================================================
// 12-03 企微选靶·跨线程状态 (视觉轮询 ↔ jumper)
//   core_trigger 视觉轮询每拍扫角标集合, 把「相对上一拍新出现的 y」经 note_new_badges
//   递进来; switch_to_unread_for 选靶时优先点提示里的 y (新增未读 = 真客户消息),
//   常驻角标 (云告警这类长期挂未读/免打扰红点) 天然被差掉。
//   另维护「已点未消」黑名单: note_badge_click 记下点过的角标 y, 下一拍若该角标还在
//   (±8px) 由 live_badge_blacklist 刷新过期时间, 120s 内不再选它 —— 挡住「点错→角标
//   不消→每 8s 重复触发」风暴, 也兜住冷启动 (无提示) 场景。
//   全部窗口相对物理 y, 与 find_unread_badge_centers 同坐标系; 只服务企微线。
// ============================================================

/// 新角标提示保留时长 (ms): 视觉轮询每拍入库, 周期 8s±3s → 取 15s 覆盖一个完整轮询周期
/// + fire→步骤2.5 的消费延迟。过期坐标只在「当前扫描仍有该 y 角标」时被采用 (pick 与
/// centers 求交), 失配自动落回非黑名单路径 → 延长无害, 缩短才会漏 (音频触发链等不到提示)。
const NEW_BADGE_HINT_TTL_MS: u64 = 15_000;
/// 已点角标「未消」拉黑时长 (ms): 比视觉轮询周期 (8s±3s) 大一个量级, 让云告警这类
/// 常驻红点在本轮挂机里持续被跳过; 到期自动放行 (真新未读落在同 y 也能被处理)。
const BADGE_CLICK_COOLDOWN_MS: u64 = 120_000;
/// 提示/黑名单与扫描中心的匹配容差 (px): 角标 y 逐拍抖动 (选中态/滚动半像素)。
const BADGE_MATCH_TOL: i32 = 8;

static NEW_BADGE_HINTS: std::sync::OnceLock<
    Mutex<Vec<(i32, std::time::Instant)>>,
> = std::sync::OnceLock::new();
static BADGE_CLICKS: std::sync::OnceLock<
    Mutex<Vec<(i32, std::time::Instant)>>,
> = std::sync::OnceLock::new();

fn hint_table() -> &'static Mutex<Vec<(i32, std::time::Instant)>> {
    NEW_BADGE_HINTS.get_or_init(|| Mutex::new(Vec::new()))
}
fn click_table() -> &'static Mutex<Vec<(i32, std::time::Instant)>> {
    BADGE_CLICKS.get_or_init(|| Mutex::new(Vec::new()))
}

/// 视觉轮询调用: 传入本拍与上一拍的角标中心集合, 差出「新出现的 y」记入提示表,
/// 并把 fresh 返回给调用方 —— 12-03 起 fire 判据直接用 fresh 非空 (红点集合出现新位置):
/// 数量增减会漏「常驻角标在场时新未读补位」(12-03 11:36-11:37 实锤: 云告警常驻角标在场,
/// 真客户红点挂在下面数量不再增加 → 客户被晾), fresh 语义 = 「有以前没见过的角标位置」。
/// 纯逻辑在 diff_new_badges (可单测); 这里只做落表。
pub fn note_new_badges(prev: &[i32], cur: &[i32]) -> Vec<i32> {
    let fresh = diff_new_badges(prev, cur, BADGE_MATCH_TOL);
    if !fresh.is_empty() {
        let mut t = hint_table().lock();
        let now = std::time::Instant::now();
        for y in &fresh {
            t.push((*y, now));
        }
        crate::runtime_log::info(&format!("[jumper] 新角标提示入库: {:?} (prev={:?})", fresh, prev));
    }
    fresh
}

/// 纯函数 (可单测): cur 中相对 prev 没有近邻 (±tol) 的 y = 新出现。
pub fn diff_new_badges(prev: &[i32], cur: &[i32], tol: i32) -> Vec<i32> {
    cur.iter()
        .filter(|&y| !prev.iter().any(|&p| (p - y).abs() <= tol))
        .copied()
        .collect()
}

/// 读当前有效提示 (未过期), 顺带清掉过期项。
pub fn live_new_badge_hints() -> Vec<i32> {
    let now = std::time::Instant::now();
    let mut t = hint_table().lock();
    t.retain(|(_, at)| now.duration_since(*at).as_millis() < NEW_BADGE_HINT_TTL_MS as u128);
    t.iter().map(|p| p.0).collect()
}

/// 读当前黑名单 (过期项剔除, 且只保留本轮扫描仍可见的角标 —— 角标消失=已处理, 自动出黑)。
pub fn live_badge_blacklist(centers: &[i32]) -> Vec<i32> {
    let now = std::time::Instant::now();
    let mut t = click_table().lock();
    // retain 闭包拿的是 & 引用改不了时间戳 → 重建: 保留项一律刷新为 now (持续拉黑),
    // 剔除 = 已过期 (真新未读可能落在同 y) 或角标已消失 (处理完了, 出黑)。
    let mut kept: Vec<(i32, std::time::Instant)> = Vec::with_capacity(t.len());
    for &(y, at) in t.iter() {
        let fresh = now.duration_since(at).as_millis() < BADGE_CLICK_COOLDOWN_MS as u128;
        let still = centers.iter().any(|&c| (c - y).abs() <= BADGE_MATCH_TOL);
        if fresh && still {
            kept.push((y, now));
        }
    }
    *t = kept;
    t.iter().map(|p| p.0).collect()
}

/// jumper 调用: 记下即将点击的角标 y (若下一拍它还在, 进黑名单)。
pub fn note_badge_click(badge_y: i32) {
    click_table().lock().push((badge_y, std::time::Instant::now()));
}

/// 点掉某个提示后把它消费掉 (避免同一条新未读重复点名)。
fn consume_new_badge_hint(badge_y: i32) {
    let mut t = hint_table().lock();
    t.retain(|(y, _)| (*y - badge_y).abs() > BADGE_MATCH_TOL);
}

/// 企微选靶 (12-03 定版): 扫描中心 × 新增提示 × 黑名单 → 要点的**角标 y** 与选靶理由。
///   优先级: 提示命中 (升序取最上) > 非黑名单最上角标; 其余一律 None。
///   None = 调用方**不点任何行** (A 案: 双击已跳进未读 → 直接 OCR; 绝不再点 row1)。
///   纯函数, 可单测。
pub fn pick_wecom_badge(
    centers: &[i32],
    hints: &[i32],
    blacklist: &[i32],
) -> Option<(i32, &'static str)> {
    let near = |a: i32, b: i32| (a - b).abs() <= BADGE_MATCH_TOL;
    // ① 新增角标优先 (视觉轮询点名 = 真新消息)
    if let Some(&y) = centers
        .iter()
        .filter(|&&c| hints.iter().any(|&h| near(c, h)))
        .min()
    {
        return Some((y, "新增"));
    }
    // ② 退而求其次: 最上面的非黑名单角标
    if let Some(&y) = centers
        .iter()
        .filter(|&&c| !blacklist.iter().any(|&b| near(c, b)))
        .min()
    {
        return Some((y, "最上非黑名单"));
    }
    None
}

/// row1_hash 的 ROI 几何 (提取成纯函数供测试钉判据):
/// 中心必须与点击链同几何 (switch_to_unread: x=clamp_row1_dx(...), y=scaled(ROW1_DY)) —
/// R3 (9/29): 旧裸 (135,82,60,60) 在 125%/150% 高 DPI 与动态边界 (5.9.41 只改了点击没改 hash,
/// 点击点与 hash 脱节) 下盯错区域 → "hash 重复=绕一圈"退出判据提前触发 = 其余未读漏回。
/// 边界=225 (老板 8/26 实测旧窗口形态) 且 100% DPI 时与旧值逐像素一致。
/// MERGE-20261130 阶段1c: per-target 实现 (个微/企微兜底列宽分叉 280/411),
///   与 switch_to_unread_for 的几何逐像素一致 = hash 不脱节。
pub fn row1_hash_roi_for(target: Target) -> (i32, i32, i32, i32) {
    let half = crate::roi_detector::scaled_cur(30);
    // 阶段2d: 读 target 分槽 (与 switch_to_unread_for 同几何, hash 不脱节)
    // 12-02 企微不回复根因修复: 中心 x 改调 clamp_row1_dx —— 与点击点逐像素一致
    //   (旧版探不到边界时点击走兜底-60=351 越界, hash 也盯着 351; 现在两者一起挪回 165)。
    let cx = clamp_row1_dx(
        crate::roi_detector::current_list_boundary_opt_for(target),
        crate::roi_detector::scaled_cur(target.row1_offset().0),
    );
    let cy = crate::roi_detector::scaled_cur(target.row1_offset().1);
    (cx - half, cy - half, half * 2, half * 2)
}

/// row1 区域截图 hash (对标 .NET IsRow1Repeated L310-330; 中心几何见 row1_hash_roi_for)
/// 多轮循环退出判定: 跟历史任一 hash 一样 = 双击循环回起点 = 全部未读处理完
/// MERGE-20261130 阶段2d: 旧个微包装已删 —— watcher 改调 `row1_hash_for(&cap, target)`。
/// per-target 版: 旧签名转发 Weixin 已移除, 本函数是唯一实现。
pub fn row1_hash_for(cap: &crate::capture::WindowCapture, target: Target) -> Option<String> {
    let (x, y, w, h) = row1_hash_roi_for(target);
    let iw = cap.width as i32;
    let ih = cap.height as i32;
    if x < 0 || y < 0 || x + w > iw || y + h > ih {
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
    fn row1_hash_roi_matches_legacy_at_boss_geometry() {
        // R3 (9/29): 边界=225 (老板 8/26 实测旧窗口形态) + 100% DPI → ROI 与旧裸值 (135,82,60,60)
        //   逐像素一致 (行为兼容锚点)。测试开头显式清零全局 (5.9.41 教训: 残留污染隔壁测试)。
        crate::roi_detector::set_current_dpi_scale(1.0);
        crate::roi_detector::set_current_list_boundary(225);
        assert_eq!(row1_hash_roi_for(Target::Weixin), (135, 82, 60, 60));
    }

    #[test]
    fn row1_hash_roi_scales_with_dpi_and_boundary() {
        // 125% DPI + 边界=350: 中心 = (350-75, 140) = (275,140), 半宽 37.5→38 → ROI (237,102,76,76)
        //   修复前这里恒 (135,82,60,60) = 高 DPI 盯侧栏图标带 → 提前判绕圈漏回未读。
        crate::roi_detector::set_current_dpi_scale(1.25);
        crate::roi_detector::set_current_list_boundary(350);
        let (x, y, w, h) = row1_hash_roi_for(Target::Weixin);
        assert_eq!((x, y, w, h), (237, 102, 76, 76));
        crate::roi_detector::set_current_dpi_scale(1.0);
        crate::roi_detector::set_current_list_boundary(0);
    }

    #[test]
    fn badge_roi_matches_boss_measure() {
        // 老板 8/28 01:06+ 拍板"改": (0,85,60,45) → (0,70,60,60)
        // 旧框切掉红点上半 (红点 y≈76-88), 上扩到 y=70 完整盖住。
        // MERGE-20261130 阶段1c: 值已迁到 target.rs, 这里钉个微侧不变。
        assert_eq!(Target::Weixin.badge_roi(), (0, 70, 60, 60));
    }

    // ==== MERGE-20261130 阶段1c: per-target 几何接线 ====

    #[test]
    fn weixin_runtime_geometry_unchanged() {
        // 零回归锚点: 个微运行时取值必须与既有裸常量逐像素一致
        //   (旧入口 switch_to_unread/check_no_badge/row1_hash_roi 全部转发 Target::Weixin)
        assert_eq!(Target::Weixin.msg_icon_offset(), (GREEN_CIRCLE_DX, GREEN_CIRCLE_DY));
        assert_eq!(Target::Weixin.row1_offset(), (ROW1_DX, ROW1_DY));
        assert_eq!(Target::Weixin.badge_roi(), (0, 70, 60, 60));
        assert_eq!(Target::Weixin.msg_tab_template(), "wechat_chat_tab_circle.png");
        assert_eq!(Target::Weixin.chat_list_width_fallback(), 280);
    }

    #[test]
    fn wecom_geometry_uses_b_repo_calibration() {
        // 企微 5.x 标定 (B 仓 unread_jumper.rs:29/44 + 11-30 事故修正):
        //   绿圆 dy=144 (193 会误点频道图标打开频道窗), badge (5,114,55,60),
        //   模板 wecom_msg_tab.png, 列表兜底 411 (台阶法失效帧)
        assert_eq!(Target::WeCom.msg_icon_offset(), (30, 144));
        assert_eq!(Target::WeCom.badge_roi(), (5, 114, 55, 60));
        assert_eq!(Target::WeCom.msg_tab_template(), "wecom_msg_tab.png");
        assert_eq!(Target::WeCom.chat_list_width_fallback(), 411);
    }

    #[test]
    fn row1_hash_roi_for_falls_back_per_target() {
        // 12-02 企微不回复根因修复后语义: 动态边界没探到 (=0) 时, 两线都用历史验证过的
        //   固定兜底 x = row1_offset().0 = 165 (在 299 窄列表和 411 宽列表里都落在文字区,
        //   既不越右缘点进聊天区, 也不越左缘点头像)。旧版这里企微吃 411-60=351 → 越界。
        crate::roi_detector::set_current_dpi_scale(1.0);
        crate::roi_detector::set_current_list_boundary_for(Target::Weixin, 0);
        crate::roi_detector::set_current_list_boundary_for(Target::WeCom, 0);
        assert_eq!(row1_hash_roi_for(Target::Weixin), (135, 82, 60, 60)); // 165-30
        assert_eq!(row1_hash_roi_for(Target::WeCom), (135, 82, 60, 60)); // 165-30 (不再 351 越界)
        crate::roi_detector::set_current_list_boundary_for(Target::WeCom, 0);
    }

    // ==== 12-02 企微不回复根因修复: clamp_row1_dx 单测 (点击 x 永不越出列表) ====

    #[test]
    fn clamp_row1_dx_none_uses_safe_fallback() {
        crate::roi_detector::set_current_dpi_scale(1.0);
        // 探不到边界 → 固定兜底 165 (绝不返回 351 越界值)
        assert_eq!(clamp_row1_dx(None, 165), 165);
        // 兜底 x 小于头像右缘 120 时抬到 120 (防御性, 现值 165 不触发)
        assert_eq!(clamp_row1_dx(None, 80), 120);
    }

    #[test]
    fn clamp_row1_dx_probed_narrow_list_boss_machine() {
        crate::roi_detector::set_current_dpi_scale(1.0);
        // 老板本机企微: 列表边界 299 → raw=239, 落在 [120,279] → 239 (点文字区, 不越界)
        assert_eq!(clamp_row1_dx(Some(299), 165), 239);
    }

    #[test]
    fn clamp_row1_dx_probed_wide_list() {
        crate::roi_detector::set_current_dpi_scale(1.0);
        // 11-30 宽列表机: 边界 411 → raw=351 ∈ [120,391] → 351 (宽列表里 351 本就安全)
        assert_eq!(clamp_row1_dx(Some(411), 165), 351);
    }

    #[test]
    fn clamp_row1_dx_extreme_narrow_no_panic() {
        crate::roi_detector::set_current_dpi_scale(1.0);
        // 极窄列表 b=130: max=110 < min=120 → 钳到 120, 不 panic
        assert_eq!(clamp_row1_dx(Some(130), 165), 120);
        // b=100 (比头像还窄): max=80<min=120 → 120
        assert_eq!(clamp_row1_dx(Some(100), 165), 120);
    }

    #[test]
    fn clamp_row1_dx_scales_with_dpi() {
        // 125% DPI: 边界/内缩全过 scaled_cur, 高屏不失真
        crate::roi_detector::set_current_dpi_scale(1.25);
        // b=374 → raw=374-75=299, min=150, max=374-25=349 → 299
        assert_eq!(clamp_row1_dx(Some(374), 206), 299);
        // None → fallback 206 (已 scaled) max(150)=206
        assert_eq!(clamp_row1_dx(None, 206), 206);
        crate::roi_detector::set_current_dpi_scale(1.0);
    }

    #[test]
    fn row1_hash_roi_for_tracks_boundary_when_probed() {
        // 探到动态边界时按线读各自槽 (阶段2d 双槽): 两槽都钉 360 → 两线同值 270。
        crate::roi_detector::set_current_dpi_scale(1.0);
        crate::roi_detector::set_current_list_boundary_for(Target::Weixin, 360);
        crate::roi_detector::set_current_list_boundary_for(Target::WeCom, 360);
        assert_eq!(row1_hash_roi_for(Target::Weixin), (270, 82, 60, 60));
        assert_eq!(row1_hash_roi_for(Target::WeCom), (270, 82, 60, 60));
        crate::roi_detector::set_current_list_boundary_for(Target::Weixin, 0);
        crate::roi_detector::set_current_list_boundary_for(Target::WeCom, 0);
    }

    #[test]
    fn boundary_slots_are_independent_per_target() {
        // MERGE-20261130 阶段2d 核心回归: 双端并发时两窗边界互不串台 ——
        //   个微轮读到企微残留的 411 = row1 点偏 (本测试钉死分槽语义)。
        crate::roi_detector::set_current_dpi_scale(1.0);
        crate::roi_detector::set_current_list_boundary_for(Target::Weixin, 280);
        crate::roi_detector::set_current_list_boundary_for(Target::WeCom, 411);
        assert_eq!(crate::roi_detector::current_list_boundary_opt_for(Target::Weixin), Some(280));
        assert_eq!(crate::roi_detector::current_list_boundary_opt_for(Target::WeCom), Some(411));
        // 12-02 企微不回复根因修复后: 探到边界时按 b-60 计算 (280→220, 411→351)
        assert_eq!(row1_hash_roi_for(Target::Weixin), (190, 82, 60, 60)); // 280-60-30=190
        assert_eq!(row1_hash_roi_for(Target::WeCom), (321, 82, 60, 60)); // 411-60-30=321
        // 旧入口 = Weixin 转发 (母线既有引用零改动)
        assert_eq!(crate::roi_detector::current_list_boundary_opt(), Some(280));
        crate::roi_detector::set_current_list_boundary_for(Target::Weixin, 0);
        crate::roi_detector::set_current_list_boundary_for(Target::WeCom, 0);
    }

    // ==== 12-02 企微不回复根因修复·第二轮: 逐行红角标选靶 (置顶错位 + 数字免疫) ====

    #[test]
    fn is_badge_red_accepts_real_badge_rejects_avatar_red() {
        // 真机实测角标红 (252,90,78) 必须命中
        assert!(is_badge_red(252, 90, 78), "角标红必须命中");
        // 真机实测头像红衬衫 (211,131,78): R-G=80 < 110 → 必须拒 (宽松判据当年误伤过它)
        assert!(!is_badge_red(211, 131, 78), "头像红衬衫必须拒");
        assert!(!is_badge_red(208, 120, 68), "头像红衬衫变体必须拒");
        // 橙色行业资讯图标 (240,160,40) 类: G≥140 → 拒
        assert!(!is_badge_red(240, 160, 40), "橙色图标必须拒");
        // 数字白字 (254,244,210): G≥140 → 拒 (判据只看红底, 白字不算)
        assert!(!is_badge_red(254, 244, 210), "角标白字不算红");
        // 灰底 (240,243,247) → 拒
        assert!(!is_badge_red(240, 243, 247), "列表底色不算红");
    }

    #[test]
    fn red_runs_in_strip_filters_by_height_and_count() {
        // 8px 宽条, 24 行: 行 0..17 = 16 行连续红 (高 16, 128 px) → 够格角标
        // 行 20..21 = 2 行短 run (高 2) → 高度闸拒; 行 23 单行 1px → 拒
        let mut grid = vec![false; 8 * 24];
        for y in 0..16 { for x in 0..8 { grid[y * 8 + x] = true; } }
        for y in 20..22 { for x in 0..8 { grid[y * 8 + x] = true; } }
        grid[23 * 8] = true;
        let runs = red_runs_in_strip(&grid, 8, 24, 8, 28, 40);
        assert_eq!(runs.len(), 1, "只应命中长 run");
        assert_eq!(runs[0].0, 0);
        assert_eq!(runs[0].1, 15);
        assert_eq!(runs[0].2, 128);
    }

    // 真机裁条 fixture (老板本机企微 1175x836, 竖条 x=100..128, y=50..796, BGR 行主序):
    //   wecom_strip_unread.bin = live-134013.png (crocodile tears 未读红「1」在 row2)
    //   wecom_strip_clean.bin  = live-133434.png (全列表无未读)
    //   wecom_strip_clean2.bin = p2-row1-clamped.png (全列表无未读, 另一时刻)
    // 探针实测 (unreadscan2.ps1): 正样本命中 1 块 16x16 @ (114,139); 负样本 0 命中。
    const STRIP_W: usize = 28;
    const STRIP_H: usize = 746;
    fn scan_fixture(b: &[u8]) -> Vec<i32> {
        assert_eq!(b.len(), STRIP_W * STRIP_H * 3, "fixture 尺寸不符");
        scan_badge_strip(b, STRIP_W, STRIP_H, 8, 28, 40, BADGE_MIN_WHITE, BADGE_MAX_SOLID_W)
    }

    #[test]
    fn real_pixels_wecom_strip_finds_unread_badge() {
        // 正样本: 必须命中且**只命中 1 个**角标, 中心 y 相对条顶 = 139-50 = 89 (±2 容差)
        let hits = scan_fixture(include_bytes!("../tests/fixtures/badge/wecom_strip_unread.bin"));
        assert_eq!(hits.len(), 1, "正样本应恰好命中 1 条未读, 实际 {hits:?}");
        assert!((hits[0] - 89).abs() <= 2, "角标中心 y 偏移超差: {}", hits[0]);
    }

    #[test]
    fn real_pixels_wecom_strip_clean_has_no_badge() {
        // 负样本 ×2: 全列表无未读 → 0 命中 (当年宽松判据 R-G>60 会误伤红衬衫 18px, 严格判据 0)
        assert_eq!(scan_fixture(include_bytes!("../tests/fixtures/badge/wecom_strip_clean.bin")).len(), 0);
        assert_eq!(scan_fixture(include_bytes!("../tests/fixtures/badge/wecom_strip_clean2.bin")).len(), 0);
    }

    // 12-07 免打扰实心点排除 (老板截图实锤: 免打扰群挂 10x10 实心红点无白字,
    //   数字角标红底白字 16px 宽 white≥30 — 同色同位纯颜色分不开, 靠「无白字+窄」双闸排除)。
    //   素材: 老板转的客户机截图 badge.png 量化: 实心点 10x10 white=0; 红「3」16x12 white=30;
    //   真机红「1」16x16 white=31 (wecom-probe-20261202)。
    #[test]
    fn scan_badge_strip_excludes_solid_muted_dot() {
        // 28px 宽条, 60 行: 行 20..30 造 10px 宽纯实心红块 (免打扰点, 无白字)
        //   → 双闸命中 (w=10<13 且 white=0<6) 必须排除 → 0 命中
        let mut b = vec![20u8; STRIP_W * 60 * 3]; // 灰底 BGR=(20,20,20)
        for y in 20..30 {
            for x in 10..20 {
                let o = (y * STRIP_W + x) * 3;
                b[o] = 78; b[o + 1] = 90; b[o + 2] = 252; // BGR 角标红 (252,90,78)
            }
        }
        let hits = scan_badge_strip(&b, STRIP_W, 60, 8, 28, 40, BADGE_MIN_WHITE, BADGE_MAX_SOLID_W);
        assert_eq!(hits.len(), 0, "免打扰实心点必须被排除: {hits:?}");

        // 同条行 40..56 造 16px 宽红块+白字芯 (数字角标形态) → 必须保留
        for y in 40..56 {
            for x in 5..21 {
                let o = (y * STRIP_W + x) * 3;
                b[o] = 78; b[o + 1] = 90; b[o + 2] = 252;
            }
        }
        // 白字芯: 中心 6x6 全白 (模拟数字区域, white=36 ≥ 6)
        for y in 45..51 {
            for x in 10..16 {
                let o = (y * STRIP_W + x) * 3;
                b[o] = 240; b[o + 1] = 240; b[o + 2] = 240;
            }
        }
        let hits2 = scan_badge_strip(&b, STRIP_W, 60, 8, 28, 40, BADGE_MIN_WHITE, BADGE_MAX_SOLID_W);
        assert_eq!(hits2.len(), 1, "数字角标形态必须保留: {hits2:?}");
        assert!((hits2[0] - 47).abs() <= 1, "角标中心 y 应为 (40+55)/2≈47: {}", hits2[0]);

        // 窄块但有白字 (宽 10 white 多) → 保留 (AND 闸: 单条不像就不排除)
        let mut b2 = vec![20u8; STRIP_W * 30 * 3];
        for y in 8..18 {
            for x in 10..20 {
                let o = (y * STRIP_W + x) * 3;
                b2[o] = 78; b2[o + 1] = 90; b2[o + 2] = 252;
            }
        }
        for y in 11..15 {
            for x in 12..18 {
                let o = (y * STRIP_W + x) * 3;
                b2[o] = 240; b2[o + 1] = 240; b2[o + 2] = 240;
            }
        }
        let hits3 = scan_badge_strip(&b2, STRIP_W, 30, 8, 28, 40, BADGE_MIN_WHITE, BADGE_MAX_SOLID_W);
        assert_eq!(hits3.len(), 1, "窄块但有白字芯必须保留 (防误杀): {hits3:?}");
    }

    #[test]
    fn find_unread_badge_centers_weixin_returns_empty() {
        // 零回归闸: 个微绝不走新扫描 (老板定性: 置顶错位是企微与个微的差异)
        let cap = crate::capture::WindowCapture {
            width: 900,
            height: 700,
            bgr: vec![0u8; 900 * 700 * 3],
            gray: vec![0u8; 900 * 700],
        };
        assert!(find_unread_badge_centers(&cap, Target::Weixin).is_empty());
    }

    #[test]
    fn badge_to_row_dy_matches_boss_machine_measure() {
        // 老板 C19 纪律: 角标中心→行中心偏移 16 是实测定数 (badge y=139, row2 带 132..178 中心 155)
        assert_eq!(BADGE_TO_ROW_DY, 16);
    }

    #[test]
    fn diff_new_badges_filters_persistent() {
        // 12-03 点错行根治核心: 常驻角标 (云告警 y=139) 在上一拍就有 → 不算新增;
        // 新未读 (y=215) 本拍才出现 → 点名。±8px 容差吸收逐拍抖动。
        assert_eq!(diff_new_badges(&[139], &[139, 215], 8), vec![215]);
        // 抖动 6px 视为同一角标 (不是新增)
        assert_eq!(diff_new_badges(&[139], &[145, 215], 8), vec![215]);
        // 冷启动 prev 空 → 全部算新增 (调用方此时靠黑名单兜底)
        assert_eq!(diff_new_badges(&[], &[139, 215], 8), vec![139, 215]);
        // 全常驻 → 无新增
        assert!(diff_new_badges(&[139, 215], &[139, 215], 8).is_empty());
    }

    #[test]
    fn pick_wecom_badge_prefers_hint_then_skips_blacklist() {
        // 云告警场景 (12-03 11:36 实锤): 列表里 139=常驻云告警角标, 215=真客户新未读
        // ① 有新增提示 215 → 必须点 215, 哪怕 139 更靠上
        assert_eq!(pick_wecom_badge(&[139, 215], &[215], &[]), Some((215, "新增")));
        // ② 冷启动无提示, 139 已被拉黑 → 点 215 (最上非黑名单)
        assert_eq!(pick_wecom_badge(&[139, 215], &[], &[139]), Some((215, "最上非黑名单")));
        // ③ 无提示且全部被拉黑 → None (调用方不点 row1, 本轮按无未读处理)
        assert_eq!(pick_wecom_badge(&[139], &[], &[139]), None);
        // ④ 多个新增取最上面那个 (逐轮从上往下排干)
        assert_eq!(pick_wecom_badge(&[215, 291], &[215, 291], &[]), Some((215, "新增")));
        // ⑤ 提示与中心 ±8px 内视为命中同一角标
        assert_eq!(pick_wecom_badge(&[215], &[220], &[]), Some((215, "新增")));
        // ⑥ 空扫描 → None (A 案 12-03: 双击已跳进未读, 调用方不点任何行直接 OCR;
        //    旧 row1 兜底已废除 —— row1 在企微 = 置顶云告警代名词)
        assert_eq!(pick_wecom_badge(&[], &[215], &[]), None);
    }

    // ==== 角标判据 · 真机像素回归 (老板 9/11 钉死: 只判"干净绿圆能否匹配") ====
    // fixture = 老板机 9/11 08:14 现场真实窗口截图 (PrintWindow 存档, 与本文件 ROI 同几何):
    //   roi_clean.bin = debug_badge_full_1.png 的 BADGE_ROI(0,70,60,60) 灰度 → 干净, 无角标
    //   roi_badge.bin = debug_badge_full_0.png 的同 ROI 灰度             → 角标 "1" 在场
    //   tpl_gray_24x24.bin = data/templates/wechat_chat_tab_circle.png 的灰度 (24x24)
    // 灰度 → 三通道取同值送入生产同款 color_ccoeff_normed, 等价于灰度 CCOEFF_NORMED。
    // ⚠ 教训: 敏感度类断言必须用真机像素。v5.39.2 那批"角标外观比对"单测用的是合成
    //   色块, 全绿通过, 但真机几何下数字只占 9/672 px → 闸永远判"未变"。
    const FIXTURE_TPL: &[u8] = include_bytes!("../tests/fixtures/badge/tpl_gray_24x24.bin");
    fn gray_to_rgb(gray: &[u8], w: u32, h: u32) -> image::RgbImage {
        let mut buf = Vec::with_capacity(gray.len() * 3);
        for v in gray {
            buf.push(*v);
            buf.push(*v);
            buf.push(*v);
        }
        image::RgbImage::from_raw(w, h, buf).expect("fixture 尺寸不符")
    }
    fn best_score_of(roi_gray: &[u8]) -> f32 {
        let roi = gray_to_rgb(roi_gray, 60, 60);
        let tpl = gray_to_rgb(FIXTURE_TPL, 24, 24);
        let (best, _, _) = crate::taskbar_actuator::color_ccoeff_normed_full(&roi, &tpl);
        best
    }

    #[test]
    fn real_pixels_clean_circle_matches() {
        // 真机实测 0.9998: 没有角标时, 无角标绿圆模板必须完美命中 → 判"无角标" (不点 row1)
        let s = best_score_of(include_bytes!("../tests/fixtures/badge/roi_clean.bin"));
        assert!(
            s >= BADGE_MATCH_THRESHOLD,
            "干净绿圆应匹配上 (真机 0.9998), 实测 {:.4} < 阈值 {:.2}",
            s,
            BADGE_MATCH_THRESHOLD
        );
    }

    #[test]
    fn real_pixels_badge_state_misses() {
        // 真机实测 0.6661: 角标盖住绿圆右上角 → 模板匹配不上 → 判"有角标" (点 row1)
        let s = best_score_of(include_bytes!("../tests/fixtures/badge/roi_badge.bin"));
        assert!(
            s < BADGE_MATCH_THRESHOLD,
            "角标在场应匹配不上 (真机 0.6661), 实测 {:.4} ≥ 阈值 {:.2}",
            s,
            BADGE_MATCH_THRESHOLD
        );
    }

    #[test]
    fn real_pixels_threshold_has_margin_on_both_sides() {
        // 阈值必须同时远离两种真机状态的分数 (否则现场瞬态会翻判)
        let clean = best_score_of(include_bytes!("../tests/fixtures/badge/roi_clean.bin"));
        let badge = best_score_of(include_bytes!("../tests/fixtures/badge/roi_badge.bin"));
        assert!(clean - BADGE_MATCH_THRESHOLD > 0.05, "干净侧余量不足: {}", clean);
        assert!(BADGE_MATCH_THRESHOLD - badge > 0.05, "角标侧余量不足: {}", badge);
    }

    // ==== v5.8.0 双判据 (彩色 + 灰度取最大) 生产路径回归 ====
    /// 走生产同款灰度分支: 灰度 ROI/模板 → 三通道复制 → color_ccoeff_normed
    fn gray_branch_score(roi_gray: &[u8], tpl_gray: &[u8], tw: u32, th: u32) -> f32 {
        let roi = gray_to_rgb(roi_gray, 60, 60);
        let tpl = gray_to_rgb(tpl_gray, tw, th);
        crate::taskbar_actuator::color_ccoeff_normed_full(&roi, &tpl).0
    }

    #[test]
    fn gray_branch_keeps_both_real_states_separated() {
        // 生产灰度分支必须保持真机两侧分离: 干净 ≥0.9 (不误点 row1) / 有角标 <0.9 (不漏未读)
        let clean = gray_branch_score(include_bytes!("../tests/fixtures/badge/roi_clean.bin"), FIXTURE_TPL, 24, 24);
        let badge = gray_branch_score(include_bytes!("../tests/fixtures/badge/roi_badge.bin"), FIXTURE_TPL, 24, 24);
        assert!(clean >= BADGE_MATCH_THRESHOLD, "灰度分支干净侧应命中: {:.4}", clean);
        assert!(badge < BADGE_MATCH_THRESHOLD, "灰度分支角标侧应不命中: {:.4}", badge);
    }

    #[test]
    fn regression_0912_color_collapse_is_rescued_by_gray() {
        // 复现 9/12 09:04 事故: 侧栏底色 ~190 (半透明侧栏随窗口后方内容变暗), 绿圆仍是模板绿 (0,195,117)。
        // 真机日志: 彩色 CCOEFF_NORMED 塌到 0.3363 → 误判"有角标" → 每轮点 row1 乱跳。
        // 这里用真机 fixture 的**真实图标几何**构造该颜色态, 断言:
        //   彩色域塌陷 (<0.6, 与真机 0.3363 同量级) 而 max(彩色,灰度) 仍 ≥0.9 → 修法救得回。
        let roi_gray = include_bytes!("../tests/fixtures/badge/roi_clean.bin");
        assert_eq!(roi_gray.len(), 60 * 60);

        // 用真机灰度的图标几何上色: 暗处 = 图标 → 模板绿; 其余 = 侧栏 190
        let mut buf = Vec::with_capacity(60 * 60 * 3);
        for v in roi_gray.iter() {
            if *v < 175 {
                buf.extend_from_slice(&[0u8, 195, 117]); // 模板绿
            } else {
                buf.extend_from_slice(&[190u8, 190, 190]); // 当场侧栏底色
            }
        }
        let roi_color = image::RgbImage::from_raw(60, 60, buf).unwrap();
        let tpl_color = image::open(tpl_path("wechat_chat_tab_circle.png"))
            .map(|t| t.to_rgb8())
            .unwrap_or_else(|_| gray_to_rgb(FIXTURE_TPL, 24, 24));

        let color = crate::taskbar_actuator::color_ccoeff_normed_full(&roi_color, &tpl_color).0;
        let gray = gray_branch_score(roi_gray, FIXTURE_TPL, 24, 24);
        let prod = color.max(gray);

        assert!(color < 0.6, "该颜色态下彩色域应塌陷 (真机 0.3363), 实测 {:.4}", color);
        assert!(
            prod >= BADGE_MATCH_THRESHOLD,
            "双判据应救回干净帧 (彩色 {:.4} / 灰度 {:.4} / 取 {:.4})",
            color, gray, prod
        );
    }
}
