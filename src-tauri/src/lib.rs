// 24h WechatAIBot-Rust - Tauri 2.0 + Svelte 5
// H22-24+: 主循环 + 4 大需求
// 批 A v2: AI 端点接通 (dingdong-server 5 key 池) + JWT 鉴权 + persona + 上下文
// 批 B: 多模态 (收图 vision + 收语音 + 发图 + 发文件)
// 批 C: 业务 UI (Svelte 5 7 tabs: dashboard/persona/kb/multimodal/whitelist/settings/log)
mod ai;
mod auth;
pub mod audio;   // v5.4 老板 P5 拍板: pub 让 lib.rs 可 pub use (外部隐藏 audio 字眼)
pub use audio as event_trigger;       // v5.4 老板 P5 拍板: 隐藏 "audio" 字眼 (核心机密)
mod calibrate;
mod capture;          // v5.2 Phase 1 (老板 8/25 02:38+ 批准)
// PATCH 2026-08-26 19:55+: 强制 proc-macro tauri::generate_context!() 重 embed 最新 dist (含 17:54 首页 A 计划 + 规则页)
mod context;
mod cropper;          // v5.2 Phase 1
mod dedup;            // v5.2 Phase 1
mod foreground;       // v5.2.4 (老板 8/25 17:04+ 拍板: SwitchToThisWindow + BringWindowToTop 激活到前台, 不走任务栏 click)
mod history_store;    // v5.2 Phase 2 (老板 8/25 08:58 批准)
mod input;
mod kb;
mod kb_context_builder; // v5.2 Phase 2
mod kb_matcher;       // v5.2 Phase 2
mod main_loop;
mod media;
mod ocr;
mod payment;
mod pipeline;
mod profile;
mod reply_pipeline;    // v5.2 Phase 3 (老板 8/25 09:13+ 拍"Phase 3-4 一气呵成")
mod roi_cache;        // v5.2 Phase 1
mod roi_detector;     // v5.2 Phase 1
mod runtime_log;      // v5.2.2 老板 8/25 12:00+ 拍 P0: 所有动作 log
mod screenshot;
mod stats;       // v5.3 (老板 8/25 17:45+ 拍板: 统计驾驶舱)
mod status;
mod trigger;          // v5.2 Phase 1 (A1 占位)
mod unread_jumper;    // v5.2.3 老板 8/25 14:07+ 拍 A: 双击绿圆+row1 切未读 (对标 SwitchToUnreadChat)
mod updater;
mod vision;
pub mod wasapi_trigger;   // v5.4 老板 P5 拍板: pub 让 lib.rs 可 pub use (外部隐藏 wasapi 字眼)
pub use wasapi_trigger as event_source;   // v5.4 老板 P5 拍板: 隐藏 "wasapi" 字眼 (核心机密)
mod watcher;          // v5.2 Phase 3
mod whitelist;

/// 全局 AppHandle (status.rs 转发线程用, 避免传参)
static APP_HANDLE: once_cell::sync::Lazy<std::sync::Mutex<Option<tauri::AppHandle>>> =
    once_cell::sync::Lazy::new(|| std::sync::Mutex::new(None));

use std::sync::mpsc;
use tauri::Manager;

#[tauri::command]
fn hello() -> String {
    "WechatAIBot-Rust H22-24+ OK".to_string()
}

#[tauri::command]
fn trigger_status() -> String {
    // v5.4 老板 P5 拍板: 改名隐藏核心机密 (事件驱动触发器)
    if event_source::is_running() { "running".to_string() }
    else if event_trigger::is_running() { "running".to_string() }
    else { "stopped".to_string() }
}

#[tauri::command]
fn trigger_start(_app: tauri::AppHandle, pid: i32) -> Result<String, String> {
    let (tx, rx) = mpsc::channel::<event_trigger::TriggerEvent>();
    crate::main_loop::start_loop(rx);
    // v5.2.3: 事件驱动触发器 (C++ DLL 轮询抓不到微信 4.1 临时 session, 判死刑)
    event_source::try_start(tx, vec![pid])
}

#[tauri::command]
fn trigger_start_pids(_app: tauri::AppHandle, pids: Vec<i32>) -> Result<String, String> {
    let (tx, rx) = mpsc::channel::<event_trigger::TriggerEvent>();
    crate::main_loop::start_loop(rx);
    // v5.2.3: 事件驱动触发器 (老板 8/25 14:07+ 拍 A)
    event_source::try_start(tx, pids)
}

#[tauri::command]
fn trigger_stop() -> Result<(), String> {
    event_source::try_stop()?;
    event_trigger::try_stop()
}

#[tauri::command]
fn trigger_stats() -> serde_json::Value {
    // v5.4: 优先事件源 stats
    let (polls, fires) = event_source::stats();
    if event_source::is_running() {
        serde_json::json!({ "polls": polls, "fires": fires })
    } else {
        let (polls, fires) = event_trigger::stats();
        serde_json::json!({ "polls": polls, "fires": fires })
    }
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

// 批 D4 v2 (8/24 16:30+ 老板 P0 拍"撤回智谱, 改用微信内置 + OCR"):
//   整图倒序扫声波图标 (跟老 .NET alpha22 FindLatestUnreadVoice 同模式, debug 验证用)
#[tauri::command]
fn voice_scan() -> Result<serde_json::Value, String> {
    let cap = screenshot::capture_primary()?;
    let tmpl_path = screenshot::data_path("templates/wechat_voice_icon.png");
    if !tmpl_path.exists() {
        return Err(format!("template not found: {}", tmpl_path.display()));
    }
    let tmpl = image::open(&tmpl_path).map_err(|e| format!("open tmpl: {}", e))?.to_luma8();
    // 8/26 22:42+ JKL+chat region: 范围限制 chat content 区
    let chat_top = (cap.height / 4).max(0) as u32;
    let chat_bottom = (cap.height * 3 / 4) as u32;
    match pipeline::find_voice_icon_inverted_y(&tmpl, &cap.gray, cap.width, cap.height, chat_top, chat_bottom) {
        Some((x, y)) => Ok(serde_json::json!({
            "found": true,
            "icon_x": x,
            "icon_y": y,
            "screen_w": cap.width,
            "screen_h": cap.height,
        })),
        None => Ok(serde_json::json!({
            "found": false,
            "screen_w": cap.width,
            "screen_h": cap.height,
        })),
    }
}

// 批 D4 v2: 触发微信内置"语音转文字" (右键声波图标 + Down + Enter)
#[tauri::command]
fn voice_convert(icon_x: i32, icon_y: i32) -> Result<String, String> {
    crate::input::convert_voice_to_text(icon_x, icon_y)?;
    Ok(format!("右键 + Down + Enter 已发, 声波图标 ({},{})", icon_x, icon_y))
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

// ===========================================================================
// 批 A v4: 手机号 + 密码注册/登录 (走 wechatbot-auth 4460, 老板 8/25 拍板)
// ===========================================================================

#[tauri::command]
fn auth_send_sms(phone: String, purpose: String) -> Result<serde_json::Value, String> {
    auth::send_sms(&phone, &purpose)
}

#[tauri::command]
fn auth_register(phone: String, sms_code: String, password: String) -> Result<serde_json::Value, String> {
    auth::register(&phone, &sms_code, &password)
}

#[tauri::command]
fn auth_login(phone: String, password: String) -> Result<serde_json::Value, String> {
    auth::login(&phone, &password)
}

#[tauri::command]
fn auth_reset_password(phone: String, sms_code: String, new_password: String) -> Result<serde_json::Value, String> {
    auth::reset_password(&phone, &sms_code, &new_password)
}

#[tauri::command]
fn auth_account() -> Result<serde_json::Value, String> {
    auth::AUTH_CLIENT.account_info()
}

#[tauri::command]
fn auth_logout() -> Result<(), String> {
    auth::AUTH_CLIENT.invalidate();
    Ok(())
}

#[tauri::command]
fn auth_status() -> serde_json::Value {
    auth::auth_status()
}

#[tauri::command]
fn auth_save_credentials(phone: String, password: Option<String>) -> Result<(), String> {
    auth::save_credentials(&phone, password.as_deref())
}

#[tauri::command]
fn auth_remember_login() -> Result<serde_json::Value, String> {
    auth::remember_login()
}

#[tauri::command]
fn auth_logout_full() -> Result<(), String> {
    auth::auth_logout_full()
}

// 老板 8/26 12:59 拍板: 套餐状态 (未激活也能用, AI 走兜底)
#[tauri::command]
fn license_status() -> serde_json::Value {
    auth::license_status()
}

#[tauri::command]
fn license_refresh() -> serde_json::Value {
    let active = auth::license_refresh_cache();
    serde_json::json!({ "active": active })
}

// ===========================================================================
// 批 A v4: 虎皮椒支付 (走 wechatbot-payment 4470)
// ===========================================================================

#[tauri::command]
fn pay_get_plans() -> Result<serde_json::Value, String> {
    payment::get_plans()
}

#[tauri::command]
fn pay_create_order(plan: String) -> Result<serde_json::Value, String> {
    payment::create_order(&plan)
}

#[tauri::command]
fn pay_get_license() -> Result<serde_json::Value, String> {
    payment::get_license()
}

#[tauri::command]
fn pay_get_orders() -> Result<serde_json::Value, String> {
    payment::get_orders()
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
fn media_transcribe(media_b64: String, mime: String, prompt: String) -> Result<String, String> {
    use base64::{engine::general_purpose, Engine as _};
    let bytes = general_purpose::STANDARD.decode(media_b64.as_bytes())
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

// 资料页手动 KB (老板 8/27 17:14+ 拍板: 资料 = 知识库, 保存结构化文字 KB)
#[tauri::command]
fn kb_manual_add(q: String, a: String) -> Result<kb::KbEntry, String> {
    kb::kb_general_add(q, a)
}

#[tauri::command]
fn kb_manual_remove(q: String) -> Result<usize, String> {
    kb::kb_general_remove(&q)
}

#[tauri::command]
fn wl_get() -> Vec<String> {
    // v5.2.1 兜底: 拿到空时自动从 data/whitelist.json 加载 (防 setup 线程时序竞争)
    let cur = whitelist::get_whitelist();
    if cur.is_empty() {
        let p = screenshot::data_path("whitelist.json");
        if let Err(e) = whitelist::wl_load(p.to_string_lossy().as_ref()) {
            eprintln!("[wl_get] 兜底加载失败: {}", e);
        }
        return whitelist::get_whitelist();
    }
    cur
}

#[tauri::command]
fn wl_save(list: Vec<String>) -> Result<String, String> {
    let path = screenshot::data_path("whitelist.json");
    let p = path.to_string_lossy().to_string();
    whitelist::wl_save(p.clone(), list)?;
    Ok(p)
}

// = v5.3 (老板 8/25 17:45+ 拍板): 黑名单 tauri commands =
#[tauri::command]
fn bl_load(path: String) -> Result<String, String> {
    whitelist::bl_load(&path)?;
    Ok("blacklist loaded".to_string())
}

#[tauri::command]
fn bl_get() -> Vec<String> {
    // v5.2.1 同 wl_get 兜底逻辑: 拿到空时自动加载
    let cur = whitelist::bl_get();
    if cur.is_empty() {
        let p = screenshot::data_path("blacklist.json");
        if let Err(e) = whitelist::bl_load(p.to_string_lossy().as_ref()) {
            eprintln!("[bl_get] 兜底加载失败: {}", e);
        }
        return whitelist::bl_get();
    }
    cur
}

#[tauri::command]
fn bl_save(list: Vec<String>) -> Result<String, String> {
    let path = screenshot::data_path("blacklist.json");
    let p = path.to_string_lossy().to_string();
    whitelist::bl_save(p.clone(), list)?;
    Ok(p)
}

#[tauri::command]
fn bl_check(chat_title: String) -> bool {
    whitelist::is_in_blacklist(&chat_title)
}

// v5.3 (老板 8/25 17:45+ 拍板): 群聊 @我检测用昵称
#[tauri::command]
fn set_my_nickname(nickname: String) -> Result<String, String> {
    whitelist::set_my_nickname(nickname.clone());
    // 持久化到 data/config.json my_nickname 字段
    let path = screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".to_string());
    let mut v: serde_json::Value = serde_json::from_str(&s).unwrap_or(serde_json::json!({}));
    v["my_nickname"] = serde_json::Value::String(nickname.clone());
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config.json: {}", e))?;
    Ok(nickname)
}

#[tauri::command]
fn get_my_nickname() -> String {
    whitelist::get_my_nickname()
}

// = v5.3 统计驾驶舱 =
#[tauri::command]
fn stats_get() -> serde_json::Value {
    let s = stats::get_snapshot();
    serde_json::json!({
        "today": {
            "date": s.today.date,
            "fires": s.today.fires,
            "replies": s.today.replies,
            "dedup_skips": s.today.dedup_skips,
            "kb_hits": s.today.kb_hits,
            "dead_loops": s.today.dead_loops,
            "blacklist_skips": s.today.blacklist_skips,
            "group_skips": s.today.group_skips,
            "hit_rate": s.today.hit_rate(),
            "avg_latency_ms": s.today.avg_latency_ms(),
        },
        "history": s.history,
    })
}

#[tauri::command]
fn stats_save() -> Result<String, String> {
    let p = screenshot::data_path("stats.json");
    let path = p.to_string_lossy().to_string();
    stats::save(&path)?;
    Ok(path)
}

#[tauri::command]
fn stats_load() -> Result<String, String> {
    let p = screenshot::data_path("stats.json");
    let path = p.to_string_lossy().to_string();
    stats::load(&path)?;
    Ok(path)
}

#[tauri::command]
fn updater_check(url: String) -> Result<serde_json::Value, String> {
    let info = updater::check_update(&url)?;
    Ok(serde_json::to_value(info).map_err(|e| e.to_string())?)
}

// ====== Phase A: 双 KB (通用 + 自动) ======

/// 统一检索 KB (通用 + 自动), 返回合并结果
#[tauri::command]
fn kb_search_unified(query: String, max_results: usize) -> Vec<crate::kb::UnifiedKbHit> {
    crate::kb::kb_search_unified(&query, max_results)
}

/// 列出自动 KB 条目
#[tauri::command]
fn kb_auto_list() -> Vec<crate::kb::KbEntry> {
    crate::kb::kb_auto_list()
}

/// 自动 KB 条目数
#[tauri::command]
fn kb_auto_count() -> usize {
    crate::kb::kb_auto_count()
}

/// 加载自动 KB 文件
#[tauri::command]
fn kb_auto_load(path: String) -> Result<usize, String> {
    crate::kb::kb_auto_load(&path)
}

/// 保存自动 KB 文件
#[tauri::command]
fn kb_auto_save(path: String) -> Result<(), String> {
    crate::kb::kb_auto_save(&path)
}

/// 删除自动 KB 条目 (按 source_ref)
#[tauri::command]
fn kb_auto_remove(source_ref: String) -> Result<usize, String> {
    crate::kb::kb_auto_remove(&source_ref)
}

/// 清空自动 KB
#[tauri::command]
fn kb_auto_clear() -> Result<usize, String> {
    crate::kb::kb_auto_clear()
}

// ====== Phase B: LLM 总结为结构化 KB ======

/// 调 LLM 总结文本 → 结构化 KbEntry → 写入自动 KB
#[tauri::command]
fn llm_summarize_to_kb(text: String, source: String, source_ref: String) -> Result<crate::kb::KbEntry, String> {
    crate::ai::llm_summarize_to_kb(&text, &source, &source_ref)
}

// ====== Phase C: 媒体素材库 ======

/// 加载素材索引
#[tauri::command]
fn media_load() -> Result<usize, String> {
    crate::media::media_load()
}

/// 列出素材
#[tauri::command]
fn media_list() -> Vec<crate::media::MediaItem> {
    crate::media::media_list()
}

/// 上传素材 (OCR/extract → LLM 总结 → auto KB)
#[tauri::command]
fn media_upload(src_path: String) -> Result<crate::media::MediaItem, String> {
    crate::media::media_upload(&src_path)
}

/// 删除素材
#[tauri::command]
fn media_delete(source_ref: String) -> Result<(), String> {
    crate::media::media_delete(&source_ref)
}

// ====== Phase E: CRM 会话画像 ======

/// 列出所有画像
#[tauri::command]
fn profiles_list() -> Vec<crate::profile::Profile> {
    crate::profile::profiles_list()
}

/// 获取单会话画像
#[tauri::command]
fn profile_get(chat_id: String) -> crate::profile::Profile {
    crate::profile::profile_get(&chat_id)
}

/// 老板手动补充/修改画像
#[tauri::command]
fn profile_set_user(chat_id: String, user_profile: String) -> Result<crate::profile::Profile, String> {
    crate::profile::profile_set_user(&chat_id, user_profile)
}

/// AI 自动生成画像 (异步)
#[tauri::command]
fn profile_generate_ai(chat_id: String) {
    crate::profile::profile_generate_ai(&chat_id);
}

// ====== v5.2: 屏幕校准 + 立即回复 + 状态 (老板 8/24 23:16+ 拍执行) ======

/// 屏幕校准: 找微信窗口 → 存 config → emit 状态
#[tauri::command]
fn calibrate_screen() -> Result<serde_json::Value, String> {
    let (rect, first) = crate::calibrate::calibrate_now()?;
    Ok(serde_json::json!({
        "ok": true,
        "first": first,
        "width": rect.width,
        "height": rect.height,
        "left": rect.left,
        "top": rect.top,
    }))
}

/// 检测微信窗口尺寸是否变化 (前端轮询, 变化 → 提示重校准)
#[tauri::command]
fn check_rect_changed() -> bool {
    crate::calibrate::check_rect_changed()
}

/// 立即回复: 手动触发一次完整链路 (对标老款 RunNow)
/// 老板 8/25 13:28+ 拍板: 点击立即回复 → 先激活微信窗口 (拉到前台), 再走 pipeline
#[tauri::command]
fn run_now() -> Result<String, String> {
    std::thread::spawn(move || {
        // 1) 先激活微信窗口 (老板 8/25 13:28+ 拍板: 点击立即回复也要有激活动作)
        match crate::calibrate::activate_wechat_window() {
            Ok(()) => crate::runtime_log::info("[run_now] 微信窗口已激活 (前台)"),
            Err(e) => crate::runtime_log::warn(&format!("[run_now] 激活微信窗口失败: {}", e)),
        }
        // 2) 完整链路
        match crate::main_loop::process_once() {
            Ok((chat, reply)) => {
                crate::runtime_log::info(&format!("[run_now] 立即回复完成: {} → {}", chat, reply));
                // 写最近记录 (Phase E 画像 touch + 记录)
                crate::profile::profile_touch(&format!("wechat:{}", chat));
            }
            Err(e) => crate::runtime_log::warn(&format!("[run_now] 立即回复结束: {}", e)),
        }
    });
    Ok("已触发立即回复".into())
}

/// 当前状态 (前端启动时拿一次)
#[tauri::command]
fn bot_status() -> String {
    "ready".to_string()
}

// ====== X 关闭弹窗 (老板 8/25 12:33+ 拍板: 点 X 让用户选最小化/退出, 保存喜好) ======

/// 读关闭行为 ("ask" 默认弹窗 / "minimize" / "exit")
#[tauri::command]
fn get_close_behavior() -> String {
    read_close_behavior().unwrap_or_else(|| "ask".to_string())
}

/// 写关闭行为到 config.json
#[tauri::command]
fn set_close_behavior(behavior: String) -> Result<String, String> {
    if behavior != "ask" && behavior != "minimize" && behavior != "exit" {
        return Err(format!("invalid behavior: {}", behavior));
    }
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".to_string());
    let mut v: serde_json::Value = serde_json::from_str(&s).unwrap_or(serde_json::json!({}));
    v["close_behavior"] = serde_json::Value::String(behavior.clone());
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config: {}", e))?;
    crate::runtime_log::info(&format!("[close] 用户偏好已保存: {}", behavior));
    Ok(behavior)
}

/// 前端弹窗选择后执行动作 (action: "minimize" | "exit")
/// v5.3.6 DEBUG (老板 8/26 21:33+ 拍板): 强制让光标移到 row1 位置, 老板肉眼确认命中
#[tauri::command]
fn debug_force_row1_click() -> Result<String, String> {
    let rect = crate::calibrate::find_wechat_window().ok_or_else(|| {
        crate::runtime_log::warn("[debug_force_row1_click] 找不到微信窗口");
        "找不到微信窗口".to_string()
    })?;
    let win_left = rect.left;
    let win_top = rect.top;
    let row_x = win_left + crate::unread_jumper::ROW1_DX_FOR_DEBUG;
    let row_y = win_top + crate::unread_jumper::ROW1_DY_FOR_DEBUG;
    let tab_x = win_left + crate::unread_jumper::GREEN_CIRCLE_DX_FOR_DEBUG;
    let tab_y = win_top + crate::unread_jumper::GREEN_CIRCLE_DY_FOR_DEBUG;
    let summary = format!(
        "WEIXIN rect=({},{})-({},{}) {}x{} | win_left={} win_top={} | green_dot_screen=({},{}) row1_screen=({},{}) | 已点击 row1 (v5.3.6 debug auto)",
        rect.left, rect.top, rect.right, rect.bottom, rect.width, rect.height,
        win_left, win_top, tab_x, tab_y, row_x, row_y
    );
    crate::runtime_log::info(&format!("[debug_force_row1_click] {}", summary));
    crate::input::click_at(row_x, row_y)?;
    Ok(summary)
}

#[tauri::command]
fn close_confirm(app: tauri::AppHandle, action: String) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        match action.as_str() {
            "minimize" => {
                // 老板 8/26 20:43+ 拍板: 最小化退到系统托盘 (通知区域), 不是任务栏
                crate::runtime_log::info("[close] 用户选择最小化 (退到系统托盘, 进程保留, 事件驱动监控继续)");
                let _ = window.hide();
            }
            "exit" => {
                crate::runtime_log::info("[close] 用户选择退出");
                let _ = window.destroy();
            }
            other => return Err(format!("invalid action: {}", other)),
        }
    }
    Ok(())
}

/// 内部: 从 config.json 读 close_behavior
fn read_close_behavior() -> Option<String> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    v.get("close_behavior").and_then(|x| x.as_str()).map(|s| s.to_string())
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
        // 老板 8/25 12:33+ 拍板: 点 X 不直接退出, 让用户选最小化/退出 (保存喜好)
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // 阻止默认直接退出
                api.prevent_close();
                let behavior = read_close_behavior().unwrap_or_else(|| "ask".to_string());
                crate::runtime_log::info(&format!("[close] X 点击, close_behavior={}", behavior));
                match behavior.as_str() {
                    "minimize" => {
                        crate::runtime_log::info("[close] 按用户偏好: 最小化退到托盘");
                        let _ = window.hide();
                    }
                    "exit" => {
                        crate::runtime_log::info("[close] 按用户偏好: 退出");
                        let _ = window.destroy();
                    }
                    _ => {
                        // "ask" 或没设置 → 通知前端弹窗让用户选
                        crate::runtime_log::info("[close] 弹窗询问用户");
                        use tauri::Emitter;
                        let _ = window.emit("close-requested-ui", ());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            hello,
            trigger_status,
            trigger_start,
            trigger_start_pids,
            trigger_stop,
            trigger_stats,
            find_wechat_pids,
            ocr_init,
            ocr_status,
            ocr_run_now,
            voice_scan,
            voice_convert,
            screenshot,
            kb_load,
            kb_count,
            kb_search,
            kb_import_json,
            kb_list,
            kb_manual_add,
            kb_manual_remove,
            ai_call,
            ai_login,
            ai_login_status,
            auth_send_sms,
            auth_register,
            auth_login,
            auth_reset_password,
            auth_account,
            auth_logout,
            auth_status,
            auth_save_credentials,
            auth_remember_login,
            auth_logout_full,
            pay_get_plans,
            pay_create_order,
            pay_get_license,
            pay_get_orders,
            persona_list,
            persona_active,
            persona_set_active,
            vision_describe,
            media_transcribe,
            send_image,
            send_file,
            wl_load,
            wl_get,
            wl_save,
            wl_check,
            bl_load,
            bl_get,
            bl_save,
            bl_check,
            set_my_nickname,
            get_my_nickname,
            stats_get,
            stats_save,
            stats_load,
            kb_import_json,
            kb_list,
            updater_check,
            // Phase A-E 新命令
            kb_search_unified,
            kb_auto_list,
            kb_auto_count,
            kb_auto_load,
            kb_auto_save,
            kb_auto_remove,
            kb_auto_clear,
            llm_summarize_to_kb,
            media_load,
            media_list,
            media_upload,
            media_delete,
            profiles_list,
            profile_get,
            profile_set_user,
            profile_generate_ai,
            calibrate_screen,
            check_rect_changed,
            run_now,
            bot_status,
            // X 关闭弹窗 (老板 8/25 12:33+ 拍板)
            get_close_behavior,
            set_close_behavior,
            close_confirm,
            // DEBUG 工具 (老板 8/26 21:33+ 拍板)
            debug_force_row1_click,
            // 套餐状态 (老板 8/26 12:59 拍板)
            license_status,
            license_refresh,
        ])
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // v5.3.2 老板 8/25 18:10+ 拍板: 第二个 EXE 启动 → 唤醒已运行窗口 + 聚焦
            crate::runtime_log::info(&format!(
                "[single-instance] 第二个 EXE 启动, 唤醒窗口 pid={}",
                std::process::id()
            ));
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            // v5.3.2 老板 8/25 18:10+ 拍板: 单实例锁 (双开 EXE 第二次应拒绝, 唤醒已开窗口)
            // tauri-plugin-single-instance: 第二次启动时回调本闭包, 不再创建新 EXE
            let app_handle_for_single = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let _ = app_handle_for_single;
            });

            // v5.2: 存 AppHandle 给 status 转发线程
            *APP_HANDLE.lock().unwrap() = Some(app.handle().clone());
            let main_window = app.get_webview_window("main").unwrap();
            let _ = main_window.set_title("微客AI助手");

            // v5.2.2 (老板 8/25 12:00+ 拍 P0): 初始化文件 log, 所有动作都要 log
            let log_path = crate::screenshot::data_path("runtime.log");
            if let Err(e) = crate::runtime_log::init(log_path.to_string_lossy().as_ref()) {
                eprintln!("[FATAL] runtime_log init failed: {}", e);
            }
            crate::runtime_log::info(&format!(
                "WechatAIBot-Rust 启动, exe={:?}, pid={}",
                std::env::current_exe().ok(),
                std::process::id()
            ));

            // v5.3.5 老板 8/26 20:43+ 拍板: 最小化要退到系统托盘 (通知区域), 不是任务栏
            //   - 创建 TrayIcon (右键 menu: 显示主窗口 / 退出)
            //   - 左键 click toggle 显隐
            //   - close dialog 选 "最小化" → hide() 退到托盘, 不再 minimize()
            {
                use tauri::tray::{TrayIconBuilder, MouseButton, MouseButtonState};
                use tauri::menu::{Menu, MenuItem};

                let show_item = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
                let sep = tauri::menu::PredefinedMenuItem::separator(app)?;
                let exit_item = MenuItem::with_id(app, "exit", "退出", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show_item, &sep, &exit_item])?;

                let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                    .tooltip("微客AI助手 (双击显示/隐藏)")
                    .menu(&menu)
                    .show_menu_on_left_click(false);  // 左键 click=直接 toggle 显隐, 不弹 menu
                if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }

                let _tray = tray_builder
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "show" => {
                            if let Some(w) = app.get_webview_window("main") {
                                let _ = w.show();
                                let _ = w.unminimize();
                                let _ = w.set_focus();
                            }
                        }
                        "exit" => {
                            crate::runtime_log::info("[tray] 用户从托盘菜单选退出");
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        // 左键按下 + 释放 → toggle
                        if let tauri::tray::TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                            if let Some(w) = tray.app_handle().get_webview_window("main") {
                                let visible = w.is_visible().unwrap_or(false);
                                if visible {
                                    crate::runtime_log::info("[tray] 左键 click → hide 退到托盘");
                                    let _ = w.hide();
                                } else {
                                    crate::runtime_log::info("[tray] 左键 click → show 主窗口");
                                    let _ = w.show();
                                    let _ = w.unminimize();
                                    let _ = w.set_focus();
                                }
                            }
                        }
                    })
                    .build(app)?;
                crate::runtime_log::info("[tray] 系统托盘 icon 已创建");
            }

            // v5.3.5 PATCH 2026-08-26 20:43+: 强制 proc-macro 重 embed + 加入 tray icon (最小化退通知区域)
            // v5.2.1 (老板 8/25 01:42+ 拍"修复对齐旧版动作逻辑"):
            //   启动时后台线程一次性初始化 OCR + 双KB + 白名单 + 素材索引
            //   旧版由前端手动点按钮触发, v5.2 极简砍了按钮 → 必须后端自动
            std::thread::spawn(|| {
                eprintln!("[init] v5.2.1 后台初始化开始");

                // v5.3.6 DEBUG (老板 8/26 21:33+ 拍板): 启动后 6s 强制 click row1 一次,
                //                                          让老板肉眼确认 v5.3.5 row1 坐标是否真命中聊天
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(6));
                    crate::runtime_log::info("[v5.3.6 debug] 启动后 6s 自动测试 row1 click");
                    match debug_force_row1_click() {
                        Ok(s) => crate::runtime_log::info(&format!("[v5.3.6 debug] OK: {}", s)),
                        Err(e) => crate::runtime_log::err(&format!("[v5.3.6 debug] FAIL: {}", e)),
                    }
                });

                // 1) OCR 加载 (models/det, models/rec, models/chars.txt)
                let models_dir = crate::screenshot::data_path("models");
                match crate::ocr::ocr_init(models_dir.to_string_lossy().as_ref()) {
                    Ok(()) => {
                        eprintln!("[init] OCR ready: {}", models_dir.display());
                        crate::runtime_log::info("[init] OCR ready");
                    }
                    Err(e) => {
                        eprintln!("[init] OCR FAIL: {}", e);
                        crate::runtime_log::err(&format!("[init] OCR FAIL: {}", e));
                    }
                }

                // 2) 通用 KB (手动) + 自动 KB (LLM 总结)
                let kb_general = crate::screenshot::data_path("kb_general.json");
                match crate::kb::kb_load(kb_general.to_string_lossy().as_ref()) {
                    Ok(n) => {
                        eprintln!("[init] KB(手动) loaded: {} entries, path={}", n, kb_general.display());
                        crate::runtime_log::info(&format!("[init] KB(手动) loaded: {} entries", n));
                    }
                    Err(e) => {
                        eprintln!("[init] KB(手动) FAIL: {}", e);
                        crate::runtime_log::err(&format!("[init] KB(手动) FAIL: {}", e));
                    }
                }
                let kb_auto = crate::screenshot::data_path("kb_auto.json");
                match crate::kb::kb_auto_load(kb_auto.to_string_lossy().as_ref()) {
                    Ok(n) => {
                        eprintln!("[init] KB(自动) loaded: {} entries, path={}", n, kb_auto.display());
                        crate::runtime_log::info(&format!("[init] KB(自动) loaded: {} entries", n));
                    }
                    Err(e) => {
                        eprintln!("[init] KB(自动) FAIL: {}", e);
                        crate::runtime_log::err(&format!("[init] KB(自动) FAIL: {}", e));
                    }
                }

                // 3) 白名单 (老板 8/15 拍板严格白名单, 不在名单不回复)
                let wl = crate::screenshot::data_path("whitelist.json");
                match crate::whitelist::wl_load(wl.to_string_lossy().as_ref()) {
                    Ok(()) => {
                        eprintln!("[init] 白名单 loaded: {}", wl.display());
                        crate::runtime_log::info(&format!("[init] 白名单 loaded: {}", wl.display()));
                    }
                    Err(e) => {
                        eprintln!("[init] 白名单 FAIL: {}", e);
                        crate::runtime_log::err(&format!("[init] 白名单 FAIL: {}", e));
                    }
                }

                // 4) 素材索引 (OCR+PDF+LLM 总结 后可发图发文件)
                match crate::media::media_load() {
                    Ok(n) => {
                        eprintln!("[init] 素材 loaded: {} items", n);
                        crate::runtime_log::info(&format!("[init] 素材 loaded: {} items", n));
                    }
                    Err(e) => {
                        eprintln!("[init] 素材 FAIL: {}", e);
                        crate::runtime_log::err(&format!("[init] 素材 FAIL: {}", e));
                    }
                }

                // 5) 自动启动事件驱动监控 (v5.4 改名隐藏核心机密)
                //    v5.2.3 (老板 8/25 14:07+ 拍 A): C++ DLL 轮询抓不到, 判死刑
                std::thread::sleep(std::time::Duration::from_secs(2));
                crate::runtime_log::info("[init] 自动启动事件驱动监控 (v5.4)...");
                let pids = find_wechat_pids();
                if pids.is_empty() {
                    crate::runtime_log::warn("[init] 没找到 Weixin 进程, 事件驱动监控未自动启动 (可手动点开始运行)");
                } else if event_source::is_running() {
                    crate::runtime_log::info("[init] 事件驱动监控已在运行 (用户手动启动过), 跳过");
                } else {
                    let (tx, rx) = mpsc::channel::<event_trigger::TriggerEvent>();
                    crate::main_loop::start_loop(rx);
                    match event_source::try_start(tx, pids.clone()) {
                        Ok(msg) => {
                            crate::runtime_log::info(&format!(
                                "[init] 事件驱动监控启动 OK, pids={:?}", pids
                            ));
                            let _ = msg;
                            // 通知前端更新 running 状态
                            if let Some(app) = APP_HANDLE.lock().unwrap().as_ref() {
                                use tauri::Emitter;
                                let _ = app.emit("trigger-auto-started", serde_json::json!({ "pids": pids }));
                            }
                        }
                        Err(e) => {
                            crate::runtime_log::warn(&format!(
                                "[init] 事件驱动监控启动失败: {} (可手动点开始运行)", e
                            ));
                        }
                    }
                }

                eprintln!("[init] v5.2.1 后台初始化完成");
                crate::runtime_log::info("[init] v5.2.1 后台初始化完成");
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            // v5.4 老板 P5 拍板: 退出清理所有后台 (事件驱动 + 进程锁)
            if let tauri::RunEvent::ExitRequested { .. } = event {
                eprintln!("[WechatAIBot-Rust] 退出清理开始");
                crate::runtime_log::info("[shutdown] 退出清理开始");

                // 1) 事件驱动监控线程 (poll + COM)
                eprintln!("[WechatAIBot-Rust] 停止事件驱动监控...");
                if let Err(e) = event_source::try_stop() {
                    eprintln!("[WechatAIBot-Rust] 事件驱动 stop 失败: {}", e);
                    crate::runtime_log::warn(&format!("[shutdown] 事件驱动 stop 失败: {}", e));
                } else {
                    crate::runtime_log::info("[shutdown] 事件驱动监控已停止");
                }

                // 2) event_trigger module 兜底
                let _ = event_trigger::try_stop();

                // 3) 保存统计到磁盘 (老板 8/25 17:45+ 拍板: 持久化)
                let stats_path = crate::screenshot::data_path("stats.json");
                if let Err(e) = stats::save(stats_path.to_string_lossy().as_ref()) {
                    eprintln!("[WechatAIBot-Rust] stats save 失败: {}", e);
                } else {
                    crate::runtime_log::info("[shutdown] 统计已保存到 data/stats.json");
                }

                // 4) PROCESS_LOCK 不需要主动 drop, 进程退出时 Rust std 会自动回收
                //    main_loop 主循环也随进程退出 (std::thread::spawn 不需要显式 join)

                eprintln!("[WechatAIBot-Rust] 退出清理完成");
                crate::runtime_log::info("[shutdown] 退出清理完成");
            }
        });
}
