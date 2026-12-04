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
/// 阶段二-2: 只读标题/角标心跳 (25s ±5s) — 音频通知音漏检时的低频兜底触发。
/// 全程仅 GetWindowTextW: 不截图、不点击、不抢焦点、不动窗口。
const TITLE_HEARTBEAT_BASE_MS: u64 = 25_000;
const TITLE_HEARTBEAT_JITTER_MS: u64 = 5_000;
/// 12-02 企微前台不响根因修复 (老板拍板「加视觉兜底轮询」):
///   企微窗口标题恒为「企业微信」不带未读数 → 上面的标题心跳对企微永远 0→0 不触发;
///   企微在前台时又不出通知音 → 音频触发也哑。两条路全堵死 = 「来信息它不响」(老板实发实锤)。
///   修法: 低频视觉轮询 — 每 8s±3s 对企微窗 PrintWindow 一次 (零点击零抢焦点, 后台窗口照样截),
///   用 unread_jumper::find_unread_badge_centers 扫会话列表红角标; 未读条数**增加**才合成
///   一次 fire (走同一个按 pid 路由的消费者)。个微不轮询 (标题心跳+音频已覆盖, 省 CPU)。
const VISUAL_POLL_BASE_MS: u64 = 8_000;
const VISUAL_POLL_JITTER_MS: u64 = 3_000;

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

// ============ MERGE-20261130 阶段2e: 双端监控开关 (并发监控 + 串行执行) ============
// 老板 11-30 形态令: 单 App 同时监控个微+企微, 首页两个独立开关, 不做切换下拉。
// 实现形态 = **单触发引擎 + 单消费者循环 + per-line 开关集合**:
//   - 音频触发器本就多槽 (2a): 个微/企微 pid 各挂各的 meter 槽, fire 带真 pid;
//   - 消费者循环本就按 fire pid 路由轮归属 (2c) + 消息链 per-target (2d);
//   - 串行执行由 PROCESS_LOCK 保证 —— 两线同时来消息, 一轮一轮排队, 桌面键鼠天然互斥。
//   两开关只是往/从 ACTIVE_LINES 增删一条线并同步 pid 集合, 不再起第二个引擎。
static ACTIVE_LINES: once_cell::sync::Lazy<Mutex<HashSet<Target>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(HashSet::new()));
/// 开关操作串行锁 (阶段2e): start_for/stop_for 全程持有 —— 防两开关并发时
/// 「都看到引擎没跑 → 各起一个消费者循环 → 其中一个 try_start 撞'已在运行' →
/// 孤儿循环随 tx drop 退出并误发'已停止运行'」的竞态 (单实例 UI 手速点不出,
/// 但 async 命令 + 前端重试可以)。锁内只做内存操作+起线程, 无长阻塞。
static SWITCH_LOCK: once_cell::sync::Lazy<Mutex<()>> =
    once_cell::sync::Lazy::new(|| Mutex::new(()));

/// 当前已开启监控的线 (前端双卡片状态对账用)。
pub fn active_lines() -> Vec<Target> {
    let mut v: Vec<Target> = ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect();
    v.sort_by_key(|t| t.key());
    v
}

/// 某线的监控开关是否打开 (≠ 该线窗口在跑 —— 窗口没开只挂不上 pid, 开关状态不变)。
pub fn is_line_active(t: Target) -> bool {
    ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).contains(&t)
}

/// 按线取主窗口 pid (无窗/拿不到 pid → None)。双端 pid 发现的唯一入口。
fn pid_of_line(t: Target) -> Option<u32> {
    let hwnd = crate::watcher::find_target_main_window(t)?;
    let mut pid: u32 = 0;
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid))
    };
    (pid != 0).then_some(pid)
}

/// 纯函数 (可单测): 按线归属过滤 pid —— 进程名认不出的 (已退/未知) 一律剔除。
fn pids_of_line(pids: &HashSet<u32>, t: Target) -> Vec<u32> {
    pids.iter()
        .copied()
        .filter(|&p| Target::classify_process_path(&crate::watcher::get_process_name(p)) == Some(t))
        .collect()
}

/// 立即重解析 target 线主窗口并同步监听 pid 集合 (开线即时挂接, 不等 30s 心跳)。
/// 返回挂上的 pid (None = 该线窗口没开 → 线保持"已开启待挂接", 心跳自动补挂)。
fn refresh_pids_for(t: Target, pids: &mut HashSet<u32>) -> Option<u32> {
    match pid_of_line(t) {
        Some(p) => {
            pids.insert(p);
            Some(p)
        }
        None => {
            for dead in pids_of_line(pids, t) {
                pids.remove(&dead);
            }
            None
        }
    }
}

/// 开一条线的监控 (首页开关 ON)。幂等。
/// 引擎没跑 → 起消费者循环 + 触发器; 已在跑 (另一线开着) → 把本线 pid 并进监听集合,
/// 立即挂接 + OnSessionCreated 按集合把关 + 心跳兜底重挂。
pub fn start_for(target: Target) -> Result<String, String> {
    let _sw = SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    merge_target(target)
}

fn merge_target(target: Target) -> Result<String, String> {
    let mut act = ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner());
    if act.contains(&target) {
        drop(act);
        return Ok("already-active".to_string());
    }
    act.insert(target);
    drop(act);

    // 引擎已在跑 (另一线开着) → STATE 锁内原地并入本线 pid
    // (clone-then-writeback 会踩掉并发心跳刚更新的 pid, 必须锁内改)。
    let merged = {
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            Some(s) => {
                let mut pids = s.weixin_pids.lock().unwrap_or_else(|e| e.into_inner());
                Some(refresh_pids_for(target, &mut pids))
            }
            None => None, // 引擎没跑 (或 is_running 与锁之间被 stop) → 走下方起引擎
        }
    };
    if let Some(got) = merged {
        crate::runtime_log::warn(&format!(
            "[core] 开关: {} 线已开启监控, pid={:?}",
            target.display_name(),
            got
        ));
        if got.is_none() {
            crate::runtime_log::warn(&format!(
                "[core] {} 主窗口暂不可见 → 已开启待挂接 (窗口打开后 30s 内心跳自动补挂)",
                target.display_name()
            ));
        }
        return Ok(match got {
            Some(_) => "monitoring-started".to_string(),
            None => "pending-window".to_string(),
        });
    }
    // 引擎没跑: 用全部已开启线的 pid 起
    let act2 = ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut pids: Vec<i32> = Vec::new();
    for t in act2 {
        if let Some(p) = pid_of_line(t) {
            pids.push(p as i32);
        }
    }
    if pids.is_empty() {
        // 一条线的窗口都没开 → 起不了引擎, 回滚开关 (别让用户对着一个没在跑的"开")
        ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).remove(&target);
        return Err(format!(
            "没找到{}窗口，请先打开并登录{}",
            target.display_name(),
            target.display_name()
        ));
    }
    // 消费者循环先行 (try_start 只起触发器; 老前端 trigger_start_pids 同款时序)
    let (tx, rx) = std::sync::mpsc::channel::<TriggerEvent>();
    crate::main_loop::start_loop(rx);
    if let Err(e) = try_start(tx, pids) {
        ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).remove(&target);
        return Err(e);
    }
    Ok("monitoring-started".to_string())
}

/// 关一条线的监控 (首页开关 OFF)。幂等; 所有线都关 → 整体停 (触发器 + 循环随通道关闭退出)。
pub fn stop_for(target: Target) -> Result<(), String> {
    let _sw = SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut act = ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner());
    act.remove(&target);
    let empty = act.is_empty();
    drop(act);
    if !is_running() {
        return Ok(()); // 引擎本就没跑, 集合已清, 幂等返回
    }
    if empty {
        return try_stop();
    }
    // 只摘本线 pid (另一线照跑), STATE 锁内原地改。
    // ⚠ 锁序铁律 = SWITCH_LOCK → ACTIVE_LINES → STATE (全链同向, 无人反向嵌套)。
    {
        let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = g.as_ref() {
            let mut pids = s.weixin_pids.lock().unwrap_or_else(|e| e.into_inner());
            for dead in pids_of_line(&pids, target) {
                pids.remove(&dead);
            }
        }
    }
    crate::runtime_log::warn(&format!("[core] 开关: {} 线已停止监控", target.display_name()));
    Ok(())
}

/// MERGE-20261130 阶段2f: 某线是否已真正挂上监听 (开关开着 ≠ 挂上 —— 窗口没开时
/// 线处于"已开启待挂接", 心跳补挂后才算真在盯)。首页双卡片用它区分
/// 「等待消息」和「已开启 · 等窗口打开」, 防止假活 (9/17 实锤: 看着活着其实啥都没干)。
/// 判据 = 引擎在跑 且 监听 pid 集合里有归属本线的 pid。
pub fn line_attached(target: Target) -> bool {
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(s) => {
            let pids = s.weixin_pids.lock().unwrap_or_else(|e| e.into_inner());
            !pids_of_line(&pids, target).is_empty()
        }
        None => false,
    }
}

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

    // MERGE-20261130 阶段2e: 用传入 pid 的线归属对账 ACTIVE_LINES —— 老前端
    // trigger_start_pids 只传个微 pid → 集合={Weixin}, 心跳行为与旧版一致 (零回归);
    // 新双开关链 (start_for) 已先写好集合, 这里只做并集补账, 不覆盖。
    // ⚠ 必须在拿 STATE 锁之前做: 锁序全链统一 = ACTIVE_LINES → STATE (try_stop 同向),
    //   若夹在 STATE guard 生命周期内就成 STATE→ACTIVE 反向嵌套 = 死锁隐患。
    {
        let mut act = ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner());
        for &p in &pids {
            if let Some(t) = Target::classify_process_path(&crate::watcher::get_process_name(p as u32)) {
                act.insert(t);
            }
        }
        if act.is_empty() {
            // pid 全认不出 (进程刚退) → 按个微兜底 (单目标发布零回归)
            act.insert(Target::Weixin);
        }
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
    let com_tx = tx.clone();
    let com_thread = std::thread::Builder::new()
        .name("es-com".into())
        .spawn(move || {
            com_thread_main(com_stop, com_pids, com_meters, com_tx);
        })
        .map_err(|e| format!("spawn com thread: {}", e))?;

    // ============ Poll 线程: 50ms 读 peak + 边沿检测 + fire ============
    let poll_stop = stop.clone();
    let poll_meters = meters.clone();
    let poll_pids = weixin_pids.clone();
    let poll_polls = polls.clone();
    let poll_fires = fires.clone();
    let vis_tx = tx.clone();
    let poll_thread = std::thread::Builder::new()
        .name("es-poll".into())
        .spawn(move || {
            poll_thread_main(poll_stop, poll_meters, poll_pids, poll_polls, poll_fires, tx);
        })
        .map_err(|e| format!("spawn worker: {}", e))?;

    // 12-02 企微前台不响根因修复: 视觉角标轮询线程 (企微线兜底触发, 见 visual_poll_thread_main)
    let vis_stop = stop.clone();
    let vis_thread = std::thread::Builder::new()
        .name("es-visual".into())
        .spawn(move || {
            visual_poll_thread_main(vis_stop, vis_tx);
        })
        .map_err(|e| format!("spawn visual poll: {}", e))?;

    *guard = Some(TriggerState {
        stop,
        weixin_pids,
        meters,
        polls,
        fires,
        threads: vec![com_thread, poll_thread, vis_thread],
    });

    Ok("event-driven trigger started".to_string())
}

/// v5.9.7 (老板 9/17 "开始运行-停止运行按钮好像没有作用: 按了停止运行, 但并没有停止回答"):
///   旧版在这里**逐个 join 线程** —— 只要有一个线程卡在 COM 调用里 (会话枚举/通知回调),
///   `trigger_stop` 就永久阻塞 → 前端 await 不返回 → 按钮看着"没作用"(其实是在等)。
///   现在: 立刻置停止位并清空 STATE (= is_running() 马上 false, 触发链不再产生新轮次),
///   线程回收丢后台做。卡住的线程最多留到进程退出, 但**用户点了停止就是立即停**。
pub fn try_stop() -> Result<(), String> {
    // MERGE-20261130 阶段2e: 整体停 = 开关集合一并清空 (否则残留线会让心跳"复活"监控)
    ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).clear();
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
    tx: Sender<TriggerEvent>,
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
        // 阶段二-2: 25s ±5s 只读标题/角标心跳 (音频漏检兜底, 零截图/零点击/零抢焦点)
        let mut next_title_heartbeat = Instant::now()
            + Duration::from_millis(crate::input::jitter_ms(
                TITLE_HEARTBEAT_BASE_MS - TITLE_HEARTBEAT_JITTER_MS,
                TITLE_HEARTBEAT_BASE_MS + TITLE_HEARTBEAT_JITTER_MS,
            ));
        let mut last_badges: HashMap<Target, u32> = HashMap::new();
        while !stop.load(Ordering::SeqCst) {
            if last_heartbeat.elapsed().as_secs() >= HEARTBEAT_INTERVAL_SECS {
                heartbeat(&weixin_pids);
                last_heartbeat = Instant::now();
            }
            if Instant::now() >= next_title_heartbeat {
                title_badge_heartbeat(&tx, &mut last_badges);
                next_title_heartbeat = Instant::now()
                    + Duration::from_millis(crate::input::jitter_ms(
                        TITLE_HEARTBEAT_BASE_MS - TITLE_HEARTBEAT_JITTER_MS,
                        TITLE_HEARTBEAT_BASE_MS + TITLE_HEARTBEAT_JITTER_MS,
                    ));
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
/// 阶段2e: 心跳只维护 ACTIVE_LINES 里的线 ——
///   ① 已关掉的线: 其残留 pid 剔除 (stop_for 已摘, 这里是双保险);
///   ② 开着但窗口当时没挂上的线 (pending-window): 窗口后来开了 → 这里自动补挂,
///      否则 OnSessionCreated 按 pid 集合把关, 新 pid 不在集合 = 永远漏挂 (开关白开)。
/// 心跳纯函数骨架 (可单测, 仿 edge_state_is_per_pid_independent: 判据逻辑与 Win32 解耦):
///   - 只维护 active 集合里的线; 已关线/认不出的 pid 剔除
///   - 已挂 pid → 用 resolve(line) 重解析最新主窗口 pid (窗口重开换 pid 自动跟)
///   - 开着但没挂上的线 → resolve 补挂 (窗口开晚了 / 上轮没开)
/// classify/resolve 注入真实现 (pid_target_line / pid_of_line) 或测试假件。
fn heartbeat_plan(
    old: &HashSet<u32>,
    active: &HashSet<Target>,
    classify: impl Fn(u32) -> Option<Target>,
    resolve: impl Fn(Target) -> Option<u32>,
) -> HashSet<u32> {
    let mut new_set = HashSet::new();
    for &pid in old {
        if let Some(line) = classify(pid) {
            if active.contains(&line) {
                if let Some(p) = resolve(line) {
                    new_set.insert(p);
                }
                // resolve=None: 窗口暂时没了 → 本轮丢, 下轮心跳/OnSessionCreated 补挂
            }
        }
    }
    for &t in active {
        if new_set.iter().any(|&p| classify(p) == Some(t)) {
            continue;
        }
        if let Some(p) = resolve(t) {
            new_set.insert(p);
        }
    }
    new_set
}

fn heartbeat(weixin_pids: &Arc<Mutex<HashSet<u32>>>) {
    let active: HashSet<Target> = ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let old = weixin_pids.lock().unwrap().clone();
    if old.is_empty() && active.is_empty() {
        return;
    }
    let new_set = heartbeat_plan(&old, &active, pid_target_line, |t| match t {
        Target::Weixin => crate::watcher::find_wechat_main_window().and_then(hwnd_pid),
        Target::WeCom => crate::watcher::find_wecom_main_window().and_then(hwnd_pid),
    });
    let dropped = old.iter().any(|p| !new_set.contains(p) && pid_target_line(*p).is_some());
    if dropped {
        crate::runtime_log::warn("[core] 心跳: 有目标主窗口消失, 已清对应 PID");
    }
    let attached: Vec<u32> = new_set.iter().filter(|p| !old.contains(*p)).copied().collect();
    if !attached.is_empty() {
        crate::runtime_log::warn(&format!(
            "[core] 心跳: 补挂/换绑 pid={:?} (active={:?})",
            attached,
            active.iter().map(|t| t.key()).collect::<Vec<_>>()
        ));
    }
    if new_set != old {
        *weixin_pids.lock().unwrap() = new_set;
    }
}

/// 从窗口标题解析未读角标数字 (纯函数, 可单测)。
/// 覆盖微信/企微常见形态: "微信 (3)" / "企业微信[12]" / "客户消息 5 条未读"。
/// 无角标一律 0; 只读标题, 不截图不点击。
fn badge_count(title: &str) -> u32 {
    let bytes = title.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let wrapped = c == b'(' || c == b'[';
        let closing = if c == b'(' { b')' } else { b']' };
        if wrapped {
            let mut j = i + 1;
            let mut digits = 0u64;
            let mut found = false;
            while j < bytes.len() && bytes[j].is_ascii_digit() && digits < 1_000_000 {
                digits = digits * 10 + (bytes[j] - b'0') as u64;
                found = true;
                j += 1;
            }
            if found && j < bytes.len() && bytes[j] == closing {
                return digits as u32;
            }
        }
        i += 1;
    }
    // "N 条未读" 形态 (中文数字不解析, 避免误报): 取"未读"之前最后一段连续数字
    if let Some(pos) = title.find("未读") {
        let prefix = &title[..pos];
        let mut last_run = String::new();
        let mut run = String::new();
        for ch in prefix.chars() {
            if ch.is_ascii_digit() {
                run.push(ch);
            } else if !run.is_empty() {
                last_run = std::mem::take(&mut run);
            }
        }
        if !run.is_empty() {
            last_run = run;
        }
        if !last_run.is_empty() {
            return last_run.parse::<u32>().unwrap_or(0);
        }
    }
    0
}

/// 阶段二-2: 标题/角标只读心跳。角标数增加 → 合成一次 fire (走同一个按 pid 路由的消费者),
/// 不增加 (已读/无变化/窗口关闭) → 零事件。全程 GetWindowTextW, 绝不截图/点击/抢焦点。
fn title_badge_heartbeat(tx: &Sender<TriggerEvent>, last_badges: &mut HashMap<Target, u32>) {
    let active: HashSet<Target> = ACTIVE_LINES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for target in active {
        let hwnd = match target {
            Target::Weixin => crate::watcher::find_wechat_main_window(),
            Target::WeCom => crate::watcher::find_wecom_main_window(),
        };
        let Some(hwnd) = hwnd else { continue };
        let mut buf = [0u16; 512];
        let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf) } as usize;
        let title = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        let badge = badge_count(&title);
        let prev = last_badges.get(&target).copied().unwrap_or(0);
        if badge > prev {
            if let Some(pid) = hwnd_pid(hwnd) {
                crate::runtime_log::warn(&format!(
                    "[core] 标题角标心跳: {} 未读 {}→{}, 合成一次触发 (只读, 零截图/点击)",
                    target.display_name(), prev, badge
                ));
                let _ = tx.send(TriggerEvent {
                    kind: "fire".to_string(),
                    peak: 0.0,
                    duration_ms: 0,
                    pid: pid as i32,
                    msg: format!("{}标题角标新增未读", target.display_name()),
                });
            }
        }
        last_badges.insert(target, badge);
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

/// 12-02 企微前台不响根因修复: 视觉角标轮询线程 (企微线专用)。
///   每 8s±3s 对企微窗 PrintWindow (零点击/零抢焦点, 后台窗口照样截), 扫会话列表红角标,
///   未读条数**增加**才合成一次 fire (同一个按 pid 路由的消费者)。
///   - 个微不轮询 (标题心跳+音频已覆盖, 省 CPU)。
///   - 本轮进行中 (PROCESS_LOCK 被占) → 跳过且不更新基线, 让忙轮的多轮排干先处理,
///     排不掉的 (发送失败/角标还在) 下一拍自然补 fire。
///   - 窗口最小化 → capture_window 直接 Err (老板 C10: 不还原), 跳过。
fn visual_poll_thread_main(stop: Arc<AtomicBool>, tx: Sender<TriggerEvent>) {
    crate::runtime_log::info(&format!(
        "[core] 视觉轮询线程启动: {}s±{}s 扫企微红角标 (前台无通知音的兜底触发)",
        VISUAL_POLL_BASE_MS / 1000,
        VISUAL_POLL_JITTER_MS / 1000
    ));
    let mut last_unread: usize = 0;
    // 12-03 点错行根治: 上一拍的角标中心集合 (不只数量)。fire 前把「新出现的 y」
    // 经 note_new_badges 递给 jumper 选靶 —— 常驻角标 (云告警) 被差掉, 新未读被点名。
    let mut last_centers: Vec<i32> = Vec::new();
    // 12-04 盘查 P0-4 修复 (老板令): 基线清零后的**首拍只建基线不 fire**。
    //   旧行为: 关线/找不到窗/最小化/重启把 last_centers 清零 → 下一拍把**几天前的
    //   存量旧未读** (含云告警常驻角标) 全当"新增" → fire → jumper 点旧会话 →
    //   answered_inbound(180s)/last_replied_frame(600s) 早已过期 → **重复回复旧消息**。
    //   新行为: 清零即置 rebasing, 首拍扫描结果原样写入基线 (且不调 note_new_badges,
    //   免得把存量角标灌进选靶提示表), 跳过 fire 判定; 此后正常差分。
    //   代价 = 恢复瞬间恰好来的新消息晚一拍 (~8s) 才走视觉兜底, 且音频边沿触发链
    //   不受影响 —— 晚一拍远好于回放旧消息。
    let mut rebasing = true;
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let dur = Duration::from_millis(crate::input::jitter_ms(
            VISUAL_POLL_BASE_MS - VISUAL_POLL_JITTER_MS,
            VISUAL_POLL_BASE_MS + VISUAL_POLL_JITTER_MS,
        ));
        std::thread::sleep(dur);
        if stop.load(Ordering::SeqCst) {
            break;
        }
        // 只对已开启的企微线轮询
        let wecom_active = ACTIVE_LINES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&Target::WeCom);
        if !wecom_active {
            last_unread = 0;
            last_centers.clear();
            rebasing = true;
            continue;
        }
        let Some(hwnd) = crate::watcher::find_wecom_main_window() else {
            last_unread = 0;
            last_centers.clear();
            rebasing = true;
            continue;
        };
        // 12-02 第三轮 (老板报「遮挡/最小化刷屏」实锤): 窗口最小化时 PrintWindow 抓不到图,
        //   capture_window 会每拍 WARN「窗口最小化, 跳过截图」刷屏 (15:16 起几十条)。视觉轮询
        //   是后台静默兜底, 最小化态不该反复撞墙。此处 IsIconic 短路: 基线清零后静默跳过本拍
        //   (P0-4 修复后: 恢复到前台的首拍只重建基线不 fire, 新未读下一拍差分触发),
        //   绝不进 capture。
        if unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(hwnd) }.as_bool() {
            last_unread = 0;
            last_centers.clear();
            rebasing = true;
            continue;
        }
        // 本轮进行中 → 跳过, 不更新基线 (忙轮的多轮排干会处理; 处理不掉的下一拍补 fire)
        // parking_lot::Mutex::try_lock 返回 Option (拿到=Some=空闲, 当场释放; 拿不到=None=忙)
        if crate::main_loop::PROCESS_LOCK.try_lock().is_none() {
            continue;
        }
        match crate::capture::capture_window(hwnd) {
            Ok(cap) => {
                let centers = crate::unread_jumper::find_unread_badge_centers(&cap, Target::WeCom);
                let n = centers.len();
                if rebasing {
                    // P0-4: 首拍只建基线; 存量角标 (旧未读/常驻角标) 不进提示表不算新增。
                    crate::runtime_log::debug(&format!(
                        "[core] 视觉轮询重建基线 (首拍不 fire): 现存角标 {} 个",
                        n
                    ));
                    rebasing = false;
                    last_unread = n;
                    last_centers = centers;
                    continue;
                }
                // 12-03: 每拍角标差分入库 + 直接充当 fire 判据 —— 「红点集合出现新位置」
                // 比「数量增加」更准: 常驻角标在场时新未读补位 (数量不变位置变) 也触发;
                // 音频触发链不经过本分支, 但 jumper 选靶同样吃提示表 (提示只在当前扫描
                // 仍有该 y 角标时被采用, 过期坐标自然失配 → 延长 TTL 无害)。
                let fresh = crate::unread_jumper::note_new_badges(&last_centers, &centers);
                if !fresh.is_empty() {
                    if let Some(pid) = hwnd_pid(hwnd) {
                        let nn = VISUAL_FIRES.fetch_add(1, Ordering::Relaxed) + 1;
                        crate::runtime_log::warn(&format!(
                            "[core] ★ 视觉轮询触发 #{}: 企微新角标 {:?} (未读 {}→{}, 前台无通知音兜底)",
                            nn, fresh, last_unread, n
                        ));
                        let _ = tx.send(TriggerEvent {
                            kind: "fire".to_string(),
                            peak: 0.0,
                            duration_ms: 0,
                            pid: pid as i32,
                            msg: "企微会话列表出现未读角标".to_string(),
                        });
                    }
                }
                last_unread = n;
                last_centers = centers;
            }
            Err(e) => {
                crate::runtime_log::debug(&format!("[core] 视觉轮询截图失败 (跳过本拍): {}", e));
            }
        }
    }
    crate::runtime_log::info("[core] 视觉轮询线程退出");
}

static VISUAL_FIRES: AtomicI64 = AtomicI64::new(0);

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

    /// 阶段二-2: 标题角标心跳 25s ±5s, 只解析文字, 不碰窗口。
    #[test]
    fn title_badge_heartbeat_interval_is_25s_plus_minus_5s() {
        assert_eq!(TITLE_HEARTBEAT_BASE_MS, 25_000);
        assert_eq!(TITLE_HEARTBEAT_JITTER_MS, 5_000);
    }

    #[test]
    fn badge_count_parses_wechat_and_wecom_title_patterns() {
        assert_eq!(badge_count("微信"), 0);
        assert_eq!(badge_count("微信 (3)"), 3);
        assert_eq!(badge_count("企业微信[12]"), 12);
        assert_eq!(badge_count("客户消息 5 条未读"), 5);
        assert_eq!(badge_count("微信 (abc)"), 0);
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

    // ==== MERGE-20261130 阶段2e: 心跳开关集合语义 (纯函数, 假件注入) ====

    fn fake_classify(map: HashMap<u32, Target>) -> impl Fn(u32) -> Option<Target> {
        move |p| map.get(&p).copied()
    }

    #[test]
    fn heartbeat_keeps_only_active_lines() {
        // 个微+企微都挂着, 只开个微 → 企微 pid 剔除 (关开关 = 真停, 不被心跳复活)
        let mut old = HashSet::new();
        old.insert(100u32); // 个微
        old.insert(200u32); // 企微
        let mut active = HashSet::new();
        active.insert(Target::Weixin);
        let mut lines = HashMap::new();
        lines.insert(100, Target::Weixin);
        lines.insert(200, Target::WeCom);
        let win = HashSet::from([100u32]);
        let new_set = heartbeat_plan(&old, &active, fake_classify(lines), |t| match t {
            Target::Weixin => Some(100),
            Target::WeCom => Some(200),
        });
        assert_eq!(new_set, win, "已关线不得被补挂");
    }

    #[test]
    fn heartbeat_reattaches_moved_main_window_pid() {
        // 个微窗口重开换 pid 100→101 → 跟到新 pid; 企微开着但没挂上 → 补挂 200
        let old = HashSet::from([100u32]);
        let active = HashSet::from([Target::Weixin, Target::WeCom]);
        let mut lines = HashMap::new();
        lines.insert(100, Target::Weixin);
        lines.insert(101, Target::Weixin);
        lines.insert(200, Target::WeCom);
        let new_set = heartbeat_plan(&old, &active, fake_classify(lines), |t| match t {
            Target::Weixin => Some(101),
            Target::WeCom => Some(200),
        });
        assert_eq!(new_set, HashSet::from([101u32, 200]));
    }

    #[test]
    fn heartbeat_line_without_window_stays_absent() {
        // 开着但窗口没起 (resolve=None) → 集合里没这条线的 pid, 也不误清别的线
        let old = HashSet::from([100u32]);
        let active = HashSet::from([Target::Weixin, Target::WeCom]);
        let mut lines = HashMap::new();
        lines.insert(100, Target::Weixin);
        let new_set = heartbeat_plan(&old, &active, fake_classify(lines), |t| match t {
            Target::Weixin => Some(100),
            Target::WeCom => None, // 企微没开窗口
        });
        assert_eq!(new_set, HashSet::from([100u32]));
    }

    #[test]
    fn heartbeat_unknown_pid_dropped() {
        // 进程已退/不认识 (classify=None) → 丢槽
        let old = HashSet::from([100u32, 999u32]);
        let active = HashSet::from([Target::Weixin]);
        let mut lines = HashMap::new();
        lines.insert(100, Target::Weixin);
        let new_set = heartbeat_plan(&old, &active, fake_classify(lines), |t| match t {
            Target::Weixin => Some(100),
            Target::WeCom => None,
        });
        assert_eq!(new_set, HashSet::from([100u32]));
    }
}
