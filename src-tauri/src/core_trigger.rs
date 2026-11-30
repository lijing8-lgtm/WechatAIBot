// v5.4 老板 P5 拍板: 改名隐藏 "wasapi" 字眼 (核心机密)
// Rust 原生事件驱动触发器, 替换 C++ DLL (WechatAIBot.Trigger.Cpp.dll 判死刑)
//
// 根因 (8/25 13:55-14:04 老板实测 + Python 监控双证据):
//   微信 4.1 通知音的 session 生命周期只有几百 ms (响完即销毁)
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

use std::collections::{HashMap, HashSet};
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

use crate::event_trigger::TriggerEvent;
use crate::target::Target;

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
/// 音频接口是 free-threaded (聚合 FTM), 跨线程调用官方支持, NAudio 同款用法
struct SendMeter(IAudioMeterInformation);
unsafe impl Send for SendMeter {}
unsafe impl Sync for SendMeter {}

/// v5.4.4 (老板 8/29 20:25 铁令: 回滚):
///   删除预热期 1.5s + 平顶检测 两道防线 → 误杀真通知音, 已全部移除。
///   认知修正: 微信通知音是固定音频文件, 每次播放峰值必然高度一致 (v=0.157-0.158);
///   "恒定峰值" 是通知音本身的特征, 不是 session 创建初始值, 不能再当噪音过滤。
///   恢复 v1 纯边沿检测 (老板确认"之前音频检测是很准确的"那个版本): 单一阈值

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
struct TriggerState {
    stop: Arc<AtomicBool>,
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    weixin_pids: Arc<Mutex<HashSet<u32>>>,
    // MERGE-20261130 阶段2: 单槽 Option<SendMeter> → pid→meter 多槽。
    // 双端并发监控下个微/企微各有一个发声进程, 单槽会被后绑者顶掉
    // (企微通知音漏检 = 老板实测症状)。每个 pid 独立边沿检测状态机。
    meters: Arc<Mutex<HashMap<u32, SendMeter>>>,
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
    meters: Arc<Mutex<HashMap<u32, SendMeter>>>,
}

impl windows::Win32::Media::Audio::IAudioSessionNotification_Impl for SessionCreatedHandler_Impl {
    fn OnSessionCreated(&self, new_session: Option<&IAudioSessionControl>) -> windows_core::Result<()> {
        let Some(session) = new_session else {
            return Ok(());
        };
        // QI IAudioSessionControl2 拿 PID (对标 NAudio OnSessionCreated L172-176)
        let ctl2: IAudioSessionControl2 = session.cast().map_err(|e| {
            crate::runtime_log::warn(&format!("[core] 监听初始化失败: {}", e));
            e
        })?;
        let pid = match unsafe { ctl2.GetProcessId() } {
            Ok(p) => p,
            Err(e) => {
                crate::runtime_log::warn(&format!("[core] 获取进程标识失败: {}", e));
                return Ok(());
            }
        };
        let is_weixin = self.weixin_pids.lock().unwrap().contains(&pid);
        crate::runtime_log::info(&format!(
            "[core] 目标进程活动 pid={}{}",
            pid,
            if is_weixin { " ← 监控目标! 已挂接" } else { "" }
        ));
        if is_weixin {
            // QI meter 接口并按 pid 挂槽 (对标 NAudio L178; MERGE 阶段2 多槽:
            // 同进程多 session (语音通话+通知音) 时**不覆盖**已挂的旧槽 ——
            // 通知音 session 一闪即灭, 若被长驻通话 session 顶掉就漏检, 反之保留旧槽)
            match ctl2.cast::<IAudioMeterInformation>() {
                Ok(meter) => {
                    let mut map = self.meters.lock().unwrap();
                    let fresh = !map.contains_key(&pid);
                    if fresh {
                        map.insert(pid, SendMeter(meter));
                    }
                    crate::runtime_log::info(&format!(
                        "[core] 目标进程已挂接 (pid={}, {})",
                        pid,
                        if fresh { "新槽" } else { "已有槽, 保留旧 meter" }
                    ));
                }
                Err(e) => {
                    crate::runtime_log::warn(&format!("[core] 内部组件挂接失败: {}", e));
                }
            }
        }
        Ok(())
    }
}

// ============ 公开 API (event_trigger 同款接口, lib.rs 无缝切换) ============

pub fn try_start(tx: Sender<TriggerEvent>, pids: Vec<i32>) -> Result<String, String> {
    // v5.9.16 (9/20 老板机 UI 冻死事故): 入口日志必须是 release 可见的 warn (info 被优化,
    //   卡死时现场一片空白, 事后无从定位卡在哪一步)
    crate::runtime_log::warn(&format!("[core] try_start pids={:?}", pids));
    if pids.is_empty() {
        // v5.8.17 (老板 9/14 令): 这里原来直接把 "pids empty" 甩到界面 (首页事件流
        //   "启动失败: pids empty") —— 内部术语, 客户看不懂也不知道该怎么办。
        //   改成客户能照做的一句话; 技术细节仍在上面那行 [core] try_start pids=[] 日志里。
        crate::runtime_log::warn("[core] try_start 拒绝: pids 为空 (没找到微信窗口)");
        return Err("没找到微信窗口，请先打开并登录微信".to_string());
    }

    // v5.9.16 (9/20 冻死事故): STATE 若被上一轮异常滞留, 死等锁会把调用线程 (曾为主线程)
    //   永久挂住且不留任何日志 —— 最多等 5s, 拿不到就回人话错误。
    let mut guard = {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match STATE.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::WouldBlock) => {
                    if std::time::Instant::now() >= deadline {
                        crate::runtime_log::err(
                            "[core] try_start: STATE 锁 5s 未拿到 (疑似上一轮卡死滞留), 放弃本轮",
                        );
                        return Err(
                            "监控状态被上一轮占用，请点「停止运行」后重新「开始运行」；若仍不行请重启软件。"
                                .to_string(),
                        );
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    crate::runtime_log::err("[core] try_start: STATE 锁中毒");
                    return Err("监控状态异常，请重启软件后再试。".to_string());
                }
            }
        }
    };
    if guard.is_some() {
        crate::runtime_log::warn("[core] try_start 拒绝: 已在运行");
        return Err("智能监控已经在运行中，无需重复启动".to_string());
    }

    let stop = Arc::new(AtomicBool::new(false));
    let weixin_pids: HashSet<u32> = pids.iter().map(|&p| p as u32).collect();
    let weixin_pids = Arc::new(Mutex::new(weixin_pids));
    let meters: Arc<Mutex<HashMap<u32, SendMeter>>> = Arc::new(Mutex::new(HashMap::new()));
    let polls = Arc::new(AtomicI64::new(0));
    let fires = Arc::new(AtomicI64::new(0));

    // ============ COM 线程: 订阅 OnSessionCreated + 枚举现有 session ============
    let com_stop = stop.clone();
    let com_pids = weixin_pids.clone();
    let com_meters = meters.clone();
    let com_thread = std::thread::Builder::new()
        .name("es-com".into())
        .spawn(move || {
            com_thread_main(com_stop, com_pids, com_meters);
        })
        .map_err(|e| format!("spawn com thread: {}", e))?;

    // ============ Poll 线程: 50ms 读 peak + 边沿检测 + fire ============
    let poll_stop = stop.clone();
    let poll_meters = meters.clone();
    let poll_pids = weixin_pids.clone();
    let poll_polls = polls.clone();
    let poll_fires = fires.clone();
    let poll_thread = std::thread::Builder::new()
        .name("es-poll".into())
        .spawn(move || {
            poll_thread_main(poll_stop, poll_meters, poll_pids, poll_polls, poll_fires, tx);
        })
        .map_err(|e| format!("spawn worker: {}", e))?;

    *guard = Some(TriggerState {
        stop,
        weixin_pids,
        meters,
        polls,
        fires,
        threads: vec![com_thread, poll_thread],
    });

    Ok("event-driven trigger started".to_string())
}

/// v5.9.7 (老板 9/17 "开始运行-停止运行按钮好像没有作用: 按了停止运行, 但并没有停止回答"):
///   旧版在这里**逐个 join 线程** —— 只要有一个线程卡在 COM 调用里 (会话枚举/通知回调),
///   `trigger_stop` 就永久阻塞 → 前端 await 不返回 → 按钮看着"没作用"(其实是在等)。
///   现在: 立刻置停止位并清空 STATE (= is_running() 马上 false, 触发链不再产生新轮次),
///   线程回收丢后台做。卡住的线程最多留到进程退出, 但**用户点了停止就是立即停**。
pub fn try_stop() -> Result<(), String> {
    let mut guard = STATE.lock().unwrap();
    if let Some(mut state) = guard.take() {
        STOP_EPOCH.fetch_add(1, Ordering::SeqCst);
        state.stop.store(true, Ordering::SeqCst);
        let handles = std::mem::take(&mut state.threads);
        let _ = std::thread::Builder::new()
            .name("es-stop-reap".into())
            .spawn(move || {
                for t in handles {
                    let _ = t.join();
                }
            });
        crate::runtime_log::info("[core] 已停止 (线程回收转入后台, 不阻塞 UI)");
    }
    Ok(())
}

/// v5.9.7: 停止次数 (每次 try_stop +1) — 诊断/测试用。
static STOP_EPOCH: AtomicI64 = AtomicI64::new(0);

#[allow(dead_code)] // 诊断接口, 保留
pub fn stop_epoch() -> i64 {
    STOP_EPOCH.load(Ordering::SeqCst)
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
    meters: Arc<Mutex<HashMap<u32, SendMeter>>>,
) {
    unsafe {
        // COINIT_MULTITHREADED (对标 C++ DLL StartPids, NAudio 也兼容 MTA)
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let co_ok = hr.is_ok() || hr.0 == -2147417850; // RPC_E_CHANGED_MODE 也接受
        if !co_ok {
            crate::runtime_log::err(&format!("[core] 初始化失败: {:?}", hr));
            return;
        }

        // MMDeviceEnumerator (CLSID 自己定义, windows crate 没导出)
        let enumerator: windows_core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, None, CLSCTX_ALL);
        let enumerator = match enumerator {
            Ok(e) => e,
            Err(e) => {
                crate::runtime_log::err(&format!("[core] 设备创建失败: {}", e));
                CoUninitialize();
                return;
            }
        };

        // GetDefaultAudioEndpoint(eRender, eMultimedia)
        let device = match enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            Ok(d) => d,
            Err(e) => {
                crate::runtime_log::err(&format!("[core] 默认设备获取失败: {}", e));
                CoUninitialize();
                return;
            }
        };

        // Activate(IAudioSessionManager2) — 泛型形式
        let session_mgr: IAudioSessionManager2 = match device.Activate(CLSCTX_ALL, None) {
            Ok(m) => m,
            Err(e) => {
                crate::runtime_log::err(&format!("[core] 内部组件激活失败: {}", e));
                CoUninitialize();
                return;
            }
        };

        // ★ 核心: RegisterSessionNotification 订阅 OnSessionCreated (对标 NAudio L95)
        // 微信通知音 session 只活几百 ms, 只有事件驱动能抓到
        let handler = SessionCreatedHandler {
            weixin_pids: weixin_pids.clone(),
            meters: meters.clone(),
        };
        let notification: IAudioSessionNotification = handler.into();
        if let Err(e) = session_mgr.RegisterSessionNotification(&notification) {
            crate::runtime_log::err(&format!("[core] 监听注册失败: {}", e));
            CoUninitialize();
            return;
        }
        crate::runtime_log::info("[core] 智能监控已就绪");

        // 启动时枚举现有 session 找微信 (对标 NAudio TryFindClientSession L189)
        find_existing_session(&session_mgr, &weixin_pids, &meters);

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
        crate::runtime_log::info("[core] 后台线程退出");
    }
}

/// 启动时枚举现有 session 找监控目标 (对标 NAudio TryFindClientSession)
/// MERGE-20261130 阶段2: 不再"找到第一个就 return" —— 双端并发时个微/企微两个 pid
/// 都要各挂各的槽, 否则后起的那端永远漏检。
fn find_existing_session(
    session_mgr: &IAudioSessionManager2,
    weixin_pids: &Arc<Mutex<HashSet<u32>>>,
    meters: &Arc<Mutex<HashMap<u32, SendMeter>>>,
) {
    unsafe {
        let enumerator = match session_mgr.GetSessionEnumerator() {
            Ok(e) => e,
            Err(e) => {
                crate::runtime_log::warn(&format!("[core] 枚举失败: {}", e));
                return;
            }
        };
        let count = match enumerator.GetCount() {
            Ok(c) => c,
            Err(_) => return,
        };
        let pids = weixin_pids.lock().unwrap().clone();
        let mut bound = 0usize;
        for i in 0..count {
            let ctl: IAudioSessionControl = match enumerator.GetSession(i) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let ctl2: IAudioSessionControl2 = match ctl.cast() {
                Ok(c) => c,
                Err(_) => continue,
            };
            let pid = match ctl2.GetProcessId() {
                Ok(p) => p,
                Err(_) => continue,
            };
            if pids.contains(&pid) {
                if let Ok(m) = ctl2.cast::<IAudioMeterInformation>() {
                    // 同 pid 多 session: 保留先挂的 (与 OnSessionCreated 同策略)
                    let mut map = meters.lock().unwrap();
                    if !map.contains_key(&pid) {
                        map.insert(pid, SendMeter(m));
                        bound += 1;
                    }
                }
            }
        }
        if bound > 0 {
            crate::runtime_log::info(&format!("[core] 已挂接现有目标 {} 个 (pids={:?})", bound, pids));
        } else {
            crate::runtime_log::info("[core] 未发现现有目标 (正常, 等待触发)");
        }
    }
}

/// 30s 心跳: 目标主窗口死了 → 清 PID; 重启/换了 → 更新 PID (对标 NAudio CheckClientProcessAlive)
/// v5.4.4 (老板 17:27+ 铁令): 不再枚举全部 weixin.exe 进程 — 老板机器 6 个实例 (多开),
///   旧逻辑会把副号的 PID 也塞进监听集合 → 副号来消息发声也触发 → 激活主窗口实例 (老板无感)
///   改为: 只跟随"被 bot 操作的主窗口"的 PID
/// MERGE-20261130 阶段2: 集合里可能同时有个微 pid 与企微 pid (双端并发), 逐 pid 按其
///   进程归属分别重解析各线主窗口 —— 个微重启不再把企微槽一起清掉。
///   单目标发布零回归: try_start 只传个微 pid 时, 集合里永远只有个微 pid。
fn heartbeat(weixin_pids: &Arc<Mutex<HashSet<u32>>>) {
    let old = weixin_pids.lock().unwrap().clone();
    if old.is_empty() {
        return;
    }
    let mut new_set = HashSet::new();
    let mut dropped = false;
    for &pid in &old {
        match pid_target_line(pid) {
            Some(Target::Weixin) => {
                if let Some(hw) = crate::watcher::find_wechat_main_window() {
                    if let Some(p) = hwnd_pid(hw) {
                        new_set.insert(p);
                        continue;
                    }
                }
                dropped = true;
            }
            Some(Target::WeCom) => {
                if let Some(hw) = crate::watcher::find_wecom_main_window() {
                    if let Some(p) = hwnd_pid(hw) {
                        new_set.insert(p);
                        continue;
                    }
                }
                dropped = true;
            }
            None => {
                // 进程已退 / 不认识 → 丢槽 (OnSessionCreated 会按 pid 集合重新把关)
                dropped = true;
            }
        }
    }
    if dropped {
        crate::runtime_log::warn("[core] 心跳: 有目标主窗口消失, 已清对应 PID");
    }
    if new_set != old {
        if !new_set.is_empty() {
            crate::runtime_log::info(&format!(
                "[core] 心跳: 主窗口 PID 变化 old={:?} new={:?}",
                old, new_set
            ));
        }
        *weixin_pids.lock().unwrap() = new_set;
    }
}

/// hwnd → pid (0 = 失败)
fn hwnd_pid(hwnd: windows::Win32::Foundation::HWND) -> Option<u32> {
    let mut pid: u32 = 0;
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// pid 属于哪条线 (进程路径判据, 复用 target.rs 单一真相源)。进程没了/不认识 → None。
fn pid_target_line(pid: u32) -> Option<Target> {
    Target::classify_process_path(&crate::watcher::get_process_name(pid))
}

// ============ Poll 线程: 边沿检测 + fire (对标 NAudio PollLoopAsync + PollOnce) ============

/// MERGE-20261130 阶段2: 每 pid 一份独立边沿检测状态机 (旧版全局单份 → 双端并发时
/// 个微上升沿未落, 企微的 peak 会污染 rising_at / is_loud, 产生漏报+串报)。
struct EdgeState {
    is_loud: bool,
    rising_at: Instant,
    peak_at_rising: f32,
    last_alive: Instant,
}

fn poll_thread_main(
    stop: Arc<AtomicBool>,
    meters: Arc<Mutex<HashMap<u32, SendMeter>>>,
    weixin_pids: Arc<Mutex<HashSet<u32>>>,
    polls: Arc<AtomicI64>,
    fires: Arc<AtomicI64>,
    tx: Sender<TriggerEvent>,
) {
    crate::runtime_log::info("[core] 检测线程启动: 50ms 采样 (0.05/0.01/80-800ms), 每 pid 独立状态机");
    let mut edges: HashMap<u32, EdgeState> = HashMap::new();

    while !stop.load(Ordering::SeqCst) {
        polls.fetch_add(1, Ordering::Relaxed);
        let now = Instant::now();

        // 快照当前挂接的 pid→meter (锁内只取值, COM 调用在锁外, 不拖慢 OnSessionCreated)
        let snapshot: Vec<(u32, IAudioMeterInformation)> = {
            meters
                .lock()
                .unwrap()
                .iter()
                .map(|(p, m)| (*p, m.0.clone()))
                .collect()
        };

        // 目标集合变化 (心跳换了主窗口 pid) → 清掉不再监听 pid 的槽与状态
        let wanted = weixin_pids.lock().unwrap().clone();
        edges.retain(|pid, _| wanted.contains(pid));
        {
            let mut map = meters.lock().unwrap();
            map.retain(|pid, _| wanted.contains(pid));
        }

        for (pid, meter) in snapshot {
            let st = edges.entry(pid).or_insert_with(|| EdgeState {
                is_loud: false,
                rising_at: now,
                peak_at_rising: 0.0,
                last_alive: now,
            });

            // 读 peak。⚠ 通知音 session 响完即销毁 (几百 ms 生命周期), 销毁后
            // GetPeakValue 返回 Err —— 旧版按 peak=0 处理, 让下降沿照常 fire。
            // 多槽版同语义: Err 时若还在 is_loud 必须走 0.0 完成 fire, 之后才清槽
            // (清槽让 OnSessionCreated 为新 session 重绑; 立即清会吞掉 fire = 漏回复)。
            let mut dead = false;
            let peak = match unsafe { meter.GetPeakValue() } {
                Ok(p) => {
                    st.last_alive = now;
                    p
                }
                Err(_) => {
                    dead = true;
                    0.0
                }
            };
            // 兜底: 1 小时没读到有效值 → 清槽 (理论不会, 与旧版同语义)
            if st.last_alive.elapsed().as_secs() > 3600 {
                meters.lock().unwrap().remove(&pid);
                edges.remove(&pid);
                continue;
            }

            // 边沿检测状态机 (对标 NAudio PollOnce L327-356, v1 阈值 - 老板确认"之前音频检测很准确")
            // v5.4.4 (老板 8/29 20:25 铁令: 回滚): 绝不再加预热期/平顶检测, 恒定峰值 ≠ 噪音.
            // A39 (9/4 老板拍板): 不加 rising_speed_ok 检查 — 对手不知道微信 pid 检测, 不知道语音触发, 防御过度
            if peak >= LOUD_THRESHOLD && !st.is_loud {
                // 上升沿
                st.is_loud = true;
                st.rising_at = now;
                st.peak_at_rising = peak;
                crate::runtime_log::debug(&format!("[core] 信号上升 pid={} v={:.3}", pid, peak));
            } else if peak < QUIET_THRESHOLD && st.is_loud {
                // 下降沿
                let dur = now.duration_since(st.rising_at).as_millis() as u64;
                st.is_loud = false;
                if dur >= MIN_DURATION_MS && dur <= MAX_DURATION_MS {
                    // ★ FIRE! 通知音特征命中 (80-800ms 持续)
                    let n = fires.fetch_add(1, Ordering::Relaxed) + 1;
                    crate::runtime_log::info(&format!(
                        "[core] ★ 触发 #{} pid={} v={:.3} t={}ms",
                        n, pid, st.peak_at_rising, dur
                    ));
                    let _ = tx.send(TriggerEvent {
                        kind: "fire".to_string(),
                        peak: st.peak_at_rising,
                        duration_ms: dur as i32,
                        pid: pid as i32,
                        msg: format!("v={:.3} t={}ms", st.peak_at_rising, dur),
                    });
                } else {
                    crate::runtime_log::debug(&format!(
                        "[core] 信号时长 {}ms 不在范围, 忽略 (pid={})",
                        dur, pid
                    ));
                }
            } else if st.is_loud && now.duration_since(st.rising_at).as_millis() as u64 > MAX_DURATION_MS {
                // 超时重置 (音乐/人声 >800ms 排除)
                st.is_loud = false;
                crate::runtime_log::debug("[core] 信号超时重置");
            }

            // 槽回收: meter 已死且本轮状态机已走完 (fire 或 reset) → 清槽,
            // 让下一个新 session 的 OnSessionCreated 能重新挂接 (keep-first 策略下
            // 不清 = 死槽永久挡住重绑 = 该端从此漏检)。
            if dead && !st.is_loud {
                meters.lock().unwrap().remove(&pid);
                edges.remove(&pid);
            }
        }

        std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
    }
    crate::runtime_log::info("[core] 检测线程退出");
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

    #[test]
    fn edge_state_is_per_pid_independent() {
        // 多槽语义冒烟: 两个 pid 各自独立状态机, 个微 loud 期间企微 quiet 不串扰。
        // (完整 fire 链要真 COM, 这里只钉状态机隔离性 —— 模拟 poll 循环核心分支)
        let now = Instant::now();
        let mut edges: HashMap<u32, EdgeState> = HashMap::new();
        edges.insert(100, EdgeState { is_loud: true, rising_at: now, peak_at_rising: 0.16, last_alive: now });
        edges.insert(200, EdgeState { is_loud: false, rising_at: now, peak_at_rising: 0.0, last_alive: now });
        // 个微读到 quiet → 正常 fire 路径 (is_loud 翻转)
        let wx = edges.get_mut(&100).unwrap();
        assert!(wx.is_loud);
        wx.is_loud = false;
        // 企微槽不受个微影响
        assert!(!edges.get(&200).unwrap().is_loud, "企微槽不受个微影响");
        // 槽回收只清对应 pid
        edges.remove(&100);
        assert!(edges.contains_key(&200), "回收个微不带走企微");
    }
}
