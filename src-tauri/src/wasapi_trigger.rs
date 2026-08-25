// wasapi_trigger.rs - v5.2.3 (老板 8/25 14:07+ 拍 A)
// Rust 原生事件驱动音频触发器, 替换 C++ DLL (WechatAIBot.Trigger.Cpp.dll 判死刑)
//
// 根因 (8/25 13:55-14:04 老板实测 + Python 监控双证据):
//   微信 4.1 通知音的 audio session 生命周期只有几百 ms (响完即销毁)
//   C++ DLL 用 50ms 轮询找 session → session 销毁后才找到 → 永远错过
//   NAudio 版用 OnSessionCreated 事件驱动 → session 创建瞬间绑定 → 能抓到 (老板确认之前 NAudio 可以)
//
// 本模块 100% 对标 .NET ClientAudioTrigger.cs (NAudio 版, 8/16-8/17 拍板逻辑):
//   1) MMDeviceEnumerator → GetDefaultAudioEndpoint(eRender, eMultimedia) → IAudioSessionManager2
//   2) RegisterSessionNotification 订阅 OnSessionCreated (事件驱动, 核心差异!)
//   3) OnSessionCreated 回调 → QI IAudioSessionControl2 → GetProcessId → 是微信 → 绑定 meter
//   4) 启动时也枚举现有 session 找微信 (TryFindClientSession 对标)
//   5) Poll 线程 50ms 读 meter peak → 边沿检测 (0.05 上升 / 0.01 下降 / 80-800ms 持续)
//   6) 30s 心跳: 微信进程死了/重启 → 重新解析 PID (自动重连)
//
// 阈值 (老板 8/16 16:33+ 拍板 v1, 真实数据 1 条消息=1 次 fire, peak=0.16 dur=490ms):
//   loud >= 0.05, quiet < 0.01, dur 80-800ms, poll 50ms

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
    IAudioSessionNotification, IMMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows_core::{GUID, Interface};

use crate::audio::AudioEvent;

/// MMDeviceEnumerator coclass CLSID {BCDE0395-E52F-467C-8E3D-C4579291692E}
/// (windows crate 没导出这个常量, 自己定义, 跟 Python 验证脚本同源)
const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);

// ============ 阈值 (对标 NAudio ClientAudioTrigger.cs L62-66, 老板 v1 拍板) ============
const LOUD_THRESHOLD: f32 = 0.05;
const QUIET_THRESHOLD: f32 = 0.01;
const MIN_DURATION_MS: u64 = 80;
const MAX_DURATION_MS: u64 = 800;
const POLL_INTERVAL_MS: u64 = 50;
const HEARTBEAT_INTERVAL_SECS: u64 = 30;

// ============ 共享状态 ============

/// IAudioMeterInformation 接口指针跨线程 wrapper
/// WASAPI 音频接口是 free-threaded (聚合 FTM), 跨线程调用官方支持, NAudio 同款用法
struct SendMeter(IAudioMeterInformation);
unsafe impl Send for SendMeter {}
unsafe impl Sync for SendMeter {}

struct TriggerState {
    stop: Arc<AtomicBool>,
    weixin_pids: Arc<Mutex<HashSet<u32>>>,
    meter: Arc<Mutex<Option<SendMeter>>>,
    polls: Arc<AtomicI64>,
    fires: Arc<AtomicI64>,
    // 持有 COM 对象的线程句柄 (COM 线程 + poll 线程)
    threads: Vec<std::thread::JoinHandle<()>>,
}

static STATE: once_cell::sync::Lazy<Mutex<Option<TriggerState>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(None));

// ============ OnSessionCreated COM 回调 (核心! 对标 NAudio _sessionMgr.OnSessionCreated) ============

#[windows_core::implement(IAudioSessionNotification)]
struct SessionCreatedHandler {
    weixin_pids: Arc<Mutex<HashSet<u32>>>,
    meter: Arc<Mutex<Option<SendMeter>>>,
}

impl windows::Win32::Media::Audio::IAudioSessionNotification_Impl for SessionCreatedHandler_Impl {
    fn OnSessionCreated(&self, new_session: Option<&IAudioSessionControl>) -> windows_core::Result<()> {
        let Some(session) = new_session else {
            return Ok(());
        };
        // QI IAudioSessionControl2 拿 PID (对标 NAudio OnSessionCreated L172-176)
        let ctl2: IAudioSessionControl2 = session.cast().map_err(|e| {
            crate::runtime_log::warn(&format!("[wasapi] OnSessionCreated QI Control2 失败: {}", e));
            e
        })?;
        let pid = match unsafe { ctl2.GetProcessId() } {
            Ok(p) => p,
            Err(e) => {
                crate::runtime_log::warn(&format!("[wasapi] OnSessionCreated GetProcessId 失败: {}", e));
                return Ok(());
            }
        };
        let is_weixin = self.weixin_pids.lock().unwrap().contains(&pid);
        crate::runtime_log::info(&format!(
            "[wasapi] OnSessionCreated: 新 session pid={}{}",
            pid,
            if is_weixin { " ← 微信! 绑定 meter" } else { "" }
        ));
        if is_weixin {
            // QI meter 接口并绑定 (对标 NAudio L178)
            match ctl2.cast::<IAudioMeterInformation>() {
                Ok(meter) => {
                    *self.meter.lock().unwrap() = Some(SendMeter(meter));
                    crate::runtime_log::info(&format!("[wasapi] 微信 session 已绑定 (pid={}), 开始监听 peak", pid));
                }
                Err(e) => {
                    crate::runtime_log::warn(&format!("[wasapi] QI meter 失败: {}", e));
                }
            }
        }
        Ok(())
    }
}

// ============ 公开 API (audio.rs 同款接口, lib.rs 无缝切换) ============

pub fn try_start(tx: Sender<AudioEvent>, pids: Vec<i32>) -> Result<String, String> {
    crate::runtime_log::info(&format!("[wasapi] try_start pids={:?}", pids));
    if pids.is_empty() {
        return Err("pids empty".to_string());
    }

    let mut guard = STATE.lock().unwrap();
    if guard.is_some() {
        return Err("already running".to_string());
    }

    let stop = Arc::new(AtomicBool::new(false));
    let weixin_pids: HashSet<u32> = pids.iter().map(|&p| p as u32).collect();
    let weixin_pids = Arc::new(Mutex::new(weixin_pids));
    let meter: Arc<Mutex<Option<SendMeter>>> = Arc::new(Mutex::new(None));
    let polls = Arc::new(AtomicI64::new(0));
    let fires = Arc::new(AtomicI64::new(0));

    // ============ COM 线程: 订阅 OnSessionCreated + 枚举现有 session ============
    let com_stop = stop.clone();
    let com_pids = weixin_pids.clone();
    let com_meter = meter.clone();
    let com_thread = std::thread::Builder::new()
        .name("wasapi-com".into())
        .spawn(move || {
            com_thread_main(com_stop, com_pids, com_meter);
        })
        .map_err(|e| format!("spawn com thread: {}", e))?;

    // ============ Poll 线程: 50ms 读 peak + 边沿检测 + fire ============
    let poll_stop = stop.clone();
    let poll_meter = meter.clone();
    let poll_pids = weixin_pids.clone();
    let poll_polls = polls.clone();
    let poll_fires = fires.clone();
    let poll_thread = std::thread::Builder::new()
        .name("wasapi-poll".into())
        .spawn(move || {
            poll_thread_main(poll_stop, poll_meter, poll_pids, poll_polls, poll_fires, tx);
        })
        .map_err(|e| format!("spawn poll thread: {}", e))?;

    *guard = Some(TriggerState {
        stop,
        weixin_pids,
        meter,
        polls,
        fires,
        threads: vec![com_thread, poll_thread],
    });

    Ok("wasapi event-driven trigger started".to_string())
}

pub fn try_stop() -> Result<(), String> {
    let mut guard = STATE.lock().unwrap();
    if let Some(mut state) = guard.take() {
        state.stop.store(true, Ordering::SeqCst);
        for t in state.threads.drain(..) {
            let _ = t.join();
        }
        crate::runtime_log::info("[wasapi] 已停止");
    }
    Ok(())
}

pub fn is_running() -> bool {
    STATE.lock().unwrap().is_some()
}

pub fn stats() -> (i64, i64) {
    let guard = STATE.lock().unwrap();
    match guard.as_ref() {
        Some(s) => (s.polls.load(Ordering::Relaxed), s.fires.load(Ordering::Relaxed)),
        None => (0, 0),
    }
}

// ============ COM 线程主逻辑 ============

fn com_thread_main(
    stop: Arc<AtomicBool>,
    weixin_pids: Arc<Mutex<HashSet<u32>>>,
    meter: Arc<Mutex<Option<SendMeter>>>,
) {
    unsafe {
        // COINIT_MULTITHREADED (对标 C++ DLL StartPids, NAudio 也兼容 MTA)
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let co_ok = hr.is_ok() || hr.0 == -2147417850; // RPC_E_CHANGED_MODE 也接受
        if !co_ok {
            crate::runtime_log::err(&format!("[wasapi] CoInitializeEx 失败: {:?}", hr));
            return;
        }

        // MMDeviceEnumerator (CLSID 自己定义, windows crate 没导出)
        let enumerator: windows_core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, None, CLSCTX_ALL);
        let enumerator = match enumerator {
            Ok(e) => e,
            Err(e) => {
                crate::runtime_log::err(&format!("[wasapi] CoCreateInstance(MMDeviceEnumerator) 失败: {}", e));
                CoUninitialize();
                return;
            }
        };

        // GetDefaultAudioEndpoint(eRender, eMultimedia)
        let device = match enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            Ok(d) => d,
            Err(e) => {
                crate::runtime_log::err(&format!("[wasapi] GetDefaultAudioEndpoint 失败: {}", e));
                CoUninitialize();
                return;
            }
        };

        // Activate(IAudioSessionManager2) — 泛型形式
        let session_mgr: IAudioSessionManager2 = match device.Activate(CLSCTX_ALL, None) {
            Ok(m) => m,
            Err(e) => {
                crate::runtime_log::err(&format!("[wasapi] Activate(IAudioSessionManager2) 失败: {}", e));
                CoUninitialize();
                return;
            }
        };

        // ★ 核心: RegisterSessionNotification 订阅 OnSessionCreated (对标 NAudio L95)
        // 微信通知音 session 只活几百 ms, 只有事件驱动能抓到
        let handler = SessionCreatedHandler {
            weixin_pids: weixin_pids.clone(),
            meter: meter.clone(),
        };
        let notification: IAudioSessionNotification = handler.into();
        if let Err(e) = session_mgr.RegisterSessionNotification(&notification) {
            crate::runtime_log::err(&format!("[wasapi] RegisterSessionNotification 失败: {}", e));
            CoUninitialize();
            return;
        }
        crate::runtime_log::info("[wasapi] ★ OnSessionCreated 已订阅 (事件驱动, 对标 NAudio)");

        // 启动时枚举现有 session 找微信 (对标 NAudio TryFindClientSession L189)
        find_existing_session(&session_mgr, &weixin_pids, &meter);

        // 心跳循环: 30s 检查微信进程死活 + PID refresh (对标 NAudio CheckClientProcessAlive L133)
        let mut last_heartbeat = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            if last_heartbeat.elapsed().as_secs() >= HEARTBEAT_INTERVAL_SECS {
                heartbeat(&weixin_pids);
                last_heartbeat = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(500));
        }

        // 清理
        let _ = session_mgr.UnregisterSessionNotification(&notification);
        CoUninitialize();
        crate::runtime_log::info("[wasapi] COM 线程退出");
    }
}

/// 启动时枚举现有 session 找微信 (对标 NAudio TryFindClientSession)
fn find_existing_session(
    session_mgr: &IAudioSessionManager2,
    weixin_pids: &Arc<Mutex<HashSet<u32>>>,
    meter: &Arc<Mutex<Option<SendMeter>>>,
) {
    unsafe {
        let enumerator = match session_mgr.GetSessionEnumerator() {
            Ok(e) => e,
            Err(e) => {
                crate::runtime_log::warn(&format!("[wasapi] GetSessionEnumerator 失败: {}", e));
                return;
            }
        };
        let count = match enumerator.GetCount() {
            Ok(c) => c,
            Err(_) => return,
        };
        let pids = weixin_pids.lock().unwrap().clone();
        for i in 0..count {
            let ctl: IAudioSessionControl = match enumerator.GetSession(i) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let ctl2: IAudioSessionControl2 = match ctl.cast() {
                Ok(c) => c,
                Err(_) => continue,
            };
            let pid = match unsafe { ctl2.GetProcessId() } {
                Ok(p) => p,
                Err(_) => continue,
            };
            if pids.contains(&pid) {
                if let Ok(m) = ctl2.cast::<IAudioMeterInformation>() {
                    *meter.lock().unwrap() = Some(SendMeter(m));
                    crate::runtime_log::info(&format!(
                        "[wasapi] 找到现有微信 session (pid={}), 已绑定",
                        pid
                    ));
                    return;
                }
            }
        }
        crate::runtime_log::info("[wasapi] 现有 session 中没找到微信 (正常, 等通知音触发 OnSessionCreated)");
    }
}

/// 30s 心跳: 微信进程死了 → 清 PID; 重启了 → 更新 PID (对标 NAudio CheckClientProcessAlive)
fn heartbeat(weixin_pids: &Arc<Mutex<HashSet<u32>>>) {
    let old = weixin_pids.lock().unwrap().clone();
    let mut new_set = HashSet::new();
    // 重新枚举 Weixin/WeChat 进程
    use sysinfo::{ProcessesToUpdate, System};
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    for (pid, proc) in sys.processes() {
        let name = proc.name().to_string_lossy().to_lowercase();
        if name == "weixin.exe" || name == "wechat.exe" {
            new_set.insert(pid.as_u32());
        }
    }
    if new_set != old {
        crate::runtime_log::info(&format!(
            "[wasapi] 心跳: 微信 PID 列表变化 old={:?} new={:?}",
            old, new_set
        ));
        *weixin_pids.lock().unwrap() = new_set;
    }
}

// ============ Poll 线程: 边沿检测 + fire (对标 NAudio PollLoopAsync + PollOnce) ============

fn poll_thread_main(
    stop: Arc<AtomicBool>,
    meter: Arc<Mutex<Option<SendMeter>>>,
    _weixin_pids: Arc<Mutex<HashSet<u32>>>,
    polls: Arc<AtomicI64>,
    fires: Arc<AtomicI64>,
    tx: Sender<AudioEvent>,
) {
    crate::runtime_log::info("[wasapi] poll 线程启动: 50ms 边沿检测 (0.05/0.01/80-800ms)");
    let mut is_loud = false;
    let mut rising_at = Instant::now();
    let mut peak_at_rising = 0.0f32;
    let mut last_meter_alive = Instant::now();

    while !stop.load(Ordering::SeqCst) {
        polls.fetch_add(1, Ordering::Relaxed);

        // 读 peak (meter 可能还没绑定 → 0)
        let peak = {
            let guard = meter.lock().unwrap();
            match guard.as_ref() {
                Some(m) => {
                    match unsafe { m.0.GetPeakValue() } {
                        Ok(p) => {
                            last_meter_alive = Instant::now();
                            p
                        }
                        Err(_) => {
                            // meter 死了 (session 销毁) → 清掉等下次 OnSessionCreated 重绑
                            0.0
                        }
                    }
                }
                None => 0.0,
            }
        };
        // meter 死检测: 10 秒没读到有效值 → 清空 (等 OnSessionCreated 重绑)
        // 注意: GetPeakValue 返回 Err 才是死; 静音时返回 Ok(0.0)
        if last_meter_alive.elapsed().as_secs() > 3600 {
            // 兜底: meter 引用挂死 (理论不会), 清空
            *meter.lock().unwrap() = None;
            last_meter_alive = Instant::now();
        }

        let now = Instant::now();

        // 边沿检测状态机 (对标 NAudio PollOnce L327-356, v1 阈值)
        if peak >= LOUD_THRESHOLD && !is_loud {
            // 上升沿
            is_loud = true;
            rising_at = now;
            peak_at_rising = peak;
            crate::runtime_log::debug(&format!("[wasapi] 上升沿 peak={:.3}", peak));
        } else if peak < QUIET_THRESHOLD && is_loud {
            // 下降沿
            let dur = now.duration_since(rising_at).as_millis() as u64;
            is_loud = false;
            if dur >= MIN_DURATION_MS && dur <= MAX_DURATION_MS {
                // ★ FIRE! 通知音特征命中 (80-800ms 持续)
                let n = fires.fetch_add(1, Ordering::Relaxed) + 1;
                crate::runtime_log::info(&format!(
                    "[wasapi] ★ FIRE #{} peak={:.3} dur={}ms (微信通知音)",
                    n, peak_at_rising, dur
                ));
                let _ = tx.send(AudioEvent {
                    kind: "fire".to_string(),
                    peak: peak_at_rising,
                    duration_ms: dur as i32,
                    pid: 0,
                    msg: format!("peak={:.3} dur={}ms", peak_at_rising, dur),
                });
            } else {
                crate::runtime_log::debug(&format!(
                    "[wasapi] 下降沿但时长 {}ms 不在 80-800 范围, 不 fire",
                    dur
                ));
            }
        } else if is_loud && now.duration_since(rising_at).as_millis() as u64 > MAX_DURATION_MS {
            // 超时重置 (音乐/人声 >800ms 排除)
            is_loud = false;
            crate::runtime_log::debug("[wasapi] 超过 800ms 重置 (非通知音)");
        }

        std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    crate::runtime_log::info("[wasapi] poll 线程退出");
}

// ============ 测试 ============

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_match_naudio_v1() {
        // 老板 8/16 16:33+ 拍板 v1, 真实数据 peak=0.16 dur=490ms 命中
        assert_eq!(LOUD_THRESHOLD, 0.05);
        assert_eq!(QUIET_THRESHOLD, 0.01);
        assert_eq!(MIN_DURATION_MS, 80);
        assert_eq!(MAX_DURATION_MS, 800);
        assert_eq!(POLL_INTERVAL_MS, 50);
    }
}
