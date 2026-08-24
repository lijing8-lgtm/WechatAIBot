// H22-24+ 主循环: 音频 fire → 截图 → OCR → 白名单 → KB/AI → 发送
// 24h WechatAIBot-Rust - 老板 8/15 13:33+ 拍板白名单 (自动回复必须严格匹配)
// 老板 8/14 16:41+ 拍板"必须真实键盘动作, 否则客户端不识别" (SendInput + keybd_event)
// 24h: 主循环框架 + 直接 SendInput 发送 (keybd_event UIPI 注意)
use std::sync::mpsc::Receiver;
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_RETURN, VIRTUAL_KEY,
};

// 主循环线程: 收到 audio fire 事件后处理
pub fn start_loop(rx: Receiver<crate::audio::AudioEvent>) {
    std::thread::spawn(move || {
        eprintln!("[loop] 主循环启动: 监听 audio fire");
        for event in rx {
            if event.kind != "fire" { continue; }
            eprintln!("[loop] FIRE 触发 peak={:.3} dur={}ms, 进入 pipeline", event.peak, event.duration_ms);
            // 1) 截全屏
            let cap = match crate::screenshot::capture_primary() {
                Ok(c) => c,
                Err(e) => { eprintln!("[loop] 截图失败: {}", e); continue; }
            };
            // 2) OCR
            let lines = match crate::ocr::ocr_run(&cap.bgr, cap.width as i32, cap.height as i32) {
                Ok(l) => l,
                Err(e) => { eprintln!("[loop] OCR 失败: {}", e); continue; }
            };
            eprintln!("[loop] OCR 识别 {} 行", lines.len());
            for l in &lines {
                eprintln!("[loop]   \"{}\" @({},{})", l.text, l.x, l.y);
            }
            // 3) 白名单 (简化: 用 OCR 第一行作为 chat title 试探)
            let first = match lines.first() {
                Some(f) => f,
                None => { eprintln!("[loop] OCR 无结果, 跳过"); continue; }
            };
            if !crate::whitelist::is_in_whitelist(&first.text) {
                eprintln!("[loop] 第一行不是白名单 chat, 跳过");
                continue;
            }
            // 4) KB 检索 + AI 调用 (批 A v2: 走真实端点)
            let query = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
            let chat_id = format!("wechat:{}", first.text);  // 用 chat title 当 chat_id
            let reply = match crate::ai::AI_CLIENT.ai_call(crate::ai::AiRequest {
                query: query.clone(),
                kb_answer: crate::kb::kb_search(&query).map(|e| e.a),
                persona: "weike_ai".to_string(),
                chat_id,
                reply_style: "warm".to_string(),
                ai_name: "小智".to_string(),
            }) {
                Ok(r) => r,
                Err(e) => { eprintln!("[loop] AI 失败: {}", e); continue; }
            };
            eprintln!("[loop] AI 回复: {}", reply);
            // 5) 发送: SetClipboardData + Ctrl+V + Enter (老板 8/14 16:41+ 拍板"必须真实键盘")
            if let Err(e) = crate::input::paste_and_send(&reply) {
                eprintln!("[loop] 发送失败: {}", e);
            } else {
                eprintln!("[loop] 已 SetClipboard + SendInput Ctrl+V + Enter, 发送 reply 成功");
            }
        }
        eprintln!("[loop] 主循环退出");
    });
}
