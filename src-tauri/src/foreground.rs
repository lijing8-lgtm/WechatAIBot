// foreground.rs - v0.3.5 零注入激活链 (老板 2026-12-01 C24 拍板 A 全套零鼠标注入 + 追加令:
//   「可以藏到其他软件后面, 但是不要最小化」)
//
// 历史脉络 (别走回头路):
//   v5.2.4: SwitchToThisWindow + 旧置顶接口 + Alt trick 组合 (不走任务栏 click)
//   v5.4.4: 旧 activate_wechat_window 删除 —— 反复激活 + minimize/restore trick 叠加导致
//           微信渲染线程挂死 (老板实测)。三件套根因: ①旧强制还原常量 强制全窗重绘循环
//           ②每轮回复无节流反复激活 ③旧置顶接口/旧置顶接口 跨进程**同步**消息
//           直插微信 UI 线程。
//   12-01:  任务栏点击路径反被企微风控确证为触发源 (19:01:39 注入鼠标点任务栏 → 弹
//           「设备环境异常」) —— 窗口 API 激活机制上不带注入签名 (WM_ACTIVATE 不含来源
//           身份, 用户点击任务栏/Alt-Tab/输入法弹窗走同一批消息), 是唯一出路。
//
// v0.3.5 温和激活阶梯 (单次尝试、绝不重试风暴):
//   1) null / IsHungAppWindow → 直接拒绝 (窗口线程挂起时碰它只会雪上加霜)
//   2) 已前台 → Ok (零开销)
//   3) 最小化 → **拒绝且不还原** (老板 12-01 令: 藏到其他软件后面可以, 不要最小化;
//      旧强制还原常量 正是老卡死三件套之一, 自动还原还会跟用户抢窗口状态)
//   4) 不可见 (托盘) → 同上拒绝 (托盘态由 taskbar_actuator 托盘提醒机制负责)
//   5) 全局激活冷却 (10s) → 冷却中拒绝 (防频率特征: 后台进程定时拽窗口前台)
//   6) SwitchToThisWindow (异步, 不产生跨进程同步消息) → 验证
//   7) Alt trick + SetForegroundWindow (15s 冷却, 既有闸) → 验证 → Ok/Err
//   删除: 旧置顶接口 + 旧置顶接口(HWND_TOP) —— 跨进程同步消息直插 UI 线程,
//         是 v5.4.4 挂死三件套之一, 而 SwitchToThisWindow 成功时它们本就多余。
//   PostMessage/UIA 操作本就不需要前台; 激活只服务打字 (TSF IME / Ctrl+V 需要键盘焦点),
//   失败即降级跳过本轮, 宁可不回不硬钢。

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, VK_MENU, KEYEVENTF_KEYUP};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsHungAppWindow, IsIconic, IsWindowVisible, SetForegroundWindow,
    SwitchToThisWindow,
};

/// 激活失败原因 (调用方按类分流: 最小化/托盘 → 提醒用户; 其他 → 跳过本轮)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FgFail {
    /// hwnd 为空
    Null,
    /// 目标窗口线程挂起 (IsHungAppWindow) — 绝不碰
    Hung,
    /// 窗口最小化 — 老板令: 不自动还原, 提醒用户
    Minimized,
    /// 窗口不可见 (收进托盘) — 提醒用户点开
    Hidden,
    /// 全局激活冷却中 (防频率特征)
    Cooldown,
    /// 两段激活尝试都没把窗口带到前台
    NoFocus,
}

impl FgFail {
    /// 人话 (客户可见文案口径: 中文、不出现内部代号, C8)
    pub fn message(self, label: &str) -> String {
        match self {
            FgFail::Null => format!("{}窗口句柄已失效", label),
            FgFail::Hung => format!("{}窗口正在卡死 (无响应), 本轮暂停操作等它恢复", label),
            FgFail::Minimized => format!(
                "{}窗口被最小化了 — 请把它点开。可以放在其他软件后面挡住, 但请不要最小化或收进托盘",
                label
            ),
            FgFail::Hidden => format!(
                "{}窗口被收进托盘了 — 请点开{}窗口 (别点 × 收进托盘), 之后会自动继续回复",
                label, label
            ),
            FgFail::Cooldown => format!("{}窗口激活冷却中, 本轮跳过 (防频繁操作)", label),
            FgFail::NoFocus => format!("{}窗口无法激活到前台, 本轮跳过 (宁可暂停也不乱操作)", label),
        }
    }
}

/// 激活冷却 (秒): 两轮激活尝试的最小间隔 —— 防止"后台进程定时拽窗口前台"的频率特征。
/// Alt trick 另有 15s 独立闸 (更凶的动作更严格)。
pub const ACTIVATION_COOLDOWN_SECS: u64 = 10;

/// Alt trick 强抢前台的最小间隔 (秒) —— 企微仓 19ffd58「两轮实机验收」定的值。
/// Alt trick = 真实 Alt 按键, 连续发会被企微/微信判为远程操控特征。
pub const ALT_TRICK_COOLDOWN_SECS: u64 = 15;

/// 全局激活冷却闸 (纯逻辑, 便于单测)。
/// 返回 true = 允许本次激活 (并顺带把冷却起点推到 now);
/// 返回 false = 距上次激活不足 ACTIVATION_COOLDOWN_SECS, 本次跳过。
pub fn activation_cooldown_allows_at(now_secs: u64, last_secs: &mut u64) -> bool {
    if now_secs.saturating_sub(*last_secs) < ACTIVATION_COOLDOWN_SECS {
        return false;
    }
    *last_secs = now_secs;
    true
}

/// Alt trick 冷却闸 (纯逻辑, 便于单测)。
pub fn alt_trick_cooldown_allows_at(now_secs: u64, last_secs: &mut u64) -> bool {
    if now_secs.saturating_sub(*last_secs) < ALT_TRICK_COOLDOWN_SECS {
        return false;
    }
    *last_secs = now_secs;
    true
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 按窗口记录的冷却表 (纯逻辑, 便于单测)。
/// 双端并发时个微/企微各有自己的冷却记录: A 端刚激活完 2 秒后 B 端来消息必须能正常切换
/// (旧版全局单时间戳让两端互撞 10s 冷却 → 漏回); 但 **A→B→A 交替时 A 自己的 10s 冷却
/// 仍必须生效** (12-04 盘查 P0-3 修复: 旧版单槽只记"最后一个 hwnd", 换 hwnd 即放行 →
/// 双线交替时任何一条线的激活/Alt-trick 冷却永不触发, 恰是 12-01 企微「设备环境异常」
/// 风控事故要防的"后台进程定时拽窗口前台"频率特征)。
pub fn cooldown_allows_for_table(
    table: &mut std::collections::HashMap<usize, u64>,
    hwnd: usize,
    now: u64,
    window_secs: u64,
) -> bool {
    match table.get(&hwnd) {
        // 同窗冷却窗内 → 拒绝, 且**不推进**时间戳 (否则永远解不开)
        Some(&last) if now.saturating_sub(last) < window_secs => false,
        _ => {
            table.insert(hwnd, now);
            true
        }
    }
}

/// 激活冷却闸 (调用点用, 按 hwnd 分表)。
fn activation_cooldown_allows_for(hwnd: HWND) -> bool {
    static TABLE: once_cell::sync::Lazy<parking_lot::Mutex<std::collections::HashMap<usize, u64>>> =
        once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
    let mut table = TABLE.lock();
    cooldown_allows_for_table(&mut table, hwnd.0 as usize, now_secs(), ACTIVATION_COOLDOWN_SECS)
}

/// Alt trick 冷却闸 (调用点用, 按 hwnd 分表)。
fn alt_trick_cooldown_allows_for(hwnd: HWND) -> bool {
    static TABLE: once_cell::sync::Lazy<parking_lot::Mutex<std::collections::HashMap<usize, u64>>> =
        once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(std::collections::HashMap::new()));
    let mut table = TABLE.lock();
    cooldown_allows_for_table(&mut table, hwnd.0 as usize, now_secs(), ALT_TRICK_COOLDOWN_SECS)
}

/// 只读状态预检 (阶段一-6 延迟激活): **不激活、不还原、不动焦点**。
/// 轮首只判窗口是否挂起 / 最小化 / 收托盘; 藏在其他软件后面是允许的, 继续后台静默处理。
/// 真正发送前一刻才由 taskbar_actuator::prepare_wechat_foreground 温和激活。
pub fn readonly_precheck(hwnd: HWND) -> Result<(), FgFail> {
    if hwnd.0.is_null() {
        return Err(FgFail::Null);
    }
    unsafe {
        if IsHungAppWindow(hwnd).as_bool() {
            return Err(FgFail::Hung);
        }
        if IsIconic(hwnd).as_bool() {
            return Err(FgFail::Minimized);
        }
        if !IsWindowVisible(hwnd).as_bool() {
            return Err(FgFail::Hidden);
        }
    }
    Ok(())
}

/// 温和激活阶梯 (v0.3.5): 单次尝试, 失败带原因返回, 调用方自行降级。
pub fn ensure_in_foreground_detailed(hwnd: HWND) -> Result<(), FgFail> {
    if hwnd.0.is_null() {
        return Err(FgFail::Null);
    }
    unsafe {
        // 1) 目标线程挂起 → 绝不碰 (老 旧置顶接口 同步消息打挂死窗口 = 卡死放大器)
        if IsHungAppWindow(hwnd).as_bool() {
            crate::runtime_log::warn("[fg] IsHungAppWindow=true, 目标窗口线程挂起, 本轮不激活");
            return Err(FgFail::Hung);
        }

        // 2) 已在前台 → skip
        if GetForegroundWindow() == hwnd {
            return Ok(());
        }

        // 3) 最小化 → 拒绝且不还原 (老板 12-01 令; 旧强制还原常量 是 v5.4.4 挂死三件套之一)
        if IsIconic(hwnd).as_bool() {
            crate::runtime_log::warn("[fg] 窗口最小化: 不自动还原 (老板令), 本轮跳过并提醒用户");
            return Err(FgFail::Minimized);
        }

        // 4) 不可见 (托盘) → 同上
        if !IsWindowVisible(hwnd).as_bool() {
            crate::runtime_log::warn("[fg] 窗口不可见 (托盘态), 本轮跳过并提醒用户");
            return Err(FgFail::Hidden);
        }

        // 5) 按 hwnd 的激活冷却 → 防频率特征, 但双端切换互不阻塞
        if !activation_cooldown_allows_for(hwnd) {
            crate::runtime_log::warn(&format!("[fg] 本窗口激活冷却中 ({}s 内), 本轮跳过", ACTIVATION_COOLDOWN_SECS));
            return Err(FgFail::Cooldown);
        }

        // 6) SwitchToThisWindow (异步激活, 不产生跨进程同步消息, 不碰重绘)
        crate::runtime_log::info("[fg] 步骤6: SwitchToThisWindow");
        SwitchToThisWindow(hwnd, true);
        std::thread::sleep(std::time::Duration::from_millis(200));
        if GetForegroundWindow() == hwnd {
            crate::runtime_log::info("[fg] 步骤6 OK: 已前台");
            return Ok(());
        }

        // 7) Alt trick + SetForegroundWindow (15s 冷却闸, 企微仓 19ffd58 原值)
        if !alt_trick_cooldown_allows_for(hwnd) {
            crate::runtime_log::warn("[fg] 步骤7: 本窗口 Alt trick 15s 冷却中, 放弃本轮激活");
            return Err(FgFail::Cooldown);
        }
        crate::runtime_log::warn("[fg] 步骤7: SwitchToThisWindow 没成功, 试 Alt trick + SetForegroundWindow");
        keybd_event(VK_MENU.0 as u8, 0, Default::default(), 0);
        let _ = SetForegroundWindow(hwnd);
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        // Alt trick 是真实键盘事件, 会刷新 GetLastInputInfo —— 不登记会被键鼠闸当成"真人在动"
        crate::input::mark_bot_input_activity();
        std::thread::sleep(std::time::Duration::from_millis(250));

        if GetForegroundWindow() == hwnd {
            crate::runtime_log::info("[fg] 步骤7 OK: Alt trick 成功");
            Ok(())
        } else {
            crate::runtime_log::warn("[fg] 步骤7 FAIL: Alt trick 也失败, 本轮降级跳过 (绝不重试风暴)");
            Err(FgFail::NoFocus)
        }
    }
}

/// 激活微信窗口到前台 (布尔口径, 兼容既有调用方 lib.rs/probe_foreground)。
/// v0.3.5: 内部已换温和阶梯 —— 最小化/托盘/挂起/冷却全部返回 false (不再自动 旧强制还原常量)。
pub fn ensure_in_foreground(hwnd: HWND) -> bool {
    ensure_in_foreground_detailed(hwnd).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_hwnd_returns_false() {
        let hwnd = HWND(std::ptr::null_mut());
        assert!(!ensure_in_foreground(hwnd));
    }

    /// MERGE-20261130 回归闸: 15s 内第二次 Alt trick 必须被拒。
    /// 这道闸在合并时丢失 → 企微每轮无脑 Alt trick 强抢前台 → 客户端异常下线。
    #[test]
    fn alt_trick_cooldown_blocks_second_call_within_window() {
        let mut last = 0u64;
        // 首次: 放行
        assert!(alt_trick_cooldown_allows_at(1000, &mut last));
        assert_eq!(last, 1000);
        // 15s 内: 拒绝 (999+15=1014 之前都拒)
        assert!(!alt_trick_cooldown_allows_at(1001, &mut last));
        assert!(!alt_trick_cooldown_allows_at(1009, &mut last));
        assert!(!alt_trick_cooldown_allows_at(1014, &mut last));
        // 被拒时冷却起点**不能**被推进 (否则永远解不开)
        assert_eq!(last, 1000);
        // 满 15s: 放行
        assert!(alt_trick_cooldown_allows_at(1015, &mut last));
        assert_eq!(last, 1015);
    }

    #[test]
    fn alt_trick_cooldown_allows_first_call_on_fresh_state() {
        let mut last = 0u64;
        assert!(alt_trick_cooldown_allows_at(100, &mut last));
        assert_eq!(last, 100);
    }

    /// v0.3.5: 全局激活冷却闸 (10s) —— 防"后台进程定时拽窗口前台"频率特征。
    #[test]
    fn activation_cooldown_blocks_rapid_succession() {
        let mut last = 0u64;
        assert!(activation_cooldown_allows_at(1000, &mut last));
        assert_eq!(last, 1000);
        assert!(!activation_cooldown_allows_at(1005, &mut last));
        assert!(!activation_cooldown_allows_at(1009, &mut last));
        assert_eq!(last, 1000, "被拒时冷却起点不能被推进");
        assert!(activation_cooldown_allows_at(1010, &mut last));
        assert_eq!(last, 1010);
    }

    /// v0.3.5: 失败原因的人话文案 (客户可见, C8: 中文、无内部代号)。
    #[test]
    fn fg_fail_messages_are_customer_friendly() {
        for (f, must_contain) in [
            (FgFail::Minimized, "最小化"),
            (FgFail::Hidden, "托盘"),
            (FgFail::Hung, "卡死"),
            (FgFail::Cooldown, "冷却"),
            (FgFail::NoFocus, "跳过"),
            (FgFail::Null, "失效"),
        ] {
            let m = f.message("微信");
            assert!(m.contains(must_contain), "FgFail::{:?} 文案缺 '{}': {}", f, must_contain, m);
        }
    }


    /// 双端并发不互杀: A 端激活后 2 秒切到 B 端必须放行 (各窗独立冷却记录)。
    /// 12-04 P0-3 修复后语义: 表按 hwnd 分记, 换窗放行 ≠ 换窗清账。
    #[test]
    fn different_hwnd_activation_switch_is_allowed() {
        let mut table = std::collections::HashMap::new();
        assert!(cooldown_allows_for_table(&mut table, 0x1111, 1000, ACTIVATION_COOLDOWN_SECS));
        assert_eq!(table.get(&0x1111), Some(&1000));
        assert!(cooldown_allows_for_table(&mut table, 0x2222, 1002, ACTIVATION_COOLDOWN_SECS));
        assert_eq!(table.get(&0x2222), Some(&1002));
        assert_eq!(table.get(&0x1111), Some(&1000), "B 端激活不得抹掉 A 端冷却记录");
    }

    /// 同一个端 10 秒内连续激活必须被拦; 被拒时不能推进时间戳。
    #[test]
    fn same_hwnd_rapid_activation_is_blocked() {
        let mut table = std::collections::HashMap::new();
        assert!(cooldown_allows_for_table(&mut table, 0x1111, 1000, ACTIVATION_COOLDOWN_SECS));
        assert!(!cooldown_allows_for_table(&mut table, 0x1111, 1002, ACTIVATION_COOLDOWN_SECS));
        assert!(!cooldown_allows_for_table(&mut table, 0x1111, 1009, ACTIVATION_COOLDOWN_SECS));
        assert_eq!(table.get(&0x1111), Some(&1000), "被拒时冷却起点不能推进");
        assert!(cooldown_allows_for_table(&mut table, 0x1111, 1010, ACTIVATION_COOLDOWN_SECS));
    }

    /// 12-04 盘查 P0-3 回归闸 (老板令): A→B→A 双线交替时, A 自己的 10s 冷却
    /// 仍必须生效 —— 旧单槽实现换 hwnd 即放行, 交替场景下两条线都永远冷却不了,
    /// 等于后台进程每轮定时拽窗口前台 (12-01 企微风控事故的频率特征)。
    #[test]
    fn alternating_hwnd_each_window_keeps_own_cooldown() {
        let mut table = std::collections::HashMap::new();
        assert!(cooldown_allows_for_table(&mut table, 0x1111, 1000, ACTIVATION_COOLDOWN_SECS));
        assert!(cooldown_allows_for_table(&mut table, 0x2222, 1002, ACTIVATION_COOLDOWN_SECS));
        // 回到 A: 距 A 上次仅 2s → 必须拒 (旧版在此放行 = bug)
        assert!(!cooldown_allows_for_table(&mut table, 0x1111, 1004, ACTIVATION_COOLDOWN_SECS));
        // B 同理: 距 B 上次 4s → 拒
        assert!(!cooldown_allows_for_table(&mut table, 0x2222, 1006, ACTIVATION_COOLDOWN_SECS));
        // 各满 10s 后放行
        assert!(cooldown_allows_for_table(&mut table, 0x1111, 1010, ACTIVATION_COOLDOWN_SECS));
        assert!(cooldown_allows_for_table(&mut table, 0x2222, 1012, ACTIVATION_COOLDOWN_SECS));
    }
}
