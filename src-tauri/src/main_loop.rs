// H22-24+ 主循环: 音频 fire → 截图 → 屏幕识别 → 白名单 → KB/AI → 发送
// 24h WechatAIBot-Rust - 老板 8/15 13:33+ 拍板白名单 (自动回复必须严格匹配)
// 老板 8/14 16:41+ 拍板"必须真实键盘动作, 否则客户端不识别" (SendInput + keybd_event)
// 批 D4 v2 (8/24 16:30+ 老板 P0 拍"撤回智谱, 改用微信内置 + OCR"):
//   整图倒序扫声波图标 → 右键 → Down+Enter → 等 2s → 重截 OCR → 用转文字结果当 query
// v5.2 (8/24 23:16+ 老板拍执行):
//   - 抽 process_once() 供 音频事件 + 立即回复 复用
//   - 全流程状态 emit (等待/识别/思考/回复/跳过/失败) 到前端
use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::status::{BotStatusKind, STATUS};

// 加载声波图标模板 (从 data/templates/wechat_voice_icon.png, 30x34 PNG, 679 字节)
fn load_voice_icon_template() -> Option<image::GrayImage> {
    let path = crate::screenshot::data_path("templates/wechat_voice_icon.png");
    if !path.exists() {
        eprintln!("[loop] 声波模板不存在: {}", path.display());
        return None;
    }
    let img = image::open(&path).ok()?.to_luma8();
    eprintln!("[loop] 声波模板加载: {}x{}", img.width(), img.height());
    Some(img)
}

/// 完整处理一次消息 (截图→识别→名单→KB/AI→发送)
/// 音频 fire 事件 + 立即回复按钮 都调这个
/// 返回 (chat_title, reply_text) 或 Err
pub fn process_once() -> Result<(String, String), String> {
    // 1) 截全屏
    STATUS.publish(BotStatusKind::Working, "正在识别消息...");
    let cap = crate::screenshot::capture_primary()
        .map_err(|e| { STATUS.publish(BotStatusKind::Error, "屏幕截图失败"); e })?;

    // 2) 屏幕识别 (第一遍: 拿 chat title 给白名单用)
    let lines = crate::ocr::ocr_run(&cap.bgr, cap.width as i32, cap.height as i32)
        .map_err(|e| { STATUS.publish(BotStatusKind::Error, "消息识别失败"); e })?;
    eprintln!("[loop] 屏幕识别 {} 行", lines.len());
    for l in &lines {
        eprintln!("[loop]   \"{}\" @({},{})", l.text, l.x, l.y);
    }

    // 3) 白名单 (OCR 第一行作为 chat title 试探)
    let first = lines.first().ok_or_else(|| {
        STATUS.publish(BotStatusKind::Warn, "未识别到消息内容");
        "无识别结果".to_string()
    })?;
    if !crate::whitelist::is_in_whitelist(&first.text) {
        eprintln!("[loop] 第一行不是白名单 chat, 跳过");
        STATUS.publish(BotStatusKind::Idle, "不在名单，已跳过");
        return Err("不在白名单".into());
    }

    // 4) D4 v2: 整图倒序扫声波图标 (语音消息处理)
    let mut query: String = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
    if let Some(tmpl) = load_voice_icon_template() {
        if let Some((icon_x, icon_y)) = crate::pipeline::find_voice_icon_inverted_y(
            &tmpl, &cap.gray, cap.width, cap.height,
        ) {
            STATUS.publish(BotStatusKind::Working, "收到语音，正在转文字...");
            eprintln!("[loop] 找到最下面未转声波图标 全屏 ({},{}), 触发微信内置转文字", icon_x, icon_y);
            if let Err(e) = crate::input::convert_voice_to_text(icon_x, icon_y) {
                eprintln!("[loop] convert_voice_to_text 失败: {}, 走文本 query", e);
            } else {
                std::thread::sleep(Duration::from_millis(2000));
                let cap2 = crate::screenshot::capture_primary()
                    .map_err(|e| { STATUS.publish(BotStatusKind::Error, "语音转文字失败"); e })?;
                let lines2 = crate::ocr::ocr_run(&cap2.bgr, cap2.width as i32, cap2.height as i32)
                    .map_err(|e| { STATUS.publish(BotStatusKind::Error, "语音转文字失败"); e })?;
                if lines2.is_empty() {
                    query = "[语音消息, 未能识别内容]".to_string();
                } else {
                    let mut peer_lines: Vec<&crate::ocr::OcrLine> = lines2.iter().collect();
                    peer_lines.sort_by_key(|l| std::cmp::Reverse(l.y));
                    query = peer_lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
                    eprintln!("[loop] 转文字 OCR {} 行, query='{}'", lines2.len(), query);
                }
            }
        }
    }

    // 5) KB 检索 (统一检索通用+自动 KB) + AI 调用 (media_refs)
    let chat_id = format!("wechat:{}", first.text);
    let kb_hits = crate::kb::kb_search_unified(&query, 3);
    let kb_answer = kb_hits.first().map(|h| h.entry.a.clone());
    STATUS.publish(BotStatusKind::Working, "AI 思考中...");
    let reply = crate::ai::AI_CLIENT.ai_call_media(crate::ai::AiRequest {
        query: query.clone(),
        kb_answer,
        persona: "weike_ai".to_string(),
        chat_id,
        reply_style: "warm".to_string(),
        ai_name: "小智".to_string(),
    })
    .map_err(|e| { STATUS.publish(BotStatusKind::Warn, "AI 服务繁忙，已用资料库回复"); e })?;
    eprintln!("[loop] AI 回复: {}", reply.text);

    // 5.1) AI 要发的文件/图片 → 自动发送
    if !reply.media_refs.is_empty() {
        for media_path in &reply.media_refs {
            eprintln!("[loop] AI 要求发送素材: {}", media_path);
            let full_path = crate::screenshot::data_path(media_path);
            if !full_path.exists() {
                eprintln!("[loop] 素材不存在: {}", full_path.display());
                continue;
            }
            let is_image = full_path.extension()
                .map(|e| {
                    let e = e.to_string_lossy().to_lowercase();
                    matches!(e.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp")
                })
                .unwrap_or(false);
            if is_image {
                if let Err(e) = crate::input::send_image(&full_path.to_string_lossy()) {
                    eprintln!("[loop] 发图失败: {}", e);
                } else {
                    eprintln!("[loop] 素材图片已发: {}", full_path.display());
                }
            } else if let Err(e) = crate::input::send_file(&[&full_path.to_string_lossy()]) {
                eprintln!("[loop] 发文件失败: {}", e);
            } else {
                eprintln!("[loop] 素材文件已发: {}", full_path.display());
            }
        }
    }

    // 6) 发送: SetClipboardData + Ctrl+V + Enter (老板 8/14 16:41+ 拍板"必须真实键盘")
    if let Err(e) = crate::input::paste_and_send(&reply.text) {
        STATUS.publish(BotStatusKind::Error, "回复发送失败");
        eprintln!("[loop] 发送失败: {}", e);
        return Err(e);
    }
    eprintln!("[loop] 已 SetClipboard + SendInput Ctrl+V + Enter, 发送 reply 成功");
    STATUS.publish(BotStatusKind::Success, "已回复");
    Ok((first.text.clone(), reply.text))
}

// 主循环线程: 收到 audio fire 事件后处理
pub fn start_loop(rx: Receiver<crate::audio::AudioEvent>) {
    std::thread::spawn(move || {
        eprintln!("[loop] 主循环启动: 监听 audio fire");
        STATUS.publish(BotStatusKind::Idle, "正在等待消息...");
        for event in rx {
            if event.kind != "fire" { continue; }
            eprintln!("[loop] FIRE 触发 peak={:.3} dur={}ms, 进入 pipeline", event.peak, event.duration_ms);
            if let Err(e) = process_once() {
                eprintln!("[loop] 处理结束(跳过或失败): {}", e);
            }
            STATUS.publish(BotStatusKind::Idle, "正在等待消息...");
        }
        eprintln!("[loop] 主循环退出");
        STATUS.publish(BotStatusKind::Idle, "已停止运行");
    });
}
