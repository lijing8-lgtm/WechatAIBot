// 24h WechatAIBot-Rust - Tauri 2.0 + Svelte 5
// H22-24+: 主循环 + 4 大需求
// 批 A v2: AI 端点接通 (dingdong-server 5 key 池) + JWT 鉴权 + persona + 上下文
// 批 B: 多模态 (收图 vision + 收语音 + 发图 + 发文件)
// 批 C: 业务 UI (Svelte 5 7 tabs: dashboard/persona/kb/multimodal/whitelist/settings/log)
mod ai;
mod auth;
mod audio;
mod context;
mod input;
mod kb;
mod main_loop;
mod ocr;
mod pipeline;
mod screenshot;
mod updater;
mod vision;
mod whitelist;

use std::sync::mpsc;
use tauri::Manager;

#[tauri::command]
fn hello() -> String {
    "WechatAIBot-Rust H22-24+ OK".to_string()
}

#[tauri::command]
fn audio_status() -> String {
    if audio::is_running() { "running".to_string() } else { "stopped".to_string() }
}

#[tauri::command]
fn audio_start(_app: tauri::AppHandle, pid: i32) -> Result<String, String> {
    let (tx, rx) = mpsc::channel::<audio::AudioEvent>();
    crate::main_loop::start_loop(rx);
    audio::try_start(tx, pid)
}

#[tauri::command]
fn audio_start_pids(_app: tauri::AppHandle, pids: Vec<i32>) -> Result<String, String> {
    let (tx, rx) = mpsc::channel::<audio::AudioEvent>();
    crate::main_loop::start_loop(rx);
    audio::try_start_pids(pids, tx)
}

#[tauri::command]
fn audio_stop() -> Result<(), String> { audio::try_stop() }

#[tauri::command]
fn audio_stats() -> serde_json::Value {
    let (polls, fires) = audio::stats();
    serde_json::json!({ "polls": polls, "fires": fires })
}

#[tauri::command]
fn find_wechat_pids() -> Vec<i32> {
    use sysinfo::{ProcessesToUpdate, System};
    let mut sys = System::new_all();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut pids = vec![];
    for (pid, proc) in sys.processes() {
        let name = proc.name().to_string_lossy().to_lowercase();
        if name == "weixin.exe" || name == "wechat.exe" {
            pids.push(pid.as_u32() as i32);
        }
    }
    pids.sort();
    pids
}

#[tauri::command]
fn ocr_init(models_dir: String) -> Result<String, String> {
    ocr::ocr_init(&models_dir)?;
    Ok(format!("ocr ready, dir={}", models_dir))
}

#[tauri::command]
fn ocr_status() -> String {
    if ocr::ocr_ready() { "ready".to_string() } else { "not loaded".to_string() }
}

#[tauri::command]
fn screenshot() -> Result<serde_json::Value, String> {
    let cap = screenshot::capture_primary()?;
    Ok(serde_json::json!({
        "width": cap.width,
        "height": cap.height,
        "bytes": cap.bgr.len(),
    }))
}

#[tauri::command]
fn ocr_run_now() -> Result<serde_json::Value, String> {
    let cap = screenshot::capture_primary()?;
    let lines = ocr::ocr_run(&cap.bgr, cap.width as i32, cap.height as i32)?;
    Ok(serde_json::json!({
        "width": cap.width,
        "height": cap.height,
        "lines": lines,
        "count": lines.len(),
    }))
}

#[tauri::command]
fn kb_load(path: String) -> Result<String, String> {
    let n = kb::kb_load(&path)?;
    Ok(format!("loaded {} entries", n))
}

#[tauri::command]
fn kb_count() -> usize { kb::kb_count() }

#[tauri::command]
fn kb_search(query: String) -> Result<serde_json::Value, String> {
    match kb::kb_search(&query) {
        Some(e) => Ok(serde_json::to_value(e).map_err(|e| e.to_string())?),
        None => Ok(serde_json::Value::Null),
    }
}

#[tauri::command]
fn ai_call(query: String) -> Result<String, String> {
    let hit = kb::kb_search(&query);
    let kb_answer = hit.as_ref().map(|e| e.a.clone());
    // 批 A v2: 走真实端点, chat_id="manual" (UI 调时用), persona 用当前 active
    let resp = ai::AI_CLIENT.ai_call(ai::AiRequest {
        query: query.clone(),
        kb_answer,
        persona: ai::AI_CLIENT.active_persona().id,
        chat_id: format!("manual:{}", chrono_now()),
        reply_style: "warm".to_string(),
        ai_name: "小智".to_string(),
    })?;
    Ok(resp)
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tauri::command]
fn ai_login() -> Result<String, String> {
    auth::AUTH_CLIENT.login()
}

#[tauri::command]
fn ai_login_status() -> serde_json::Value {
    serde_json::json!({
        "has_token": auth::AUTH_CLIENT.ensure_token().is_ok(),
    })
}

#[tauri::command]
fn persona_list() -> Vec<ai::PersonaPreset> {
    ai::AI_CLIENT.list_presets()
}

#[tauri::command]
fn persona_active() -> ai::PersonaPreset {
    ai::AI_CLIENT.active_persona()
}

#[tauri::command]
fn persona_set_active(id: String) -> Result<String, String> {
    ai::AI_CLIENT.set_active(&id);
    Ok(id)
}

// 批 B: 多模态 4 子项 (老板 8/24 12:54+ 拍"按 ABC 全部干完")
#[tauri::command]
fn vision_describe(image_b64: String, prompt: String, max_tokens: u32) -> Result<String, String> {
    use base64::{engine::general_purpose, Engine as _};
    let bytes = general_purpose::STANDARD.decode(image_b64.as_bytes())
        .map_err(|e| format!("base64 decode: {}", e))?;
    crate::vision::describe_image(&bytes, &prompt, max_tokens)
}

#[tauri::command]
fn audio_transcribe(audio_b64: String, mime: String, prompt: String) -> Result<String, String> {
    use base64::{engine::general_purpose, Engine as _};
    let bytes = general_purpose::STANDARD.decode(audio_b64.as_bytes())
        .map_err(|e| format!("base64 decode: {}", e))?;
    crate::vision::transcribe_audio(&bytes, &mime, &prompt)
}

#[tauri::command]
fn send_image(path: String) -> Result<String, String> {
    crate::input::send_image(&path)?;
    Ok(format!("image sent: {}", path))
}

#[tauri::command]
fn send_file(paths: Vec<String>) -> Result<String, String> {
    let p: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
    crate::input::send_file(&p)?;
    Ok(format!("{} file(s) sent", p.len()))
}

#[tauri::command]
fn wl_load(path: String) -> Result<String, String> {
    whitelist::wl_load(&path)?;
    Ok("whitelist loaded".to_string())
}

#[tauri::command]
fn wl_check(chat_title: String) -> bool {
    whitelist::is_in_whitelist(&chat_title)
}

// 批 D: P1 补齐 - KB 导入/列出 + 白名单读写
#[tauri::command]
fn kb_import_json(json_str: String) -> Result<usize, String> {
    kb::kb_import_json(json_str)
}

#[tauri::command]
fn kb_list() -> Vec<kb::KbEntry> {
    kb::kb_list()
}

#[tauri::command]
fn wl_get() -> Vec<String> {
    whitelist::get_whitelist()
}

#[tauri::command]
fn wl_save(list: Vec<String>) -> Result<String, String> {
    let path = screenshot::data_path("whitelist.json");
    let p = path.to_string_lossy().to_string();
    whitelist::wl_save(p.clone(), list)?;
    Ok(p)
}

#[tauri::command]
fn updater_check(url: String) -> Result<serde_json::Value, String> {
    let info = updater::check_update(&url)?;
    Ok(serde_json::to_value(info).map_err(|e| e.to_string())?)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // 老板 8/18 11:00+ 拍板 4 大需求 #1: 第二实例通知老实例, 老实例 show + 退
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
                let _ = window.unminimize();
            }
        }))
        .plugin(tauri_plugin_shell::init())
        .invoke_handler(tauri::generate_handler![
            hello,
            audio_status,
            audio_start,
            audio_start_pids,
            audio_stop,
            audio_stats,
            find_wechat_pids,
            ocr_init,
            ocr_status,
            ocr_run_now,
            screenshot,
            kb_load,
            kb_count,
            kb_search,
            kb_import_json,
            kb_list,
            ai_call,
            ai_login,
            ai_login_status,
            persona_list,
            persona_active,
            persona_set_active,
            vision_describe,
            audio_transcribe,
            send_image,
            send_file,
            wl_load,
            wl_get,
            wl_save,
            wl_check,
            kb_import_json,
            kb_list,
            updater_check,
        ])
        .setup(|app| {
            let main_window = app.get_webview_window("main").unwrap();
            let _ = main_window.set_title("WechatAIBot-Rust - 24h H22-24+ 4大需求+主循环");
            // 老板 8/18 11:00+ 拍板 4 大需求 #2 退出杀后台: 抽 cleanup_all 串行清理
            // Tauri 2.0: 注册 RunEvent::ExitRequested handler + App.on_window_event
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            // 老板 8/18 11:00+ 拍板 4 大需求 #2: 退出时杀后台 (audio 线程, OCR session)
            if let tauri::RunEvent::ExitRequested { .. } = event {
                eprintln!("[WechatAIBot-Rust] 4大需求 #2 退出清理: stopping audio");
                let _ = audio::try_stop();
                eprintln!("[WechatAIBot-Rust] cleanup done");
            }
        });
}
