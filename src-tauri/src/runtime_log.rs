// runtime_log.rs - 文件 log, 老板 8/25 12:00+ 拍 P0: 加所有动作 log
// Tauri 2.0 release 是 GUI subsystem, eprintln 写到 stderr 没 console → 全丢
// 必须写文件才能 debug
// 同时也写 stderr (万一有 console / cmd / bash 启动能看到)
use chrono::Local;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::Mutex;

static LOG_FILE: Mutex<Option<File>> = Mutex::new(None);
static LOG_PATH: Mutex<Option<String>> = Mutex::new(None);

// 终审 9/22: release 只在启动时轮转 → 长稳运行单文件无限涨 (一周可几十 MB), 且 prev 被
//   启动轮转覆盖, 出事时的现场只剩最后一段。改为运行期限长: 每写 512 行查一次, 超 5MB
//   原地轮转到 prev (prev 覆盖式), 现场始终保有最近 ~10MB。
use std::sync::atomic::{AtomicUsize, Ordering};
static LOG_LINES: AtomicUsize = AtomicUsize::new(0);
const ROTATE_CHECK_EVERY: usize = 512;
const MAX_LOG_BYTES: u64 = 5 * 1_048_576;

fn rotate_in_place(guard: &mut Option<File>, path: &str) {
    // 先放掉句柄再改名 (Windows 不许改打开中的文件名)
    *guard = None;
    let prev = format!("{}.prev.log", path.trim_end_matches(".log"));
    let _ = std::fs::remove_file(&prev);
    if std::fs::rename(path, &prev).is_err() {
        let _ = std::fs::remove_file(path); // 改名失败退回删除, 保证一定能继续写
    }
    match OpenOptions::new().create(true).append(true).open(path) {
        Ok(f) => {
            *guard = Some(f);
            let line = format!("[{}] [INFO] runtime.log 达 5MB, 已轮转到 prev (现场保留最近两段)\n",
                Local::now().format("%Y-%m-%d %H:%M:%S%.3f"));
            if let Some(f) = guard.as_mut() {
                let _ = f.write_all(line.as_bytes());
                let _ = f.flush();
            }
        }
        Err(_) => { /* 开不回来就丢文件日志, stderr 那路不受影响 */ }
    }
}

/// 初始化 log 文件 (在 lib.rs setup 里调一次)
/// 路径用绝对路径, 例如 "D:\\WechatAIBot-Rust-Test2\\data\\runtime.log"
pub fn init(log_path: &str) -> Result<(), String> {
    if let Some(parent) = std::path::Path::new(log_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // v5.4.5 上线审计 P0-4 (老板 9/1 晚拍 A): 启动清空旧日志 —— 防止旧版本遗留的机制描述字样残留。
    // 9/20 老板拍板(排障地基) 改版: **改为轮转保留上一轮**, 不再直接删除。
    //   事故模式实锤: 看门狗 420s 卡死自愈 (main_loop.rs) 会拉起新进程, 而新进程第一件事
    //   就是删掉卡死那一轮的日志 —— 看门狗动作本身销毁了唯一现场; 崩溃/断电重启同理。
    //   现在: 旧 runtime.log → runtime.prev.log (只保留 1 份, 覆盖式), 再开新文件。
    //   机制描述字样防残留的目标不变: data/ 目录不在升级包内 (装机只覆盖程序目录),
    //   prev 文件只留在客户本机且与新版本同源, 不构成"旧版本字样被分发"的路径。
    // - release: 每次启动轮转一次 (prev 保留上一轮)
    // - debug (老板维护用): 超过 1MB 时才轮转, 防止无限增长
    let need_rotate = if cfg!(debug_assertions) {
        std::fs::metadata(log_path)
            .map(|m| m.len() > 1_048_576)
            .unwrap_or(false)
    } else {
        true
    };
    if need_rotate {
        let prev = format!("{}.prev.log", log_path.trim_end_matches(".log"));
        if std::path::Path::new(log_path).exists() {
            if std::fs::rename(log_path, &prev).is_err() {
                // 改名失败 (占用/权限) 退回删除, 保证当前进程一定能开日志文件
                let _ = std::fs::remove_file(log_path);
            }
        }
    }
    let f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|e| format!("open log {}: {}", log_path, e))?;
    *LOG_FILE.lock().unwrap() = Some(f);
    *LOG_PATH.lock().unwrap() = Some(log_path.to_string());
    log("INIT", &format!("runtime_log initialized: {}", log_path));
    Ok(())
}

/// 写一行 log (内部用, 业务用 info/warn/err)
pub fn log(level: &str, msg: &str) {
    let now = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("[{}] [{}] {}\n", now, level, redact_secrets(msg));

    // 写到文件 (+ 终审 9/22 的运行期限长轮转)
    if let Ok(mut guard) = LOG_FILE.lock() {
        if let Some(f) = guard.as_mut() {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
        let n = LOG_LINES.fetch_add(1, Ordering::Relaxed) + 1;
        if n % ROTATE_CHECK_EVERY as usize == 0 {
            if let Some(path) = LOG_PATH.lock().ok().and_then(|p| p.clone()) {
                let over = std::fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false);
                if over {
                    rotate_in_place(&mut guard, &path);
                }
            }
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

/// 12-01 安全审计: 日志脱敏 (纯函数, 可单测)。
///   日志会被客户截图/发回来排障, 令牌与密码绝不能带着走:
///   ① JWT (`eyJ...`) → `eyJ***`
///   ② "Bearer xxx" → "Bearer ***"
///   ③ password=xxx / "password":"xxx" / "jwt":"xxx" / "token":"xxx" → 值打码
///   只做这几类"结构性机密", 不动手机号/会话名 (那是排障必需信息)。
pub(crate) fn redact_secrets(msg: &str) -> String {
    const KEYS: &[&str] = &["password", "passwd", "jwt", "token", "secret", "api_key", "apikey"];
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while !rest.is_empty() {
        // ① JWT
        if rest.starts_with("eyJ") {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .unwrap_or(rest.len());
            let token = &rest[..end];
            if token.len() >= 20 && token.matches('.').count() >= 2 {
                out.push_str("eyJ***");
                rest = &rest[end..];
                continue;
            }
        }
        // ② Bearer
        if rest.starts_with("Bearer ") {
            let end = rest["Bearer ".len()..]
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                .map(|n| "Bearer ".len() + n)
                .unwrap_or(rest.len());
            out.push_str("Bearer ***");
            rest = &rest[end..];
            continue;
        }
        // ③ JSON 形态 "key": "value"
        if rest.starts_with('"') {
            if let Some((masked, consumed)) = json_secret_at(rest, KEYS) {
                out.push_str(&masked);
                rest = &rest[consumed..];
                continue;
            }
        }
        // ④ key=value 形态
        if let Some((masked, consumed)) = kv_secret_at(rest, KEYS) {
            out.push_str(&masked);
            rest = &rest[consumed..];
            continue;
        }
        let ch = rest.chars().next().unwrap_or('?');
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// `"password" : "xxx"` → (`"password": "***"`, 消费字节数)
fn json_secret_at(rest: &str, keys: &[&str]) -> Option<(String, usize)> {
    for k in keys {
        let quoted = format!("\"{}\"", k);
        let Some(head) = rest.get(..quoted.len()) else { continue };
        if !head.eq_ignore_ascii_case(&quoted) {
            continue;
        }
        let after = &rest[quoted.len()..];
        let ws = after.trim_start();
        if !ws.starts_with(':') {
            continue;
        }
        let tail = ws[1..].trim_start();
        if !tail.starts_with('"') {
            continue;
        }
        let inner = &tail[1..];
        let Some(endq) = inner.find('"') else { continue };
        let consumed = quoted.len() + (after.len() - ws.len()) + 1 + (ws[1..].len() - tail.len())
            + 1 + endq + 1;
        return Some((format!("\"{}\": \"***\"", k), consumed));
    }
    None
}

/// `password=xxx` → (`password=***`, 消费字节数)
fn kv_secret_at(rest: &str, keys: &[&str]) -> Option<(String, usize)> {
    for k in keys {
        let Some(head) = rest.get(..k.len()) else { continue };
        if !head.eq_ignore_ascii_case(k) || rest.as_bytes().get(k.len()) != Some(&b'=') {
            continue;
        }
        let val = &rest[k.len() + 1..];
        let vlen = val
            .find(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '&' || c == '"')
            .unwrap_or(val.len());
        if vlen > 0 {
            return Some((format!("{}=***", k), k.len() + 1 + vlen));
        }
    }
    None
}

#[cfg(test)]
mod redact_tests {
    use super::*;

    #[test]
    fn masks_jwt_and_bearer() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.abcdefghijklmnop";
        let s = format!("[auth] header=Bearer {} body jwt={} end", jwt, jwt);
        let r = redact_secrets(&s);
        assert!(!r.contains("eyJhbGciOiJIUzI1NiJ9"), "JWT 不得留在日志: {r}");
        assert!(r.contains("Bearer ***"));
        assert!(r.contains("jwt=***"));
        assert!(r.contains("end"), "尾部普通文本保留");
    }

    #[test]
    fn masks_json_and_kv_password_fields() {
        let s = r#"login {"phone":"13800000000","password":"Secret123"} note password=hunter2 完"#;
        let r = redact_secrets(s);
        assert!(!r.contains("Secret123"), "JSON 密码必须打码: {r}");
        assert!(!r.contains("hunter2"), "key=value 密码必须打码: {r}");
        assert!(r.contains("\"password\": \"***\""));
        assert!(r.contains("password=***"));
        assert!(r.contains("13800000000"), "手机号是排障信息, 保留");
        assert!(r.ends_with("完"));
    }

    #[test]
    fn leaves_normal_log_text_untouched() {
        let s = "[loop] 已回复 chat=张女士 reply=在的 (12ms)";
        assert_eq!(redact_secrets(s), s);
    }
}
