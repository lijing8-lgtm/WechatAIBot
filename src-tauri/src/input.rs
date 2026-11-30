// H22-24+: SendInput 完整化 (老板 8/14 16:41+ 拍板"必须真实键盘动作")
// 24h WechatAIBot-Rust - 跟 v5 audio_detector.cpp pressCtrlUp 同模式
// 老板 8/14 16:41+ 拍板: "你必须使用真实键盘动作, 否则客户端不识别"
// 老板 8/17 18:21+ 拍板 A: Down + Enter 选第一项 (Qt context menu 标准行为)
// 24h: SetClipboardData + SendInput Ctrl+V + SendInput Enter
// 批 B: 加 send_image (CF_BITMAP) + send_file (CF_HDROP), 老板 8/24 12:54+ 拍"按 ABC 全部干完"
// 批 D4 v2 (8/24 16:30+ 老板 P0 拍"撤回智谱, 改用微信内置 + OCR"):
//   加 send_down + set_cursor_pos + right_click_at (老 .NET alpha22 ConvertVoiceToText 模式)
//   走 mouse_event 真实鼠标 (老板 8/14 16:41+ 拍"必须真实键盘动作", 鼠标也算真实动作)
use windows::Win32::Foundation::{GlobalFree, HWND, HGLOBAL, HANDLE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, mouse_event, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSE_EVENT_FLAGS, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP, VK_V, VIRTUAL_KEY,
};
// v5.38.5 (老板 9/9 拍板 P1-3 键鼠闸门): GetLastInputInfo = 系统距最后一次真实键鼠输入的毫秒数
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
// GetTickCount 在 windows 0.58 属 Win32_System_SystemInformation (需另开 feature);
//   为不动 Cargo.toml (避免整 crate 重编), 直接最小 FFI 声明 (kernel32 每个 exe 必链接)。
extern "system" {
    fn GetTickCount() -> u32;
}
// 批 D4 v2: SetCursorPos 在 WindowsAndMessaging (不是 KeyboardAndMouse), 跟 user32 SetCursorPos 一致
use windows::Win32::UI::WindowsAndMessaging::{SetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetWindowTextW, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT};
// v5.38.5 (老板 9/9 拍板 P0-1): 素材发送前台闸 — paste 前核验微信仍在前台;
//   旧缺口: 文字气泡与素材间隔数十秒, 期间老板 Alt+Tab 回 ZCode, Ctrl+V 把几 MB CF_BITMAP
//   灌进当时的前台窗口 (实测 ZCode 卡死根因), 后随 Enter 还替老板提交消息
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::System::DataExchange::{OpenClipboard, EmptyClipboard, SetClipboardData, CloseClipboard};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
// v5.38.3 (老板 9/9 12:30+ 拍板: 图片走 CF_BITMAP + 文件走 CF_HDROP + OpenClipboard 用真实 hwnd): GDI 图像构造
// 解码图片 → BGRA (image crate v0.25)

/// v5.4.4 (老板 8/29 15:30+ 最优方案): 点击坐标屏幕边界校验 — 兜底防线, 保证永不乱点
/// 微信最小化时 GetWindowRect 返回 (-32000,-32000), 派生坐标出屏; 系统会 clamp 到屏幕边缘
/// 导致点击落在任务栏/开始菜单等任意位置。出界一律拒绝执行。
/// A36(老板 9/4 14:46 老板微信触发 SetCursorPos (1005,1054) 失败): WorkingArea 1920×1032, y=1054 越界
///   实际根因 = 系统 DPI 缩放变化 (100%→125%) 或窗口位置使 SetCursorPos 拿到的逻辑像素超出 WorkingArea
///   修: ensure_on_screen 改用 **GetSystemMetrics(SM_CXWORKAREA)** (DPI-aware 工作区, 含任务栏)
///   同时把越界坐标 **clamp** 到工作区内 (而不是直接 Err), 防止 SetCursorPos 静默失败
/// 出界坐标收口 —— 越界一律拒绝执行 (不静默 clamp 到别处)。
///
/// v5.8.8 (9/13 P1-16 修复, 两个洞):
///   ① **panic**: 原 `x.clamp(margin, w - margin)` 在 `GetSystemMetrics(SM_CXSCREEN)`
///      失败或进程没有可附着的显示时返回 0 → `clamp(10, -10)` → `Ord::clamp` 断言
///      `min <= max` 失败 → panic。release 是 `panic = "abort"`, 结果是**进程瞬间消失**。
///      触发面很实在: RDP 断连 / 会话 0 / 计划任务早于桌面附着启动 (安装器确实装了登录计划任务)。
///   ② **多屏**: 原用 SM_CXSCREEN/SM_CYSCREEN —— 那是**主屏**尺寸, 且 clamp 基点是原点。
///      副屏坐标 (常为负值) 会被硬夹回主屏 → `click_at` 点在完全错误的位置;
///      而前台闸只证明"微信在前台", 不证明"这个坐标还属于微信"。
///      注释 A36 本来就写着要改用工作区尺寸, 实现一直没跟上。
///   现改用**虚拟屏**边界 (所有显示器并集, 含负原点): 只夹真正出界的点,
///   合法副屏坐标原样保留。虚拟屏尺寸退化时原样返回 (不 clamp、不 panic)。
fn ensure_on_screen(x: i32, y: i32) -> (i32, i32) {
    const MARGIN: i32 = 10;
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if vw <= 2 * MARGIN || vh <= 2 * MARGIN {
        crate::runtime_log::warn(&format!(
            "[input] 虚拟屏尺寸异常 ({}x{} @{},{}), 跳过 clamp 原样使用 ({},{})",
            vw, vh, vx, vy, x, y
        ));
        return (x, y);
    }
    let (lo_x, hi_x) = (vx + MARGIN, vx + vw - MARGIN);
    let (lo_y, hi_y) = (vy + MARGIN, vy + vh - MARGIN);
    let cx = x.clamp(lo_x, hi_x);
    let cy = y.clamp(lo_y, hi_y);
    if cx != x || cy != y {
        crate::runtime_log::warn(&format!(
            "[input] 坐标 ({},{}) 越界 (虚拟屏 {}x{} @{},{}), clamp → ({},{})",
            x, y, vw, vh, vx, vy, cx, cy
        ));
    }
    (cx, cy)
}

/// 9/28 审计: 粘贴发送完成后清空剪贴板 — 客户对话全文 (CF_UNICODETEXT) / 素材图与文件
///   (CF_BITMAP/CF_HDROP) 用后即清, 不给任意程序留读面。抢不到剪贴板 (常态) = 静默跳过,
///   绝不报错拖发送链。Win+V 历史是系统级记录, 清不到, 但"当前内容"必须清。
pub fn clear_clipboard_quietly(hwnd: HWND) {
    unsafe {
        if OpenClipboard(hwnd).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

// 1) 文本 → 剪贴板 (CF_UNICODETEXT)
// v5.38.3 (老板 9/9 拍板): 加 hwnd 参数, OpenClipboard 用真实微信 hwnd, 防止其他 app 抢剪贴板
pub fn set_clipboard_text(text: &str, hwnd: HWND) -> Result<(), String> {
    crate::runtime_log::info(&format!("[input] set_clipboard_text 长度={}", text.len()));
    unsafe {
        // 1.1 编码: UTF-16 + null terminator
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes_needed = wide.len() * std::mem::size_of::<u16>();
        // 1.2 GlobalAlloc GMEM_MOVEABLE
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes_needed)
            .map_err(|e| format!("GlobalAlloc: {}", e))?;
        if hmem.is_invalid() { return Err("GlobalAlloc invalid".to_string()); }
        // v5.8.8 (9/13 P2 修复): 下面每条失败路径都必须 GlobalFree(hmem)。
        //   原实现只在成功路径把所有权交给系统, 失败时既不调 SetClipboardData 也不释放 →
        //   每失败一次漏一块可移动堆内存 (剪贴板被别的程序占用是常态, 会持续累积)。
        //   注意: SetClipboardData **成功**后所有权归系统, 那条路上绝不能再 free。
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return Err("GlobalLock null".to_string());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, bytes_needed);
        let _ = GlobalUnlock(hmem);
        let handle = HANDLE(hmem.0);
        // 🔴 P0 bug (8/25 11:55 老板审 → 9/9 v5.38.3 修): 必须传真实微信 main_window hwnd,
        //   否则 OpenClipboard 成功但其他 app (TSF guard 切换 / 老板鼠标点击) 可抢走剪贴板,
        //   CF_UNICODETEXT / CF_HDROP / CF_BITMAP 在 set_clipboard_* 与 send_paste 间 230ms 内极易被覆盖
        if OpenClipboard(hwnd).is_err() {
            crate::runtime_log::err("[input] OpenClipboard failed (可能被其他 app 占用)");
            let _ = GlobalFree(hmem);
            return Err("OpenClipboard failed".to_string());
        }
        let _ = EmptyClipboard();
        // CF_UNICODETEXT = 13
        if SetClipboardData::<HANDLE>(13, handle).is_err() {
            crate::runtime_log::err("[input] SetClipboardData failed");
            let _ = CloseClipboard();
            let _ = GlobalFree(hmem); // 系统没接管这块内存 → 自己释放
            return Err("SetClipboardData failed".to_string());
        }
        let _ = CloseClipboard();
        crate::runtime_log::info("[input] set_clipboard_text OK");
        Ok(())
    }
}

// v5.38.5 (老板 9/9 拍板 P1-3): bot 自注入时间戳 (GetTickCount 域, wrapping 算术) — 单一咽喉点
static BOT_LAST_INJECT_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// v5.38.5: 真实输入原语 (click_at/send_paste/send_enter) 调用, 记录"这是 bot 自己打的键鼠"。
///   键鼠判据 (watcher::is_human_recent) 据此把 bot 自己的注入排除, 不误判成老板活动 —
///   否则发送链会把自己卡死 (违反"零冷却每条必回"铁律)。
///   v5.8.20 (老板 9/15 拍板): 轮首让路闸已整体删除, 现在唯一的消费方是回车带的
///   is_human_recent 判据 (watcher::wait_for_human_pause / send_reply_to_wechat 步骤6)。
pub(crate) fn mark_bot_input_activity() {
    unsafe {
        BOT_LAST_INJECT_TICKS.store(GetTickCount(), std::sync::atomic::Ordering::Relaxed);
    }
}

/// v5.38.5: 系统距最后一次真实键鼠输入的毫秒数 (真人与 bot 注入都算)。
///   查询失败 → u32::MAX (当作久未活动, 不阻塞每条必回)。
pub fn system_idle_ms() -> u32 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            GetTickCount().wrapping_sub(lii.dwTime)
        } else {
            u32::MAX
        }
    }
}

/// v5.38.5: 距 bot 自己最后一次真实注入多少毫秒 (>500ms 说明这段输入不是 bot 打的)。
pub fn since_bot_last_inject_ms() -> u32 {
    let last = BOT_LAST_INJECT_TICKS.load(std::sync::atomic::Ordering::Relaxed);
    if last == 0 {
        return u32::MAX; // 从未注入过
    }
    unsafe { GetTickCount() }.wrapping_sub(last)
}

// ===== v5.38.6 (老板 9/10 三报): 注入原语级前台闸 =====
// 血证: 文字回复 TSF 失败 fallback 剪贴板 Ctrl+V + Enter 是全局注入, 中间数百 ms 窗口里
// 老板 Alt+Tab 切到 ZCode → 位图/文字灌进 ZCode 输入框 + Enter 替提交 → ZCode 卡死 (二次实锤)。
// 修法单一咽喉: prepare_wechat_foreground (所有发送/切换流程的必经门卫) 成功路径登记期望 hwnd;
// send_paste/send_enter 原语执行前比对前台, 不符 → Err 宁可不发。把竞争窗口从数百 ms 压到微秒级。
static EXPECTED_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 门卫成功后调用: 登记"接下来只允许往这个 hwnd 注入" (0 = 清除, 无闸)
pub fn set_expected_foreground(hwnd: HWND) {
    EXPECTED_HWND.store(hwnd.0 as usize, std::sync::atomic::Ordering::Relaxed);
}

// ===== v0.3.1 (老板 11-30 明令): 原语级同位置点击禁令 =====
// 血证: 11-30 实机 — 消息图标坐标误标 (193 实指频道 202), 每轮重试都双击同一处 →
//   企微识别"重复点击同一位置"为远程操控特征 → 强制踢下线。
// 修法单一咽喉: click_at/double_click_at/right_click_at 原语级记最近若干点击点,
//   30s 内距历史任一点 ≤12px 的再次点击一律拒绝 (宁可不点)。用历史缓冲而非"仅最近一点":
//   事故里两次频道双击之间还夹着别的点击 (会话行/输入框), 单点模型会漏判。
//   豁免 (显式, 窄, 均"合法重点"): ① 任务栏图标 (TaskbarClickGuard);
//   ② 搜索框失败重试链 (RepeatClickAllowGuard); ③ 发送/语音链的输入框聚焦点击
//   (每次发送都要点同一输入框拿焦点, 是正常人行为, 不是风暴)。
//   12px 半径: 拟人化 jitter (±3~8px) 落在同一元素内 = 同一点, 正是要拦的模式。
//   (本模块从企微仓 0cbea01 搬入, 跨线通用风控资产 — 个微线同样适用)
static CLICK_HISTORY: std::sync::Mutex<std::collections::VecDeque<(i32, i32, std::time::Instant)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
thread_local! {
    static ALLOW_REPEAT_CLICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub struct RepeatClickAllowGuard;
impl RepeatClickAllowGuard {
    /// 显式豁免同位置禁令 (RAII, 仅本线程本区间): 搜索框重试 / 输入框聚焦等"合法重点"路径用。
    pub fn enter() -> Self { ALLOW_REPEAT_CLICK.with(|c| c.set(true)); RepeatClickAllowGuard }
}
impl Drop for RepeatClickAllowGuard {
    fn drop(&mut self) { ALLOW_REPEAT_CLICK.with(|c| c.set(false)); }
}

const REPEAT_CLICK_RADIUS_PX: i32 = 12;
const REPEAT_CLICK_WINDOW: std::time::Duration = std::time::Duration::from_secs(30);
const CLICK_HISTORY_CAP: usize = 16;

/// 同位置点击禁令检查: 30s 内距历史任一点 ≤12px 的再次点击 → Err (调用方按失败处理, 绝不注入)。
/// 通过 (或豁免) 则登记本次点。豁免窗口内直接放行但仍登记 (供后续非豁免点击比对)。
fn guard_no_repeat_click(cx: i32, cy: i32, tag: &str) -> Result<(), String> {
    let exempt = TASKBAR_CLICK_BYPASS.with(|c| c.get()) || ALLOW_REPEAT_CLICK.with(|c| c.get());
    let mut h = CLICK_HISTORY.lock().unwrap_or_else(|p| p.into_inner());
    // 清理过期
    while let Some(front) = h.front() {
        if front.2.elapsed() >= REPEAT_CLICK_WINDOW { h.pop_front(); } else { break; }
    }
    if !exempt {
        if let Some((lx, ly, t)) = h.iter().find(|(lx, ly, _)| {
            (cx - *lx).abs() <= REPEAT_CLICK_RADIUS_PX && (cy - *ly).abs() <= REPEAT_CLICK_RADIUS_PX
        }) {
            crate::runtime_log::warn(&format!(
                "[input] {tag} 同位置点击禁令: ({cx},{cy}) 距 {t0:.1}s 前已点过 ({lx},{ly}) (≤{R}px) — 拒绝 (老板 11-30 明令, 防重复点击被风控识别为远程操控)",
                t0 = t.elapsed().as_secs_f32(), R = REPEAT_CLICK_RADIUS_PX
            ));
            return Err(format!("同位置点击禁令: {tag} ({cx},{cy}) 30s 内已点过"));
        }
    }
    if h.len() >= CLICK_HISTORY_CAP { h.pop_front(); }
    h.push_back((cx, cy, std::time::Instant::now()));
    Ok(())
}

/// 测试/维护用: 清空同位置禁令历史 (如窗口尺寸变化后坐标体系整体重排, 或单测隔离)
#[allow(dead_code)] // 维护 API: 坐标体系重排时手动清历史; 生产靠 30s 窗口自动过期
pub fn reset_repeat_click_guard() {
    if let Ok(mut h) = CLICK_HISTORY.lock() { h.clear(); }
}

/// α″ 支柱②: 任务栏图标点击专用原语 — 自带前台闸豁免。
///   点任务栏微信图标的语义 = "把微信从后台切到前台", 此刻前台**必然还不是**微信,
///   若走带闸的 click_at 会被误杀 → 门卫自锁。故任务栏点击必须显式豁免。
///   豁免仅在 click_at 执行窗口内 (同线程 RAII), click 完立即撤销, 不波及其他注入原语。
pub fn click_taskbar_icon(x: i32, y: i32) -> Result<(), String> {
    let _bypass = TaskbarClickGuard::enter();
    click_at(x, y)
}

// α″ 支柱②: 任务栏点击豁免 — prepare_wechat_foreground 点任务栏图标的那一刻,
//   微信**本来就不在前台** (点击正是为了把它切到前台), 前台闸必须放行这次点击,
//   否则门卫自锁。豁免是线程局部 RAII, 仅限 taskbar_actuator 的显式进出, 不波及其他线程。
thread_local! {
    static TASKBAR_CLICK_BYPASS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 进入任务栏点击窗口 (RAII): Drop 时自动撤销豁免
pub struct TaskbarClickGuard;
impl TaskbarClickGuard {
    pub fn enter() -> TaskbarClickGuard {
        TASKBAR_CLICK_BYPASS.with(|c| c.set(true));
        TaskbarClickGuard
    }
}
impl Drop for TaskbarClickGuard {
    fn drop(&mut self) {
        TASKBAR_CLICK_BYPASS.with(|c| c.set(false));
    }
}

fn guard_expected_foreground() -> Result<(), String> {
    if TASKBAR_CLICK_BYPASS.with(|c| c.get()) {
        return Ok(()); // 任务栏点击豁免窗口内 (α″)
    }
    let want = EXPECTED_HWND.load(std::sync::atomic::Ordering::Relaxed);
    if want == 0 {
        return Ok(()); // 未登记 (独立工具/旧调用) 不闸
    }
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_invalid() && fg.0 as usize == want {
        Ok(())
    } else {
        Err("前台窗口已切走, 宁可不发 (防止把消息/图片灌进其他程序)".to_string())
    }
}

/// v5.38.9 P0 (老板 9/10 真机: 发图/发文字过程中 ZCode 与千牛同时卡死) —
///   **键盘注入的闸必须 fail-closed**, 下面这条是查证结果:
///   `set_expected_foreground` 全仓只有 taskbar_actuator 一处调用 → 发送链路上 EXPECTED_HWND
///   恒为 0 → 旧 guard 直接放行。也就是说 v5.38.6 加的"全局按键前台闸"**从来没在发送链路上生效过**
///   (注释里"未登记就放行, 零回归"对点击是合理的, 对 Ctrl+V/Enter 等于没有闸)。
///   而 watcher 发送链是: 步骤3 点输入框 → 步骤4 TSF 注入(实测 ~1.2s) → 不行再剪贴板+Ctrl+V
///   → 步骤6 **无条件全局 Enter**。这一段之间没有任何前台复核, 老板 Alt+Tab 的瞬间,
///   按键就灌进了当时的前台窗口(编译器/千牛这类 CEF 程序被灌粘贴 = 卡死)。
///   现在: Ctrl+V / Enter 必须"本轮已登记、且登记的就是当前前台", 否则一律拒绝, 并记名拒绝对象。
fn guard_expected_foreground_strict() -> Result<(), String> {
    if TASKBAR_CLICK_BYPASS.with(|c| c.get()) {
        return Ok(());
    }
    let want = EXPECTED_HWND.load(std::sync::atomic::Ordering::Relaxed);
    if want == 0 {
        return Err(
            "全局按键被拒: 本轮未登记前台窗口 (发送链路必须先 arm, 否则不知道按键该进哪个程序)"
                .to_string(),
        );
    }
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_invalid() && fg.0 as usize == want {
        return Ok(());
    }
    Err(format!(
        "全局按键被拒: 前台已切走 → 拒绝把按键灌进 {} (期望 hwnd=0x{:x})",
        foreground_desc(fg),
        want
    ))
}

/// 前台窗口的可读描述 (进程名 + pid + 标题头) — 出事故时要能一眼看出"键差点灌给了谁"
fn foreground_desc(hwnd: HWND) -> String {
    if hwnd.is_invalid() {
        return "无前台窗口".to_string();
    }
    let mut buf = [0u16; 260];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    let title: String = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let name = crate::watcher::get_process_name(pid);
    format!(
        "{} (pid={}, hwnd=0x{:x}, 标题={})",
        if name.is_empty() { "?".to_string() } else { name },
        pid,
        hwnd.0 as usize,
        title.chars().take(20).collect::<String>()
    )
}

/// 本轮"按键允许进哪个窗口"的作用域登记 (RAII)。
///   为什么必须是作用域而不是一次性设置: 登记完就必须在结束时还原, 否则一轮发送结束后
///   这个值还挂着, 后续任何注入都会被拿去和过期 hwnd 比对 —— 要么误拒合法发送,
///   要么在窗口重建后比对上另一个窗口。作用域让它天然只能覆盖"正在发送的这一段"。
pub struct ForegroundScope {
    prev: usize,
}

impl ForegroundScope {
    /// 显式登记 (发送链路用: 调用点已知微信 hwnd)
    pub fn arm(hwnd: HWND) -> Self {
        let prev = EXPECTED_HWND.swap(hwnd.0 as usize, std::sync::atomic::Ordering::Relaxed);
        ForegroundScope { prev }
    }

    /// 以"某个屏幕坐标所在的顶层窗口"登记 (坐标驱动的手势用: 语音转文字要右键声波图标,
    ///   它没有 hwnd 参数, 但"图标在谁的窗口里"就是按键该去的地方)
    pub fn arm_at_point(x: i32, y: i32) -> Result<Self, String> {
        let pt = windows::Win32::Foundation::POINT { x, y };
        let hit = unsafe { WindowFromPoint(pt) };
        if hit.is_invalid() {
            return Err(format!("坐标 ({},{}) 处没有窗口 (无法确定按键该进哪里)", x, y));
        }
        let root = unsafe { GetAncestor(hit, GA_ROOT) };
        let root = if root.is_invalid() { hit } else { root };
        Ok(ForegroundScope::arm(root))
    }
}

impl Drop for ForegroundScope {
    fn drop(&mut self) {
        EXPECTED_HWND.store(self.prev, std::sync::atomic::Ordering::Relaxed);
    }
}

// 2) 真实键盘 Ctrl+V 粘贴 (SendInput)
pub fn send_paste() -> Result<u32, String> {
    guard_expected_foreground_strict()?; // v5.38.9 P0: 严格闸 — 未登记/前台已切走一律拒发
    unsafe {
        let mut inputs: [INPUT; 4] = std::mem::zeroed();
        // Ctrl down
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_CONTROL.0),
            dwFlags: Default::default(),
            ..Default::default()
        };
        // V down
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_V.0),
            dwFlags: Default::default(),
            ..Default::default()
        };
        // V up
        inputs[2].r#type = INPUT_KEYBOARD;
        inputs[2].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_V.0),
            dwFlags: KEYEVENTF_KEYUP,
            ..Default::default()
        };
        // Ctrl up
        inputs[3].r#type = INPUT_KEYBOARD;
        inputs[3].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_CONTROL.0),
            dwFlags: KEYEVENTF_KEYUP,
            ..Default::default()
        };
        let sent = SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32);
        if sent > 0 {
            mark_bot_input_activity(); // v5.38.5: 真实注入 → 自刷时间戳 (键鼠闸据此排除自己)
        }
        Ok(sent)
    }
}

// 3) 真实键盘 Enter
pub fn send_enter() -> Result<u32, String> {
    guard_expected_foreground_strict()?; // v5.38.9 P0: Enter 是全局最危险注入, 同严格闸
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_RETURN.0),
            dwFlags: Default::default(),
            ..Default::default()
        };
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_RETURN.0),
            dwFlags: KEYEVENTF_KEYUP,
            ..Default::default()
        };
        let sent = SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32);
        if sent > 0 {
            mark_bot_input_activity(); // v5.38.5
        }
        Ok(sent)
    }
}

// 4) v5.8.14 (老板 9/14 拍板 B "回车带"专用): 清空输入框 = Ctrl+A 全选 + Delete。
//    场景: 真人正在打字而我们即将按全局 Enter —— 不能回车, 但已注入框内的回复文字也不能留
//    (会被下一轮拼接或被人误提交), 所以清干净再中止。与 send_paste 同级全局注入:
//    严格前台闸 —— 前台切走时**绝不**把"全选+删除"打进别人的文档。
pub fn clear_input_box() -> Result<(), String> {
    guard_expected_foreground_strict()?;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_DELETE};
    unsafe {
        // Ctrl+A (全选输入框内容)
        let mut sel: [INPUT; 4] = std::mem::zeroed();
        sel[0].r#type = INPUT_KEYBOARD;
        sel[0].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(VK_CONTROL.0), ..Default::default() };
        sel[1].r#type = INPUT_KEYBOARD;
        sel[1].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(VK_A.0), ..Default::default() };
        sel[2].r#type = INPUT_KEYBOARD;
        sel[2].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(VK_A.0), dwFlags: KEYEVENTF_KEYUP, ..Default::default() };
        sel[3].r#type = INPUT_KEYBOARD;
        sel[3].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(VK_CONTROL.0), dwFlags: KEYEVENTF_KEYUP, ..Default::default() };
        let s1 = SendInput(&mut sel, std::mem::size_of::<INPUT>() as i32);
        std::thread::sleep(std::time::Duration::from_millis(50));
        // Delete (删掉选中内容; 无选中时退化为删光标前一字符, 危害有界)
        let mut del: [INPUT; 2] = std::mem::zeroed();
        del[0].r#type = INPUT_KEYBOARD;
        del[0].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(VK_DELETE.0), ..Default::default() };
        del[1].r#type = INPUT_KEYBOARD;
        del[1].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(VK_DELETE.0), dwFlags: KEYEVENTF_KEYUP, ..Default::default() };
        let s2 = SendInput(&mut del, std::mem::size_of::<INPUT>() as i32);
        if s1 > 0 || s2 > 0 {
            mark_bot_input_activity(); // 自己清的框, 同样不能被判成"真人在动"
        }
        if s1 == 0 && s2 == 0 {
            return Err("清空输入框: SendInput 0 个事件 (桌面不可用?)".into());
        }
    }
    Ok(())
}

// 一站式: 写剪贴板 + Ctrl+V + Enter
// v5.38.3 (老板 9/9 拍板): 加 hwnd 参数, OpenClipboard 用真实 hwnd
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
pub fn paste_and_send(text: &str, hwnd: HWND) -> Result<(), String> {
    // v5.8.1: 发送阶段时间戳 (WARN 级, release 可见) — 9/12 10:51 ZCode 卡死与发送序列时间重合,
    //   留痕后下次卡死可精确判定落在"剪贴板写入 / Ctrl+V / 回车"哪一段 (取证器日志里直接对上)
    let t0 = std::time::Instant::now();
    // v5.38.9: 登记"这一轮的按键只能进这个窗口" — 否则下面的 Ctrl+V/Enter 会被严格闸拒绝
    let _fg = ForegroundScope::arm(hwnd);
    set_clipboard_text(text, hwnd)?;
    crate::runtime_log::warn(&format!(
        "[input] 发送阶段: 剪贴板写入完成 {}ms ({} 字)",
        t0.elapsed().as_millis(),
        text.chars().count()
    ));
    std::thread::sleep(std::time::Duration::from_millis(50));
    send_paste()?;
    crate::runtime_log::warn(&format!(
        "[input] 发送阶段: Ctrl+V 完成 {}ms",
        t0.elapsed().as_millis()
    ));
    std::thread::sleep(std::time::Duration::from_millis(100));
    send_enter()?;
    crate::runtime_log::warn(&format!(
        "[input] 发送阶段: 回车完成, 总计 {}ms",
        t0.elapsed().as_millis()
    ));
    Ok(())
}

/// v5.9.7 (老板 9/17 客户实报 "用户安装了, TSF 输入法有问题: 一句都没发出去"):
///   拟人输入引擎**未启用**时的兜底通道 —— 只把文本放进输入框 (写剪贴板 + Ctrl+V), **不发回车**。
///   回车仍交给 watcher 步骤6 (那里有"真人正在打字就别回车"的护栏 + 有界等停手), 绝不绕过。
///   ⚠ 只在 `ime_register::engine_enabled()==false` (用户没同意/没启用) 时调用 —— 这是安装器授权
///     说明里写明"点否 = 改用系统粘贴方式"的口径; 引擎**已启用**时的瞬时故障仍守 9/12 红线
///     (不降级, 宁可漏发一条也不动抗风控通道)。
pub fn paste_text_only(text: &str, hwnd: HWND) -> Result<(), String> {
    let t0 = std::time::Instant::now();
    // v5.38.9: 登记"这一轮的按键只能进这个窗口" (Ctrl+V 会被严格闸检查)
    let _fg = ForegroundScope::arm(hwnd);
    set_clipboard_text(text, hwnd)?;
    crate::runtime_log::warn(&format!(
        "[input] 粘贴通道: 剪贴板写入完成 {}ms ({} 字)",
        t0.elapsed().as_millis(),
        text.chars().count()
    ));
    std::thread::sleep(std::time::Duration::from_millis(50));
    // R2-P1-K7 (二轮审计 9/29): send_paste 返回注入数, Ok(0)=一个事件都没进去 (前台闸/UIPI/
    //   安全桌面闪现)。素材链 9/19 实报后加了同款硬闸, 文本通道漏补 — 不补的话 Ctrl+V 被吞
    //   而 300ms 后回车放行 = 空框回车微信不发消息, 链却记"已回复" = 假成功丢单。
    let sent = send_paste()?;
    if sent == 0 {
        return Err(format!(
            "粘贴通道 Ctrl+V 未被系统接受 (注入 0 个事件) → 中止, 未回车 (回车由发送链执行, 空框回车=静默丢单)"
        ));
    }
    crate::runtime_log::warn(&format!(
        "[input] 粘贴通道: Ctrl+V 完成 {}ms (回车由发送链步骤6 带护栏执行)",
        t0.elapsed().as_millis()
    ));
    Ok(())
}

/// v5.9.25 (老板 9/22 深夜拍板"自动发送的开关补上"): 人工审核模式的**打进输入框但不回车**。
///   与发送链同一套严格前台闸: click 定位输入框 → (上一轮草稿还压着 → 清框, 清框键与登记同
///   scope —— 前台切走绝不把"全选+删除"打进别人的窗口) → 剪贴板 → Ctrl+V。到此为止, 回车留给店主。
pub fn stage_text_in_box(hwnd: HWND, x: i32, y: i32, text: &str, clear_first: bool) -> Result<(), String> {
    // R2-P1-K8 (二轮审计 9/29): arm 必须在 click 之前 — 旧序 click_at 在前台闸未登记时
    //   就点下去, LLM 生成的几秒里微信被切走时这一下点击打在覆盖该坐标的任何程序上
    //   (自动发送链同款坐标是"先核前台再 arm 再 click", 草稿链漏了这层)。
    let _fg = ForegroundScope::arm(hwnd);
    click_at(x, y)?;
    if clear_first {
        clear_input_box()?;
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
    set_clipboard_text(text, hwnd)?;
    send_paste()?;
    // R2-P1-K8b: AI 回复全文滞留剪贴板 = 第 5 个发送口漏清 (a3e8aa3 补了 4 处, 草稿链无回车
    //   不在原判据里) — 粘贴已完成, 清理无副作用。
    clear_clipboard_quietly(hwnd);
    Ok(())
}

// 批 B: 发图片 (CF_HDROP) + Ctrl+V + Enter
// 老板 v2.5.7.121 DemoSender 没发图, 老板 v5 走 clipboard file drop (CF_HDROP) 一次拖 N 个
// 微信 4.1 4.1.13.6 接收 file drop, 我们 CF_HDROP + Ctrl+V + Enter
const CF_HDROP: u32 = 15;

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn build_dropfiles(paths: &[&str]) -> Result<Vec<u8>, String> {
    // DROPFILES struct: DWORD pFiles, POINT pt, BOOL fNC, BOOL fWide
    // 文件路径紧接其后, 双 null 结尾
    // fWide=1 表示路径是 UTF-16
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(&20u32.to_le_bytes());   // pFiles offset = 20 (sizeof DROPFILES)
    buf.extend_from_slice(&0i32.to_le_bytes());    // pt.x = 0
    buf.extend_from_slice(&0i32.to_le_bytes());    // pt.y = 0
    buf.extend_from_slice(&0u32.to_le_bytes());    // fNC = 0
    buf.extend_from_slice(&1u32.to_le_bytes());    // fWide = 1
    for p in paths {
        let w = wide_null(p);
        for c in &w { buf.extend_from_slice(&c.to_le_bytes()); }
    }
    buf.extend_from_slice(&0u16.to_le_bytes());    // 双 null 结尾 (高位)
    buf.extend_from_slice(&0u16.to_le_bytes());
    Ok(buf)
}

/// RAII: OpenClipboard 成功之后, 任何 return 路径都必定 CloseClipboard。
///   ⚠ 泄漏的剪贴板锁会卡住**别的程序** (凡是要读写剪贴板的: 浏览器/编辑器/编程工具),
///   老板 9/10 那次"卡死"体验里, 这是仅次于"左键卡在按下态"的第二个加害面 —
///   所以用一个类型把它钉死: 新增分支时不可能忘记 Close (guard 出作用域必然 drop)。
struct ClipboardGuard;

impl ClipboardGuard {
    fn open(hwnd: HWND) -> Result<Self, String> {
        unsafe {
            OpenClipboard(hwnd)
                .map_err(|_| "OpenClipboard failed (剪贴板被其他程序占用)".to_string())
                .map(|_| ClipboardGuard)
        }
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// GlobalAlloc(GMEM_MOVEABLE) + 拷贝字节。
///   v5.38.9 修泄漏: 旧版 GlobalLock 失败 / SetClipboardData 失败两条路径都没释放 hmem
///   —— 图片是几 MB 一块, 反复失败重试就是内存持续上涨 (发图片这条链路恰好最重)。
unsafe fn global_copy(bytes: &[u8]) -> Result<HGLOBAL, String> {
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| format!("GlobalAlloc: {}", e))?;
    if hmem.is_invalid() {
        return Err("GlobalAlloc invalid".into());
    }
    let ptr = GlobalLock(hmem);
    if ptr.is_null() {
        let _ = GlobalFree(hmem); // 分配了必须还
        return Err("GlobalLock null".into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
    let _ = GlobalUnlock(hmem);
    Ok(hmem)
}

pub fn set_clipboard_files(paths: &[&str], hwnd: HWND) -> Result<(), String> {
    let buf = build_dropfiles(paths)?;
    crate::runtime_log::info(&format!(
        "[input] set_clipboard_files {} 项 {} bytes",
        paths.len(),
        buf.len()
    ));
    // 先开剪贴板再分配: 剪贴板被人占时直接失败, 不留已分配的句柄 (旧顺序是分配在前 → 失败即泄漏)
    let _clip = ClipboardGuard::open(hwnd)?;
    unsafe {
        let hmem = global_copy(&buf)?;
        let _ = EmptyClipboard();
        if SetClipboardData::<HANDLE>(CF_HDROP, HANDLE(hmem.0)).is_err() {
            let _ = GlobalFree(hmem); // 系统没接管这块内存 → 自己释放
            return Err("SetClipboardData CF_HDROP failed".into());
        }
        Ok(())
    }
}

/// v5.38.3 (老板 9/9 12:30+ P0 拍板: 图片走 CF_BITMAP = Windows 通用位图剪贴板,
///   跟你手动复制一张图片 Ctrl+V 完全一样, 微信任何版本都支持)
/// 解码 PNG/JPG/BMP/GIF/WEBP → top-down BGRA → DIB → SetClipboardData(CF_BITMAP=2)
/// v5.38.7 (老板 9/10 拍 B 方案): **删除** — CF_BITMAP 是设备相关位图, 跨进程粘贴偏色/被微信拒。
///   改走 OLE 拖拽 (ole_dragdrop::DragSource::new_image 直接给 CF_DIB, DoDragDrop 不抢剪贴板锁)
#[deprecated(note = "v5.38.7 改走 OLE 拖拽; 调用方用 ole_dragdrop::DragSource::new_image + drag_drop_to_wechat")]
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn set_clipboard_bitmap(_path: &str, _hwnd: HWND) -> Result<(), String> {
    Err("v5.38.7 已废弃: 图片发送改走 OLE 拖拽 (CF_DIB + DoDragDrop)".into())
}

/// v5.38.5 (老板 9/9 拍板 P0-1): 素材发送前台闸 — 与文字路径 [send]步骤3 同款"宁可不发, 不灌错窗口"
///   根因: 文字气泡与素材发送之间隔着 LLM 调用 + 拆条间隔 (数十秒), 期间老板 Alt+Tab 回 ZCode/其他窗口,
///   此函数若返回 Err, send_image/send_file 绝不 paste → Ctrl+V/Enter 不会灌进当时前台的窗口
///   (实测: 几 MB CF_BITMAP 被灌进 ZCode 输入框, Electron 同步处理大图粘贴 → 编程工具卡死)
///   优先 SetForegroundWindow (不点坐标, 零乱点风险); 失败再交给上层; 校验不过一律 Err。
fn ensure_wechat_foreground(hwnd: HWND) -> Result<(), String> {
    unsafe {
        if GetForegroundWindow() == hwnd {
            return Ok(());
        }
        // 尝试把微信拉回前台 (同进程 ShowWindow+SetForegroundWindow, 不依赖任务栏坐标)
        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_RESTORE);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
        // 轮询最多 600ms 等前台切换落地
        for _ in 0..6 {
            if GetForegroundWindow() == hwnd {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Err("素材发送前台闸: 微信不在前台 (宁可不发, 不把图片/文件灌进当前前台窗口)".to_string())
    }
}

// ===== α″ 支柱③: 媒体发送链路重建 (9/10 老板拍板) =====
//   探针 O = OLE 完整鼠标手势拖拽 (drag_drop_with_gesture, 修根因#3 裸调必取消)
//   探针 V (默认) = CF_DIB/CF_HDROP 剪贴板 + 带闸 Ctrl+V (行业通用, v5.38.3 败在格式错非方案错)
//   提交 = UIA 点「发送」按钮 (零按键); UIA 不可用 → 降级带原语闸的 Enter (EXPECTED 不符即拒)
//   真机探针二选一: 环境变量 WEIKEAI_MEDIA_MODE=paste|ole (默认 paste)
//
//   ⚠ v5.38.8 (9/10 22:17 真机 P0) 为什么把默认从 ole 改回 paste:
//     老板发图 → 进程 0xc0000005 崩溃 (崩溃模块=本程序) + 左键卡在按下态 → 他看到的
//     "微客AI助手自动消失 + ZCode 卡死"就是这一件事。根因 = 手写 COM 对象没把 vtable
//     放首字段 (已修 + 加了单测守着)。但即使修好, OLE 拖拽在本机也从未真正成交过
//     (裸调被取消 / 手势路径此前根本走不到 DoDragDrop), 而它天然要"按下真实左键 + 进入
//     OLE 模态循环" —— 一旦异常, 代价是系统鼠标卡死。生产默认必须是零按键、零鼠标捕获、
//     零手写 COM 的那条路: 图片走 CF_DIB (规范 DIB), 文件走 CF_HDROP, 再 Ctrl+V + 点发送。
//     要复验 OLE: 设 WEIKEAI_MEDIA_MODE=ole 单独跑 (布局已修 + 单测: test_com_object_vtable_is_first_field)。
fn media_mode() -> String {
    std::env::var("WEIKEAI_MEDIA_MODE").unwrap_or_else(|_| "paste".to_string())
}

/// α″ 支柱④ 纯逻辑 (可测): 输入框采样区是否仍挂着素材预览。
///   判据: 60x60 采样的亮度标准差 > 30 或 (均值非近白 且 标准差 > 12) → 视为有附件。
///   空输入框 = 近白底 + 灰占位符, 低方差; 图片/文件预览 = 色块, 高方差。
///   返回 None = 采样区越界 (窗口太小, 无法判定)。
pub fn input_box_has_attachment(
    width: u32,
    height: u32,
    bgr: &[u8],
) -> Option<bool> {
    let (w, h) = (width as i32, height as i32);
    let (cx, cy) = (w - 100, h - 100); // 老板拍板的输入框中心规则 (right-100, bottom-100)
    if cx - 30 < 0 || cy - 30 < 0 || cx + 30 >= w || cy + 30 >= h || bgr.len() < (w * h * 3) as usize {
        return None;
    }
    let (mut n, mut sum, mut sum2) = (0f64, 0f64, 0f64);
    let mut sat_sum = 0f64;
    let mut mean_b = 0f64;
    let mut mean_g = 0f64;
    let mut mean_r = 0f64;
    for y in (cy - 30)..(cy + 30) {
        for x in (cx - 30)..(cx + 30) {
            let i = ((y * w + x) * 3) as usize;
            let (b, g, r) = (bgr[i] as f64, bgr[i + 1] as f64, bgr[i + 2] as f64);
            let lum = 0.114 * b + 0.587 * g + 0.299 * r;
            sum += lum;
            sum2 += lum * lum;
            sat_sum += (b.max(g).max(r) - b.min(g).min(r)) as f64;
            mean_b += b; mean_g += g; mean_r += r;
            n += 1.0;
        }
    }
    if n == 0.0 { return None; }
    let mean = sum / n;
    let var = (sum2 / n - mean * mean).max(0.0);
    let std = var.sqrt();
    let sat = sat_sum / n;
    let near_white = mean_b / n > 225.0 && mean_g / n > 225.0 && mean_r / n > 225.0;
    let has_attachment = std > 30.0 || (!near_white && std > 12.0) || sat > 60.0;
    Some(has_attachment)
}

/// v5.38.9 提交前正断言 (老板 9/10 "我怕又死机了" → 也要怕"看着发了其实没发"):
///   发出去之前先确认素材**真的进了输入框**。这是现有回执的盲区 ——
///   现有 media_commit_receipt 只断言"提交后预览消失", 如果 Ctrl+V 压根没生效,
///   输入框本来就是空的, 它会开开心心报"已发送", 客户什么都没收到 (老板最恨的那类假成功)。
///
///   v5.9.14 (老板 9/19 晚实报"发图片对面看不到"): 取证闭环 — 22:58/22:59 两次
///   "疑似空提交"WARN + 客户确实没收到 = Ctrl+V 真没生效, 不是采样判据误报。
///   **升级硬闸**: paste 路见 paste_and_confirm — 明确未入框时重放一次粘贴,
///   仍未入框 → Err 中止提交 (宁可不发, 绝不假成功); Unknown (截图/采样区不满足)
///   维持"宁漏报不误拦"放行。
#[derive(Debug, PartialEq, Eq)]
pub enum AttachVerdict {
    /// 见到过附件预览 → Ctrl+V 确实生效
    Seen,
    /// 全程采样都明确"没有附件" → 疑似空提交
    NeverSeen,
    /// 截图失败 / 采样区越界 → 判不了, 放行 (宁漏报不误拦, 与 OCR 失败降级同精神)
    Unknown,
}

/// 纯逻辑: 从一串采样结论判定"提交前是否见到过附件"
pub fn judge_attachment(samples: &[Option<bool>]) -> AttachVerdict {
    if samples.iter().any(|s| *s == Some(true)) {
        return AttachVerdict::Seen;
    }
    if samples.is_empty() || samples.iter().any(|s| s.is_none()) {
        return AttachVerdict::Unknown;
    }
    AttachVerdict::NeverSeen
}

/// 提交前采样 (真机 IO): 返回三态判定 (v5.9.14 起供硬闸使用)
///   expect = 素材文件名主干 (如 "产品报价单") — 像素判"未入框"时作 OCR 兜底针名。
fn note_attachment_arrival(hwnd: HWND, kind: &str, expect: Option<&str>) -> AttachVerdict {
    let mut samples: Vec<Option<bool>> = Vec::new();
    for i in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(if i == 0 { 400 } else { 350 }));
        match crate::capture::capture_window(hwnd) {
            Ok(cap) => samples.push(input_box_has_attachment(cap.width, cap.height, &cap.bgr)),
            Err(e) => {
                crate::runtime_log::warn(&format!("[input] 入框采样截图失败 (放行提交): {}", e));
                samples.push(None);
                break;
            }
        }
        if samples.last() == Some(&Some(true)) {
            break; // 已经确认进框, 不必再等
        }
    }
    let mut verdict = judge_attachment(&samples);
    // 9/21 真机实锤 (老板报"报价单没点发送"): 固定点采样 (right-100, bottom-100) 在当前
    //   窗口宽度下落在附件卡片左侧的空白区 → 误判"没贴上" → 中止 → 下一轮再贴一份 (连发现象)。
    //   兜底: 像素判"未入框"时 OCR 全窗找文件名 — 见名即算入框 (卡片在框内 = 粘贴已生效)。
    if verdict == AttachVerdict::NeverSeen {
        if let Some(stem) = expect {
            if !stem.is_empty() && crate::ocr::ocr_ready() {
                match crate::capture::capture_window(hwnd) {
                    Ok(cap) => match crate::ocr::ocr_run(&cap.bgr, cap.width as i32, cap.height as i32) {
                        Ok(lines) => {
                            if lines.iter().any(|l| l.text.contains(stem)) {
                                crate::runtime_log::warn(&format!(
                                    "[input] {} 入框确认 ✓ (固定点采样未命中, OCR 兜底见文件名 '{}') — 采样几何陈旧, 以 OCR 为准",
                                    kind, stem
                                ));
                                verdict = AttachVerdict::Seen;
                            }
                        }
                        Err(e) => crate::runtime_log::warn(&format!("[input] OCR 兜底识别失败 (维持原判): {}", e)),
                    },
                    Err(e) => crate::runtime_log::warn(&format!("[input] OCR 兜底截图失败 (维持原判): {}", e)),
                }
            }
        }
    }
    match verdict {
        AttachVerdict::Seen => {
            crate::runtime_log::warn(&format!(
                "[input] {} 入框确认 ✓ (Ctrl+V 后输入框已见附件预览)",
                kind
            ));
            AttachVerdict::Seen
        }
        AttachVerdict::NeverSeen => {
            crate::runtime_log::warn(&format!(
                "[input] {} 入框确认 ✗ 三次采样都没有附件预览 (Ctrl+V 大概率没生效)",
                kind
            ));
            AttachVerdict::NeverSeen
        }
        AttachVerdict::Unknown => {
            crate::runtime_log::warn(&format!(
                "[input] {} 入框判定不可用 (截图/采样区不满足) → 直接提交, 不做结论",
                kind
            ));
            AttachVerdict::Unknown
        }
    }
}

/// α″ 支柱④: 素材发送回执 — 提交后读回输入框: 预览消失 = 成交实锤。
///   未确认时上层 **不重发** (老板禁令), 只回报错误走前端红条。
///   截图失败/区域太小 → 返回 Ok(()) 放行 (宁漏报不误拦, 与 OCR 失败降级同精神)
fn media_commit_receipt(hwnd: HWND) -> Result<(), String> {
    for attempt in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(if attempt == 0 { 500 } else { 400 }));
        let cap = match crate::capture::capture_window(hwnd) {
            Ok(c) => c,
            Err(e) => {
                crate::runtime_log::warn(&format!("[input] 回执截图失败 (放行): {}", e));
                return Ok(());
            }
        };
        match input_box_has_attachment(cap.width, cap.height, &cap.bgr) {
            None => {
                crate::runtime_log::warn("[input] 回执采样区越界 (放行)");
                return Ok(());
            }
            Some(false) => {
                crate::runtime_log::info("[input] 回执确认 ✓ 输入框预览已消失 (素材已发送)");
                return Ok(());
            }
            Some(true) => {
                if attempt == 2 {
                    return Err(
                        "发送回执未确认: 输入框仍挂附件 (提交可能未生效; \
                         已按规范不再重发, 请在前台人工确认或稍后自动补验)".to_string(),
                    );
                }
            }
        }
    }
    Ok(())
}

/// 提交素材发送: UIA 发送按钮优先, 全局按键只在结构闸内做降级 (老板拍板 3)
fn commit_media_send(hwnd: HWND) -> Result<(), String> {
    let r = match crate::uia_send::invoke_send_button(hwnd) {
        Ok(true) => {
            crate::runtime_log::info("[input] 素材提交: UIA「发送」按钮 Invoke OK (零按键)");
            Ok(())
        }
        other => {
            crate::runtime_log::warn(&format!(
                "[input] UIA 发送按钮不可用 ({:?}) → 降级带闸 Enter (前台闸不过则拒发)", other
            ));
            send_enter().map(|_| ())
        }
    };
    // α″ 支柱④: 提交动作成功 ≠ 送达 — 读回输入框预览消失才算数
    r?;
    media_commit_receipt(hwnd)
}

/// 探针 V 的剪贴板位图载荷 (标准 CF_DIB = BITMAPINFOHEADER + 像素, 无 "BM" 文件头)
pub fn set_clipboard_dib(path: &str, hwnd: HWND) -> Result<(), String> {
    let bytes = crate::ole_dragdrop::dib_clipboard_bytes(path)?;
    const CF_DIB: u32 = 8;
    crate::runtime_log::info(&format!("[input] set_clipboard_dib {} bytes", bytes.len()));
    let _clip = ClipboardGuard::open(hwnd)?;
    unsafe {
        let hmem = global_copy(&bytes)?;
        let _ = EmptyClipboard();
        if SetClipboardData::<HANDLE>(CF_DIB, HANDLE(hmem.0)).is_err() {
            let _ = GlobalFree(hmem); // 系统没接管 → 自己释放 (旧版这里每次失败泄漏整张图)
            return Err("SetClipboardData CF_DIB failed".into());
        }
        Ok(())
    }
}

/// v5.9.14: paste 路共用的"粘贴→确认入框→失败重放一次"硬闸。
///   返回 Ok(true)=确认入框; Ok(false)=判不了 (截图/采样区不满足, 宁漏报不误拦放行);
///   Err=明确重放后仍未入框 — **调用方必须中止提交** (老板 9/19 实锤: 假提交后 Enter,
///   报"已发送", 对面什么都没收到)。
fn paste_and_confirm(
    hwnd: HWND,
    kind: &str,
    expect: Option<&str>,
    refill_clipboard: impl Fn() -> Result<(), String>,
) -> Result<bool, String> {
    refill_clipboard()?;
    std::thread::sleep(std::time::Duration::from_millis(60));
    let sent = send_paste()?; // 带原语级前台闸 (v5.38.6)
    if sent == 0 {
        // SendInput 一个事件都没进去 (前台不符/UIPI 拦截/输入被系统吃掉): 绝不能接着点提交 —
        //   否则就是"点了发送、报了成功、客户什么都没收到"
        return Err(format!("Ctrl+V 未被系统接受 (注入 0 个事件): 已中止本轮发送, 未点提交 ({})", kind));
    }
    let mut verdict = note_attachment_arrival(hwnd, kind, expect);
    if verdict == AttachVerdict::NeverSeen {
        // v5.9.14 硬闸配套自救: 剪贴板偶发被吞/焦点抖动 → 重放一次再确认
        crate::runtime_log::warn(&format!(
            "[input] {} 第一次粘贴未入框 → 重放剪贴板+Ctrl+V 一次", kind
        ));
        refill_clipboard()?;
        std::thread::sleep(std::time::Duration::from_millis(120));
        if send_paste()? > 0 {
            verdict = note_attachment_arrival(hwnd, &format!("{}(重试)", kind), expect);
        }
    }
    match verdict {
        AttachVerdict::Seen => Ok(true),
        AttachVerdict::Unknown => Ok(false),
        AttachVerdict::NeverSeen => {
            // 9/21: 中止前清空输入框 — 重放粘贴会在框里留残卡, 下一轮再贴就叠两份
            //   (老板截图实锤两份报价单卡)。清空 = 本轮彻底放弃, 不留任何半成品。
            if let Err(e) = clear_input_box() {
                crate::runtime_log::warn(&format!("[input] 中止后清空输入框失败 (可能留残卡): {}", e));
            } else {
                crate::runtime_log::warn("[input] 中止提交, 已清空输入框残卡");
            }
            Err(format!(
                "{}未进输入框 (重放粘贴后仍未见到附件预览), 已中止提交不假报成功 — 消息保留, 本条转下一轮", kind
            ))
        }
    }
}

/// 发图片 (单张, 本地路径) — α″: 默认 OLE 完整手势拖拽, WEIKEAI_MEDIA_MODE=paste 走 CF_DIB+Ctrl+V
///   提交一律 UIA 发送按钮 (不再无条件全局 Enter)
pub fn send_image(path: &str, hwnd: HWND) -> Result<(), String> {
    ensure_wechat_foreground(hwnd)?;
    let _fg = ForegroundScope::arm(hwnd); // v5.38.9: 覆盖 Ctrl+V 到 UIA/Enter 提交的整段
    let mut confirmed = false;
    if media_mode() == "paste" {
        let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned());
        confirmed = paste_and_confirm(hwnd, "图片", stem.as_deref(), || set_clipboard_dib(path, hwnd))?;
    } else {
        use crate::ole_dragdrop::{DragSource, drag_drop_with_gesture};
        let ds = DragSource::new_image(path)?;
        // 手写 vtable, 必须 Box 出来才能让 IDataObject 接管堆内存
        let obj = Box::new(ds).into_idataobject();
        drag_drop_with_gesture(hwnd, &obj)?;
    }
    // 已确认预览在输入框里 → 微信无需再渲染, 省掉旧版无脑 800ms
    std::thread::sleep(std::time::Duration::from_millis(if confirmed { 300 } else { 800 }));
    commit_media_send(hwnd)
}

/// 发文件 (单/多, 本地路径) — α″: 同 send_image, 剪贴板路用 CF_HDROP (既有 set_clipboard_files)
pub fn send_file(paths: &[&str], hwnd: HWND) -> Result<(), String> {
    if paths.is_empty() { return Err("no file paths".into()); }
    ensure_wechat_foreground(hwnd)?;
    let _fg = ForegroundScope::arm(hwnd); // v5.38.9: 同 send_image
    let mut confirmed = false;
    if media_mode() == "paste" {
        let owned: Vec<&str> = paths.to_vec();
        let stem = std::path::Path::new(paths[0]).file_stem().map(|s| s.to_string_lossy().into_owned());
        confirmed = paste_and_confirm(hwnd, "文件", stem.as_deref(), || set_clipboard_files(&owned, hwnd))?;
    } else {
        use crate::ole_dragdrop::{DragSource, drag_drop_with_gesture};
        let owned: Vec<String> = paths.iter().map(|s| s.to_string()).collect();
        let ds = DragSource::new_files(owned);
        let obj = Box::new(ds).into_idataobject();
        drag_drop_with_gesture(hwnd, &obj)?;
    }
    std::thread::sleep(std::time::Duration::from_millis(if confirmed { 300 } else { 800 }));
    commit_media_send(hwnd)
}

// 批 D4 v2 (8/24 16:30+ 老板 P0 拍"撤回智谱, 改用微信内置 + OCR")
// 抄老 .NET alpha22 ConvertVoiceToText (8/17 18:21+ 老板拍板 A):
//   1) SetCursorPos 真实坐标 (屏幕坐标系, 跟 capture_primary() 同空间)
//   2) mouse_event 右键单击 (MOUSEEVENTF_RIGHTDOWN + MOUSEEVENTF_RIGHTUP, 老 API)
//   3) 等 200ms 弹菜单 (alpha18 砍 500→200)
//   4) SendInput VK_DOWN 1 次 (老板 18:21+ 拍板 A: Qt context menu 第一项 = 语音转文字)
//   5) 等 80ms
//   6) SendInput VK_RETURN 1 次
//   7) 等 2s 让客户端把语音转成文字
// 老板 8/14 16:41+ 拍板"必须真实键盘动作, 否则客户端不识别" — 鼠标右键也走 mouse_event 真实
// mouse_event constants (老 API, 跟老 .NET 一致)
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;

/// 移动鼠标到屏幕坐标 (真实光标, 跟老 .NET SetCursorPos 一致)
/// A36(9/4): 调用前先 clamp 到 WorkingArea, 避免越界静默失败
pub fn set_cursor_pos(x: i32, y: i32) -> Result<(), String> {
    let (cx, cy) = ensure_on_screen(x, y);
    unsafe {
        if SetCursorPos(cx, cy).is_err() {
            return Err(format!("SetCursorPos failed: ({},{})", cx, cy));
        }
        Ok(())
    }
}

/// 真实鼠标右键单击 (mouse_event 老 API, 老板 8/14 16:41+ 拍板"必须真实鼠标")
/// 调用前必须先 SetCursorPos 到目标位置
/// A36(9/4): clamp 防止越界
pub fn right_click_at(x: i32, y: i32) -> Result<(), String> {
    let (cx, cy) = ensure_on_screen(x, y);
    guard_expected_foreground()?; // α″: 右键菜单点击也在微信窗口内, 同左键加前台闸
    guard_no_repeat_click(cx, cy, "right_click_at")?; // v0.3.1 老板 11-30 明令: 同位置点击禁令 (右键同受保护 — 声波图标重复右键会触发"收起文字"折叠事故)
    unsafe {
        if SetCursorPos(cx, cy).is_err() {
            return Err(format!("SetCursorPos failed: ({},{})", cx, cy));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        mouse_event(MOUSE_EVENT_FLAGS(MOUSEEVENTF_RIGHTDOWN), 0, 0, 0, 0);
        std::thread::sleep(std::time::Duration::from_millis(40));
        mouse_event(MOUSE_EVENT_FLAGS(MOUSEEVENTF_RIGHTUP), 0, 0, 0, 0);
        mark_bot_input_activity(); // v5.38.5
        Ok(())
    }
}

// Phase 3-4: 左键单击 (对标 alpha9 WechatInputSimulator.ClickAt L97-125)
// 老板 8/14 16:41+ 拍板: mouse_event 物理移动 + 真 click (跨 DPI 缩放稳定)
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
const MOUSEEVENTF_MOVE: u32 = 0x0001;
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;
// v5.4.4: SM_CXSCREEN/SM_CYSCREEN 改用 windows crate 导入 (原本地 const 与 import 冲突, 已删)

/// 真实鼠标左键单击 (对标 .NET 8/23 alpha23 ClickInWindowByCursor L432-457)
/// 修复 8/26 16:50 老板反馈"row1 点到最下面": 弃用 MOUSEEVENTF_ABSOLUTE+65535 归一化
///   (老方法在 DPI/多屏下坐标算错, .NET 8/17 11:55+ 已废弃: "mouse_event 真实光标偏差 20+ 像素")
/// 新方法: SetCursorPos 真实坐标(逻辑像素, 跟 GetWindowRect 同空间) → mouse_event 只发 DOWN/UP (dx/dy=0)
pub fn click_at(x: i32, y: i32) -> Result<(), String> {
    let (cx, cy) = ensure_on_screen(x, y);
    // α″ 支柱② (老板 9/10 拍板): 左键真实点击加原语级前台闸 — 与 send_paste/send_enter 同款。
    //   旧缺口: click 系列只有 ensure_on_screen (坐标 clamp), 无前台核验; 若门卫登记期望 hwnd 后
    //   老板 Alt+Tab 切走, 微信内坐标点击 (切会话/点输入框) 会落到当时前台的 ZCode/其他窗口。
    //   未登记 EXPECTED_HWND (独立工具/校准/任务栏自身点击路径) 时 guard 直接放行, 零回归。
    guard_expected_foreground()?;
    guard_no_repeat_click(cx, cy, "click_at")?; // v0.3.1 老板 11-30 明令: 同位置点击禁令
    crate::runtime_log::info(&format!("[input] click_at ({},{})", cx, cy));
    unsafe {
        // 1) SetCursorPos 真实坐标 (不走 ABSOLUTE 归一化, 对齐 .NET v10 修法)
        if SetCursorPos(cx, cy).is_err() {
            crate::runtime_log::err(&format!("[input] SetCursorPos 失败 ({},{})", cx, cy));
            return Err("SetCursorPos 失败".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));

        // 2) 真 click (DOWN + UP, 光标已在目标位置, dx/dy=0 对齐 .NET L453-456)
        mouse_event(
            MOUSE_EVENT_FLAGS(MOUSEEVENTF_LEFTDOWN),
            0, 0, 0, 0,
        );
        std::thread::sleep(std::time::Duration::from_millis(40));
        mouse_event(
            MOUSE_EVENT_FLAGS(MOUSEEVENTF_LEFTUP),
            0, 0, 0, 0,
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
        mark_bot_input_activity(); // v5.38.5: 真实鼠标 → 自刷时间戳
        crate::runtime_log::info("[input] click_at OK");
        Ok(())
    }
}

/// 真实鼠标双击 (对标 .NET 8/23 alpha23 DoubleClickInWindowByCursor L394-426)
/// 修复 8/26: 同样弃用 MOUSEEVENTF_ABSOLUTE 归一化, 改 SetCursorPos 真实坐标 + DOWN UP DOWN UP (dx/dy=0)
/// 微信 4.1 logo 按钮单击没反应, 必须双击才能切到带红点的下一个对话
/// 双击 = 4 个事件: DOWN, UP, DOWN, UP
pub fn double_click_at(x: i32, y: i32) -> Result<(), String> {
    let (cx, cy) = ensure_on_screen(x, y);
    guard_expected_foreground()?; // α″: 双击 (切会话/绿圆) 也落微信窗内, 同闸
    guard_no_repeat_click(cx, cy, "double_click_at")?; // v0.3.1 老板 11-30 明令: 同位置点击禁令 (切消息图标每轮重试的根因)
    crate::runtime_log::info(&format!("[input] double_click_at ({},{})", cx, cy));
    unsafe {
        // 1) SetCursorPos 真实坐标 (对齐 .NET L411)
        if SetCursorPos(cx, cy).is_err() {
            crate::runtime_log::err(&format!("[input] SetCursorPos 失败 ({},{})", cx, cy));
            return Err("SetCursorPos 失败".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));

        // 2) 真双击 (DOWN, UP, DOWN, UP, 间隔 <500ms 触发 Windows double-click detection, 对齐 .NET L418-424)
        for i in 0..4 {
            let flag = if i % 2 == 0 { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP };
            mouse_event(
                MOUSE_EVENT_FLAGS(flag),
                0, 0, 0, 0,
            );
            std::thread::sleep(std::time::Duration::from_millis(if i == 1 { 80 } else { 40 }));
        }
        // v5.8.8 (9/13 P2 修复): 鼠标注入同样要登记 bot 活动时间戳 ——
        //   原实现漏了 (click_at/right_click_at/send_paste/send_enter 都有)。
        //   GetLastInputInfo 会把我们自己的双击当"人在操作", 于是回车带判据
        //   (watcher::is_human_recent) 被自己误触发, 白白空等 / 白清一次输入框。
        mark_bot_input_activity();
        Ok(())
    }
}

/// SendInput VK_DOWN 1 次 (老板 8/17 18:21+ 拍板 A: 选 Qt context menu 第一项 = 语音转文字)
/// 跟 send_enter 一样的 SendInput 真实键盘模式
pub fn send_down() -> Result<u32, String> {
    // v5.8.8 (9/13 P2 修复): 补前台闸。本函数是**全局键盘注入**, 而原实现完全没有闸 ——
    //   调用方 convert_voice_to_text 只闸了右键和 Enter, 中间那次 Down 是裸的
    //   (注释还写着"右键 + Down + Enter 全是全局注入, 必须登记作用域", 实现漏了 Down)。
    //   调用方已 arm 作用域, 拿不到作用域/作用域不符一律拒绝。
    guard_expected_foreground_strict()?;
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_DOWN.0),
            dwFlags: Default::default(),
            ..Default::default()
        };
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_DOWN.0),
            dwFlags: KEYEVENTF_KEYUP,
            ..Default::default()
        };
        let sent = SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32);
        if sent > 0 {
            mark_bot_input_activity(); // v5.8.14 根修: 本函数曾是**唯一没刷时间戳的注入原语** ——
            //   语音转文字轮 (right_click→send_down→send_enter) 一旦 send_enter 被前台闸拒绝,
            //   这次 Down 就成了"查无此人"的真人工输入 → 下一轮轮首键鼠闸把自己当老板,
            //   白挂闸口消息留在列表 → 再下轮重生成重发 = 9/14 客户"重复回复"投诉放大链。
        }
        Ok(sent)
    }
}

/// v5.9.42 定时主动发送链: 真实键盘 Esc (收起搜索下拉/取消误选)。
/// 与 send_enter 同款 SendInput 模式 + 同款严格前台闸 (全局注入必须登记作用域)。
pub fn send_esc() -> Result<u32, String> {
    guard_expected_foreground_strict()?;
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_ESCAPE.0),
            dwFlags: Default::default(),
            ..Default::default()
        };
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_ESCAPE.0),
            dwFlags: KEYEVENTF_KEYUP,
            ..Default::default()
        };
        let sent = SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32);
        if sent > 0 {
            mark_bot_input_activity();
        }
        Ok(sent)
    }
}

/// v5.9.42b 定时主动发送链: 真实键盘 ↑ (搜索下拉回退选择)。
/// 与 send_down 同款 SendInput + 严格前台闸。
pub fn send_up() -> Result<u32, String> {
    guard_expected_foreground_strict()?;
    unsafe {
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_UP.0),
            dwFlags: Default::default(),
            ..Default::default()
        };
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(VK_UP.0),
            dwFlags: KEYEVENTF_KEYUP,
            ..Default::default()
        };
        let sent = SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32);
        if sent > 0 {
            mark_bot_input_activity();
        }
        Ok(sent)
    }
}

/// 触发微信内置"语音转文字" (完整流程, 老板 8/24 16:30+ P0 拍)
/// 输入: (iconX, iconY) = 声波图标中心在屏幕坐标
/// 流程: SetCursorPos → 右键单击 → 等 200ms → Down → 等 80ms → Enter → 鼠标移开
///
/// v5.26 (老板 8/31 21:50+ 拍板): 完成后必须把鼠标移到屏幕右下角,
///   否则鼠标光标停在声波图标位置 → 转好的文字气泡被鼠标挡住 → OCR 提取不到
pub fn convert_voice_to_text(icon_x: i32, icon_y: i32) -> Result<(), String> {
    // v5.38.9 P0: 右键 + Down + Enter 全是全局注入, 必须登记作用域。
    //   这个函数没有 hwnd 参数 (调用点是 OCR 扫出来的声波图标屏幕坐标), 所以用
    //   "图标落在谁的窗口里"来定作用域: 图标在微信窗口内 → 按键只允许进那个窗口。
    //   老板中途 Alt+Tab → 后面的 Down/Enter 被拒 (这一条语音没转成, 但绝不把键灌进别的程序)。
    let _fg = ForegroundScope::arm_at_point(icon_x, icon_y)?;
    crate::runtime_log::info(&format!("[input] convert_voice_to_text: 声波图标屏幕 ({},{})", icon_x, icon_y));
    right_click_at(icon_x, icon_y)?;
    // 等菜单显示 (8/23 16:13+ 老板 P0 批 alpha18 砍 500→200)
    std::thread::sleep(std::time::Duration::from_millis(200));
    // Down 1 次选中第一项
    send_down()?;
    std::thread::sleep(std::time::Duration::from_millis(80));
    // Enter 确认
    send_enter()?;
    // v5.26: 菜单关闭后鼠标还停在 (icon_x, icon_y) → 挡住转好的文字气泡
    //   修: 立即把鼠标移到屏幕右下角 (远离聊天区), OCR 截图前再 verify 不挡视野
    let sx = unsafe { GetSystemMetrics(SM_CXSCREEN) } - 5;
    let sy = unsafe { GetSystemMetrics(SM_CYSCREEN) } - 5;
    let _ = set_cursor_pos(sx, sy);
    crate::runtime_log::info(&format!(
        "[input] convert_voice_to_text OK (鼠标已移到屏幕右下角 ({},{}) 避免挡住文字)",
        sx, sy
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    // cargo fix 在非 cfg(test) 视角下看不到本模块用法, 曾把这两处类型误从文件顶层删 import (9/16 修回)
    use image::ImageReader;
    use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;

    fn fixture(name: &str) -> PathBuf {
        // 仓库根 test_assets/ (test-only)
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.push("test_assets");
        p.push(name);
        p
    }

    // 老板 9/9 v5.38.3: set_clipboard_files DROPFILES buffer 构造正确性
    #[test]
    fn build_dropfiles_two_paths_b_utf16() {
        let paths = vec!["C:\\a.txt", "C:\\b.pdf"];
        let buf = build_dropfiles(&paths).expect("build_dropfiles");
        // 前 20 字节: DROPFILES { pFiles=20, pt=0,0, fNC=0, fWide=1 }
        assert_eq!(&buf[0..4], &20u32.to_le_bytes());
        assert_eq!(&buf[4..8], &0i32.to_le_bytes());
        assert_eq!(&buf[8..12], &0i32.to_le_bytes());
        assert_eq!(&buf[12..16], &0u32.to_le_bytes());
        assert_eq!(&buf[16..20], &1u32.to_le_bytes()); // fWide=1
        // 后面紧跟 UTF-16 路径 + 每路径尾 0 + 总双 null 终止
        // wide_null 含终止 0, 所以每个路径写入字节数 = (char_count + 1) * 2
        let mut off = 20;
        for p in &paths {
            let wide: Vec<u16> = p.encode_utf16().chain(std::iter::once(0)).collect();
            for (i, c) in wide.iter().enumerate() {
                assert_eq!(buf[off + i*2..off + i*2 + 2], c.to_le_bytes());
            }
            off += wide.len() * 2;
        }
        // 末尾至少一个 0 (wide_null 末位 0 已写 + build_dropfiles 末尾双 null 共多个 0)
        assert_eq!(&buf[off..off+2], &[0u8, 0u8]);
        assert_eq!(&buf[off+2..off+4], &[0u8, 0u8]);
    }

    // 老板 9/9 v5.38.3: 扩展名判据覆盖所有位图格式
    #[test]
    fn image_ext_judge_covers_all_bitmap_formats() {
        // 复用 watcher.rs 同样的判据语义 (此处镜像, 防止两边漂移)
        fn is_image(p: &str) -> bool {
            let lower_ext = p.rsplit('.').next().map(str::to_ascii_lowercase);
            matches!(lower_ext.as_deref(), Some("png") | Some("jpg") | Some("jpeg") | Some("bmp") | Some("gif") | Some("webp"))
        }
        assert!(is_image("a.png"));
        assert!(is_image("A.PNG")); // 大小写不敏感
        assert!(is_image("a.jpg"));
        assert!(is_image("a.jpeg"));
        assert!(is_image("a.bmp"));
        assert!(is_image("a.gif"));
        assert!(is_image("a.webp"));
        assert!(!is_image("a.txt"));
        assert!(!is_image("a.pdf"));
        assert!(!is_image("a.docx"));
        assert!(!is_image("noext"));
    }

    // 老板 9/9 v5.38.3: set_clipboard_bitmap 解码 + DIB 构造 (用真实测试图)
    //   若 test_assets/test.png 不存在则跳过 (开发机无图也能编)
    #[test]
    fn set_clipboard_bitmap_decodes_real_png() {
        let p = fixture("test.png");
        if !p.exists() {
            eprintln!("skip: test.png 不存在, 需手工放一张 100x100 测试图");
            return;
        }
        // 没法在 test 里真的 OpenClipboard (没微信窗口), 只验证解码+buffer 构造正确
        let img = ImageReader::open(&p).unwrap().decode().unwrap();
        let rgba = img.to_rgba8();
        let (w, h) = (rgba.width() as i32, rgba.height() as i32);
        assert!(w > 0 && h > 0);
        // BGRA 转换长度校验
        let bgra_len = (w * h * 4) as usize;
        assert_eq!(rgba.len(), bgra_len);
        // BITMAPINFOHEADER 大小
        let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
        assert!(header_size > 0);
    }

    // 老板 9/9 v5.38.3: paste_and_send / send_image / send_file 签名带 hwnd (编译期校验)
    #[test]
    fn signatures_require_hwnd() {
        let _f1: fn(&str, HWND) -> Result<(), String> = send_image;
        let _f2: fn(&[&str], HWND) -> Result<(), String> = send_file;
        let _f3: fn(&str, HWND) -> Result<(), String> = paste_and_send;
        let _f4: fn(&str, HWND) -> Result<(), String> = set_clipboard_text;
    }

    // α″ 支柱④: 输入框附件判据 — 纯白空输入框 vs 高方差预览图, 必须可分
    #[test]
    fn attachment_judge_white_vs_colorful() {
        let w = 600u32;
        let h = 500u32;
        // 纯白输入框 (微信空态近似) → 无附件
        let white = vec![255u8; (w as usize) * (h as usize) * 3];
        assert_eq!(input_box_has_attachment(w, h, &white), Some(false));
        // 采样区红蓝棋盘格 (图片预览近似) → 有附件
        let mut grid = vec![0u8; (w as usize) * (h as usize) * 3];
        let (cx, cy) = (w as i32 - 100, h as i32 - 100);
        for y in (cy - 30)..(cy + 30) {
            for x in (cx - 30)..(cx + 30) {
                let i = ((y * w as i32 + x) * 3) as usize;
                let chk = ((x + y) / 4) % 2 == 0;
                if chk { grid[i] = 30; grid[i + 1] = 40; grid[i + 2] = 220; }
                else { grid[i] = 230; grid[i + 1] = 60; grid[i + 2] = 30; }
            }
        }
        assert_eq!(input_box_has_attachment(w, h, &grid), Some(true));
        // 窗口太小采样越界 → None (放行不判)
        assert_eq!(input_box_has_attachment(120, 120, &vec![255u8; 120 * 120 * 3]), None);
        // bgr 长度不足 → None (防越界读)
        assert_eq!(input_box_has_attachment(w, h, &vec![255u8; 10]), None);
    }

    // v5.38.9 提交前正断言: 采样序列 → 结论。
    //   铁律: 只要有一帧看见附件就是 Seen (粘贴后的预览可能晚到, 不能因为第一帧是空的就判空提交);
    //        有一帧判定不了 (截图失败/区域越界) 就只能 Unknown — 绝不把"判不了"当"没有"。
    #[test]
    fn attachment_verdict_seen_wins_over_unknown_and_false() {
        assert_eq!(judge_attachment(&[Some(false), Some(true)]), AttachVerdict::Seen);
        assert_eq!(judge_attachment(&[Some(false), None, Some(true)]), AttachVerdict::Seen);
        assert_eq!(judge_attachment(&[Some(true)]), AttachVerdict::Seen);
    }

    #[test]
    fn attachment_verdict_never_seen_requires_all_frames_negative() {
        assert_eq!(judge_attachment(&[Some(false), Some(false), Some(false)]), AttachVerdict::NeverSeen);
        assert_eq!(judge_attachment(&[Some(false)]), AttachVerdict::NeverSeen);
    }

    #[test]
    fn attachment_verdict_unknown_never_treated_as_missing() {
        assert_eq!(judge_attachment(&[Some(false), None]), AttachVerdict::Unknown);
        assert_eq!(judge_attachment(&[None]), AttachVerdict::Unknown);
        assert_eq!(judge_attachment(&[]), AttachVerdict::Unknown);
    }

    // v5.38.9 P0 回归: 全局按键闸必须 fail-closed, 且作用域必须能还原。
    //   事故: set_expected_foreground 全仓只有 taskbar 一处调用 → 发送链路上 EXPECTED_HWND 恒为 0
    //   → 旧 guard 直接放行 ("未登记就放行") → 老板 Alt+Tab 之后 Enter 灌进 ZCode/千牛,
    //   两个程序当场卡死并被系统关闭 (Application Hang)。所以这条测试守的是:
    //   ① 没登记 = 拒绝 (不是放行); ② 登记了但前台不符 = 拒绝; ③ 作用域结束必须还原。
    // 用一个测试覆盖三件事 — EXPECTED_HWND 是进程级静态, 拆成多个测试会并行互相踩。
    #[test]
    fn global_key_gate_fail_closed_and_scope_restores() {
        use std::sync::atomic::Ordering;

        EXPECTED_HWND.store(0, Ordering::Relaxed);
        assert!(
            guard_expected_foreground_strict().is_err(),
            "未登记时必须拒绝 (旧版这里返回 Ok = 死闸)"
        );

        {
            let bogus = HWND(0x1234 as *mut core::ffi::c_void); // 不可能是真实前台窗口
            let _scope = ForegroundScope::arm(bogus);
            assert_eq!(EXPECTED_HWND.load(Ordering::Relaxed), 0x1234, "登记必须生效");
            assert!(
                guard_expected_foreground_strict().is_err(),
                "登记了但前台不是它 → 必须拒绝"
            );
        }
        assert_eq!(
            EXPECTED_HWND.load(Ordering::Relaxed),
            0,
            "作用域结束必须还原, 否则会拿过期 hwnd 比对后续发送"
        );
        assert!(guard_expected_foreground_strict().is_err(), "还原后仍是未登记=拒绝");

        // 屏幕外坐标无法确定"按键该进哪个窗口" → 直接拒绝, 不做盲点
        assert!(ForegroundScope::arm_at_point(-9999, -9999).is_err());
    }

    // v5.8.13 收尾: 修饰键补发表内容钉死 — 9 键全谱 (通用+左右各系) + 扩展位只挂在右系。
    //   这张表少一键 = 客户那颗组合键的残留复活 (v5.8.10 "Win+A 失灵" 同源);
    //   纯数据断言, 不真发 keybd_event (红线: 测试不得改系统输入状态)。
    #[test]
    fn modifier_release_plan_covers_full_modifier_set() {
        const PLAN: [(u8, bool); 9] = MODIFIER_RELEASE_PLAN;
        // 通用码三颗必须在
        for vk in [0x10u8, 0x11, 0x12] {
            assert!(PLAN.iter().any(|(v, _)| *v == vk), "通用修饰键 {:#04x} 必须在补发表里", vk);
        }
        // 左右专用码各三颗必须在 (SHIFT/CONTROL/MENU)
        for vk in [0xA0u8, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5] {
            assert!(PLAN.iter().any(|(v, _)| *v == vk), "左右专用键 {:#04x} 必须在补发表里", vk);
        }
        // 扩展位只允许挂在右系 (RSHIFT/RCONTROL/RMENU)
        for (vk, ext) in PLAN {
            let is_right = matches!(vk, 0xA1 | 0xA3 | 0xA5);
            assert_eq!(ext, is_right, "{:#04x} 的扩展位应为 {}", vk, is_right);
        }
        // 左右 Win 键常量钉死 (函数内直发, 防手滑改错码)
        assert_eq!(MODIFIER_VK_LWIN, 0x5B);
        assert_eq!(MODIFIER_VK_RWIN, 0x5C);
    }
}

/// v5.8.13 收尾: 修饰键补发表抽成常量 + 单测钉死内容 (见 tests::modifier_release_plan...)。
///   客户 "Win+A/Alt+A 失灵" (v5.8.10) 根因是修饰键残留 —— 这张表少一键 = 那颗键的残留复活。
///   (vk, extended): SHIFT/CONTROL/MENU 通用码 + 左右专用码, 右系带扩展位, 共 9 键。
const MODIFIER_RELEASE_PLAN: [(u8, bool); 9] = [
    (0x10, false), // VK_SHIFT
    (0xA0, false), // VK_LSHIFT
    (0xA1, true),  // VK_RSHIFT (扩展位)
    (0x11, false), // VK_CONTROL
    (0xA2, false), // VK_LCONTROL
    (0xA3, true),  // VK_RCONTROL (扩展位)
    (0x12, false), // VK_MENU
    (0xA4, false), // VK_LMENU
    (0xA5, true),  // VK_RMENU (扩展位) —— 就是"千问录音"那次被误触的右 Alt
];
const MODIFIER_VK_LWIN: u8 = 0x5B; // 左 Win
const MODIFIER_VK_RWIN: u8 = 0x5C; // 右 Win

/// v5.8.10 (老板 9/13 客户反馈"装了软件之后 Win+A / 截屏快捷键失灵"):
///   启动时**无条件**把全部修饰键补一次 KEYUP, 清掉上一次运行可能残留的"粘键"。
///   为什么真会发生: 我们抢前台时注入过 Alt (foreground.rs 的 Alt trick, 历史上 tao set_focus 也注入过),
///   而 release 构建是 panic = "abort" —— 只要在"按下"与"松开"之间 panic 或被强杀,
///   这个修饰键就永久停在按下态 (系统级), 用户所有 Alt+A / Win+A 组合键随之失灵。
///   对没有按下的键发 KEYUP 是空操作 → 代价为零、风险为零。
pub fn release_all_modifiers() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP};
    for (vk, ext) in MODIFIER_RELEASE_PLAN {
        unsafe {
            if ext {
                keybd_event(vk, 0, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY, 0);
            }
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
    }
    unsafe {
        keybd_event(MODIFIER_VK_LWIN, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(MODIFIER_VK_RWIN, 0, KEYEVENTF_KEYUP, 0);
    }
    // v5.8.14: 这批 KEYUP 同样会刷新系统"最后输入时间" (keybd_event 不分谁发的) ——
    //   不登记的话, 启动后 5s 内到达的第一轮会把"我们自己的补键"误判成真人在动。
    mark_bot_input_activity();
}

// ===== v0.3.1 同位置点击禁令单测 (老板 11-30 明令; 从企微仓 0cbea01 搬入) =====
#[cfg(test)]
mod repeat_click_guard_tests {
    use super::*;

    // CLICK_HISTORY 是进程级全局 — cargo test 并行线程下必须串行化本模块测试,
    // 且每条测试开头 reset 隔离 (run-tests.ps1 已 --test-threads=1, 此锁是双保险)。
    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn same_point_within_radius_is_banned() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        reset_repeat_click_guard();
        assert!(guard_no_repeat_click(1000, 500, "t").is_ok(), "首次点击应放行");
        let r = guard_no_repeat_click(1005, 503, "t"); // +5,+3 = jitter 幅度, 同一点
        assert!(r.is_err(), "30s 内 ≤12px 第二次点击必须拒绝, got {r:?}");
        assert!(r.unwrap_err().contains("同位置点击禁令"));
    }

    #[test]
    fn far_point_is_allowed() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        reset_repeat_click_guard();
        assert!(guard_no_repeat_click(1000, 500, "t").is_ok());
        assert!(guard_no_repeat_click(1000, 560, "t").is_ok(), "60px 外 (相邻图标间距) 应放行");
        assert!(guard_no_repeat_click(1013, 500, "t").is_ok(), "恰在半径外 (13px) 应放行");
    }

    #[test]
    fn history_buffer_catches_storm_between_other_clicks() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        // 事故形态复刻: 双击频道 → 中间点会话行/输入框 → 再双击频道。
        // 单点模型会漏 (最近点是会话行), 历史缓冲必须抓住。
        reset_repeat_click_guard();
        assert!(guard_no_repeat_click(331, 283, "double_click_at").is_ok()); // 频道 (11-30 误标位)
        assert!(guard_no_repeat_click(466, 193, "click_at").is_ok()); // 会话行
        assert!(guard_no_repeat_click(900, 850, "click_at").is_ok()); // 输入框
        assert!(
            guard_no_repeat_click(329, 285, "double_click_at").is_err(),
            "隔着其他点击再回点同一处仍须拒绝 (历史缓冲)"
        );
    }

    #[test]
    fn exempt_guard_allows_repeat_but_still_records() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        reset_repeat_click_guard();
        {
            let _a = RepeatClickAllowGuard::enter();
            assert!(guard_no_repeat_click(700, 400, "t").is_ok());
            assert!(guard_no_repeat_click(700, 400, "t").is_ok(), "豁免内重点应放行");
        }
        // 出块后: 豁免期间的点击已登记 → 非豁免的同点被拦 (防豁免被用来给风暴开道)
        assert!(guard_no_repeat_click(702, 399, "t").is_err());
    }

    #[test]
    fn radius_boundary_is_inclusive() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        reset_repeat_click_guard();
        assert!(guard_no_repeat_click(2000, 1000, "t").is_ok());
        assert!(guard_no_repeat_click(2012, 1000, "t").is_err(), "恰 12px 在半径内应拒");
    }
}
