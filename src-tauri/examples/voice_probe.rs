// v5.9.0 语音全链真机验证:
//   0) 唤微信前台 + OCR 认当前会话头, 必须是「文件传输助手」才准发 (老板铁律: 不发真实客户)
//   1) 处理链素材 → 走生产代理 enroll (客户端零key路径) → profile 落盘
//   2) synthesize 短句 → 虚拟声卡定向播放 + 右Alt 录制发送 (PoC 时序 1:1)
// 用法: voice_probe send "要发的话"
use wechat_ai_bot_lib::voice_probe_api as vp;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();

    // 兜底路径: `voice_probe file <录音.wav>` 跑同一条素材处理链
    if arg == "file" {
        let src = std::env::args().nth(2).unwrap_or_default();
        println!("=== 导入素材: {src} ===");
        match vp::process_file(&src) {
            Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
            Err(e) => {
                println!("FAILED: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if arg == "dump" {
        match wechat_ai_bot_lib::probe_dump_upload() {
            Ok(p) => println!("DUMP_OK {p}"),
            Err(e) => { println!("DUMP_FAIL: {e}"); std::process::exit(1); }
        }
        return;
    }

    if arg != "send" {
        eprintln!("用法: voice_probe send \"文本\" | voice_probe file <录音.wav>");
        std::process::exit(2);
    }
    let text = std::env::args().nth(2).unwrap_or_else(|| "您好，这是一条微客AI语音功能测试消息。".into());

    // ---- 0) 微信窗口 + 会话头安全闸 ----
    let hwnd = match wechat_ai_bot_lib::probe_hwnd() {
        Some(h) => h,
        None => { println!("ABORT: 未找到微信主窗口"); std::process::exit(1); }
    };
    println!("[0] 微信窗口已找到");
    if !wechat_ai_bot_lib::probe_foreground(hwnd) {
        println!("ABORT: 微信无法激活到前台");
        std::process::exit(1);
    }
    std::thread::sleep(std::time::Duration::from_millis(800));

    // OCR 认会话头 (窗口顶部标题条 = 当前打开的聊天名)
    let models = wechat_ai_bot_lib::probe_models_dir();
    if let Err(e) = wechat_ai_bot_lib::probe_ocr_init(&models) {
        println!("ABORT: OCR 初始化失败 ({e}) —— 无法确认当前会话, 拒绝盲发");
        std::process::exit(1);
    }
    match wechat_ai_bot_lib::probe_chat_title(hwnd) {
        Ok(title) => {
            println!("[0] 当前会话头: [{title}]");
            if !title.contains("文件传输助手") {
                println!("ABORT: 当前会话不是文件传输助手, 按铁律拒绝发送 (不发真实客户消息)");
                std::process::exit(1);
            }
        }
        Err(e) => {
            println!("ABORT: 会话头识别失败 ({e}) —— 拒绝盲发");
            std::process::exit(1);
        }
    }

    // ---- 1) 云端复刻 (走生产代理; 素材用处理链产物) ----
    // 若 profile 里已有 voice_id 就跳过登记 (百炼音色额度有限, 别重复烧)
    let prof = wechat_ai_bot_lib::probe_voice_profile_get();
    if prof["cloned_voice_id"].as_str().unwrap_or("").is_empty() {
        println!("[1] 素材未登记过 → 走代理 enroll …");
        match vp::enroll() {
            Ok(v) => println!("[1] enroll OK: {}", v),
            Err(e) => { println!("ABORT: enroll 失败: {e}"); std::process::exit(1); }
        }
    } else {
        println!("[1] 已有音色: {} (跳过登记)", prof["voice"].as_str().unwrap_or(""));
    }

    // ---- 2) 合成 + 发送 ----
    println!("[2] synthesize + send …");
    match wechat_ai_bot_lib::probe_voice_send(hwnd, &text) {
        Ok(secs) => println!("SEND_OK {secs:.1}s"),
        Err(e) => { println!("SEND_FAIL: {e}"); std::process::exit(1); }
    }
}
// 追加 dump 模式: 在 main 的 file 分支后加 (通过修改 arg 分发实现)
