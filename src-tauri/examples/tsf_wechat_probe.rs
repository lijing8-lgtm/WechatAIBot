// TSF real-probe against Weixin.exe (Win32 desktop WeChat) — v3
// 修复 v2 两个 bug:
//   1) 截图上下颠倒: GetDIBits info 头给了负高度 (top-down) 而 BMP 文件头声明正高度 (bottom-up)
//   2) BitBrowser 抢焦点: 用 AttachThreadInput 强制前台 + 发送前二次校验, 不是 WeChat 就中止
// 流程: 最小化竞品 → 找 WeChat 主窗 → 强制前台 → 点 96% 输入行 → 空格+退格激活输入会话
//       → tsf_send_with_guard (生产原路径) → PrintWindow 全窗截图

use std::time::{Duration, Instant};

extern "system" {
    fn EnumWindows(lpEnumFunc: unsafe extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn GetWindowTextW(hwnd: isize, lp: *mut u16, n: i32) -> i32;
    fn GetWindowRect(hwnd: isize, rect: *mut RECT) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn SetForegroundWindow(hwnd: isize) -> i32;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    fn BringWindowToTop(hwnd: isize) -> i32;
    fn AttachThreadInput(idAttach: u32, idAttachTo: u32, fAttach: i32) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn mouse_event(flags: u32, dx: i32, dy: i32, data: u32, extra: isize);
    fn keybd_event(bVk: u8, bScan: u8, dwFlags: u32, dwExtra: isize);
    fn GetForegroundWindow() -> isize;
    fn PrintWindow(hwnd: isize, hdc: isize, flags: u32) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }

// --- 进程名查缓存 (避免每次 EnumWindows 回调都起 powershell) ---
use std::collections::HashMap;
use std::sync::Mutex;
static PID_NAME: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

fn pid_name(pid: u32) -> String {
    let mut cache = PID_NAME.lock().unwrap();
    let map = cache.get_or_insert_with(HashMap::new);
    if let Some(n) = map.get(&pid) {
        return n.clone();
    }
    let name = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &format!("(Get-Process -Id {pid} -EA 0).ProcessName")])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_lowercase())
        .unwrap_or_default();
    map.insert(pid, name.clone());
    name
}

unsafe fn find_wechat_windows() -> Vec<(isize, String, RECT, i32)> {
    unsafe extern "system" fn cb(hwnd: isize, lparam: isize) -> i32 {
        if IsWindowVisible(hwnd) == 0 { return 1; }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 { return 1; }
        if pid_name(pid) != "weixin" { return 1; }
        let mut tb = [0u16; 256];
        let n = GetWindowTextW(hwnd, tb.as_mut_ptr(), 256);
        let title = String::from_utf16_lossy(&tb[..n as usize]);
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r);
        let area = (r.right - r.left) * (r.bottom - r.top);
        (&mut *(lparam as *mut Vec<(isize, String, RECT, i32)>)).push((hwnd, title, r, area));
        1
    }
    let mut out: Vec<(isize, String, RECT, i32)> = Vec::new();
    EnumWindows(cb, (&mut out) as *mut _ as isize);
    out
}

unsafe fn minimize_competitors() {
    unsafe extern "system" fn cb(hwnd: isize, _lparam: isize) -> i32 {
        if IsWindowVisible(hwnd) == 0 { return 1; }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 { return 1; }
        let name = pid_name(pid);
        // IsWindowVisible 会把已最小化窗口也算 true, ShowWindow(MINIMIZE) 幂等无害
        if ["bitbrowser", "qqbrowser", "msedge", "chrome", "firefox"].iter().any(|c| name.contains(c)) {
            ShowWindow(hwnd, 6); // SW_MINIMIZE
        }
        1
    }
    EnumWindows(cb, 0);
}

/// 强制前台 (经典 AttachThreadInput 法): 普通/SetForegroundWindow 在前台进程拒绝让位时静默失败,
/// 先把自己线程挂到前台窗口线程的输入队列再调, 成功率接近 100%
unsafe fn force_foreground(hwnd: isize) -> bool {
    let mut fg_pid: u32 = 0;
    let fg_thread = GetWindowThreadProcessId(GetForegroundWindow(), &mut fg_pid);
    let my_thread = GetCurrentThreadId();
    AttachThreadInput(my_thread, fg_thread, 1);
    ShowWindow(hwnd, 9); // SW_RESTORE
    BringWindowToTop(hwnd);
    let ok = SetForegroundWindow(hwnd);
    AttachThreadInput(my_thread, fg_thread, 0);
    std::thread::sleep(Duration::from_millis(300));
    GetForegroundWindow() == hwnd && ok != 0
}

fn save_full_window_screenshot(hwnd: isize, path: &str) -> Result<usize, String> {
    unsafe {
        extern "system" {
            fn GetDC(hwnd: isize) -> isize;
            fn CreateCompatibleDC(hdc: isize) -> isize;
            fn CreateCompatibleBitmap(hdc: isize, w: i32, h: i32) -> isize;
            fn SelectObject(hdc: isize, h: isize) -> isize;
            fn DeleteObject(h: isize) -> i32;
            fn DeleteDC(hdc: isize) -> i32;
            fn ReleaseDC(hwnd: isize, hdc: isize) -> i32;
            fn GetDIBits(hdc: isize, hbm: isize, start: u32, lines: u32, bits: *mut u8, info: *mut u8, usage: u32) -> i32;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r);
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w <= 0 || h <= 0 { return Err(format!("bad rect {w}x{h}")); }

        let screen_dc = GetDC(0);
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        let old = SelectObject(mem_dc, bmp);
        let pw_ok = PrintWindow(hwnd, mem_dc, 2); // PW_RENDERFULLCONTENT
        SelectObject(mem_dc, old);

        // 24bpp bottom-up (与 BMP 文件头正高度声明一致 — v2 的颠倒 bug 就是这里给了负数)
        let row_bytes = ((w * 3 + 3) / 4) * 4;
        let img_size = (row_bytes * h) as usize;
        let mut info = Vec::<u8>::with_capacity(40);
        info.extend_from_slice(&40u32.to_le_bytes());
        info.extend_from_slice(&(w as i32).to_le_bytes());
        info.extend_from_slice(&(h as i32).to_le_bytes()); // 正 = bottom-up, 与文件头一致
        info.extend_from_slice(&1u16.to_le_bytes());
        info.extend_from_slice(&24u16.to_le_bytes());
        info.extend_from_slice(&0u32.to_le_bytes());
        info.extend_from_slice(&(img_size as u32).to_le_bytes());
        info.extend_from_slice(&2835u32.to_le_bytes());
        info.extend_from_slice(&2835u32.to_le_bytes());
        info.extend_from_slice(&0u32.to_le_bytes());
        info.extend_from_slice(&0u32.to_le_bytes());

        let mut pixels = vec![0u8; img_size];
        let gd = GetDIBits(mem_dc, bmp, 0, h as u32, pixels.as_mut_ptr(), info.as_mut_ptr(), 0);

        let file_size = 14 + 40 + img_size;
        let mut buf = Vec::with_capacity(file_size);
        buf.extend_from_slice(b"BM");
        buf.extend_from_slice(&(file_size as u32).to_le_bytes());
        buf.extend_from_slice(&[0u8; 4]);
        buf.extend_from_slice(&(54u32).to_le_bytes());
        buf.extend_from_slice(&info);

        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(0, screen_dc);

        if pw_ok == 0 || gd == 0 {
            return Err(format!("PrintWindow={pw_ok} GetDIBits={gd}"));
        }
        // 手拼文件头后补像素 (info 头直接复用)
        buf.extend_from_slice(&pixels);
        std::fs::write(path, &buf).map_err(|e| e.to_string())?;
        Ok(buf.len())
    }
}

fn main() {
    println!("=== [1] 最小化竞品浏览器 ===");
    unsafe { minimize_competitors(); }

    println!("=== [2] 找 WeChat 主窗 ===");
    let wins = unsafe { find_wechat_windows() };
    let Some((hwnd, title, rect, _)) = wins.iter().max_by_key(|(_, _, _, a)| *a).cloned() else {
        println!("FAILED: 无可见微信窗口");
        return;
    };
    println!("selected hwnd=0x{:X} title='{}' rect=({},{},{},{})", hwnd as u32, title, rect.left, rect.top, rect.right, rect.bottom);

    println!("=== [3] 强制前台 + 二次校验 ===");
    let fg_ok = unsafe { force_foreground(hwnd) };
    println!("force_foreground: {fg_ok}");
    if !fg_ok {
        println!("FAILED: 前台抢不到, 中止 (不往不确定的窗口注入文本)");
        return;
    }

    // 恢复后重抓 rect (最小化窗口 GetWindowRect 返回 -32000 假坐标, 恢复动画需要时间)
    let rect = unsafe {
        let mut r = RECT::default();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            GetWindowRect(hwnd, &mut r);
            if r.left > -30000 && (r.right - r.left) > 200 {
                break r;
            }
            if Instant::now() >= deadline {
                break r;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    };
    if rect.left <= -30000 {
        println!("FAILED: 窗口未能从最小化恢复 rect=({},{},{},{})", rect.left, rect.top, rect.right, rect.bottom);
        return;
    }
    println!("restored rect=({},{},{},{})", rect.left, rect.top, rect.right, rect.bottom);

    println!("=== [4] 点击 96% 输入行 + 空格/退格激活输入会话 ===");
    unsafe {
        let cx = (rect.left + rect.right) / 2;
        let cy = rect.top + (rect.bottom - rect.top) * 96 / 100;
        SetCursorPos(cx, cy);
        std::thread::sleep(Duration::from_millis(120));
        mouse_event(0x0002, 0, 0, 0, 0);
        mouse_event(0x0004, 0, 0, 0, 0);
        println!("clicked ({cx},{cy})");
        std::thread::sleep(Duration::from_millis(500));

        // 空格 + 退格: WeChat 输入框 TSF 文档默认只读 (TF_E_READONLY), 有输入会话才可写
        keybd_event(0x20, 0, 0, 0);
        keybd_event(0x20, 0, 2, 0);
        std::thread::sleep(Duration::from_millis(80));
        keybd_event(0x08, 0, 0, 0);
        keybd_event(0x08, 0, 2, 0);
        std::thread::sleep(Duration::from_millis(400));
    }

    // 发送前最后一刻再校验一次前台 (BitBrowser 曾在点击后瞬间抢回)
    unsafe {
        if GetForegroundWindow() != hwnd {
            println!("FAILED: 点击后前台被抢走, 中止");
            return;
        }
    }

    println!("=== [5] ImeGuard + TSF 注入 (生产 tsf_send_with_guard) ===");
    let t0 = Instant::now();
    let result = wechat_ai_bot_lib::tsf_send_with_guard("【微客AI真机验收】TSF通道文本可见性测试");
    println!("tsf_send_with_guard: {}ms", t0.elapsed().as_millis());
    println!("RESULT: {result}");

    println!("=== [6] 全窗截图 ===");
    std::thread::sleep(Duration::from_millis(800));
    match save_full_window_screenshot(hwnd, "D:\\WechatAIBot-Rust\\data\\wechat_tsf_final.bmp") {
        Ok(n) => println!("saved {} ({} bytes)", r"D:\WechatAIBot-Rust\data\wechat_tsf_final.bmp", n),
        Err(e) => println!("screenshot FAIL: {e}"),
    }

    let _ = std::io::Write::flush(&mut std::io::stdout());
}
