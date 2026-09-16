// v5.4: 事件驱动触发器 (老板 P5 拍板: 隐藏 "audio" 字眼, 核心机密)
// 直接 FFI 调 6 个导出函数: WAT_Start/StartPids/Stop/IsRunning/SetPeakCallback/GetLastPeak/GetVersion
use libloading::{Library, Symbol};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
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
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
type EngineGetLastPeak = unsafe extern "C" fn() -> f32;
type EngineGetVersion = unsafe extern "C" fn() -> *const i8;

// 全局状态
struct TriggerState {
    lib: Option<Library>,
    tx: Option<Sender<TriggerEvent>>,
}

// v5.8.17 (老板 9/14 令 "pids empty 这种内部术语要改掉"):
//   这一组是**会显示到界面的**错误文案 (前端 catch 后直接 "启动失败: {e}"), 所以必须是人话。
//   技术细节 (符号名/返回码/DLL 状态) 一律走 runtime_log, 不进返回值 —— 客户看不懂也不该看到。
const ALREADY_RUNNING: &str = "智能监控已经在运行中，无需重复启动";
const COMPONENT_BROKEN: &str = "软件组件不完整，请重新安装软件后再试";
const START_FAILED: &str = "启动失败，请重启软件后重试";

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
    // v5.8.8 (9/13 P1-11 修复): 改用 **try_lock** —— 这个回调跑在引擎自己的线程上,
    //   而 try_stop / try_start 会在**持有 STATE.lock() 的情况下**调用 DLL
    //   (WAT_Stop / WAT_Start)。回调若在这里阻塞等锁, 而 DLL 的 stop 又等待回调线程收尾,
    //   就是教科书式锁反转死锁: 停止路径永久挂住, 最终被看门狗强杀进程。
    //   "丢一个触发事件"远好过"整条链路挂死": 拿不到锁就记一行日志直接返回 (不阻塞 DLL)。
    if let Some(state) = STATE.try_lock() {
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
    } else {
        crate::runtime_log::warn("[trigger] 触发时状态锁被占用 (DLL 正在 start/stop), 丢弃本轮触发");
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
        return Err(ALREADY_RUNNING.to_string());
    }
    let path = dll_path();
    if !path.exists() {
        // v5.4.5 上线审计 P1-4: 错误日志不回显完整 DLL 路径 (防机制字样泄露进 runtime.log)
        crate::runtime_log::err("[trigger] 组件加载失败 (文件缺失)");
        return Err(COMPONENT_BROKEN.to_string());
    }
    let lib = unsafe { Library::new(&path) }
        .map_err(|_| {
            crate::runtime_log::err("[trigger] 组件加载失败");
            COMPONENT_BROKEN.to_string()
        })?;
    state.lib = Some(lib);
    state.tx = Some(tx);

    // v5.8.8 (9/13 审计): 符号解析失败必须**把状态清干净**再返回 —— 原实现用 `?` 直接退出,
    //   而 state.lib 已经是 Some → 之后每次 try_start 都被 "already loaded" 永久拒绝,
    //   触发器彻底死掉直到重启进程, 同时还漏着一个已加载的模块句柄。
    // v5.8.17 (老板 9/14 令): 返回值也不再带 "入口2 not found: …" 这种内部术语 ——
    //   技术细节照旧进 runtime.log, 界面只给客户能照做的一句话。
    macro_rules! sym_or_cleanup {
        ($name:literal, $ty:ty, $what:literal) => {
            match state.lib.as_ref().unwrap().get::<$ty>($name) {
                Ok(s) => s,
                Err(e) => {
                    crate::runtime_log::err(&format!("[trigger] 符号缺失 {}: {}", $what, e));
                    state.lib = None;
                    state.tx = None;
                    return Err(COMPONENT_BROKEN.to_string());
                }
            }
        };
    }

    unsafe {
        let start: Symbol<EngineStart> = sym_or_cleanup!(b"WAT_Start", EngineStart, "入口1");
        let set_cb: Symbol<EngineSetPeakCallback> =
            sym_or_cleanup!(b"WAT_SetPeakCallback", EngineSetPeakCallback, "入口2");
        let get_ver: Symbol<EngineGetVersion> =
            sym_or_cleanup!(b"WAT_GetVersion", EngineGetVersion, "入口3");

        // 设置 callback
        set_cb(Some(peak_callback));
        crate::runtime_log::info("[trigger] 回调注册 OK");

        // 启动监控
        let r = start(target_pid);
        if r == 0 {
            crate::runtime_log::err("[trigger] 启动返回 0");
            return Err(START_FAILED.to_string());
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
        // v5.8.18 (老板 9/14 令): 返回值不再带 "入口4 not found: …" 这种内部术语 ——
        //   技术细节进 runtime.log, 界面只给客户能照做的一句话。
        //   同时把"符号缺失就提前 return"改成继续清理状态: 原写法会留下一个已加载的模块句柄
        //   和 tx (半截状态), 与 v5.8.8 在 try_start 修掉的是同一类问题。
        match unsafe { lib.get::<EngineStop>(b"WAT_Stop") } {
            Ok(stop) => unsafe { stop() },
            Err(e) => crate::runtime_log::warn(&format!(
                "[trigger] 停止入口 (WAT_Stop) 缺失: {} → 跳过调用, 仍清理状态",
                e
            )),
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
        return Err(ALREADY_RUNNING.to_string());
    }
    let path = dll_path();
    if !path.exists() {
        crate::runtime_log::err("[trigger] 组件加载失败 (文件缺失)");
        return Err(COMPONENT_BROKEN.to_string());
    }
    let lib = unsafe { Library::new(&path) }
        .map_err(|_| {
            crate::runtime_log::err("[trigger] 组件加载失败");
            COMPONENT_BROKEN.to_string()
        })?;
    state.lib = Some(lib);
    state.tx = Some(tx);

    unsafe {
        // v5.8.17: 符号缺失原本会把 "入口2 not found: …" 返回给界面 (内部术语),
        //   现在细节进日志、界面统一给一句客户能照做的提示; 同时把已加载状态清干净,
        //   否则后续每次启动都被 "already loaded" 永久拒绝 (v5.8.8 同类修复的遗漏点)。
        macro_rules! sym_or_cleanup_pids {
            ($name:literal, $ty:ty, $what:literal) => {
                match state.lib.as_ref().unwrap().get::<$ty>($name) {
                    Ok(s) => s,
                    Err(e) => {
                        crate::runtime_log::err(&format!("[trigger] 符号缺失 {}: {}", $what, e));
                        state.lib = None;
                        state.tx = None;
                        return Err(COMPONENT_BROKEN.to_string());
                    }
                }
            };
        }
        let set_cb: Symbol<EngineSetPeakCallback> =
            sym_or_cleanup_pids!(b"WAT_SetPeakCallback", EngineSetPeakCallback, "入口2");
        let get_ver: Symbol<EngineGetVersion> =
            sym_or_cleanup_pids!(b"WAT_GetVersion", EngineGetVersion, "入口3");

        set_cb(Some(peak_callback));
        crate::runtime_log::info("[trigger] 回调注册 OK");

        if pids.is_empty() {
            crate::runtime_log::warn("[trigger] try_start_pids 拒绝: pids 为空 (没找到微信窗口)");
            return Err("没找到微信窗口，请先打开并登录微信".to_string());
        }
        let start_pids: Symbol<EngineStartPids> =
            sym_or_cleanup_pids!(b"WAT_StartPids", EngineStartPids, "入口5");
        let r = start_pids(pids.as_ptr(), pids.len() as i32);
        if r == 0 {
            crate::runtime_log::err("[trigger] 启动(多进程)返回 0");
            return Err(START_FAILED.to_string());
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
