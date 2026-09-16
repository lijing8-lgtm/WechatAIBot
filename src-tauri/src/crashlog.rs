// crashlog.rs — v5.38.9 (老板 9/10 "你彻底解决这些问题我再测试。我怕又死机了。")
//
// 为什么不能只靠 runtime.log:
//   1) 生产是 panic=abort (v5.4.5 上线审计 P1-6): 任何线程 panic → 进程瞬间终止,
//      没有 unwind / 没有 Drop / 也不会有第二行日志。
//   2) runtime_log::init 在 release 下**每次启动清空 runtime.log**, 且 info/debug 是 no-op
//      (v5.4.4 铁的脱敏要求)。于是进程"自动消失"之后, 上一轮的日志也一起没了。
//   3) 访问冲突 (0xC0000005) **不走 panic 路径**。9/10 20:17 那次崩溃就是这种: 现场为零,
//      最后只能靠 Windows 事件查看器 (Application Error 1000) 倒推崩溃模块是谁。
//
// 本模块补上三件事 (只加观测, 不改任何业务行为):
//   A. panic 钩子 → 无锁 append 到 data/crash.log (时间 / 线程名 / 消息 / 文件:行:列 / 栈回溯)。
//      panic=abort 下钩子仍会先于 abort 执行, 所以"panic 类死亡"从此有现场。
//      钩子里**绝不能**调 runtime_log — 它背后是 static Mutex, 若 panic 发生在持锁线程,
//      钩子里再抢同一把锁就是自死锁: 进程从"崩"变成"挂死", 比崩更糟 (老板红线: 不许卡)。
//   B. 进程运行标记 data/run-state.txt: 启动写 clean=0, 正常退出改 clean=1。
//      启动时读到上轮 clean=0 → 上轮是**非正常退出** (崩溃/被强杀/断电)。
//      连 panic 钩子都不会跑的那类死亡 (AV 就是), 这是唯一能发现它的手段。
//   C. 启动回灌: 把上轮崩溃原文写进新一份 runtime.log (ERROR 级, release 也留),
//      并归档到 crash-archive.log (不重复上报, 但原文永久保留)。
//      于是下次"老板说它自己消失了", 打开 runtime.log 就能看到原因, 不用再靠猜。

use std::io::Write;
use std::path::{Path, PathBuf};

pub const CRASH_FILE: &str = "crash.log";
pub const STATE_FILE: &str = "run-state.txt";
const ARCHIVE_FILE: &str = "crash-archive.log";
/// 单条记录上限 (栈回溯可能几十 KB)
const MAX_RECORD_BYTES: usize = 32 * 1024;
/// crash.log 轮转阈值 (防止 panic 循环把文件写到天上去)
const MAX_CRASH_BYTES: u64 = 1_048_576;

fn stamp() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f")
        .to_string()
}

/// UTF-8 安全截断 (按字节上限)。
///   栈回溯常常几十 KB, 截断点必须落在字符边界 —— 否则 `&s[..max]` 自己 panic,
///   而这段代码本身跑在 panic 钩子里, 再 panic 一次就是递归中止。
fn clamp_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// 组装一条崩溃记录 (纯逻辑, 可测)
pub fn format_record(ts: &str, thread: &str, msg: &str, loc: &str, backtrace: &str) -> String {
    format!(
        "\n===== CRASH {} =====\nthread: {}\nkind: panic\nmessage: {}\nlocation: {}\nbacktrace:\n{}\n===== /CRASH =====\n",
        ts,
        clamp_utf8(thread, 256),
        clamp_utf8(msg, 4096),
        clamp_utf8(loc, 512),
        clamp_utf8(backtrace, MAX_RECORD_BYTES),
    )
}

/// 运行标记的一行结论 (纯逻辑, 可测): 上轮是否走正常退出流程
pub fn describe_previous_run(pid: &str, started: &str, clean: bool) -> Option<String> {
    if clean {
        return None;
    }
    Some(format!(
        "上次运行未走正常退出流程 (pid={} 起于 {}) — 进程可能崩溃/被强杀/断电; \
         正常关闭会写 clean=1。若下面有 panic 现场则是 panic 类, 没有则是访问冲突或被外部结束。",
        if pid.is_empty() { "?" } else { pid },
        if started.is_empty() { "?" } else { started },
    ))
}

fn parse_state(text: &str) -> (String, String, bool) {
    let mut pid = String::new();
    let mut started = String::new();
    let mut clean = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("pid=") {
            pid = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("started=") {
            started = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("clean=") {
            clean = v.trim() == "1";
        }
    }
    (pid, started, clean)
}

/// 追加一条记录到 <dir>/crash.log (无锁, 不做任何可能阻塞的同步)
pub fn append_record(dir: &Path, record: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(CRASH_FILE);
    let need_rotate = std::fs::metadata(&path)
        .map(|m| m.len() > MAX_CRASH_BYTES)
        .unwrap_or(false);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true);
    if need_rotate {
        opts.write(true).truncate(true);
    } else {
        opts.append(true);
    }
    let mut f = opts.open(&path)?;
    if need_rotate {
        f.write_all("\n===== crash.log 超过 1MB 已轮转 (旧内容见 crash-archive.log) =====\n".as_bytes())?;
    }
    f.write_all(record.as_bytes())?;
    f.flush()
}

/// 装 panic 钩子。必须在任何工作线程起来之前调用 (lib.rs setup 早段)。
pub fn install(data_dir: PathBuf) {
    let _ = std::fs::create_dir_all(&data_dir);
    std::panic::set_hook(Box::new(move |info| {
        // 钩子内三条铁律: 不抢锁 (不碰 runtime_log)、不 panic、出错全吞。
        let thread = std::thread::current()
            .name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "unnamed".to_string());
        let payload = info.payload();
        let msg = if let Some(s) = payload.downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = payload.downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".to_string()
        };
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let record = format_record(&stamp(), &thread, &msg, &loc, &backtrace);
        let _ = append_record(&data_dir, &record);
        // 有控制台时也留一份 (stderr → data/bot-stdout.log.err)
        let _ = std::io::stderr().write_all(record.as_bytes());
    }));
}

/// 进程启动标记: 返回"上一轮非正常退出"的结论 (无则 None), 并把本轮标记为 clean=0
pub fn begin_run(dir: &Path) -> Option<String> {
    let path = dir.join(STATE_FILE);
    let prev = std::fs::read_to_string(&path).ok();
    let conclusion = prev.as_deref().and_then(|text| {
        let (pid, started, clean) = parse_state(text);
        describe_previous_run(&pid, &started, clean)
    });
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(
        &path,
        format!(
            "pid={}\nstarted={}\nclean=0\n",
            std::process::id(),
            stamp()
        ),
    );
    conclusion
}

/// 正常退出时打标 (RunEvent::ExitRequested)
pub fn mark_clean_exit(dir: &Path) {
    let path = dir.join(STATE_FILE);
    let prev = std::fs::read_to_string(&path).unwrap_or_default();
    let (pid, started, _) = parse_state(&prev);
    let _ = std::fs::write(
        &path,
        format!(
            "pid={}\nstarted={}\nclean=1\n",
            if pid.is_empty() {
                std::process::id().to_string()
            } else {
                pid
            },
            started
        ),
    );
}

/// 启动回灌: crash.log 有内容 → 归档到 crash-archive.log + 清空, 返回原文 (同一次崩溃只报一次)
pub fn surface_previous(dir: &Path) -> Option<String> {
    let path = dir.join(CRASH_FILE);
    let text = std::fs::read_to_string(&path).ok()?;
    if text.trim().is_empty() {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    // 归档失败也不能让同一条崩溃每次启动都重报 → 先归档, 再无条件清空
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(ARCHIVE_FILE))
    {
        let _ = f.write_all(text.as_bytes());
        let _ = f.flush();
    }
    let _ = std::fs::write(&path, b"");
    Some(text)
}

// ---- 便捷包装 (走 exe 同目录的 data/) ----

fn app_data_dir() -> PathBuf {
    crate::screenshot::rel_path("data")
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn install_here() {
    install(app_data_dir());
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn begin_run_here() -> Option<String> {
    begin_run(&app_data_dir())
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn surface_previous_here() -> Option<String> {
    surface_previous(&app_data_dir())
}

pub fn mark_clean_exit_here() {
    mark_clean_exit(&app_data_dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("waib_crashlog_{}", name));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn test_clamp_utf8_never_splits_multibyte() {
        // "崩溃" = 每个汉字 3 字节; 上限切在汉字中间时必须退到字符边界 (否则切片 panic)
        let s = "崩溃现场abc";
        for max in 0..s.len() {
            let got = clamp_utf8(s, max);
            assert!(got.len() <= max);
            assert!(s.starts_with(got), "截断必须是前缀: {:?}", got);
        }
        assert_eq!(clamp_utf8(s, 1000), s);
    }

    #[test]
    fn test_format_record_has_all_fields() {
        let r = format_record("2026-09-10 21:00:00.000", "watcher", "boom", "src/a.rs:1:2", "bt");
        assert!(r.contains("CRASH 2026-09-10 21:00:00.000"));
        assert!(r.contains("thread: watcher"));
        assert!(r.contains("message: boom"));
        assert!(r.contains("src/a.rs:1:2"));
        assert!(r.contains("bt"));
        assert!(r.contains("/CRASH"));
    }

    #[test]
    fn test_describe_previous_run_only_when_unclean() {
        assert!(describe_previous_run("123", "2026-09-10", true).is_none());
        let s = describe_previous_run("123", "2026-09-10", false).expect("未正常退出必须有结论");
        assert!(s.contains("未走正常退出流程"));
        assert!(s.contains("pid=123"));
        // 缺字段也不能出现 "pid=?" 之外的怪东西
        assert!(describe_previous_run("", "", false).unwrap().contains("pid=?"));
    }

    #[test]
    fn test_parse_state_roundtrip() {
        let (pid, started, clean) = parse_state("pid=99\nstarted=2026-09-10 21:00:00.000\nclean=1\n");
        assert_eq!(pid, "99");
        assert_eq!(started, "2026-09-10 21:00:00.000");
        assert!(clean);
        assert!(!parse_state("pid=1\n").2, "缺 clean 视为不干净 (保守)");
    }

    #[test]
    fn test_begin_run_detects_unclean_then_clean() {
        let dir = tmp("state");
        // 首次运行: 没有上轮标记 → 无结论
        assert!(begin_run(&dir).is_none());
        // 模拟"上轮没打 clean=1 (崩溃)": 直接再开一轮
        let first = begin_run(&dir).expect("上轮 clean=0 → 必须报非正常退出");
        assert!(first.contains("未走正常退出流程"));
        // 正常退出后再开一轮 → 无结论
        mark_clean_exit(&dir);
        assert!(begin_run(&dir).is_none(), "clean=1 之后不应再报");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_append_record_appends_and_creates_dir() {
        let dir = tmp("append");
        assert!(!dir.exists());
        append_record(&dir, "REC-A\n").unwrap();
        append_record(&dir, "REC-B\n").unwrap();
        let text = std::fs::read_to_string(dir.join(CRASH_FILE)).unwrap();
        assert!(text.contains("REC-A"));
        assert!(text.contains("REC-B"));
        assert_eq!(text.matches("REC-").count(), 2, "必须是追加不是覆盖");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_surface_previous_archives_and_reports_once() {
        let dir = tmp("surface");
        std::fs::create_dir_all(&dir).unwrap();
        append_record(&dir, "PANIC-XYZ\n").unwrap();
        let got = surface_previous(&dir).expect("有崩溃必须回灌");
        assert!(got.contains("PANIC-XYZ"));
        // 归档保留原文
        let arch = std::fs::read_to_string(dir.join(ARCHIVE_FILE)).unwrap();
        assert!(arch.contains("PANIC-XYZ"));
        // 同一条崩溃只报一次
        assert!(surface_previous(&dir).is_none(), "清空后不应重复上报");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_surface_previous_none_when_missing_or_blank() {
        let dir = tmp("surface_empty");
        assert!(surface_previous(&dir).is_none(), "文件不存在 → None");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(CRASH_FILE), b"\n  \n").unwrap();
        assert!(surface_previous(&dir).is_none(), "只有空白 → None");
        assert!(!dir.join(CRASH_FILE).exists(), "空白文件应被清掉, 不要每次启动都读它");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
