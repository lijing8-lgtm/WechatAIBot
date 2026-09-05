// v5.5.5 TSF 通道端到端验证探针 (验收物, 不进安装包)
//
// 用生产代码原路径跑完整链路:
//   1) ime_register::ensure_registered  — 首启自注册 (模拟客户机新装)
//   2) 起 Notepad + 前台 (模拟微信输入框聚焦)
//   3) ime_switcher::activate_wechat_ai — 发送前切「微客 AI 输入」(ImeGuard 同款)
//   4) tsf_client::submit_text_via_tsf  — 管道注入 (前台 pid/tid 定位管道)
//   5) 恢复原输入法
// 期望: 步骤 4 返回 Committed, Notepad 出现注入文本
//
// 运行: cargo run --release --example tsf_e2e_probe
// 前置: WechatAIBotIme64.dll 与探针同目录 (cp tsf-ime/WechatAIBotIme64.dll target/release/examples/)

use std::io::Write as _;
use std::process::Command;
use std::time::Duration;

fn main() {
    println!("=== [1] 自注册 ===");
    match wechat_ai_bot_lib::ime_register_ensure() {
        Ok(outcome) => println!("ensure_registered: {outcome:?}"),
        Err(e) => println!("ensure_registered (继续测试): {e}"),
    }

    println!("=== [2] Notepad 前台 + 真实点击编辑区 ===");
    let mut child = Command::new("notepad").spawn().expect("spawn notepad");
    std::thread::sleep(Duration::from_millis(1200));
    let hwnd = unsafe { windows_get_foreground() };
    let (pid, tid) = unsafe { windows_pid_tid(hwnd) };
    println!("notepad pid={pid} tid={tid} hwnd=0x{hwnd:X?}");
    unsafe { windows_set_foreground(hwnd) };
    std::thread::sleep(Duration::from_millis(400));
    // 对齐生产发送链路: click_at 物理点击输入框 → TSF 文档焦点 (SetForegroundWindow
    // 对 WinUI/Win11 notepad 不一定给编辑框键盘焦点 → GetFocus 文档为空 → E_FAIL)
    let (cx, cy) = unsafe { windows_window_center(hwnd) };
    unsafe { windows_left_click(cx, cy) };
    println!("clicked at ({cx},{cy})");
    std::thread::sleep(Duration::from_millis(300));

    println!("=== [3+4] ImeGuard 切输入法 + TSF 管道注入 (生产同款流程) ===");
    let t0 = std::time::Instant::now();
    let result = wechat_ai_bot_lib::tsf_send_with_guard("TSF通道E2E验证OK-905");
    println!("submit 耗时: {}ms (含切输入法)", t0.elapsed().as_millis());
    match result.as_str() {
        "Committed" => println!("RESULT: Committed ✓ (文本已插入前台窗口)"),
        other => println!("RESULT: {other}"),
    }

    println!("=== [5] 恢复 ===");
    println!("notepad 留开供人工截图验收 (pid={pid})");
    let _ = child.id();
    let _ = std::io::stdout().flush();
}

// --- 精简 Win32 胶水 (探针专用) ---
fn windows_get_foreground() -> isize {
    extern "system" {
        fn GetForegroundWindow() -> isize;
    }
    unsafe { GetForegroundWindow() }
}

fn windows_set_foreground(hwnd: isize) {
    extern "system" {
        fn SetForegroundWindow(hwnd: isize) -> i32;
    }
    unsafe { SetForegroundWindow(hwnd) };
}

unsafe fn windows_pid_tid(hwnd: isize) -> (u32, u32) {
    extern "system" {
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    }
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    (pid, tid)
}

unsafe fn windows_window_center(hwnd: isize) -> (i32, i32) {
    #[repr(C)]
    struct RECT {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    extern "system" {
        fn GetWindowRect(hwnd: isize, rect: *mut RECT) -> i32;
    }
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    unsafe { GetWindowRect(hwnd, &mut r) };
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

unsafe fn windows_left_click(x: i32, y: i32) {
    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }
    extern "system" {
        fn SetCursorPos(x: i32, y: i32) -> i32;
        fn mouse_event(flags: u32, dx: i32, dy: i32, data: u32, extra: isize) -> ();
    }
    unsafe {
        SetCursorPos(x, y);
        std::thread::sleep(Duration::from_millis(60));
        mouse_event(0x0002, 0, 0, 0, 0); // LEFTDOWN
        mouse_event(0x0004, 0, 0, 0, 0); // LEFTUP
    }
}
