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
use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
use windows::Win32::System::DataExchange::{OpenClipboard, EmptyClipboard, SetClipboardData, CloseClipboard};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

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
        // 🔴 P0 bug (8/25 11:55 老板审): HWND::null_mut() 会被其他 app 抢, 应传 main_window hwnd
        if OpenClipboard(HWND(std::ptr::null_mut())).is_err() {
            crate::runtime_log::err("[input] OpenClipboard failed (可能被其他 app 占用)");
            return Err("OpenClipboard failed".to_string());
        }
        let _ = EmptyClipboard();
        // CF_UNICODETEXT = 13
        // windows 0.58 没 impl From<HGLOBAL> for HANDLE, 走 raw cast
        let handle = HANDLE(std::mem::transmute_copy(&hmem));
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
        let handle = HANDLE(std::mem::transmute_copy(&hmem));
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
pub fn set_cursor_pos(x: i32, y: i32) -> Result<(), String> {
    unsafe {
        if let Err(e) = SetCursorPos(x, y) {
            return Err(format!("SetCursorPos failed: ({},{}) {}", x, y, e));
        }
        Ok(())
    }
}

/// 真实鼠标右键单击 (mouse_event 老 API, 老板 8/14 16:41+ 拍板"必须真实鼠标")
/// 调用前必须先 SetCursorPos 到目标位置
pub fn right_click_at(x: i32, y: i32) -> Result<(), String> {
    unsafe {
        if let Err(e) = SetCursorPos(x, y) {
            return Err(format!("SetCursorPos failed: ({},{}) {}", x, y, e));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        // windows crate 0.58 mouse_event 签名: (MOUSE_EVENT_FLAGS, i32 dx, i32 dy, i32 dwdata, usize dwextrainfo)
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
const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;

/// 真实鼠标左键单击 (鼠标物理移动 + 真 click, 对标 alpha9 L97-125)
/// 输入: 屏幕坐标 (物理像素)
pub fn click_at(x: i32, y: i32) -> Result<(), String> {
    crate::runtime_log::info(&format!("[input] click_at ({},{})", x, y));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SYSTEM_METRICS_INDEX,
        };

        let screen_w = GetSystemMetrics(SYSTEM_METRICS_INDEX(SM_CXSCREEN as i32));
        let screen_h = GetSystemMetrics(SYSTEM_METRICS_INDEX(SM_CYSCREEN as i32));
        if screen_w <= 0 || screen_h <= 0 {
            crate::runtime_log::err("[input] GetSystemMetrics 失败");
            return Err("GetSystemMetrics 失败".into());
        }
        // ABSOLUTE 坐标 (按 65535 比例, 跨 DPI 缩放稳定)
        let abs_x = (x as i64 * 65535 / screen_w as i64) as i32;
        let abs_y = (y as i64 * 65535 / screen_h as i64) as i32;

        // 1) 物理移动光标
        mouse_event(
            MOUSE_EVENT_FLAGS(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE),
            abs_x, abs_y, 0, 0,
        );
        std::thread::sleep(std::time::Duration::from_millis(100));

        // 2) 真 click (DOWN + UP, 100% 真鼠标事件)
        mouse_event(
            MOUSE_EVENT_FLAGS(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_ABSOLUTE),
            abs_x, abs_y, 0, 0,
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
        mouse_event(
            MOUSE_EVENT_FLAGS(MOUSEEVENTF_LEFTUP | MOUSEEVENTF_ABSOLUTE),
            abs_x, abs_y, 0, 0,
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
        crate::runtime_log::info("[input] click_at OK");
        Ok(())
    }
}

/// 真实鼠标双击 (对标 alpha9 WechatInputSimulator.DoubleClickAt L132-163)
/// 微信 4.1 logo 按钮单击没反应, 必须双击才能切到带红点的下一个对话
/// 双击 = 4 个事件: DOWN, UP, DOWN, UP
pub fn double_click_at(x: i32, y: i32) -> Result<(), String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SYSTEM_METRICS_INDEX,
        };

        let screen_w = GetSystemMetrics(SYSTEM_METRICS_INDEX(SM_CXSCREEN as i32));
        let screen_h = GetSystemMetrics(SYSTEM_METRICS_INDEX(SM_CYSCREEN as i32));
        if screen_w <= 0 || screen_h <= 0 {
            return Err("GetSystemMetrics 失败".into());
        }
        let abs_x = (x as i64 * 65535 / screen_w as i64) as i32;
        let abs_y = (y as i64 * 65535 / screen_h as i64) as i32;

        // 1) 物理移动
        mouse_event(
            MOUSE_EVENT_FLAGS(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE),
            abs_x, abs_y, 0, 0,
        );
        std::thread::sleep(std::time::Duration::from_millis(100));

        // 2) 双击 (DOWN, UP, DOWN, UP)
        for i in 0..4 {
            let flag = if i % 2 == 0 { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP };
            mouse_event(
                MOUSE_EVENT_FLAGS(flag | MOUSEEVENTF_ABSOLUTE),
                abs_x, abs_y, 0, 0,
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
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
/// 流程: SetCursorPos → 右键单击 → 等 200ms → Down → 等 80ms → Enter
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
    crate::runtime_log::info("[input] convert_voice_to_text OK");
    Ok(())
}
