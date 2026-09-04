// runtime_log.rs - 文件 log, 老板 8/25 12:00+ 拍 P0: 加所有动作 log
// Tauri 2.0 release 是 GUI subsystem, eprintln 写到 stderr 没 console → 全丢
// 必须写文件才能 debug
// 同时也写 stderr (万一有 console / cmd / bash 启动能看到)
use chrono::Local;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::Mutex;

static LOG_FILE: Mutex<Option<File>> = Mutex::new(None);

/// 初始化 log 文件 (在 lib.rs setup 里调一次)
/// 路径用绝对路径, 例如 "D:\\WechatAIBot-Rust-Test2\\data\\runtime.log"
pub fn init(log_path: &str) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(log_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // v5.4.5 上线审计 P0-4 (老板 9/1 晚拍 A):
    // - release (生产分发): 启动即清空旧日志 — 防止旧版本遗留的机制描述字样残留在用户机器
    //   (release 只写 WARN/ERROR, 无历史价值, 清空零损失)
    // - debug (老板维护用): 保持追加; 但超过 1MB 时轮转清空, 防止无限增长
    let need_truncate = if cfg!(debug_assertions) {
        std::fs::metadata(log_path)
            .map(|m| m.len() > 1_048_576)
            .unwrap_or(false)
    } else {
        true
    };
    if need_truncate {
        let _ = std::fs::remove_file(log_path);
    }
    let f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| format!("open log {}: {}", log_path, e))?;
    *LOG_FILE.lock().unwrap() = Some(f);
    log("INIT", &format!("runtime_log initialized: {}", log_path));
    Ok(())
}

/// 写一行 log (内部用, 业务用 info/warn/err)
pub fn log(level: &str, msg: &str) {
    let now = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("[{}] [{}] {}\n", now, level, msg);

    // 写到文件
    if let Ok(mut guard) = LOG_FILE.lock() {
        if let Some(f) = guard.as_mut() {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }

    // 也写 stderr (如果有 console)
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// v5.4.4 (老板 8/29 13:13+ 铁令): 生产版最小日志
/// - DEBUG 构建 (老板实测): 全量日志写 runtime.log (维护性)
/// - RELEASE 构建 (生产分发): INFO/DEBUG 直接 no-op, 只保留 WARN/ERROR
///   (步骤级机制日志如 ROI/OCR/jumper/click 完全消失, 防止机制泄露)
/// 注意: WARN/ERROR 也已全部脱敏 (不含 audio/session/wasapi/机制描述字样)
pub fn info(msg: &str) {
    if !cfg!(debug_assertions) { return; }
    log("INFO", msg);
}
pub fn warn(msg: &str) { log("WARN", msg); }
pub fn err(msg: &str) { log("ERROR", msg); }
pub fn debug(msg: &str) {
    if !cfg!(debug_assertions) { return; }
    log("DEBUG", msg);
}
