// 清理探针残留: 把 WeChat 输入框里的测试草稿清掉 (ctrl+A + Delete)
// 与 probe 同款: 最小化竞品 → AttachThreadInput 强制前台 → 恢复后重抓 rect → 点输入行 → 清空
use std::time::{Duration, Instant};

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(lpEnumFunc: unsafe extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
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

static PID_NAME: std::sync::Mutex<Option<std::collections::HashMap<u32, String>>> = std::sync::Mutex::new(None);
fn pid_name(pid: u32) -> String {
    let mut cache = PID_NAME.lock().unwrap();
    let map = cache.get_or_insert_with(std::collections::HashMap::new);
    if let Some(n) = map.get(&pid) { return n.clone(); }
    let name = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &format!("(Get-Process -Id {pid} -EA 0).ProcessName")])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_lowercase())
        .unwrap_or_default();
    map.insert(pid, name.clone());
    name
}

fn main() {
    unsafe {
        // 最小化竞品
        unsafe extern "system" fn min_cb(hwnd: isize, _: isize) -> i32 {
            if IsWindowVisible(hwnd) == 0 { return 1; }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 { return 1; }
            let n = pid_name(pid);
            if ["bitbrowser", "qqbrowser", "msedge", "chrome", "firefox"].iter().any(|c| n.contains(c)) {
                ShowWindow(hwnd, 6);
            }
            1
        }
        EnumWindows(min_cb, 0);
        std::thread::sleep(Duration::from_millis(300));

        // 找微信主窗 (可能最小化: 假坐标 area 很小也先选中, 后面强制前台+恢复再重抓)
        unsafe extern "system" fn find_cb(hwnd: isize, lparam: isize) -> i32 {
            if IsWindowVisible(hwnd) == 0 { return 1; }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 { return 1; }
            if pid_name(pid) != "weixin" { return 1; }
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r);
            let area = (r.right - r.left) * (r.bottom - r.top);
            if area > (&mut *(lparam as *mut (isize, i32))).1 {
                (&mut *(lparam as *mut (isize, i32))).0 = hwnd;
                (&mut *(lparam as *mut (isize, i32))).1 = area;
            }
            1
        }
        let mut best: (isize, i32) = (0, 0);
        EnumWindows(find_cb, (&mut best) as *mut _ as isize);
        let hwnd = best.0;
        if hwnd == 0 { println!("FAILED: 无微信窗口"); return; }

        // 强制前台
        let mut fg_pid: u32 = 0;
        let fg_thread = GetWindowThreadProcessId(GetForegroundWindow(), &mut fg_pid);
        let my = GetCurrentThreadId();
        AttachThreadInput(my, fg_thread, 1);
        ShowWindow(hwnd, 9);
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        AttachThreadInput(my, fg_thread, 0);
        std::thread::sleep(Duration::from_millis(500));
        if GetForegroundWindow() != hwnd { println!("FAILED: 前台"); return; }

        // 恢复后重抓 rect
        let mut r = RECT::default();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            GetWindowRect(hwnd, &mut r);
            if r.left > -30000 && (r.right - r.left) > 200 { break; }
            if Instant::now() >= deadline { break; }
            std::thread::sleep(Duration::from_millis(150));
        }
        println!("rect=({},{},{},{})", r.left, r.top, r.right, r.bottom);

        // 点输入行
        let cx = (r.left + r.right) / 2;
        let cy = r.top + (r.bottom - r.top) * 96 / 100;
        SetCursorPos(cx, cy);
        std::thread::sleep(Duration::from_millis(100));
        mouse_event(0x0002, 0, 0, 0, 0);
        mouse_event(0x0004, 0, 0, 0, 0);
        std::thread::sleep(Duration::from_millis(400));
        if GetForegroundWindow() != hwnd { println!("FAILED: 点击后前台被抢"); return; }

        // ctrl+A 全选草稿 → Delete 清空
        keybd_event(0x11, 0, 0, 0); // VK_CONTROL down
        keybd_event(0x41, 0, 0, 0); // VK_A down
        keybd_event(0x41, 0, 2, 0); // A up
        keybd_event(0x11, 0, 2, 0); // ctrl up
        std::thread::sleep(Duration::from_millis(120));
        keybd_event(0x2E, 0, 0, 0); // VK_DELETE down
        keybd_event(0x2E, 0, 2, 0); // delete up
        std::thread::sleep(Duration::from_millis(600));

        // 截图验证
        #[link(name = "user32")]
        extern "system" {
            fn GetDC(hwnd: isize) -> isize;
            fn ReleaseDC(hwnd: isize, hdc: isize) -> i32;
        }
        #[link(name = "gdi32")]
        extern "system" {
            fn CreateCompatibleDC(hdc: isize) -> isize;
            fn CreateCompatibleBitmap(hdc: isize, w: i32, h: i32) -> isize;
            fn SelectObject(hdc: isize, h: isize) -> isize;
            fn DeleteObject(h: isize) -> i32;
            fn DeleteDC(hdc: isize) -> i32;
            fn GetDIBits(hdc: isize, hbm: isize, start: u32, lines: u32, bits: *mut u8, info: *mut u8, usage: u32) -> i32;
        }
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        let sdc = GetDC(0);
        let mdc = CreateCompatibleDC(sdc);
        let bmp = CreateCompatibleBitmap(sdc, w, h);
        let old = SelectObject(mdc, bmp);
        PrintWindow(hwnd, mdc, 2);
        SelectObject(mdc, old);
        let row = ((w * 3 + 3) / 4) * 4;
        let sz = (row * h) as usize;
        let mut info = Vec::with_capacity(40);
        info.extend_from_slice(&40u32.to_le_bytes());
        info.extend_from_slice(&(w as i32).to_le_bytes());
        info.extend_from_slice(&(h as i32).to_le_bytes());
        info.extend_from_slice(&1u16.to_le_bytes());
        info.extend_from_slice(&24u16.to_le_bytes());
        info.extend_from_slice(&0u32.to_le_bytes());
        info.extend_from_slice(&(sz as u32).to_le_bytes());
        info.extend_from_slice(&2835u32.to_le_bytes());
        info.extend_from_slice(&2835u32.to_le_bytes());
        info.extend_from_slice(&0u32.to_le_bytes());
        info.extend_from_slice(&0u32.to_le_bytes());
        let mut px = vec![0u8; sz];
        GetDIBits(mdc, bmp, 0, h as u32, px.as_mut_ptr(), info.as_mut_ptr(), 0);
        let mut buf = Vec::with_capacity(14 + 40 + sz);
        buf.extend_from_slice(b"BM");
        buf.extend_from_slice(&((14 + 40 + sz) as u32).to_le_bytes());
        buf.extend_from_slice(&[0u8; 4]);
        buf.extend_from_slice(&54u32.to_le_bytes());
        buf.extend_from_slice(&info);
        buf.extend_from_slice(&px);
        DeleteObject(bmp);
        DeleteDC(mdc);
        ReleaseDC(0, sdc);
        std::fs::write(r"D:\WechatAIBot-Rust\data\wechat_tsf_cleaned.bmp", &buf).unwrap();
        println!("cleaned + screenshot saved ({} bytes)", buf.len());
    }
}
