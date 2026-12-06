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
    GetForegroundWindow, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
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
    /// 恢复激活限流中 (被外部抢焦点后的抢回次数/间隔用尽)
    RecoverLimited,
    /// 12-06 老板令: 另一条线正在回复中, 100% 串行 → 本轮绝不抢它前台
    CrossLine,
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
            FgFail::RecoverLimited => format!(
                "{}窗口反复被切走, 已达抢回上限, 本轮先跳过 (稍后会自动重试这条消息)",
                label
            ),
            FgFail::CrossLine => format!(
                "另一边的消息还在回复中, 按顺序排队, 轮到{}时再继续 (不抢前台)",
                label
            ),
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

// ===== 12-06 老板令: 前台被外部抢走后的「排队等待 + 限流恢复激活」 =====
// 事故形态 (老板 12-06 报): 企微还没回复成功, 就被个微来信息切走了。
//   根因链: 企微轮激活企微 → OCR → LLM 思考 (数秒~数十秒) → 发送; 期间个微来消息,
//   个微侧改造过的音频触发会在 **1 秒内自己把个微窗口激活到前台** (外部行为, 本进程拦不住)。
//   企微发送链三处一律 fail-closed 立即失败 (发送前前台预检 / send_paste / send_enter),
//   企微这条消息直接漏回; 且想抢回前台会被按 hwnd 的 10s 激活冷却拒掉 (企微刚激活过)。
//   新机制: ① 先**只读排队等待** (不动任何窗口) 等前台自己回到本线;
//           ② 超时再做**限流恢复激活** (豁免 10s 冷却, 但有自己的最小间隔 + 窗口次数上限);
//           ③ 仍失败才保留原 fail-closed 语义 (宁可不发, 绝不把按键灌进别的程序)。

/// 排队等待前台回到本线窗口的上限 (毫秒)。
pub const FG_QUEUE_WAIT_MS: u64 = 6000;
/// 排队等待轮询间隔 (毫秒) —— 只读 GetForegroundWindow, 不产生任何窗口消息/激活。
const FG_QUEUE_POLL_MS: u64 = 120;
/// 恢复激活最小间隔 (秒) —— 防"我们抢回 ↔ 外部再抢"来回拉锯成频率特征 (12-01 风控教训)。
pub const RECOVER_MIN_GAP_SECS: u64 = 4;
/// 恢复激活窗口内次数上限 —— 超限即放弃本轮, 宁可漏一条也不与外部高频抢焦点。
pub const RECOVER_MAX_PER_WINDOW: u32 = 4;
/// 恢复激活计数窗口 (秒)。
pub const RECOVER_WINDOW_SECS: u64 = 60;

/// 恢复激活限流 (纯逻辑, 可单测): 窗口内次数上限 + 最小间隔双闸。
/// 通过则登记本次时间戳; 被拒不登记 (否则永远解不开, 与既有冷却闸同口径)。
pub fn recover_allows_at(history: &mut std::collections::VecDeque<u64>, now: u64) -> bool {
    while let Some(&front) = history.front() {
        if now.saturating_sub(front) >= RECOVER_WINDOW_SECS {
            history.pop_front();
        } else {
            break;
        }
    }
    if history.len() as u32 >= RECOVER_MAX_PER_WINDOW {
        return false;
    }
    if let Some(&last) = history.back() {
        if now.saturating_sub(last) < RECOVER_MIN_GAP_SECS {
            return false;
        }
    }
    history.push_back(now);
    true
}

/// 恢复激活限流闸 (调用点用, 全局一份 —— 跨线共用, 拉锯是全局行为)。
fn recover_allows() -> bool {
    static HIST: once_cell::sync::Lazy<parking_lot::Mutex<std::collections::VecDeque<u64>>> =
        once_cell::sync::Lazy::new(|| parking_lot::Mutex::new(std::collections::VecDeque::new()));
    let mut hist = HIST.lock();
    recover_allows_at(&mut hist, now_secs())
}

/// 12-06 老板令: 恢复激活成功标志 —— 供发送链「重新聚焦输入框」消费。
///   窗口被抢走再抢回来后, 键盘焦点可能已经不在输入框里 (窗口回来了 ≠ 光标还在输入框),
///   直接 Ctrl+V/Enter 会落空 → 这条回复还是发不出去。发送链在注入前/回车前读一次本标志,
///   为真就重新 SetFocus 输入框。
static RECOVERED_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 读一次并清零 (一轮发送里最多触发一次重聚焦, 避免反复点输入框)。
pub fn take_recovered() -> bool {
    RECOVERED_FLAG.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// 标记「前台刚被抢走过、现已回到本线」—— 发送链据此重新聚焦输入框。
///   两种情形都要标: ① 恢复激活抢回成功; ② 排队等待期间前台自己回来了 (外部激活结束)。
pub fn mark_recovered() {
    RECOVERED_FLAG.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// 排队等待前台回到 hwnd (只读轮询, **不动任何窗口**)。
/// 返回 true = 前台已回到 hwnd; false = 超时仍是别的窗口。
pub fn wait_for_foreground(hwnd: HWND, max_ms: u64) -> bool {
    // 无效句柄 (窗口已销毁 / 单测里的假 hwnd) 一律不等 —— 等也等不回来, 白拖时间。
    if hwnd.0.is_null() || !unsafe { IsWindow(hwnd) }.as_bool() {
        return false;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(max_ms);
    loop {
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_invalid() && fg == hwnd {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(FG_QUEUE_POLL_MS));
    }
}

/// 12-06 老板令: **100% 串行硬闸** —— 有轮次正在进行 (PROCESS_LOCK 被持有) 且本轮归属线
/// ≠ 目标窗口所属线 → 拒绝激活。防任何锁外线程在 A 线回复未完成时把 B 线窗口拽到前台截图/操作。
/// 空闲时 (无轮) 一律放行, 窗口 pid 认不出归属也放行 (保守, 不误伤正常路径)。
pub fn cross_line_blocked(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    // 只有「钉线有效的轮内」才存在"另一条线还没回完"这回事。
    //   轮末是「先清归属钉 → 再放锁」, 清钉后锁仍被本轮持有 —— 这时绝不能把默认归属
    //   (个微) 当成"另一条线"去拦本线尾部的激活 (老板 12-06 追问出来的边界)。
    if !crate::target::round_pinned() {
        return false;
    }
    if !crate::main_loop::PROCESS_LOCK.is_locked() {
        return false; // 没有轮次在跑 → 不存在"另一条线还没回完"
    }
    let mut pid = 0u32;
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let Some(line) = crate::target::Target::for_pid(pid) else {
        return false;
    };
    line != crate::target::round_target()
}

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
    activate_impl(hwnd, false)
}

/// 12-06 老板令: **恢复激活** —— 前台被外部 (个微侧音频触发 1s 内自激活) 抢走后的抢回路径。
///   与常规激活的唯一差别: 豁免按 hwnd 的 10s 激活冷却 (企微刚激活过, 常规路径必被冷却拒掉,
///   这正是"被切走就漏回"的另一半根因), 改走恢复限流 (最小间隔 + 窗口次数上限);
///   挂起/最小化/托盘/跨线/Alt trick 15s 闸等安全预检**一条不少**。
pub fn ensure_in_foreground_recover(hwnd: HWND) -> Result<(), FgFail> {
    activate_impl(hwnd, true)
}

fn activate_impl(hwnd: HWND, recover: bool) -> Result<(), FgFail> {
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

        // 4.5) 12-06 老板令: 100% 串行硬闸 —— 另一条线正在回复 → 绝不抢它前台
        if cross_line_blocked(hwnd) {
            crate::runtime_log::warn(
                "[fg] 跨线串行闸: 另一条线正在回复中, 本轮不激活本窗口 (老板 12-06 令 100% 串行)",
            );
            return Err(FgFail::CrossLine);
        }

        // 5) 冷却闸: 常规路径走按 hwnd 的 10s 冷却; 恢复路径走恢复限流 (豁免 10s)
        if recover {
            if !recover_allows() {
                crate::runtime_log::warn(&format!(
                    "[fg] 恢复激活限流中 ({}s 间隔 / {} 次每 {}s), 本轮不再抢前台",
                    RECOVER_MIN_GAP_SECS, RECOVER_MAX_PER_WINDOW, RECOVER_WINDOW_SECS
                ));
                return Err(FgFail::RecoverLimited);
            }
            crate::runtime_log::warn("[fg] 恢复激活: 前台被外部抢走, 排队等待已超时 → 限流抢回本线窗口");
        } else if !activation_cooldown_allows_for(hwnd) {
            crate::runtime_log::warn(&format!("[fg] 本窗口激活冷却中 ({}s 内), 本轮跳过", ACTIVATION_COOLDOWN_SECS));
            return Err(FgFail::Cooldown);
        }

        // 6) SwitchToThisWindow (异步激活, 不产生跨进程同步消息, 不碰重绘)
        crate::runtime_log::info("[fg] 步骤6: SwitchToThisWindow");
        SwitchToThisWindow(hwnd, true);
        std::thread::sleep(std::time::Duration::from_millis(200));
        if GetForegroundWindow() == hwnd {
            crate::runtime_log::info("[fg] 步骤6 OK: 已前台");
            if recover {
                mark_recovered();
            }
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
            if recover {
                mark_recovered();
            }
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

    /// 12-06 老板令: 恢复激活限流 —— 最小间隔闸 (防与外部激活来回拉锯成频率特征)。
    #[test]
    fn recover_min_gap_blocks_rapid_reclaim() {
        let mut hist = std::collections::VecDeque::new();
        assert!(recover_allows_at(&mut hist, 1000), "首次恢复激活必须放行");
        assert!(!recover_allows_at(&mut hist, 1001), "间隔内必须拒");
        assert!(!recover_allows_at(&mut hist, 1003), "间隔内必须拒");
        assert_eq!(hist.len(), 1, "被拒不得登记 (否则永远解不开)");
        assert!(recover_allows_at(&mut hist, 1004), "满最小间隔放行");
        assert_eq!(hist.len(), 2);
    }

    /// 12-06 老板令: 恢复激活窗口次数上限 —— 外部持续抢焦点时绝不无限对抢。
    #[test]
    fn recover_window_cap_stops_endless_reclaim() {
        let mut hist = std::collections::VecDeque::new();
        let mut now = 1000u64;
        for i in 0..RECOVER_MAX_PER_WINDOW {
            assert!(recover_allows_at(&mut hist, now), "第 {} 次应放行", i + 1);
            now += RECOVER_MIN_GAP_SECS;
        }
        // 窗口内已满 → 再抢必须拒
        assert!(!recover_allows_at(&mut hist, now), "窗口内超限必须拒");
        // 滑出窗口后恢复放行
        let later = 1000 + RECOVER_WINDOW_SECS + 1;
        assert!(recover_allows_at(&mut hist, later), "过期记录清出后应重新放行");
    }

    /// 12-06 新增失败原因的人话文案 (客户可见, 中文、无内部代号)。
    #[test]
    fn new_fg_fail_messages_are_customer_friendly() {
        let m = FgFail::CrossLine.message("企业微信");
        assert!(m.contains("排队"), "CrossLine 文案应说明排队: {}", m);
        let m2 = FgFail::RecoverLimited.message("企业微信");
        assert!(m2.contains("上限"), "RecoverLimited 文案应说明上限: {}", m2);
    }

    /// 跨线硬闸的纯逻辑边界: 空句柄一律放行 (不误伤)。
    #[test]
    fn cross_line_check_never_blocks_null_hwnd() {
        assert!(!cross_line_blocked(HWND(std::ptr::null_mut())));
    }

    /// 12-06 老板追问出的边界: 轮末「先清钉 → 再放锁」, 清钉后绝不能把默认归属 (个微)
    /// 当成"另一条线"去拦本线尾部的激活。未钉线时闸必须完全失效。
    #[test]
    fn cross_line_check_is_inert_when_round_not_pinned() {
        crate::target::clear_round_target();
        assert!(!crate::target::round_pinned(), "清钉后 pinned 必须为假");
        let some_window = HWND(0x1234 as *mut core::ffi::c_void);
        assert!(
            !cross_line_blocked(some_window),
            "未钉线 (轮尾/锁外) 时跨线闸必须不拦, 否则本线尾部激活会被误拒"
        );
    }
}
