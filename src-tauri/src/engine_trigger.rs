// v5.4: 事件驱动触发器 (老板 P5 拍板: 隐藏 "audio" 字眼, 核心机密)
// 直接 FFI 调 6 个导出函数: WAT_Start/StartPids/Stop/IsRunning/SetPeakCallback/GetLastPeak/GetVersion
use libloading::{Library, Symbol};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, AtomicI32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

// 事件类型: 推给 Svelte 5 UI
#[derive(Clone, serde::Serialize)]
pub struct TriggerEvent {
    pub kind: String,    // "fire" / "start" / "stop" / "error"
    pub peak: f32,
    pub duration_ms: i32,
    pub pid: i32,
    pub msg: String,
}

// Cdecl 函数签名 (跟 C# DllImport Cdecl 一致, Rust extern "C" 默认就是 Cdecl)
type EngineStart = unsafe extern "C" fn(i32) -> i32;
type EngineStartPids = unsafe extern "C" fn(*const i32, i32) -> i32;
type EngineStop = unsafe extern "C" fn();
type EngineIsRunning = unsafe extern "C" fn() -> i32;
type EngineSetPeakCallback = unsafe extern "C" fn(Option<unsafe extern "C" fn(f32, i32)>);
type EngineGetLastPeak = unsafe extern "C" fn() -> f32;
type EngineGetVersion = unsafe extern "C" fn() -> *const i8;

// 全局状态
struct TriggerState {
    lib: Option<Library>,
    tx: Option<Sender<TriggerEvent>>,
}

static STATE: Lazy<Arc<Mutex<TriggerState>>> = Lazy::new(|| {
    Arc::new(Mutex::new(TriggerState { lib: None, tx: None }))
});

static POLL_COUNT: AtomicI64 = AtomicI64::new(0);
static FIRE_COUNT: AtomicI64 = AtomicI64::new(0);
static LAST_PID: AtomicI32 = AtomicI32::new(0);

// Peak callback (Cdecl) - 静态函数避免被回收
unsafe extern "C" fn peak_callback(peak: f32, duration_ms: i32) {
    let polls = POLL_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    let fires = FIRE_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    LAST_PID.store(LAST_PID.load(Ordering::Relaxed), Ordering::Relaxed);
    crate::runtime_log::info(&format!(
        "[trigger] 触发 #{} (采样={} 触发={}) v={:.3} t={}ms",
        fires, polls, fires, peak, duration_ms
    ));
    let state = STATE.lock();
    if let Some(tx) = &state.tx {
        let _ = tx.send(TriggerEvent {
            kind: "fire".to_string(),
            peak,
            duration_ms,
            pid: LAST_PID.load(Ordering::Relaxed),
            msg: format!("v={:.3} t={}ms", peak, duration_ms),
        });
    } else {
        crate::runtime_log::warn("[trigger] 触发但无消费者");
    }
}

// DLL 路径 - 跟 EXE 同目录
fn dll_path() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let dir = exe.parent().unwrap_or(std::path::Path::new("."));
    dir.join("WechatAIBot.Trigger.Cpp.dll")
}

pub fn try_start(tx: Sender<TriggerEvent>, target_pid: i32) -> Result<String, String> {
    crate::runtime_log::info(&format!("[trigger] try_start pid={}", target_pid));
    let mut state = STATE.lock();
    if state.lib.is_some() {
        crate::runtime_log::warn("[trigger] try_start: already loaded");
        return Err("already loaded".to_string());
    }
    let path = dll_path();
    if !path.exists() {
        // v5.4.5 上线审计 P1-4: 错误日志不回显完整 DLL 路径 (防机制字样泄露进 runtime.log)
        crate::runtime_log::err("[trigger] 组件加载失败 (文件缺失)");
        return Err("组件加载失败".to_string());
    }
    let lib = unsafe { Library::new(&path) }
        .map_err(|_| {
            crate::runtime_log::err("[trigger] 组件加载失败");
            "组件加载失败".to_string()
        })?;
    state.lib = Some(lib);
    state.tx = Some(tx);

    unsafe {
        let start: Symbol<EngineStart> = state.lib.as_ref().unwrap().get(b"WAT_Start")
            .map_err(|e| format!("入口1 not found: {}", e))?;
        let set_cb: Symbol<EngineSetPeakCallback> = state.lib.as_ref().unwrap().get(b"WAT_SetPeakCallback")
            .map_err(|e| format!("入口2 not found: {}", e))?;
        let get_ver: Symbol<EngineGetVersion> = state.lib.as_ref().unwrap().get(b"WAT_GetVersion")
            .map_err(|e| format!("入口3 not found: {}", e))?;

        // 设置 callback
        set_cb(Some(peak_callback));
        crate::runtime_log::info("[trigger] 回调注册 OK");

        // 启动监控
        let r = start(target_pid);
        if r == 0 {
            crate::runtime_log::err("[trigger] 启动返回 0");
            return Err("启动返回 0".to_string());
        }
        crate::runtime_log::info(&format!("[trigger] 启动 OK ({})", target_pid));

        // 拿版本
        let ver_ptr = get_ver();
        let ver = if !ver_ptr.is_null() {
            std::ffi::CStr::from_ptr(ver_ptr).to_string_lossy().to_string()
        } else {
            "(null)".to_string()
        };

        crate::runtime_log::info(&format!("[trigger] started, pid={}, ver={}", target_pid, ver));
        let _ = state.tx.as_ref().unwrap().send(TriggerEvent {
            kind: "start".to_string(),
            peak: 0.0,
            duration_ms: 0,
            pid: target_pid,
            msg: format!("started, ver={}", ver),
        });
        Ok(ver)
    }
}

pub fn try_stop() -> Result<(), String> {
    let mut state = STATE.lock();
    if let Some(lib) = state.lib.as_ref() {
        unsafe {
            let stop: Symbol<EngineStop> = lib.get(b"WAT_Stop")
                .map_err(|e| format!("入口4 not found: {}", e))?;
            stop();
        }
    }
    state.lib = None;
    let _ = state.tx.as_ref().map(|tx| tx.send(TriggerEvent {
        kind: "stop".to_string(),
        peak: 0.0,
        duration_ms: 0,
        pid: 0,
        msg: "stopped".to_string(),
    }));
    state.tx = None;
    Ok(())
}

pub fn is_running() -> bool {
    let state = STATE.lock();
    if let Some(lib) = state.lib.as_ref() {
        unsafe {
            if let Ok(is_r) = lib.get::<EngineIsRunning>(b"WAT_IsRunning") {
                return is_r() != 0;
            }
        }
    }
    false
}

pub fn stats() -> (i64, i64) {
    (POLL_COUNT.load(Ordering::Relaxed), FIRE_COUNT.load(Ordering::Relaxed))
}

pub fn try_start_pids(pids: Vec<i32>, tx: Sender<TriggerEvent>) -> Result<String, String> {
    crate::runtime_log::info(&format!("[trigger] try_start_pids pids={:?}", pids));
    let mut state = STATE.lock();
    if state.lib.is_some() {
        crate::runtime_log::warn("[trigger] try_start_pids: already loaded");
        return Err("already loaded".to_string());
    }
    let path = dll_path();
    if !path.exists() {
        crate::runtime_log::err("[trigger] 组件加载失败 (文件缺失)");
        return Err("组件加载失败".to_string());
    }
    let lib = unsafe { Library::new(&path) }
        .map_err(|_| {
            crate::runtime_log::err("[trigger] 组件加载失败");
            "组件加载失败".to_string()
        })?;
    state.lib = Some(lib);
    state.tx = Some(tx);

    unsafe {
        let set_cb: Symbol<EngineSetPeakCallback> = state.lib.as_ref().unwrap().get(b"WAT_SetPeakCallback")
            .map_err(|e| format!("入口2 not found: {}", e))?;
        let get_ver: Symbol<EngineGetVersion> = state.lib.as_ref().unwrap().get(b"WAT_GetVersion")
            .map_err(|e| format!("入口3 not found: {}", e))?;

        set_cb(Some(peak_callback));
        crate::runtime_log::info("[trigger] 回调注册 OK");

        if pids.is_empty() {
            return Err("pids empty".to_string());
        }
        let start_pids: Symbol<EngineStartPids> = state.lib.as_ref().unwrap().get(b"WAT_StartPids")
            .map_err(|e| format!("入口5 not found: {}", e))?;
        let r = start_pids(pids.as_ptr(), pids.len() as i32);
        if r == 0 {
            crate::runtime_log::err("[trigger] 启动(多进程)返回 0");
            return Err("启动(多进程)返回 0".to_string());
        }
        crate::runtime_log::info(&format!("[trigger] 启动 OK ({:?})", pids));

        let ver_ptr = get_ver();
        let ver = if !ver_ptr.is_null() {
            std::ffi::CStr::from_ptr(ver_ptr).to_string_lossy().to_string()
        } else {
            "(null)".to_string()
        };

        crate::runtime_log::info(&format!("[trigger] started pids={:?}, ver={}", pids, ver));
        let _ = state.tx.as_ref().unwrap().send(TriggerEvent {
            kind: "start".to_string(),
            peak: 0.0,
            duration_ms: 0,
            pid: pids[0],
            msg: format!("started pids={:?}, ver={}", pids, ver),
        });
        Ok(ver)
    }
}
