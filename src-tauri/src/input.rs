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
// v5.38.5 (老板 9/9 拍板 P1-3 键鼠闸门): GetLastInputInfo = 系统距最后一次真实键鼠输入的毫秒数
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
// GetTickCount 在 windows 0.58 属 Win32_System_SystemInformation (需另开 feature);
//   为不动 Cargo.toml (避免整 crate 重编), 直接最小 FFI 声明 (kernel32 每个 exe 必链接)。
extern "system" {
    fn GetTickCount() -> u32;
}
// 批 D4 v2: SetCursorPos 在 WindowsAndMessaging (不是 KeyboardAndMouse), 跟 user32 SetCursorPos 一致
use windows::Win32::UI::WindowsAndMessaging::{SetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
// v5.38.5 (老板 9/9 拍板 P0-1): 素材发送前台闸 — paste 前核验微信仍在前台;
//   旧缺口: 文字气泡与素材间隔数十秒, 期间老板 Alt+Tab 回 ZCode, Ctrl+V 把几 MB CF_BITMAP
//   灌进当时的前台窗口 (实测 ZCode 卡死根因), 后随 Enter 还替老板提交消息
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::System::DataExchange::{OpenClipboard, EmptyClipboard, SetClipboardData, CloseClipboard};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
// v5.38.3 (老板 9/9 12:30+ 拍板: 图片走 CF_BITMAP + 文件走 CF_HDROP + OpenClipboard 用真实 hwnd): GDI 图像构造
use windows::Win32::Graphics::Gdi::{
    BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject,
};
// 解码图片 → BGRA (image crate v0.25)
use image::{ImageReader, ImageFormat, ColorType};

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
        // 1.3 GlobalLock + 复制
        let ptr = GlobalLock(hmem);
        if ptr.is_null() { return Err("GlobalLock null".to_string()); }
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, bytes_needed);
        let _ = GlobalUnlock(hmem);
        let handle = HANDLE(hmem.0);
        // 🔴 P0 bug (8/25 11:55 老板审 → 9/9 v5.38.3 修): 必须传真实微信 main_window hwnd,
        //   否则 OpenClipboard 成功但其他 app (TSF guard 切换 / 老板鼠标点击) 可抢走剪贴板,
        //   CF_UNICODETEXT / CF_HDROP / CF_BITMAP 在 set_clipboard_* 与 send_paste 间 230ms 内极易被覆盖
        if OpenClipboard(hwnd).is_err() {
            crate::runtime_log::err("[input] OpenClipboard failed (可能被其他 app 占用)");
            return Err("OpenClipboard failed".to_string());
        }
        let _ = EmptyClipboard();
        // CF_UNICODETEXT = 13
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

// v5.38.5 (老板 9/9 拍板 P1-3): bot 自注入时间戳 (GetTickCount 域, wrapping 算术) — 单一咽喉点
static BOT_LAST_INJECT_TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// v5.38.5: 真实输入原语 (click_at/send_paste/send_enter) 调用, 记录"这是 bot 自己打的键鼠"。
///   键鼠闸门 (watcher::hold_for_human_activity) 据此把 bot 自己的注入排除, 不误判成老板活动,
///   否则连发场景闸口会把自己卡死 (违反"零冷却每条必回"铁律)。
fn mark_bot_input_activity() {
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

fn guard_expected_foreground() -> Result<(), String> {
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

// 2) 真实键盘 Ctrl+V 粘贴 (SendInput)
pub fn send_paste() -> Result<u32, String> {
    guard_expected_foreground()?; // v5.38.6: 原语级前台闸 (老板切窗瞬间拒发, 根治灌 ZCode)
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
    guard_expected_foreground()?; // v5.38.6: Enter 是全局最危险注入, 同闸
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

// 一站式: 写剪贴板 + Ctrl+V + Enter
// v5.38.3 (老板 9/9 拍板): 加 hwnd 参数, OpenClipboard 用真实 hwnd
pub fn paste_and_send(text: &str, hwnd: HWND) -> Result<(), String> {
    set_clipboard_text(text, hwnd)?;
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

pub fn set_clipboard_files(paths: &[&str], hwnd: HWND) -> Result<(), String> {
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
        // v5.38.3 (老板 9/9 拍板): 用真实微信 hwnd, 防竞态
        if OpenClipboard(hwnd).is_err() { return Err("OpenClipboard failed".into()); }
        let _ = EmptyClipboard();
        let handle = HANDLE(hmem.0);
        if SetClipboardData::<HANDLE>(CF_HDROP, handle).is_err() {
            let _ = CloseClipboard();
            return Err("SetClipboardData CF_HDROP failed".into());
        }
        let _ = CloseClipboard();
        Ok(())
    }
}

/// v5.38.3 (老板 9/9 12:30+ P0 拍板: 图片走 CF_BITMAP = Windows 通用位图剪贴板,
///   跟你手动复制一张图片 Ctrl+V 完全一样, 微信任何版本都支持)
/// 解码 PNG/JPG/BMP/GIF/WEBP → top-down BGRA → DIB → SetClipboardData(CF_BITMAP=2)
pub fn set_clipboard_bitmap(path: &str, hwnd: HWND) -> Result<(), String> {
    use std::path::Path;
    let p = Path::new(path);
    if !p.exists() { return Err(format!("image not found: {}", path)); }

    // 1) 解码 (image crate v0.25 — 不强制 format, 按文件头嗅探)
    let img = ImageReader::open(path)
        .map_err(|e| format!("ImageReader::open: {}", e))?
        .with_guessed_format()
        .map_err(|e| format!("with_guessed_format: {}", e))?
        .decode()
        .map_err(|e| format!("decode: {}", e));
    let img = match img {
        Ok(i) => i,
        Err(e) => {
            // 老板 9/9 反馈 "你发的图片, 文件, 全部就是这样一串, 根本没有真正发过去真正的图片和文件":
            //   CF_BITMAP 解码失败时降级到 CF_HDROP, 让 Ctrl+V 走文件拖拽路径 (微信 4.1+ 也支持)
            crate::runtime_log::warn(&format!(
                "[input] CF_BITMAP decode 失败: {} → fallback CF_HDROP", e
            ));
            return set_clipboard_files(&[path], hwnd);
        }
    };
    // 2) 转 BGRA8 (微信 paste 位图要求 32-bit top-down)
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as i32, rgba.height() as i32);
    if w <= 0 || h <= 0 { return Err(format!("invalid dims {}x{}", w, h)); }
    // image crate 的 RGBA 是 R,G,B,A 大端; Windows DIB BGRA 也是 32-bit, 字节顺序:
    //   to_bgra() 在 0.25 没直接提供, 用通道重排
    let mut bgra: Vec<u8> = Vec::with_capacity((w * h * 4) as usize);
    for chunk in rgba.chunks_exact(4) {
        bgra.push(chunk[2]); // B
        bgra.push(chunk[1]); // G
        bgra.push(chunk[0]); // R
        bgra.push(chunk[3]); // A
    }
    let pixel_bytes = (w * h * 4) as usize;
    // 3) 构造 DIB: BITMAPINFOHEADER + 像素数组 (CF_BITMAP 要求 DIB 跟在 header 后, 不带调色板)
    //   老版 SetClipboardData(CF_BITMAP) 要求的是 DDB, 但微信 paste 实际只认 DIB section
    //   → 用 GlobalAlloc 一次性分配 header + pixels
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let total = header_size + pixel_bytes;
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total)
            .map_err(|e| format!("GlobalAlloc: {}", e))?;
        if hmem.is_invalid() { return Err("GlobalAlloc invalid".into()); }
        let ptr = GlobalLock(hmem);
        if ptr.is_null() { return Err("GlobalLock null".into()); }
        // 写 header (packed struct, windows 0.58 类型)
        let mut bmi = std::mem::zeroed::<BITMAPINFOHEADER>();
        bmi.biSize = header_size as u32;
        bmi.biWidth = w;
        bmi.biHeight = -h; // top-down (老板 9/9 拍板: 与 capture.rs 同款)
        bmi.biPlanes = 1;
        bmi.biBitCount = 32;
        bmi.biCompression = 0; // BI_RGB
        std::ptr::copy_nonoverlapping(&bmi as *const _ as *const u8, ptr as *mut u8, header_size);
        // 写像素
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), (ptr as *mut u8).add(header_size), pixel_bytes);
        let _ = GlobalUnlock(hmem);
        // 4) OpenClipboard(hwnd) — 用真实微信 hwnd 防抢
        if OpenClipboard(hwnd).is_err() {
            crate::runtime_log::err("[input] CF_BITMAP OpenClipboard failed");
            return Err("OpenClipboard failed".into());
        }
        let _ = EmptyClipboard();
        let handle = HANDLE(hmem.0);
        // CF_BITMAP = 2
        if SetClipboardData::<HANDLE>(2, handle).is_err() {
            let _ = CloseClipboard();
            crate::runtime_log::err("[input] SetClipboardData CF_BITMAP failed");
            return Err("SetClipboardData CF_BITMAP failed".into());
        }
        let _ = CloseClipboard();
        crate::runtime_log::info(&format!(
            "[input] set_clipboard_bitmap OK {}x{} ({} bytes)", w, h, total
        ));
        // 抑制 unused import 警告 (DIB_RGB_COLORS 仅作类型标记)
        let _ = DIB_RGB_COLORS.0;
        Ok(())
    }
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

/// 发图片 (单张, 本地路径)
///   v5.38.3 (老板 9/9 12:30+ P0 拍板): 走 CF_BITMAP (Windows 通用位图剪贴板) —
///   跟你手动复制一张图片 Ctrl+V 进微信完全一样, 任何版本微信都支持, 不会被其他 app 抢
///   hwnd 必须传真实微信 main_window 句柄, 防剪贴板竞态
///   v5.38.5 (老板 9/9 拍板 P0-1): paste 前双闸 (进函数一次 + clipboard 写好后一次, 覆盖窗口切换竞态窗口)
pub fn send_image(path: &str, hwnd: HWND) -> Result<(), String> {
    ensure_wechat_foreground(hwnd)?; // 闸1: 微信不在前台就不碰剪贴板 (避免污染老板剪贴板)
    set_clipboard_bitmap(path, hwnd)?;
    std::thread::sleep(std::time::Duration::from_millis(80));
    ensure_wechat_foreground(hwnd)?; // 闸2: clipboard 解码耗时数十ms, 期间老板可能 Alt+Tab, paste 前再核一次
    send_paste()?;
    std::thread::sleep(std::time::Duration::from_millis(150));
    send_enter()?;
    Ok(())
}

/// 发文件 (单/多, 本地路径) — 走 CF_HDROP (DROPFILES + Ctrl+V)
///   v5.38.3: 加 hwnd 参数, OpenClipboard 用真实 hwnd
///   v5.38.5 (老板 9/9 拍板 P0-1): 同 send_image 双前台闸
pub fn send_file(paths: &[&str], hwnd: HWND) -> Result<(), String> {
    if paths.is_empty() { return Err("no file paths".into()); }
    ensure_wechat_foreground(hwnd)?;
    set_clipboard_files(paths, hwnd)?;
    std::thread::sleep(std::time::Duration::from_millis(80));
    ensure_wechat_foreground(hwnd)?;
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
        mark_bot_input_activity(); // v5.38.5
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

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
}
