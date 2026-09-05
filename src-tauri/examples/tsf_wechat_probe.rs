// Copy of tsf_e2e_probe but without notepad spawn — uses whatever is already foreground.
// Run after manually setting WeChat foreground (via PowerShell SetForegroundWindow + click).

extern "system" {
    fn GetForegroundWindow() -> isize;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
}

use std::time::{Duration, Instant};

fn main() {
    println!("=== [1] Verify foreground is Weixin.exe ===");
    unsafe {
        let fg = GetForegroundWindow();
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, &mut pid);
        let pname = std::process::Command::new("powershell")
            .args(&["-NoProfile", "-Command", &format!("(Get-Process -Id {} -ErrorAction SilentlyContinue).ProcessName", pid)])
            .output();
        let pname_str = pname.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        println!("foreground hwnd=0x{:X} pid={} name={}", fg as u32, pid, pname_str);
        if !pname_str.to_lowercase().contains("weixin") {
            println!("FAILED: foreground is not Weixin. Set WeChat foreground first.");
            return;
        }
    }

    println!("=== [2] ImeGuard + TSF 注入 (生产同款 tsf_send_with_guard) ===");
    let t0 = Instant::now();
    let result = wechat_ai_bot_lib::tsf_send_with_guard("TSF v5.5.5-poc2 验收 2026-09-05 21:55");
    let elapsed = t0.elapsed().as_millis();
    println!("tsf_send_with_guard: {}ms", elapsed);
    println!("RESULT: {}", result);

    println!("=== [3] ImeDiagLog tail (C:\\Users\\Public\\weike_ime_dll.log) ===");
    std::thread::sleep(Duration::from_millis(1500));
    match std::fs::read_to_string("C:\\Users\\Public\\weike_ime_dll.log") {
        Ok(s) => {
            println!("file exists, size = {} bytes", s.len());
            let tail = if s.len() > 5000 { &s[s.len() - 5000..] } else { &s[..] };
            println!("---tail---\n{}", tail);
        }
        Err(e) => println!("read fail: {} (file not yet written)", e),
    }

    println!("=== [4] runtime.log tail ([send] lines + ImeDiagLog mentions) ===");
    let path = "D:\\WechatAIBot-Rust\\data\\runtime.log";
    match std::fs::read_to_string(path) {
        Ok(s) => {
            let recent: Vec<&str> = s.lines().rev().take(80).collect();
            println!("---last 80 lines---");
            for line in recent.into_iter().rev() {
                if line.contains("[send]") || line.contains("TSF") || line.contains("ImeGuard") || line.contains("ime_switcher") || line.contains("[p4]") {
                    println!("{}", line);
                }
            }
        }
        Err(e) => println!("read fail: {}", e),
    }
}
