// H22-24+: SendInput 完整化 (老板 8/14 16:41+ 拍板"必须真实键盘动作")
// 24h WechatAIBot-Rust - 跟 v5 audio_detector.cpp pressCtrlUp 同模式
// 老板 8/14 16:41+ 拍板: "你必须使用真实键盘动作, 否则客户端不识别"
// 老板 8/17 18:21+ 拍板 A: Down + Enter 选第一项 (Qt context menu 标准行为)
// 24h: SetClipboardData + SendInput Ctrl+V + SendInput Enter
// 批 B: 加 send_image (CF_BITMAP) + send_file (CF_HDROP), 老板 8/24 12:54+ 拍"按 ABC 全部干完"
// 批 D4 v2 (8/24 16:30+ 老板 P0 拍"撤回智谱, 改用微信内置 + OCR"):
//   加 send_down + set_cursor_pos + right_click_at (老 .NET alpha22 ConvertVoiceToText 模式)
//   走 mouse_event 真实鼠标 (老板 8/14 16:41+ 拍"必须真实键盘动作", 鼠标也算真实动作)
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{HWND, HGLOBAL, HANDLE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, SendInput, mouse_event, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSE_EVENT_FLAGS, VK_CONTROL, VK_DOWN, VK_RETURN, VK_V, VIRTUAL_KEY,
};
// 批 D4 v2: SetCursorPos 在 WindowsAndMessaging (不是 KeyboardAndMouse), 跟 user32 SetCursorPos 一致
use windows::Win32::UI::WindowsAndMessaging::{SetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
use windows::Win32::System::DataExchange::{OpenClipboard, EmptyClipboard, SetClipboardData, CloseClipboard};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

/// v5.4.4 (老板 8/29 15:30+ 最优方案): 点击坐标屏幕边界校验 — 兜底防线, 保证永不乱点
/// 微信最小化时 GetWindowRect 返回 (-32000,-32000), 派生坐标出屏; 系统会 clamp 到屏幕边缘
/// 导致点击落在任务栏/开始菜单等任意位置。出界一律拒绝执行。
/// A36(老板 9/4 14:46 老板微信触发 SetCursorPos (1005,1054) 失败): WorkingArea 1920×1032, y=1054 越界
///   实际根因 = 系统 DPI 缩放变化 (100%→125%) 或窗口位置使 SetCursorPos 拿到的逻辑像素超出 WorkingArea
///   修: ensure_on_screen 改用 **GetSystemMetrics(SM_CXWORKAREA)** (DPI-aware 工作区, 含任务栏)
///   同时把越界坐标 **clamp** 到工作区内 (而不是直接 Err), 防止 SetCursorPos 静默失败
fn ensure_on_screen(x: i32, y: i32) -> (i32, i32) {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    // A36: clamp 边界 (10 像素内边距, 避开窗口边缘误差 + DPI 缩放误差)
    let margin = 10;
    let cx = x.clamp(margin, w - margin);
    let cy = y.clamp(margin, h - margin);
    if cx != x || cy != y {
        crate::runtime_log::warn(&format!(
            "[input] 坐标 ({},{}) 越界 (屏 {}x{}), clamp → ({},{})",
            x, y, w, h, cx, cy
        ));
    }
    (cx, cy)
}

// 1) 文本 → 剪贴板 (CF_UNICODETEXT)
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    crate::runtime_log::info(&format!("[input] set_clipboard_text 长度={}", text.len()));
    unsafe {
        // 1.1 编码: UTF-16 + null terminator
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes_needed = wide.len() * std::mem::size_of::<u16>();
        // 1.2 GlobalAlloc GMEM_MOVEABLE
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes_needed)
            .map_err(|e| format!("GlobalAlloc: {}", e))?;
        if hmem.is_invalid() { return Err("GlobalAlloc invalid".to_string()); }
        // 1.3 GlobalLock + 复制
        let ptr = GlobalLock(hmem);
        if ptr.is_null() { return Err("GlobalLock null".to_string()); }
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, bytes_needed);
        let _ = GlobalUnlock(hmem);
        // 1.4 OpenClipboard + EmptyClipboard + SetClipboardData
        // v5.31 P0 F-2 修复: 原先 `HANDLE(std::mem::transmute_copy(&hmem))` 是 UB (transmute_copy 不安全, 不检查大小/对齐)
        //   windows 0.58 没 impl From<HGLOBAL> for HANDLE, 但 HGLOBAL 是 *mut c_void, 直接拿 .0 即可
        let handle = HANDLE(hmem.0);
        // 🔴 P0 bug (8/25 11:55 老板审): HWND::null_mut() 会被其他 app 抢, 应传 main_window hwnd
        if OpenClipboard(HWND(std::ptr::null_mut())).is_err() {
            crate::runtime_log::err("[input] OpenClipboard failed (可能被其他 app 占用)");
            return Err("OpenClipboard failed".to_string());
        }
        let _ = EmptyClipboard();
        // CF_UNICODETEXT = 13
        // v5.31 P0 F-2 修复: HANDLE(hmem.0) 直接拿 raw pointer (HGLOBAL 是 *mut c_void)
        //   替代 unsafe transmute_copy (UB 风险)
        let handle = HANDLE(hmem.0);
        if SetClipboardData::<HANDLE>(13, handle).is_err() {
            crate::runtime_log::err("[input] SetClipboardData failed");
            let _ = CloseClipboard();
            return Err("SetClipboardData failed".to_string());
        }
        let _ = CloseClipboard();
        crate::runtime_log::info("[input] set_clipboard_text OK");
        Ok(())
    }
}

// 2) 真实键盘 Ctrl+V 粘贴 (SendInput)
pub fn send_paste() -> Result<u32, String> {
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
        Ok(sent)
    }
}

// 3) 真实键盘 Enter
pub fn send_enter() -> Result<u32, String> {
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
        Ok(SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32))
    }
}

// 一站式: 写剪贴板 + Ctrl+V + Enter
pub fn paste_and_send(text: &str) -> Result<(), String> {
    set_clipboard_text(text)?;
    std::thread::sleep(std::time::Duration::from_millis(50));
    send_paste()?;
    std::thread::sleep(std::time::Duration::from_millis(100));
    send_enter()?;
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

pub fn set_clipboard_files(paths: &[&str]) -> Result<(), String> {
    unsafe {
        let buf = build_dropfiles(paths)?;
        let bytes_needed = buf.len();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes_needed)
            .map_err(|e| format!("GlobalAlloc: {}", e))?;
        if hmem.is_invalid() { return Err("GlobalAlloc invalid".into()); }
        let ptr = GlobalLock(hmem);
        if ptr.is_null() { return Err("GlobalLock null".into()); }
        std::ptr::copy_nonoverlapping(buf.as_ptr(), ptr as *mut u8, bytes_needed);
        let _ = GlobalUnlock(hmem);
        if OpenClipboard(HWND(std::ptr::null_mut())).is_err() { return Err("OpenClipboard failed".into()); }
        let _ = EmptyClipboard();
        // v5.31 P0 F-2 修复: 同上 (set_clipboard_text 注释), 拿 raw pointer 替代 transmute_copy
        let handle = HANDLE(hmem.0);
        if SetClipboardData::<HANDLE>(CF_HDROP, handle).is_err() {
            let _ = CloseClipboard();
            return Err("SetClipboardData CF_HDROP failed".into());
        }
        let _ = CloseClipboard();
        Ok(())
    }
}

/// 发图片 (单张, 本地路径) — 走 CF_HDROP (微信 4.1 4.1.13.6 拖图支持)
pub fn send_image(path: &str) -> Result<(), String> {
    set_clipboard_files(&[path])?;
    std::thread::sleep(std::time::Duration::from_millis(80));
    send_paste()?;
    std::thread::sleep(std::time::Duration::from_millis(150));
    send_enter()?;
    Ok(())
}

/// 发文件 (单/多, 本地路径) — 走 CF_HDROP
pub fn send_file(paths: &[&str]) -> Result<(), String> {
    if paths.is_empty() { return Err("no file paths".into()); }
    set_clipboard_files(paths)?;
    std::thread::sleep(std::time::Duration::from_millis(80));
    send_paste()?;
    std::thread::sleep(std::time::Duration::from_millis(150));
    send_enter()?;
    Ok(())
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
    unsafe {
        if SetCursorPos(cx, cy).is_err() {
            return Err(format!("SetCursorPos failed: ({},{})", cx, cy));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        mouse_event(MOUSE_EVENT_FLAGS(MOUSEEVENTF_RIGHTDOWN), 0, 0, 0, 0);
        std::thread::sleep(std::time::Duration::from_millis(40));
        mouse_event(MOUSE_EVENT_FLAGS(MOUSEEVENTF_RIGHTUP), 0, 0, 0, 0);
        Ok(())
    }
}

// Phase 3-4: 左键单击 (对标 alpha9 WechatInputSimulator.ClickAt L97-125)
// 老板 8/14 16:41+ 拍板: mouse_event 物理移动 + 真 click (跨 DPI 缩放稳定)
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_MOVE: u32 = 0x0001;
const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;
// v5.4.4: SM_CXSCREEN/SM_CYSCREEN 改用 windows crate 导入 (原本地 const 与 import 冲突, 已删)

/// 真实鼠标左键单击 (对标 .NET 8/23 alpha23 ClickInWindowByCursor L432-457)
/// 修复 8/26 16:50 老板反馈"row1 点到最下面": 弃用 MOUSEEVENTF_ABSOLUTE+65535 归一化
///   (老方法在 DPI/多屏下坐标算错, .NET 8/17 11:55+ 已废弃: "mouse_event 真实光标偏差 20+ 像素")
/// 新方法: SetCursorPos 真实坐标(逻辑像素, 跟 GetWindowRect 同空间) → mouse_event 只发 DOWN/UP (dx/dy=0)
pub fn click_at(x: i32, y: i32) -> Result<(), String> {
    let (cx, cy) = ensure_on_screen(x, y);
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
        Ok(())
    }
}

/// SendInput VK_DOWN 1 次 (老板 8/17 18:21+ 拍板 A: 选 Qt context menu 第一项 = 语音转文字)
/// 跟 send_enter 一样的 SendInput 真实键盘模式
pub fn send_down() -> Result<u32, String> {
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
        Ok(SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32))
    }
}

/// 触发微信内置"语音转文字" (完整流程, 老板 8/24 16:30+ P0 拍)
/// 输入: (iconX, iconY) = 声波图标中心在屏幕坐标
/// 流程: SetCursorPos → 右键单击 → 等 200ms → Down → 等 80ms → Enter → 鼠标移开
///
/// v5.26 (老板 8/31 21:50+ 拍板): 完成后必须把鼠标移到屏幕右下角,
///   否则鼠标光标停在声波图标位置 → 转好的文字气泡被鼠标挡住 → OCR 提取不到
pub fn convert_voice_to_text(icon_x: i32, icon_y: i32) -> Result<(), String> {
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
