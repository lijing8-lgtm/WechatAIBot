// 24h WechatAIBot-Rust - Tauri 2.0 + Svelte 5
// H22-24+: 主循环 + 4 大需求
// 批 A v2: AI 端点接通 (dingdong-server 5 key 池) + JWT 鉴权 + persona + 上下文
// 批 B: 多模态 (收图 vision + 收语音 + 发图 + 发文件)
// 批 C: 业务 UI (Svelte 5 7 tabs: dashboard/persona/kb/multimodal/whitelist/settings/log)
mod ai;
mod atomic_write;     // v5.8.8 (9/13 审计 P1-4): 本地状态文件原子写 (临时文件+rename), 防截断 JSON
mod auth;
pub mod engine_trigger;   // v5.4.4 老板 8/29 13:13+ 铁令: 文件名去 audio 字眼 (panic 路径 + 符号表暴露)
mod express;          // 老板 9/8: 物流轨迹接入 (单号识别 + 云端 /api/express/query 代理, 客户端零密钥)
pub use engine_trigger as event_trigger;       // 对外别名 (核心机密保护)
mod calibrate;
// A13(老板 9/2 19:38 拍板): few-shot 模块整体删除 (每轮白烧 50~120 字, 风格锚定交给压缩后的标点规范)
mod tsf_client;        // 2026-08-31: TSF 输入法注入 (命名管道客户端)
mod image_detect;     // v5.12 (老板 8/31 15:48+ 拍板): 图片气泡轮廓识别 (抄 .NET DetectPeerImageBubble)
mod ime_switcher;    // v5.13 (老板 8/31 16:17+ 拍板): 100% 自动输入法切换 (RAII guard + TSF COM)
mod ime_register;     // v5.5.5 客户机「微客 AI 输入」TSF 输入法首启自注册 (per-user HKCU)
mod capture;          // v5.2 Phase 1 (老板 8/25 02:38+ 批准)
mod emoji_codes;      // 9/11 老板拍板: 微信官方表情·文字指令 ([表情:名字]→/名字, 白名单=真机探测)
// PATCH 2026-08-26 19:55+: 强制 proc-macro tauri::generate_context!() 重 embed 最新 dist (含 17:54 首页 A 计划 + 规则页)
mod cloud_brain;    // v5.9.19 大脑上云 (老板 9/20 拍板): 配置/语料/决策三通道, 服务端=wechatbot-ai /api/brain/*
mod context;
mod cropper;          // v5.2 Phase 1
mod dedup;            // v5.2 Phase 1
mod foreground;       // v0.3.5 (2026-12-01 零注入): 温和窗口 API 激活阶梯, 不走任务栏点击
mod history_store;    // v5.2 Phase 2 (老板 8/25 08:58 批准)
mod heartbeat;        // v5.9.91 (老板 12-08 拍板): 客户行为统计心跳上报 — 修 Heartbeats 表全空 (回复量/触发量/KB命中落云端)
mod net;              // 11/29: 云端客户端统一入口 — 系统代理僵尸检测 (代理工具关了但设置没清 → 直连)
mod gzh;              // P2 (9/30 老板令「打包装机」): 公众号模块云代理 — 租户绑定/知识库发布, 契约 docs/gzh-p1-contract-20260930.md
mod input;
pub mod ole_dragdrop;     // 9/10 P0 (老板拍 B 方案): OLE 拖拽发图/发文件 (替换 CF_BITMAP 偏色 + 剪贴板竞争)
mod kb;
mod kb_pack;        // A13(老板 9/2 拍板 A): 行业 KB 套包加载器
mod kb_suggest;     // A13-2(老板 9/3 拍板): 未命中→AI候选→一键采纳 成长闭环
mod feed_summary;     // 11/29 (老板令): 消息处理记录一键汇总 — 低置信度回答 → 可入库知识条目建议 (只建议不写库)
mod fact_card;      // A29(老板 9/3 拍板 D4/D11/D12): 上传→原子事实卡→数字回比→核对向导→kb_auto
mod chat_csv;       // 老板 12-05 拍板两段式蒸馏②入口: 聊天导出 CSV 纯解析 (会话分组+问答配对)
mod qa_distill;     // 老板 12-05 拍板两段式蒸馏: CSV 问答对 → LLM 提炼 → 核对向导 (500字=1条)
mod kb_context_builder; // v5.2 Phase 2
pub mod kb_matcher;  // v5.2 Phase 2 (A43: pub 化供 example 集成验证)
mod kb_embedding;     // A40(老板 9/4 拍板): 词库坐标检索 — 远程 DashScope text-embedding-v3 双路并行
mod limits;           // M2: 分层限额引擎 — 月池+加油包 (12-02 老板令: 周额度取消, 撞墙即停不再降级)
mod main_loop;
mod media;
mod memory;           // 12-04 老板令「跨天记忆」: 情景记忆分层引擎 (L1 压缩沉淀 + 重逢协议)
mod ocr;
mod payment;
mod pipeline;
mod profile;
mod reply_pipeline;    // v5.2 Phase 3 (老板 8/25 09:13+ 拍"Phase 3-4 一气呵成")
mod roi_cache;        // v5.2 Phase 1
mod roi_detector;     // v5.2 Phase 1
mod runtime_log;      // v5.2.2 老板 8/25 12:00+ 拍 P0: 所有动作 log
mod crashlog;         // v5.38.9 老板 9/10 "我怕又死机了": 崩溃现场保全 (panic 钩子 + 上轮非正常退出 + 启动回灌)
mod screenshot;
mod semantic_cache; // A30-D12(老板 9/3 拍板): 语义缓存 — 只缓存商家盖章答案的 7 天直返
mod stats;       // v5.3 (老板 8/25 17:45+ 拍板: 统计驾驶舱)
mod status;
mod settings;     // v5.9.25 (老板 9/22 深夜拍板): 真·行为开关 (自动发送等), 进程态+config.json+启动恢复三件套
mod scheduled;    // v5.9.42 (老板 9/28 拍板): 定时主动发送 — 任务持久化 + 30s 扫描调度 + 错过标记
mod trigger;          // v5.2 Phase 1 (A1 占位)
mod unread_jumper;    // v5.2.3 老板 8/25 14:07+ 拍 A: 双击绿圆+row1 切未读 (对标 SwitchToUnreadChat)
mod updater;
mod vision;
pub mod core_trigger;   // v5.4.4 老板 8/29 13:13+ 铁令: 文件名去 wasapi 字眼 (panic 路径 + 符号表暴露)
pub use core_trigger as event_source;   // 对外别名 (核心机密保护)
mod watcher;          // v5.2 Phase 3
mod taskbar_actuator;  // v3.1.2 老板 8/28 12:25+ 拍板: 纯鼠标点击, 无后台程序干预 (模板匹配 + click_at)
pub mod target;        // MERGE-20261130 阶段0: 双端目标抽象层 (Weixin/WeCom per-target 档案, 单一真相源)
mod taskbar_uia;       // MERGE-20261130 阶段1d: 任务栏 UIA 只读定位 (幽灵残影复核/兜底, 从企微仓搬, 不搬 Win+B 托盘恢复)
mod uia_nav;          // v0.3.5 零注入改造 (老板 12-01 C24-A): UIA 通用导航 (选会话/聚焦输入框/子树文本扫描)
mod zero_inject;      // v0.3.5 零注入改造 (老板 12-01 C24-A): PostMessage 直投目标窗口, 不产生注入签名
mod uia_send;          // α″ 支柱③: UIA 点微信「发送」按钮 (媒体路径消灭全局 Enter)
mod ime;
pub mod rules;  // A43: pub 化供 example 集成验证
mod whitelist;
pub mod manual_takeover; // 2026-12-04 老板令: 人工接待状态机 (安抚句→停答→播报/弹窗→AI继续接待)
mod voice;            // v5.9.0 老板 9/16 拍板: 声音复刻 — 录音采集(实时电平) + 素材处理链
mod voice_out;        // v5.9.0: 语音发送链 — TTS→CABLE 定向播放 + 右Alt 录制发送 (PoC 1:1 移植)
mod weather;          // v5.9.6 老板 9/17 拍板: 天气查询 (高德 key 在云端, pro/unl 专属, 与快递同构)
mod audio_endpoint;   // v5.9.2 老板 9/17 真机 "语音有气泡没声音" 根治: 录音期间临时切默认录音→CABLE Output
mod vbcable_install;  // v5.9.11 老板 9/18 拍板 A+B: VB-CABLE 随软件一键安装 (devcon 式静默装驱动, 用户点击后才提权)
mod reply_pace;   // A27 (老板拍板 D8+D6): 发送节奏两挡 + 长回复拆条 + 逐气泡回环匹配
mod legacy_cleanup; // v5.8.4 (老板 9/12): 清历史残留快捷方式 + 托盘图标任务栏常显
#[cfg(test)]
mod regression_tests; // v5.6.1 P0-2 (目标模式): mock 回归链路, scripts/run-tests.ps1 闸门
mod soak; // v5.6.1 P0-3 (老板目标模式): 测试挂机模式 (WEIKEAI_SOAK=1 门, 生产零影响)

// ==== 探针验收 API (examples/tsf_e2e_probe.rs 用, 生产逻辑原样透传, 不进安装包链路) ====
// v5.9.0 声音复刻探针 (examples/voice_probe.rs 用): 真机验证录音链路 + 素材处理链。
//   只读透传 voice 模块, 不改任何行为; 不进安装包链路 (与生产命令同一条代码路径)。
pub mod voice_probe_api {
    pub use crate::voice::{
        list_input_devices as list_mics, process_file, recording_status as status,
        start_recording as start, stop_recording as stop, InputDevice as Mic,
    };
    pub use crate::voice::enroll_my_voice as enroll;
}

// ==== v5.9.2 音频端点切换探针 (examples/audio_endpoint_probe.rs 用) ====
//   验证"录音期间切默认录音→CABLE Output"这条修复真的生效 (不是只看代码)。
pub mod audio_endpoint_probe_api {
    pub use crate::audio_endpoint::{
        current_default_capture_id as current_capture_id, find_capture_id as find_capture,
        CaptureScope,
    };
    /// 语音素材目录 (探针默认找 tts_last.wav 用)
    pub fn voice_dir() -> std::path::PathBuf {
        crate::voice::voice_dir()
    }

    pub fn arm(dev: &str) -> Result<CaptureScope, String> {
        CaptureScope::arm(dev)
    }

    /// 播 wav 进 CABLE In, 用**当前默认录音设备**录制, 返回 (RMS, 播放秒数)。
    ///   用来证明"切换后微信到底能不能录到声音" —— 这是修复是否生效的直接判据。
    pub fn probe_mapper_rms(wav: &str) -> Result<(f64, f64), String> {
        let dev_name = crate::voice_out::find_cable_output_device()
            .ok_or("未检测到虚拟声卡 (VB-Cable)")?;
        let host = cpal::default_host();
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

        // 1) 用默认录音设备起一路录音 (与微信取端点的方式一致)
        let rec = host.default_input_device().ok_or("没有可用的录音设备")?;
        let rec_name = rec.name().unwrap_or_default();
        println!("  (录制的默认设备 = {rec_name})");
        let cfg = rec.default_input_config().map_err(|e| format!("录音配置: {e}"))?;
        let sr = cfg.sample_rate().0;
        let ch = cfg.channels() as usize;

        let peak = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let peak2 = peak.clone();
        let stream = rec
            .build_input_stream(
                &cfg.into(),
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    let mut m = 0f64;
                    for v in data.iter() {
                        let a = (*v as f64).abs();
                        if a > m {
                            m = a;
                        }
                    }
                    let cur = f64::from_bits(peak2.load(std::sync::atomic::Ordering::Relaxed));
                    if m > cur {
                        peak2.store(m.to_bits(), std::sync::atomic::Ordering::Relaxed);
                    }
                    let _ = ch;
                },
                |e| eprintln!("  录音流错误: {e}"),
                None,
            )
            .map_err(|e| format!("建录音流失败: {e}"))?;
        stream.play().map_err(|e| format!("启动录音失败: {e}"))?;
        std::thread::sleep(std::time::Duration::from_millis(250));

        // 2) 播一段 (定向播进虚拟声卡)
        let secs = crate::voice_out::play_wav_to_device(wav, &dev_name)?;
        std::thread::sleep(std::time::Duration::from_millis(250));
        drop(stream);

        // 峰值 → 等效 16bit RMS 量级 (与离线实验的 RMS 口径可比: peak*32767/sqrt(2))
        let p = f64::from_bits(peak.load(std::sync::atomic::Ordering::Relaxed));
        let rms = p * 32767.0 / std::f64::consts::SQRT_2;
        let _ = sr;
        Ok((rms, secs))
    }
}

// ==== 语音真机验证探针 (examples/voice_probe.rs send 用) ====
// 只读透传生产逻辑, 不改任何行为。OCR 会话头安全闸 = 不盲发真实客户的唯一保险。
pub fn probe_hwnd() -> Option<windows::Win32::Foundation::HWND> {
    crate::watcher::find_wechat_main_window()
}
pub fn probe_foreground(hwnd: windows::Win32::Foundation::HWND) -> bool {
    crate::foreground::ensure_in_foreground(hwnd)
}
pub fn probe_models_dir() -> std::path::PathBuf {
    crate::screenshot::data_path("models")
}
pub fn probe_ocr_init(models_dir: &std::path::Path) -> Result<(), String> {
    crate::ocr::ocr_init(models_dir.to_string_lossy().as_ref())
}
/// 截微信窗口顶部标题条并 OCR, 拼出当前会话名 (识别不出 = Err, 调用方必须拒绝盲发)
pub fn probe_chat_title(hwnd: windows::Win32::Foundation::HWND) -> Result<String, String> {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut rect = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetWindowRect(hwnd, &mut rect) };
    if !ok.is_ok() {
        return Err("GetWindowRect 失败".into());
    }
    let cap = crate::screenshot::capture_primary()?;
    // 标题条: 窗口顶部 12% 高度、左 55% 宽 (聊天名在左上); capture_primary 抓主屏, 坐标同源
    let x0 = rect.left.clamp(0, cap.width as i32) as u32;
    let y0 = rect.top.clamp(0, cap.height as i32) as u32;
    let x1 = (rect.left + (rect.right - rect.left) * 55 / 100).min(cap.width as i32) as u32;
    let y1 = (rect.top + (rect.bottom - rect.top) * 12 / 100).min(cap.height as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return Err("标题区尺寸异常".into());
    }
    let mut crop_bgr = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 3) as usize);
    for y in y0..y1 {
        let row = (y as usize) * (cap.width as usize) * 3;
        let a = row + (x0 as usize) * 3;
        let b = row + (x1 as usize) * 3;
        crop_bgr.extend_from_slice(&cap.bgr[a..b]);
    }
    let lines = crate::ocr::ocr_run(&crop_bgr, (x1 - x0) as i32, (y1 - y0) as i32)?;
    let mut texts: Vec<String> = lines.into_iter().map(|l| l.text).collect();
    texts.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
    Ok(texts.join(" "))
}
/// 完整语音回复链 (合成 + 发送), 探针与生产 voice_test_send 同一条代码路径
pub fn probe_voice_send(hwnd: windows::Win32::Foundation::HWND, text: &str) -> Result<f64, String> {
    crate::voice_out::try_send_voice_reply(hwnd, text)
}
pub fn probe_voice_profile_get() -> serde_json::Value {
    serde_json::to_value(crate::voice::profile_load()).unwrap_or(serde_json::json!({}))
}
/// 把"将要上传"的确切字节 (16k 重采样 + wav16) 落盘, 供与 ffmpeg 产物逐字节对比
pub fn probe_dump_upload() -> Result<String, String> {
    let (samples, sr) = crate::voice::material_bytes_preview_samples()?;
    let out = crate::voice::voice_dir().join("upload_preview.wav");
    crate::voice::write_wav16(&out.to_string_lossy(), 16000, &samples)?;
    Ok(out.to_string_lossy().into_owned())
}
pub fn ime_register_ensure() -> Result<crate::ime_register::RegOutcome, String> {
    crate::ime_register::ensure_registered()
}
pub fn tsf_send_with_guard(text: &str) -> String {
    // 与 watcher 发送同款流程: ImeGuard 切「微客 AI 输入」→ TSF 管道注入 → Drop 恢复
    // α″ 支柱②: 管道钉死微信主窗口进程的 PID (探针路径同样走钉死版, 保持与生产一致)
    let pids = crate::active_wechat_pid();
    let wechat_pid = match pids.first() {
        Some(p) => *p as u32,
        None => return "TransportError(找不到微信主窗口进程, TSF 通道拒绝注入)".into(),
    };
    let _guard = crate::ime_switcher::ImeGuard::enter();
    match crate::tsf_client::submit_text_via_tsf(text, wechat_pid) {
        crate::tsf_client::TsfResult::Committed => "Committed".into(),
        crate::tsf_client::TsfResult::Rejected(c) => format!("Rejected({c})"),
        crate::tsf_client::TsfResult::TransportError(e) => format!("TransportError({e})"),
    }
}

/// 全局 AppHandle (status.rs 转发线程用, 避免传参)
pub static APP_HANDLE: once_cell::sync::Lazy<std::sync::Mutex<Option<tauri::AppHandle>>> =
    once_cell::sync::Lazy::new(|| std::sync::Mutex::new(None));

use std::sync::mpsc;
use tauri::Manager;
use tauri::Emitter;  // v5.34.1: init 完成后 emit "kb_ready" 事件给前端

#[tauri::command]
fn hello() -> String {
    "WechatAIBot-Rust H22-24+ OK".to_string()
}

// v5.9.16 (9/20 冻死复盘全面扫查): is_running() 内部要拿 core_trigger 的 STATE 锁,
//   同步命令拿锁 = 上一轮卡住时整个 UI 跟着冻死。前端轮询命令一律 offload 出主线程。
#[tauri::command]
async fn trigger_status() -> Result<String, String> {
    // v5.4 老板 P5 拍板: 改名隐藏核心机密 (事件驱动触发器)
    tauri::async_runtime::spawn_blocking(|| {
        if event_source::is_running() { "running".to_string() }
        else if event_trigger::is_running() { "running".to_string() }
        else { "stopped".to_string() }
    })
    .await
    .map_err(|e| format!("join: {e}"))
}

/// v5.9.7 (老板 9/17 铁令): 未登录一律拒绝启动 —— "还没有正式登录...不能进行任何的动作"。
///   返回人话错误, 前端原样提示 (不暴露内部实现)。
fn login_gate() -> Result<(), String> {
    if crate::auth::is_logged_in() {
        return Ok(());
    }
    crate::runtime_log::warn("[gate] 未登录 → 拒绝启动监控 (老板 9/17 铁令: 未登录不得有任何动作)");
    Err("请先登录软件, 登录后才能开始运行".to_string())
}

/// v5.9.16 (9/20 老板机 UI 冻死事故): 触发器启停命令一律 async —— 同步命令跑在主线程,
///   内部任何一个锁/加载卡住, 整个界面跟着冻死 (9/20 实锤: 界面无响应约 30 分钟)。
#[tauri::command]
async fn trigger_start(_app: tauri::AppHandle, pid: i32) -> Result<String, String> {
    login_gate()?;
    let (tx, rx) = mpsc::channel::<event_trigger::TriggerEvent>();
    crate::main_loop::start_loop(rx);
    // v5.2.3: 事件驱动触发器 (C++ DLL 轮询抓不到微信 4.1 临时 session, 判死刑)
    event_source::try_start(tx, vec![pid])
}

#[tauri::command]
async fn trigger_start_pids(_app: tauri::AppHandle, pids: Vec<i32>) -> Result<String, String> {
    login_gate()?;
    let (tx, rx) = mpsc::channel::<event_trigger::TriggerEvent>();
    crate::main_loop::start_loop(rx);
    // v5.2.3: 事件驱动触发器 (老板 8/25 14:07+ 拍 A)
    event_source::try_start(tx, pids)
}

#[tauri::command]
async fn trigger_stop() -> Result<(), String> {
    event_source::try_stop()?;
    event_trigger::try_stop()
}

// ============ MERGE-20261130 阶段2e: 双端独立监控开关 (首页两个开关, 无切换下拉) ============
// 老板 11-30 形态令: 单 App 同时监控个微+企微 (并发监控 + 串行执行)。
// 实现 = 单触发引擎 + 单消费者循环 + per-line 开关集合 (见 core_trigger::start_for/stop_for):
//   两开关只增删 ACTIVE_LINES 并同步监听 pid, 不起第二个引擎; 串行由 PROCESS_LOCK 保证。
// 一律 async (9/20 冻死铁令): 内部要拿 SWITCH_LOCK/STATE 锁, 不得占主线程。

/// 开一条线的监控 (target: "weixin" | "wecom")。幂等。
/// 引擎已在跑 (另一线开着) → 只把本线并进监听集合; 没跑 → 起消费者循环 + 触发器。
#[tauri::command]
async fn monitor_start(_app: tauri::AppHandle, target: String) -> Result<String, String> {
    login_gate()?;
    let t: crate::target::Target = target
        .parse()
        .map_err(|_| "未知监控目标".to_string())?;
    // 12-01 定价终令 C21: 企业微信功能 = 专业版/畅享版专属 (68 标准月卡灰显不可用)。
    //   后端硬闸 (前端灰显只是体验, 不能只靠前端): 档位不够 → 返回升级人话, 不起监听。
    //   个微线 (Weixin) 零门禁 —— 老客户的定海神针, 任何档位照旧可开。
    if t == crate::target::Target::WeCom && !crate::limits::wecom_feature_enabled() {
        crate::runtime_log::warn("[monitor] monitor_start 被拒: 企业微信为专业版/畅享版功能 (当前档位不足)");
        return Err("企业微信自动回复是专业版 / 畅享版功能，标准版暂不能使用。升级后即可开启，个微不受影响。".to_string());
    }
    crate::runtime_log::warn(&format!(
        "[monitor] monitor_start target={} (阶段2e 双开关)",
        t.key()
    ));
    event_source::start_for(t)
}

/// 关一条线的监控。幂等; 所有线都关 → 整体停 (触发器 + 循环随通道关闭退出)。
#[tauri::command]
async fn monitor_stop(_app: tauri::AppHandle, target: String) -> Result<(), String> {
    let t: crate::target::Target = target
        .parse()
        .map_err(|_| "未知监控目标".to_string())?;
    crate::runtime_log::warn(&format!("[monitor] monitor_stop target={}", t.key()));
    event_source::stop_for(t)
}

/// 当前已开启监控的线 + 是否已挂上窗口 (阶段2f 结构化, 前端双卡片状态对账):
/// [{target:"weixin", attached:true}, ...] —— attached=false = 开关开着但窗口没开,
/// 心跳补挂后自动转真 (前端据此显示「已开启 · 等窗口打开」而非「正在等待消息」)。
#[tauri::command]
async fn monitor_lines() -> Result<Vec<serde_json::Value>, String> {
    Ok(event_source::active_lines()
        .iter()
        .map(|t| {
            serde_json::json!({
                "target": t.key(),
                "attached": event_source::line_attached(*t),
            })
        })
        .collect())
}

// v5.9.16: 同 trigger_status — stats() 要拿 STATE 锁, offload 出主线程。
#[tauri::command]
async fn trigger_stats() -> Result<serde_json::Value, String> {
    // v5.4: 优先事件源 stats
    tauri::async_runtime::spawn_blocking(|| {
        let (polls, fires) = event_source::stats();
        if event_source::is_running() {
            serde_json::json!({ "polls": polls, "fires": fires })
        } else {
            let (polls, fires) = event_trigger::stats();
            serde_json::json!({ "polls": polls, "fires": fires })
        }
    })
    .await
    .map_err(|e| format!("join: {e}"))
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

/// v5.4.4 (老板 8/29 17:27+ 反馈铁令): 只监听"被 bot 操作的那个微信实例"的 PID
/// 背景: 老板机器上跑着 6 个 weixin.exe/wechat.exe 进程 (微信多开/多实例)。
///   旧 find_wechat_pids 把全部 6 个实例都监听 → 副号(另一实例)来消息发声也触发
///   → 激活的是主窗口实例 → 老板感知"我的微信没消息却被激活到前台"。
/// 修复: 触发器只绑定主窗口 (find_wechat_main_window) 所属进程的 PID。
pub fn active_wechat_pid() -> Vec<i32> {
    let Some(hwnd) = crate::watcher::find_wechat_main_window() else {
        crate::runtime_log::warn("[trigger] 找不到微信主窗口, 返回空 PID 列表");
        return vec![];
    };
    let mut pid: u32 = 0;
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        crate::runtime_log::warn("[trigger] GetWindowThreadProcessId 拿不到 PID");
        return vec![];
    }
    crate::runtime_log::info(&format!("[trigger] 单实例绑定: 主窗口 hwnd=0x{:X} pid={}", hwnd.0 as usize, pid));
    vec![pid as i32]
}

#[tauri::command(async)] // v5.9.17: 模型加载秒级, 不占主线程 (9/20 冻死案底收尾)
fn ocr_init(models_dir: String) -> Result<String, String> {
    // 9/22 审计【中】: models_dir 此前零校验, 套 guard_local_path 收口到程序目录内
    let safe = guard_ocr_models_dir(&models_dir)?;
    ocr::ocr_init(&safe.to_string_lossy())?;
    Ok(format!("ocr ready, dir={}", safe.display()))
}

#[tauri::command]
fn ocr_status() -> String {
    if ocr::ocr_ready() { "ready".to_string() } else { "not loaded".to_string() }
}

#[tauri::command(async)]
fn screenshot() -> Result<serde_json::Value, String> {
    let cap = screenshot::capture_primary()?;
    Ok(serde_json::json!({
        "width": cap.width,
        "height": cap.height,
        "bytes": cap.bgr.len(),
    }))
}

#[tauri::command(async)] // v5.9.17: 整屏 ONNX 推理秒级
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
#[tauri::command(async)] // v5.9.17: 整屏模板匹配百ms~秒级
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
#[tauri::command(async)] // v5.9.17: 右键菜单链含 sleep 序列
fn voice_convert(hwnd: i64, icon_x: i32, icon_y: i32) -> Result<String, String> {
    let hwnd = windows::Win32::Foundation::HWND(hwnd as isize as *mut std::ffi::c_void);
    crate::input::convert_voice_to_text(hwnd, icon_x, icon_y)?;
    Ok(format!("右键 + Down + Enter 已发, 声波图标 ({},{})", icon_x, icon_y))
}

// ==================== v5.9.0 声音复刻 (老板 9/16 拍板) ====================
// 「录制我的声音」主路径: 电脑录音窗。全部只碰**录音设备**, 绝不切系统默认播放设备
// (老板 9/16 明令: 上次误切导致他电脑突然没声音)。素材处理链见 voice.rs 模块头注释。

/// 列出可用麦克风 (给录制窗的设备下拉)
#[tauri::command]
fn voice_list_mics() -> Vec<crate::voice::InputDevice> {
    crate::voice::list_input_devices()
}

/// 开始录音
#[tauri::command]
fn voice_record_start(device: Option<String>) -> Result<serde_json::Value, String> {
    crate::voice::start_recording(device)
}

/// 录音中的实时状态 (前端 ~80ms 轮询一次: 音量条 + 判定 + 建议语)
#[tauri::command]
fn voice_record_status() -> serde_json::Value {
    crate::voice::recording_status()
}

/// 结束录音 → 落盘 + 素材处理 → 返回质量报告
/// v5.9.16: join 录音线程 + DSP 处理链 = 秒级耗时, offload 出主线程 (9/20 冻死复盘)。
#[tauri::command]
async fn voice_record_stop() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::voice::stop_recording)
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// 取消录音 (丢弃素材)
#[tauri::command]
fn voice_record_cancel() -> serde_json::Value {
    crate::voice::cancel_recording()
}

/// 兜底路径: 已有录音文件直接导入, 走同一条素材处理链。
/// 9/22 安全审计【中】: 原注释以"路径来自系统文件选择框、只读"为由不设闸 —— 审计拍板收口
/// (webview 侧失陷时"选择框来源"在后端不可证明): 套 guard_local_path + 限定语音目录,
/// 见 guard_voice_import_path。客户从桌面/下载目录挑的录音会被拒, 需先放进 data\voice\。
#[tauri::command]
async fn voice_import_file(path: String) -> Result<serde_json::Value, String> {
    // v5.9.16: 解码 + DSP 处理链秒级, offload 出主线程。
    tauri::async_runtime::spawn_blocking(move || {
        if path.trim().is_empty() {
            return Err("未选择文件".into());
        }
        let safe = guard_voice_import_path(&path)?;
        crate::voice::process_file(&safe.to_string_lossy())
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

/// 素材回显 (UI 显示"已录制 12.3 秒")
#[tauri::command]
fn voice_material_info() -> serde_json::Value {
    crate::voice::material_info()
}

/// 上传素材 → 云端复刻 → 存 voice_id (客户端零 key, 走 ai-proxy)
#[tauri::command]
async fn voice_enroll() -> Result<serde_json::Value, String> {
    // v5.9.16: 内部 reqwest::blocking 网络上传, 超时上限 90s —— 主线程杀手, 必须 offload。
    tauri::async_runtime::spawn_blocking(crate::voice::enroll_my_voice)
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// 文字 → TTS 合成 (落盘 data/voice/tts_last.wav), UI"试听"用
#[tauri::command]
async fn voice_say(text: String) -> Result<serde_json::Value, String> {
    // v5.9.16: TTS 合成 = 网络等待, offload 出主线程。
    tauri::async_runtime::spawn_blocking(move || crate::voice::synthesize(&text))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// 音色配置读写 (enabled / voice / cloned_voice_id)
#[tauri::command]
fn voice_profile_get() -> serde_json::Value {
    serde_json::to_value(crate::voice::profile_load()).unwrap_or(serde_json::json!({}))
}

#[tauri::command]
fn voice_profile_set(
    enabled: Option<bool>,
    voice: Option<String>,
    voice_name: Option<String>,
    reply_mode: Option<String>,
) -> Result<serde_json::Value, String> {
    let mut p = crate::voice::profile_load();
    if let Some(v) = enabled {
        // 开语音前先确认这台机器真能走通 (没虚拟声卡就开了也发不出去, 提前拦)
        if v && crate::voice_out::find_cable_output_device().is_none() {
            return Err("未检测到虚拟声卡 (VB-Cable)。语音回复需要它才能发进微信，请先安装后再开启。".into());
        }
        p.enabled = v;
    }
    if let Some(v) = voice {
        p.voice = v;
    }
    if let Some(n) = voice_name {
        p.voice_name = n;
    }
    if let Some(m) = reply_mode {
        // v5.9.1 (老板 9/17 拍板): 语音回复时机二选一, 非法值直接拒
        if m != "voice_for_voice" && m != "all_voice" {
            return Err("reply_mode 只支持 voice_for_voice / all_voice".into());
        }
        p.reply_mode = m;
    }
    crate::voice::profile_save(&p)?;
    Ok(serde_json::to_value(&p).unwrap_or(serde_json::json!({})))
}

/// v5.9.3 (老板 9/17 拍板): 拟人输入引擎状态 (设置页状态行)。
/// profile_ok=false → 发送走剪贴板兜底; 用户点「启用」按钮走 ime_enable (唯一运行期 UAC 入口)。
#[tauri::command]
fn ime_status() -> serde_json::Value {
    crate::ime_register::engine_status()
}

/// 用户显式同意后才请求管理员 (安装期之外唯一 runas 入口; 取消 UAC 不炸, 回人话提示)
/// v5.9.16: 改 async —— 同步命令跑在主线程, 内部 ShellExecuteExW+等提权子进程一旦卡住
///   (9/20 实锤: 老板机提权子进程僵死 → 界面冻死 30 分钟), 整个 UI 跟着死。
#[tauri::command]
async fn ime_enable() -> Result<&'static str, String> {
    crate::ime_register::enable_by_user_consent()
}

/// 12-06 老板令: 设置页「一键恢复输入法」— 输入法列表里看不到 / TSF 又丢条目时,
///   用户自助重跑一次机器级注册 (与「启用拟人输入」同一提权链, 同 10 分钟限流)。
///   与 ime_enable 的差异只在语义: 修复形态允许"已就位时也把三件套全补一遍"
///   (ensure_registered_elevated 本来就幂等: COM/Assemblies 免提权重写, 档案在则零 UAC)。
#[tauri::command]
async fn ime_repair() -> Result<&'static str, String> {
    crate::ime_register::enable_by_user_consent()
}

/// 手动触发一条语音回复 (设置页"测试一条"用): 走完整合成+发送链, 失败返回原始原因。
/// 安全闸: 只允许发进「文件传输助手」(OCR 认会话头) —— 测试按钮绝不碰真实客户会话。
/// v5.9.16: 改 async —— 合成+发送链可跑几十秒, 同步命令会冻结 UI (9/20 冻死事故同类)。
#[tauri::command]
async fn voice_test_send(text: String) -> Result<serde_json::Value, String> {
    // v5.9.13 (老板 9/19 报"对面最新版还是不能语音回复"): 套餐闸补齐 ——
    //   自动回复链第一道就是 voice_feature_enabled (专业/无限版专属), 而本按钮此前直连
    //   合成链不过闸: 测试能发、自动回复却永远静默降级文字, 店主完全看不出是套餐原因。
    //   现在测试前先同闸同判, 拒因直达前端弹窗, 两分钟定位。
    if !crate::limits::voice_feature_enabled() {
        return Err(
            "语音回复是专业版 / 畅享版功能，当前套餐还没开放 — 所以自动回复一直在用文字回。升级后这里就能发出语音。".into(),
        );
    }
    // 12-04 盘查 P0-1/F2 修复 (老板令): 语音测试链同样动剪贴板/前台/键鼠, 必须与回复轮
    //   串行并钉死归属个微 — 旧版锁外裸跑, 企微轮在跑时 round_target()=WeCom,
    //   voice_out 内部按企微动态中心公式对**个微窗口**算点击点 → 点空/点进列表。
    //   本命令是 async (tokio worker 上跑), 等锁收敛到 30s: 测试按钮不值得陪卡死轮
    //   等 180s, 拿不到直接回"稍后再试"。守卫同时钉归属个微, 链内几何/文案全读对。
    let _desk =
        crate::main_loop::DesktopRoundGuard::acquire(crate::target::Target::Weixin, 30_000)
            .ok_or("上一条消息处理未结束, 请稍后再试")?;
    let hwnd = crate::watcher::find_wechat_main_window().ok_or("未找到微信窗口，请先打开微信")?;
    if !crate::foreground::ensure_in_foreground(hwnd) {
        return Err("微信无法激活到前台".into());
    }
    std::thread::sleep(std::time::Duration::from_millis(600));
    let title = probe_chat_title(hwnd)?;
    if !title.contains("文件传输助手") {
        return Err(format!(
            "当前打开的会话是「{}」。测试消息只发到文件传输助手，请先在微信里打开文件传输助手再试。",
            title.chars().take(12).collect::<String>()
        ));
    }
    let _fg = crate::input::ForegroundScope::arm(hwnd);
    let secs = crate::voice_out::try_send_voice_reply(hwnd, &text)?;
    Ok(serde_json::json!({ "sent": true, "secs": (secs * 10.0).round() / 10.0 }))
}

/// 试听: 把最近合成的 tts_last.wav 播到系统默认扬声器 (定向播放, 不切任何默认设备)
#[tauri::command]
async fn voice_preview_play() -> Result<serde_json::Value, String> {
    // v5.9.16: play_wav_to_device 会**阻塞到整段播完** (音频时长+10s 兜底) ——
    //   试听一条 5s 语音 = 同步命令时主线程冻 5 秒+。offload 出主线程。
    tauri::async_runtime::spawn_blocking(|| {
        let path = crate::voice::voice_dir().join("tts_last.wav");
        if !path.exists() {
            return Err("还没有可试听的语音，请先试合成一条".into());
        }
        let host = cpal::default_host();
        let (dev, name) = {
            use cpal::traits::{DeviceTrait as _, HostTrait as _};
            let d = host.default_output_device().ok_or("没有可用的扬声器")?;
            let n = d.name().unwrap_or_default();
            (d, n)
        };
        let secs = crate::voice_out::play_wav_to_device(&path.to_string_lossy(), &name)?;
        Ok(serde_json::json!({ "played": true, "secs": (secs * 10.0).round() / 10.0 }))
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

/// 虚拟声卡检测 (UI 显示语音功能是否可用)
#[tauri::command]
fn voice_cable_available() -> bool {
    crate::voice_out::find_cable_output_device().is_some()
}

/// 扫码手机录制: 创建会话并出二维码 (data URI PNG + 手机页链接)
#[tauri::command]
async fn voice_qr_create() -> Result<serde_json::Value, String> {
    // v5.9.16: 云端建会话 = 网络等待, offload 出主线程。
    tauri::async_runtime::spawn_blocking(crate::voice::qr_create)
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// 扫码手机录制: 轮询手机是否录完; 录完自动取回并跑处理链
#[tauri::command]
async fn voice_qr_poll(sid: String) -> Result<serde_json::Value, String> {
    // v5.9.16 (HANDOFF 遗留销账): 15s 超时 GET + ensure_token 可能触发网络重登,
    //   前端每 ~2s 轮询一次 —— 网络一慢就是连环冻。offload 出主线程。
    tauri::async_runtime::spawn_blocking(move || {
        let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
        let token = crate::auth::AUTH_CLIENT.ensure_token()?;
        crate::voice::qr_poll(&endpoint, &token, &sid)
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

/// v5.9.11 (老板 9/18 拍板): 「一键安装语音声卡」按钮的唯一入口。
///   ⚠ 只允许由用户点击触发 (UAC 治理铁律: 运行链绝不自弹提权), 内部含 30s+ 轮询/等待,
///   必须 async 走线程池, 界面线程一秒都不能占 (v5.7.9 同款教训)。
#[tauri::command(async)]
fn install_vbcable() -> Result<String, String> {
    crate::vbcable_install::ensure_installed()
}

/// 一键安装按钮的可见性材料: 装机版才有随包驱动 (热更 zip 通道不带 vbcable 目录)
#[tauri::command]
fn vbcable_pack_present() -> bool {
    crate::vbcable_install::pack_present()
}

#[tauri::command]
fn kb_load(path: String) -> Result<String, String> {
    let safe = guard_local_path(&path)?;
    let n = kb::kb_load(safe.to_string_lossy().as_ref())?;
    Ok(format!("loaded {} entries", n))
}

#[tauri::command]
fn kb_count() -> usize { kb::kb_count() }

#[tauri::command]
fn kb_search(query: String) -> Result<serde_json::Value, String> {
    // v5.31 P1-11 修复: 长度限制 (kb_search 接受任意字符串, 大 query 会拖慢相似度算法)
    //   上限 256 字符 (业务场景 query 通常 < 100 字符)
    const MAX_QUERY_LEN: usize = 256;
    if query.len() > MAX_QUERY_LEN {
        return Err(format!("kb_search query 过长: {} > {} 字符", query.len(), MAX_QUERY_LEN));
    }
    match kb::kb_search(&query) {
        Some(e) => Ok(serde_json::to_value(e).map_err(|e| e.to_string())?),
        None => Ok(serde_json::Value::Null),
    }
}

#[tauri::command(async)]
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
        images: vec![],
        context_user_text: None,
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
async fn ai_login() -> Result<String, String> {
    // 终审 9/22 收尾 (63fa76c 同族): blocking 登录请求不许直跑 tokio worker → spawn_blocking
    tauri::async_runtime::spawn_blocking(|| auth::AUTH_CLIENT.login())
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

// v5.9.17 (9/20 冻死案底收尾): ensure_token 过期时会走 reqwest::blocking 网络重登 —
//   同步命令=主线程网络等待; tokio worker 也不许 (reqwest::blocking 在 worker 上 panic)。
//   spawn_blocking 才合法 (cloud_quota_fetch 同款)。
#[tauri::command]
async fn ai_login_status() -> serde_json::Value {
    let has = tauri::async_runtime::spawn_blocking(|| auth::AUTH_CLIENT.ensure_token().is_ok())
        .await
        .unwrap_or(false);
    serde_json::json!({ "has_token": has })
}

// ===========================================================================
// 批 A v4: 手机号 + 密码注册/登录 (走 wechatbot-auth 4460, 老板 8/25 拍板)
// ===========================================================================

#[tauri::command]
async fn auth_send_sms(phone: String, purpose: String) -> Result<serde_json::Value, String> {
    // v5.31 P1-11 修复: 入参长度校验 (手机号 + 用途都是已知短字符串)
    if phone.len() > 32 { return Err(format!("phone 过长: {}", phone.len())); }
    if purpose.len() > 32 { return Err(format!("purpose 过长: {}", purpose.len())); }
    // 终审 9/22 收尾: blocking HTTP → spawn_blocking (下同, 不再逐条标注)
    tauri::async_runtime::spawn_blocking(move || auth::send_sms(&phone, &purpose))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

#[tauri::command]
async fn auth_register(phone: String, sms_code: String, password: String, referral_code: Option<String>) -> Result<serde_json::Value, String> {
    // v5.31 P1-11 修复: 入参长度校验 (手机号 11 位 + 验证码 6 位 + 密码 + 推荐码)
    if phone.len() > 32 { return Err(format!("phone 过长: {}", phone.len())); }
    if sms_code.len() > 16 { return Err(format!("sms_code 过长: {}", sms_code.len())); }
    if password.len() > 128 { return Err(format!("password 过长: {}", password.len())); }
    if let Some(ref c) = referral_code {
        if c.len() > 64 { return Err(format!("referral_code 过长: {}", c.len())); }
    }
    // v5.14 (老板 8/31 16:56+ 拍板): 推荐码字段 (选填, 云端注册成功后建立推荐关系, 双方各得 7 天时长)
    tauri::async_runtime::spawn_blocking(move || auth::register(&phone, &sms_code, &password, referral_code.as_deref()))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

#[tauri::command]
async fn auth_login(phone: String, password: String) -> Result<serde_json::Value, String> {
    // v5.31 P1-11 修复: 入参长度校验
    if phone.len() > 32 { return Err(format!("phone 过长: {}", phone.len())); }
    if password.len() > 128 { return Err(format!("password 过长: {}", password.len())); }
    let r = tauri::async_runtime::spawn_blocking(move || auth::login(&phone, &password))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")));
    // P3 (老板 8/30 00:49 拍板 A): 登录成功即预热扫描任务栏坐标 (后台线程, 不阻塞登录返回)
    //   之后每条消息直接用缓存坐标点击, 跳过 4.3s 全屏彩色 CCOEFF
    if r.is_ok() {
        crate::taskbar_actuator::prewarm_taskbar_icon();
    }
    r
}

#[tauri::command]
async fn auth_reset_password(phone: String, sms_code: String, new_password: String) -> Result<serde_json::Value, String> {
    // v5.31 P1-11 修复: 入参长度校验
    if phone.len() > 32 { return Err(format!("phone 过长: {}", phone.len())); }
    if sms_code.len() > 16 { return Err(format!("sms_code 过长: {}", sms_code.len())); }
    if new_password.len() > 128 { return Err(format!("new_password 过长: {}", new_password.len())); }
    tauri::async_runtime::spawn_blocking(move || auth::reset_password(&phone, &sms_code, &new_password))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

#[tauri::command]
async fn auth_account() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(|| auth::AUTH_CLIENT.account_info())
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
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

#[tauri::command(async)]
fn auth_remember_login() -> Result<serde_json::Value, String> {
    let r = auth::remember_login();
    // P3 (老板 8/30 00:49 拍板 A): 记住登录路径也要预热 (同上)
    if r.is_ok() {
        crate::taskbar_actuator::prewarm_taskbar_icon();
    } else {
        // A45b (老板 9/5 反馈"记住密码功能失效"): 失败原因必须落盘可查
        //   (凭证明明在 config.json 时为什么自动登录没成 — release 下此前零日志)
        crate::runtime_log::warn(&format!(
            "[auth] 自动登录失败: {} (phone 存在={}, remember_until={})",
            r.as_ref().err().map(|e| e.as_str()).unwrap_or("?"),
            auth::config_has_phone(),
            auth::config_remember_until().map(|t| t.to_string()).unwrap_or_else(|| "none".into()),
        ));
    }
    r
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
async fn license_refresh() -> serde_json::Value {
    let active = tauri::async_runtime::spawn_blocking(auth::license_refresh_cache)
        .await
        .unwrap_or(false);
    serde_json::json!({ "active": active })
}

// ===========================================================================
// 批 A v4: 虎皮椒支付 (走 wechatbot-payment 4470)
// ===========================================================================

#[tauri::command]
async fn pay_get_plans() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(payment::get_plans)
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

#[tauri::command]
async fn pay_create_order(plan: String, qty: Option<u32>) -> Result<serde_json::Value, String> {
    // 12-01 定价终令: qty 只对加油包有意义 (1-99, 服务端硬校验); 订阅单前端不传 → None。
    tauri::async_runtime::spawn_blocking(move || payment::create_order(&plan, qty))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

/// M3: 升级/续费报价 (套餐页显示抵扣/顺延金额)
#[tauri::command]
async fn pay_get_quote(plan: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || payment::get_quote(&plan))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

#[tauri::command]
async fn pay_get_license() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(payment::get_license)
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

// ===========================================================================
// 推荐返佣 + 激活码 (上市批 9/18): 账号页「推荐返佣」「激活码兑换」两卡片
// ===========================================================================

#[tauri::command]
async fn referral_summary() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(auth::referral_summary)
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

#[tauri::command]
async fn referral_bind(code: String) -> Result<serde_json::Value, String> {
    if code.len() > 64 {
        return Err("推荐码格式不对, 请核对后重试".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || auth::referral_bind(&code))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

#[tauri::command]
async fn pay_redeem_code(code: String) -> Result<serde_json::Value, String> {
    if code.len() > 64 {
        return Err("激活码格式不对, 请核对后重试".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || payment::redeem_code(&code))
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}


#[tauri::command]
async fn pay_get_orders() -> Result<serde_json::Value, String> {
    let v = tauri::async_runtime::spawn_blocking(payment::get_orders)
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))?;
    // M2: 加油包到账确认 — PAID 的 pack700 订单 → 本月额度 +700 (按订单 Id 幂等)
    //   路径兼容 {code,data:{orders:[...]}} 与 {data:[...]} 两种返回
    let orders = v
        .get("data")
        .and_then(|d| d.get("orders").cloned().or_else(|| d.as_array().map(|a| serde_json::Value::Array(a.clone()))))
        .or_else(|| v.get("orders").cloned());
    if let Some(arr) = orders.and_then(|o| o.as_array().cloned()) {
        for o in &arr {
            let plan = o.get("Plan").or_else(|| o.get("plan")).and_then(|x| x.as_str()).unwrap_or("");
            let status = o.get("Status").or_else(|| o.get("status")).and_then(|x| x.as_str()).unwrap_or("");
            let id = o.get("Id").or_else(|| o.get("id")).and_then(|x| x.as_i64()).unwrap_or(0);
            if plan == "pack700" && status == "PAID" && id > 0 {
                crate::limits::add_pack(id);
            }
        }
    }
    Ok(v)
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
    // A17(老板 9/3 拍板): 套包人设统一由「资料→行业套包」入口管理, 防止人设与话术错配
    if id.starts_with("pack_") {
        return Err("套包人设由行业套包管理: 请在「资料 → 行业套包」启用/卸载来自动切换".into());
    }
    ai::AI_CLIENT.set_active(&id);
    Ok(id)
}

/// v3.1 老板 8/28 拍"完整全部执行并检验": 用户自定义人设保存
/// v5.8.4: 改 async — 走线程池 (写盘 + 抢 AI 状态锁, 不再占界面线程)
#[tauri::command(async)]
fn persona_save_custom(preset: ai::PersonaPreset) -> Result<ai::PersonaPreset, String> {
    ai::AI_CLIENT.save_custom_persona(preset)
}

/// v3.1 老板 8/28 拍"完整全部执行并检验": 删除用户自定义人设
/// v5.8.4: 改 async — 走线程池
#[tauri::command(async)]
fn persona_delete_custom(id: String) -> Result<(), String> {
    // A17: 套包镜像人设随包文件管理, 禁止从人设页删除
    if id.starts_with("pack_") {
        return Err("套包人设不能删除 (随行业套包管理)".into());
    }
    ai::AI_CLIENT.delete_custom_persona(&id)
}

// 批 B: 多模态 4 子项 (老板 8/24 12:54+ 拍"按 ABC 全部干完")
#[tauri::command(async)]
fn vision_describe(image_b64: String, prompt: String, max_tokens: u32) -> Result<String, String> {
    use base64::{engine::general_purpose, Engine as _};
    // v5.8.8 (9/13 审计 P2): 解码前先卡长度 —— 原实现直接 decode 任意长度的字符串,
    //   传进来几百 MB 就是一次巨量分配 + CPU 峰值 (OOM/卡顿)。
    //   其它同类命令 (kb_search 256 / kb_embed_search 2048 / 各 auth 入参) 都已有上限, 这两条漏了。
    //   上限 64MB base64 ≈ 48MB 图片, 远高于任何真实截图/照片。
    const MAX_B64_LEN: usize = 64 * 1024 * 1024;
    if image_b64.len() > MAX_B64_LEN {
        return Err(format!("图片数据过大 ({} 字符, 上限 {})", image_b64.len(), MAX_B64_LEN));
    }
    let bytes = general_purpose::STANDARD.decode(image_b64.as_bytes())
        .map_err(|e| format!("base64 decode: {}", e))?;
    crate::vision::describe_image(&bytes, &prompt, max_tokens)
}

#[tauri::command(async)]
fn media_transcribe(media_b64: String, mime: String, prompt: String) -> Result<String, String> {
    use base64::{engine::general_purpose, Engine as _};
    // v5.8.8 (9/13 审计 P2): 同 vision_describe, 解码前卡长度
    const MAX_B64_LEN: usize = 64 * 1024 * 1024;
    if media_b64.len() > MAX_B64_LEN {
        return Err(format!("音频数据过大 ({} 字符, 上限 {})", media_b64.len(), MAX_B64_LEN));
    }
    let bytes = general_purpose::STANDARD.decode(media_b64.as_bytes())
        .map_err(|e| format!("base64 decode: {}", e))?;
    crate::vision::transcribe_audio(&bytes, &mime, &prompt)
}

/// 本地文件路径参数收口 (P1-15, 9/13 全量漏洞审计)。
///
/// `kb_load` / `kb_auto_load` / `kb_auto_save` / `wl_load` / `bl_load` 这五个命令收的是
/// **调用方给的任意路径**并直接读写 —— 它们都注册在 invoke_handler 上, 而前端其实一个都没调,
/// 属于纯暴露面: webview 里任何能触发 invoke 的东西都能藉此读走进程可读的任意文件,
/// 或在任意可写位置落一个 JSON (含覆盖 config.json 之类自伤)。
/// 这里收口为"必须落在程序自己的目录内" (安装目录 / data 目录), 并拒 `..` 与越界绝对路径。
/// 内部启动路径全部走 `screenshot::data_path(...)`, 因此不受影响。
fn guard_local_path(path: &str) -> Result<std::path::PathBuf, String> {
    if path.trim().is_empty() {
        return Err("路径为空".into());
    }
    if path.contains("..") {
        return Err("路径不允许包含 '..'".into());
    }
    let p = std::path::Path::new(path);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        crate::screenshot::exe_dir().join(p)
    };
    // 目标文件可能还不存在 (保存场景), 所以校验**父目录**必须落在程序目录内。
    // 已经拒掉 `..`, 父目录即代表了最终位置。
    // 两侧统一走 norm_for_compare (含去 Windows `\\?\` verbatim 前缀) —— 否则
    // "canonicalize 成功的根 vs 没 canonicalize 的父目录" 会因前缀不同而永远比不相等,
    // 把合法路径误判成越界 (v5.8.8 单测当场抓到过这个坑)。
    let parent = abs.parent().unwrap_or_else(|| std::path::Path::new("."));
    let n_parent = crate::screenshot::norm_for_compare(parent);
    let root = crate::screenshot::exe_dir();
    let n_root = crate::screenshot::norm_for_compare(&root);
    if !n_parent.starts_with(&n_root) {
        return Err("路径必须位于程序目录内".into());
    }
    Ok(abs)
}

/// v5.6.1 P0-1 同类扫描修复: 直发命令末闸 — 前端 invoke 的图片/文件发送必须过
/// 9/4 老板铁律的发送库末闸 (与 watcher 步骤9.5 同一闸刀): 只放行 data/media_send/
/// 在册素材, 学习库/任意路径一律拒绝 (此前两个直发命令零校验, 绕过末闸直插当前聊天)。
/// 接受绝对路径 (必须在数据目录内) 或相对路径 (data/ 起步); 返回归一化后的绝对路径。
fn gate_sendable_path(path: &str) -> Result<std::path::PathBuf, String> {
    let p = std::path::Path::new(path);
    let rel = if p.is_absolute() {
        let data_dir = crate::screenshot::data_path("");
        let rel = p
            .strip_prefix(&data_dir)
            .map_err(|_| format!("路径不在数据目录内, 拒绝发送: {}", path))?;
        rel.to_string_lossy().to_string()
    } else {
        path.trim_start_matches("./").to_string()
    };
    if rel.contains("..") {
        return Err(format!("路径含 '..' (防穿越), 拒绝发送: {}", path));
    }
    if !crate::media::is_sendable_ref(&rel) {
        return Err(format!(
            "素材不在发送库在册清单, 拒绝发送 (9/4 末闸铁律): {}",
            path
        ));
    }
    Ok(crate::screenshot::data_path(&rel))
}

/// 9/22 安全审计【中】`ocr_init` 的 models_dir 参数收口。
/// 原实现把 invoke 给的任意目录直接交给 ocr::ocr_init 去加载外部 onnx —— 现套
/// guard_local_path: 只允许程序目录 (安装目录 / data) 内的模型子目录, 拒 `..` 与
/// 盘符越界的绝对路径。内部启动路径固定传 `data_path("models")` (boot 初始化线程), 不受影响。
fn guard_ocr_models_dir(models_dir: &str) -> Result<std::path::PathBuf, String> {
    guard_local_path(models_dir)
}

/// 9/22 安全审计【高】`voice_import_file` 的 path 收口 (只读, 但仍是任意文件读原语)。
/// 原注释 (见 voice_import_file) 以"路径来自系统文件选择框、只读"为由不套闸 —— 审计拍板改为
/// 收口: 复用 guard_local_path (程序目录内, 拒 `..`/盘符越界, 父目录 canonicalize 参与比对),
/// 再要求父目录落在 data\voice\ 语音目录内。客户录音需先放进软件 data\voice\ 再导入。
fn guard_voice_import_path(path: &str) -> Result<std::path::PathBuf, String> {
    const HINT: &str = "出于安全考虑, 只能导入软件目录 data\\voice 文件夹内的录音 (请先把录音放进来再导入)";
    let abs = guard_local_path(path).map_err(|_| HINT.to_string())?;
    let voice_root = crate::voice::voice_dir();
    let n_root = crate::screenshot::norm_for_compare(&voice_root);
    let n_parent =
        crate::screenshot::norm_for_compare(abs.parent().unwrap_or_else(|| std::path::Path::new(".")));
    if !n_parent.starts_with(&n_root) {
        return Err(HINT.into());
    }
    Ok(abs)
}

/// 9/22 安全审计【高】`media_upload` 的 src_path 收口。
/// 原实现零校验直读: webview 侧失陷即可把本机任意文件指进来, 经"资料学习"抽文本送 LLM /
/// 落发送库 → 本机任意文件外传。三重闸:
///   ① 复用 guard_local_path: 目录前缀必须在程序目录内 (拒 `..`、拒盘符越界绝对路径,
///      父目录 canonicalize 参与比对 → 目录级符号链接逃逸同样被拦);
///   ② 扩展名白名单 = media.rs 双库支持面并集 (图片/文档/视频);
///   ③ 显式拒绝符号链接 (文件本体是链接、目标在目录外时 ① 看不出来)。
/// v5.9.38 (客户实报 9/27 "Excel 无法上传"): 9/22 收口把"webview 乱指路径"和"用户从
///   系统文件选择框亲手挑的文件"一刀切了 —— 对话框返回的天然是桌面/下载等任意路径,
///   全被 ① 拒掉 (xlsx 明明在白名单里, 客户报"无法上传")。拆开威胁模型:
///   **from_dialog=true** (前端 tauri dialog open() 的返回值, 用户亲手挑 = 用户已授权)
///   → 保留 ②扩展名白名单 + ③拒符号链接 + 仍拒 `..`, 但允许程序目录外的绝对路径;
///   **from_dialog=false** (字符串拼接路径, 失陷 webview 可伪造) → 三重闸原样, 一字不松。
///   两种来源都**不**自动复制文件, 后续仍走 media.rs 的落库/限额闸。
fn guard_media_upload_path(src_path: &str, from_dialog: bool) -> Result<std::path::PathBuf, String> {
    if !from_dialog {
        let abs = guard_local_path(src_path).map_err(|_| {
            "出于安全考虑, 只能上传软件安装目录内 (data 文件夹) 的文件, 请先把文件放进来再上传".to_string()
        })?;
        return guard_media_upload_ext_and_link(&abs);
    }
    // 对话框来源: 用户在系统选择框亲手挑的文件。
    //   仍拒 `..` (防前端把对话框结果和拼接路径混着传) 与符号链接; 目录不再限制。
    if src_path.contains("..") {
        return Err("路径不允许包含 '..'".into());
    }
    let abs = std::path::PathBuf::from(src_path);
    guard_media_upload_ext_and_link(&abs)
}

/// ②+③: 扩展名白名单 + 拒符号链接 (两种来源共用)
fn guard_media_upload_ext_and_link(abs: &std::path::Path) -> Result<std::path::PathBuf, String> {
    // 与 media.rs media_upload / media_upload_send 的支持面保持一致
    // (视频只走发送库, 学习库侧由 media.rs 再拒一次, 这里按外发面收口不细分 purpose)。
    const OK_EXTS: [&str; 16] = [
        "png", "jpg", "jpeg", "bmp", "webp", "gif", "txt", "md", "pdf", "docx", "xlsx", "pptx",
        "mp4", "mov", "avi", "mkv",
    ];
    let ext = abs
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !OK_EXTS.contains(&ext.as_str()) {
        let shown = if ext.is_empty() { "(无扩展名)".to_string() } else { format!(".{}", ext) };
        return Err(format!("不支持的文件类型: {}", shown));
    }
    if let Ok(md) = std::fs::symlink_metadata(abs) {
        if md.file_type().is_symlink() {
            return Err("这个文件是快捷方式/链接, 请直接选择原文件".into());
        }
    }
    Ok(abs.to_path_buf())
}

/// 9/22 安全审计【中】更新器防降级闸补"下载前重拉"复检。
/// guarded 只核了**前端传入**的 candidate, inner 里重拉到的 fresh 版本直接进 download_and_verify
/// —— 服务端回滚 / 两次请求间内容变化时, 本地新版会被覆盖回旧版。拿到 fresh 后必须再过一次
/// 同口径方向闸。文案与 guarded 的既有方向闸逐字一致 (对外可懂、无内部术语)。
fn ensure_fresher_than_local(remote_version: &str, local_version: &str) -> Result<(), String> {
    if crate::updater::is_newer(remote_version, local_version) {
        Ok(())
    } else {
        Err(format!(
            "云端版本 v{} 不比当前 v{} 新, 已阻止更新 (防降级安装; 确需重装请到官网手动下载)",
            remote_version, local_version
        ))
    }
}

#[tauri::command(async)] // v5.9.17: 拟人发送序列含多处 sleep (生产链本就在 worker 线程跑同款, COM 各调用自初始化)
fn send_image(path: String, target: Option<String>) -> Result<String, String> {
    let target = parse_optional_target(target)?;
    ensure_wecom_allowed(target)?;
    let abs = gate_sendable_path(&path)?;
    // 12-04 盘查 P0-1 修复 (老板令): 素材发送必须与回复轮串行 — 旧版不拿 PROCESS_LOCK
    //   直接抢剪贴板+前台, 与另一条线在跑的轮次并发时 EXPECTED_HWND 单槽被互相覆盖 →
    //   给企微客户的图打进个微窗口 (错窗事故); 剪贴板被覆盖 → 图片变文字。
    //   守卫同时钉线归属, 链内 round_target() 全链读对。
    let _desk = crate::main_loop::DesktopRoundGuard::acquire(target, 180_000)
        .ok_or("上一条消息处理未结束, 请稍后再发")?;
    let hwnd = crate::watcher::find_target_main_window(target)
        .ok_or_else(|| format!("找不到{}主窗口", target.display_name()))?;
    crate::input::send_image(&abs.to_string_lossy(), hwnd)?;
    Ok(format!("image sent: {}", path))
}

#[tauri::command(async)]
fn send_file(paths: Vec<String>, target: Option<String>) -> Result<String, String> {
    let target = parse_optional_target(target)?;
    ensure_wecom_allowed(target)?;
    // 先全量过闸, 再统一发送 (部分过闸部分拒绝 = 半途发送, 不允许)
    let mut abs_all: Vec<String> = Vec::with_capacity(paths.len());
    for p in &paths {
        let abs = gate_sendable_path(p)?;
        abs_all.push(abs.to_string_lossy().to_string());
    }
    let p: Vec<&str> = abs_all.iter().map(|s| s.as_str()).collect();
    // 12-04 盘查 P0-1 修复: 同 send_image — 文件发送与回复轮串行 + 钉线归属。
    let _desk = crate::main_loop::DesktopRoundGuard::acquire(target, 180_000)
        .ok_or("上一条消息处理未结束, 请稍后再发")?;
    let hwnd = crate::watcher::find_target_main_window(target)
        .ok_or_else(|| format!("找不到{}主窗口", target.display_name()))?;
    crate::input::send_file(&p, hwnd)?;
    Ok(format!("{} file(s) sent", p.len()))
}

#[tauri::command]
fn wl_load(path: String) -> Result<String, String> {
    let safe = guard_local_path(&path)?;
    whitelist::wl_load(safe.to_string_lossy().as_ref())?;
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
// 12-01 双端: scope 可选 "shared"(通用, 默认) / "weixin"(仅个微) / "wecom"(仅企微)
// v5.9.92 (老板 12-10 拍板): 激活了行业套包时默认存入该套包的业务知识库
//   (A 套包 = A 人设 + A 业务知识库); 未激活 = 旧行为存通用库, 零回归
/// 向量 upsert 走后台线程 (embed 是 3s 超时的网络调用 — 同步 command 里跑会占主线程
///   冻结 UI, v5.9.88 蒸馏假死同型坑; 失败静默, 启动 backfill 兜底)
fn spawn_biz_embed(key: String, q: String, a: String) {
    std::thread::Builder::new()
        .name("biz-kb-embed".into())
        .spawn(move || {
            kb_embedding::upsert(&key, &q, &a);
        })
        .ok();
}

#[tauri::command]
fn kb_manual_add(q: String, a: String, scope: Option<String>) -> Result<kb::KbEntry, String> {
    if let Some(ind) = kb_pack::active_industry() {
        let (entry, key) = kb::business_add(ind, q, a, scope)?;
        spawn_biz_embed(key, entry.q.clone(), entry.a.clone());
        return Ok(entry);
    }
    kb::kb_general_add_scoped(q, a, scope)
}

// v5.9.92: 行业套包挂载业务知识库 (老板 12-10 拍板: 每个行业套包挂一个独立业务知识库)
// 前端契约: list(industry)→KbEntry[]; add(industry,q,a,scope)→KbEntry; update/remove→usize;
//   import(industry,json)→usize; export(industry)→String
#[tauri::command]
fn kb_business_list(industry: String) -> Vec<kb::KbEntry> {
    kb::business_list(&industry)
}

#[tauri::command]
fn kb_business_add(industry: String, q: String, a: String, scope: Option<String>) -> Result<kb::KbEntry, String> {
    let (entry, key) = kb::business_add(industry, q, a, scope)?;
    spawn_biz_embed(key, entry.q.clone(), entry.a.clone());
    Ok(entry)
}

#[tauri::command]
fn kb_business_update(industry: String, q: String, a: String) -> Result<usize, String> {
    let n = kb::business_update(&industry, &q, &a)?;
    if n > 0 {
        // 答案变了 → 向量后台刷 (upsert 文本没变自跳过, 失败静默 backfill 兜底)
        if let Some(e) = kb::business_list(&industry).into_iter().find(|e| e.q == q) {
            spawn_biz_embed(e.source_ref.clone(), e.q.clone(), e.a.clone());
        }
    }
    Ok(n)
}

#[tauri::command]
fn kb_business_remove(industry: String, q: String) -> Result<usize, String> {
    let (n, key) = kb::business_remove(&industry, &q)?;
    if !key.is_empty() {
        kb_embedding::remove(&key);
    }
    Ok(n)
}

/// 从 JSON 文件导入 (替换该套包业务库)。路径来自 dialog open (from_dialog 守卫同 csv 先例)
#[tauri::command]
fn kb_business_import_file(industry: String, path: String, from_dialog: bool) -> Result<usize, String> {
    let abs = guard_kb_json_path(&path, from_dialog)?;
    let json = std::fs::read_to_string(&abs)
        .map_err(|e| format!("读文件失败: {}", e))?;
    let (n, _keys) = kb::business_import(&industry, &json)?;
    // 激活中的套包: 内存已刷新, 向量逐条后台补 (整库替换场景, 启动 backfill 兜底)
    let entries = kb::business_list(&industry);
    std::thread::Builder::new()
        .name("biz-kb-embed-import".into())
        .spawn(move || {
            for e in &entries {
                kb_embedding::upsert(&e.source_ref, &e.q, &e.a);
            }
        })
        .ok();
    crate::runtime_log::info(&format!("[pack] 业务KB导入: {} ← {} 条 (path 不回显)", industry, n));
    Ok(n)
}

/// 导出到指定路径 (dialog save 选中), 原子写
#[tauri::command]
fn kb_business_export_to(industry: String, path: String, from_dialog: bool) -> Result<(), String> {
    let abs = guard_kb_json_path(&path, from_dialog)?;
    let json = kb::business_export(&industry)?;
    crate::atomic_write::write_atomic(&abs, json.as_bytes())
        .map_err(|e| format!("写文件失败: {}", e))
}

#[tauri::command]
fn kb_manual_remove(q: String) -> Result<usize, String> {
    kb::kb_general_remove(&q)
}

/// v5.9.6 (老板 9/17 "知识库条目不能编辑"): 改一条**手写**条目的答案
#[tauri::command]
fn kb_manual_update(q: String, a: String) -> Result<usize, String> {
    kb::kb_general_update(&q, &a)
}

/// v5.9.6: 删一条**学到**的条目 (按 q + source_ref 精确定位, 防误删同名知识)。
///   命名说明: 既有的 `kb_auto_remove(source_ref)` 是"按来源整批删"(删资料时用),
///   这里是"按条目精删" —— 语义不同故各自独立, 不改老命令的行为。
#[tauri::command]
fn kb_auto_entry_remove(q: String, source_ref: String) -> Result<usize, String> {
    kb::kb_auto_remove_entry(&q, &source_ref)
}

/// v5.9.6: 改一条**学到**的条目答案
#[tauri::command]
fn kb_auto_entry_update(q: String, source_ref: String, a: String) -> Result<usize, String> {
    kb::kb_auto_update(&q, &source_ref, &a)
}

// A13(老板 9/2 拍板 A): 行业 KB 套包命令 (前端契约: apply→number, unload→null, list→PackMeta[], active→string|null)
// v5.8.4: 改 async — 这条要读写套包/persona 多个 JSON 文件, 不能占界面线程
#[tauri::command(async)]
fn kb_pack_apply(industry: String) -> Result<usize, String> { kb_pack::apply(industry) }

// v5.8.4: 改 async — 写盘
#[tauri::command(async)]
fn kb_pack_unload() -> Result<(), String> { kb_pack::unload() }

#[tauri::command]
fn kb_pack_list_available() -> Vec<kb_pack::PackMeta> { kb_pack::list_available() }

#[tauri::command]
fn kb_pack_active() -> Option<String> { kb_pack::active_industry() }

// A13-2(老板 9/3 拍板): 成长闭环命令 (前端契约: list→Suggestion[], adopt(id)→number(auto总数), ignore(id)→null)
#[tauri::command]
fn kb_suggest_list() -> Vec<kb_suggest::Suggestion> { kb_suggest::list() }

#[tauri::command]
fn kb_suggest_adopt(id: i64) -> Result<usize, String> { kb_suggest::adopt(id) }

#[tauri::command]
fn kb_suggest_ignore(id: i64) -> Result<(), String> { kb_suggest::ignore(id) }

// A29(老板 9/3 拍板 D4/D11/D12): 上传→原子事实卡→数字回比→核对向导→kb_auto 管线命令
// 前端契约: pending_list→FactCard[], pending_count→number,
//   fact_confirm(id)→KbEntry (数字存疑卡 reject), fact_edit(id, topic/attr/value 可选)→FactCard,
//   fact_discard(id)→null, fact_discard_doc(source_ref)→number
#[tauri::command]
fn fact_pending_list() -> Vec<fact_card::FactCard> { fact_card::pending_list() }

#[tauri::command]
fn fact_pending_count() -> usize { fact_card::pending_count() }

#[tauri::command]
fn fact_confirm(id: String) -> Result<kb::KbEntry, String> { fact_card::confirm_card(&id) }

#[tauri::command]
fn fact_edit(id: String, topic: Option<String>, attr: Option<String>, value: Option<String>) -> Result<fact_card::FactCard, String> {
    fact_card::edit_card(&id, topic, attr, value)
}

#[tauri::command]
fn fact_discard(id: String) -> Result<(), String> { fact_card::discard_card(&id) }

#[tauri::command]
fn fact_discard_doc(source_ref: String) -> Result<usize, String> { fact_card::discard_doc(&source_ref) }

// ══ 聊天 CSV 导入蒸馏 (老板 12-05 拍板两段式: 独立导出 exe 只出原始 CSV,
//    本客户端蒸馏成问答对 → 现成核对向导入库; 计费 500 字=1 条, 全失败退还) ══

/// v5.9.92 业务 KB JSON 路径守卫: 只收 .json + 拒 `..` + 拒符号链接 (仿 guard_chat_csv_path)
fn guard_kb_json_path(src_path: &str, from_dialog: bool) -> Result<std::path::PathBuf, String> {
    if !from_dialog {
        let abs = guard_local_path(src_path).map_err(|_| {
            "出于安全考虑, 只能导入/导出软件安装目录内 (data 文件夹) 的知识库文件, 请先把文件放进来".to_string()
        })?;
        return guard_kb_json_ext_and_link(&abs);
    }
    // 对话框来源: 用户在系统选择框亲手挑的文件。仍拒 `..` 与符号链接。
    if src_path.contains("..") {
        return Err("路径不允许包含 '..'".into());
    }
    let abs = std::path::PathBuf::from(src_path);
    guard_kb_json_ext_and_link(&abs)
}

fn guard_kb_json_ext_and_link(abs: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let ext = abs
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext != "json" {
        let shown = if ext.is_empty() { "(无扩展名)".to_string() } else { format!(".{ext}") };
        return Err(format!("只支持导入 JSON 知识库文件, 当前是 {}", shown));
    }
    if let Ok(md) = std::fs::symlink_metadata(abs) {
        if md.file_type().is_symlink() {
            return Err("这个文件是快捷方式/链接, 请直接选择原文件".into());
        }
    }
    Ok(abs.to_path_buf())
}

/// csv 路径守卫: 扩展名白名单只有 csv + 拒 `..` + 拒符号链接 (仿 guard_media_upload_path)
fn guard_chat_csv_path(src_path: &str, from_dialog: bool) -> Result<std::path::PathBuf, String> {
    if !from_dialog {
        let abs = guard_local_path(src_path).map_err(|_| {
            "出于安全考虑, 只能导入软件安装目录内 (data 文件夹) 的 CSV, 请先把文件放进来再导入".to_string()
        })?;
        return guard_chat_csv_ext_and_link(&abs);
    }
    // 对话框来源: 用户在系统选择框亲手挑的文件。仍拒 `..` 与符号链接。
    if src_path.contains("..") {
        return Err("路径不允许包含 '..'".into());
    }
    let abs = std::path::PathBuf::from(src_path);
    guard_chat_csv_ext_and_link(&abs)
}

fn guard_chat_csv_ext_and_link(abs: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let ext = abs
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext != "csv" {
        let shown = if ext.is_empty() { "(无扩展名)".to_string() } else { format!(".{ext}") };
        return Err(format!("只支持导入 CSV 聊天导出文件, 当前是 {}", shown));
    }
    if let Ok(md) = std::fs::symlink_metadata(abs) {
        if md.file_type().is_symlink() {
            return Err("这个文件是快捷方式/链接, 请直接选择原文件".into());
        }
    }
    Ok(abs.to_path_buf())
}

fn read_chat_csv_text(abs: &std::path::Path) -> Result<String, String> {
    std::fs::read_to_string(abs)
        .map_err(|e| format!("读 CSV 失败: {} (请确认文件存在且为 UTF-8 编码的导出文件)", e))
}

/// 前端契约: chat_csv_scan(srcPath, selfNames, fromDialog) → SessionStat[]
///   只解析统计 (会话名/条数/字数/问答对上限), 不落库不蒸馏不扣费。
#[tauri::command]
fn chat_csv_scan(
    src_path: String,
    self_names: Vec<String>,
    from_dialog: Option<bool>,
) -> Result<Vec<chat_csv::SessionStat>, String> {
    let abs = guard_chat_csv_path(&src_path, from_dialog.unwrap_or(false))?;
    let text = read_chat_csv_text(&abs)?;
    let outcome = chat_csv::parse_chat_csv(&text, &self_names)?;
    if !outcome.bad_rows.is_empty() {
        crate::runtime_log::warn(&format!(
            "[chat_csv] {} 行格式异常已跳过 (只记行数, 不落内容)",
            outcome.bad_rows.len()
        ));
    }
    let stats: Vec<chat_csv::SessionStat> =
        outcome.sessions.iter().map(chat_csv::session_stat).collect();
    crate::runtime_log::info(&format!(
        "[chat_csv] 扫描 OK: {} 个会话, 异常行 {}",
        stats.len(),
        outcome.bad_rows.len()
    ));
    Ok(stats)
}

/// 前端契约: chat_csv_distill(srcPath, selfNames, selectedSessions, fromDialog) → DistillOutcome
///   选中会话 → LLM 蒸馏问答对 → 待核对卡进向导 (kb_pending.json); 重新导入同文件 = 替换旧候选。
/// 12-07 假死修复 (老板现场反馈「蒸馏84会话时窗口未响应」): 原为同步 fn, Tauri 把同步命令
///   跑在主线程 → 逐块 LLM 串行期间 Win32 消息泵停摆, Windows 标「未响应」(逻辑其实活着)。
///   改 async + spawn_blocking 挪到阻塞线程池, 每块 emit "qa-distill-progress" {done,total,failed,staged}
///   给前端画进度条 (同 updater-progress 先例); 数据与计费语义零改动。
#[tauri::command]
async fn chat_csv_distill(
    app: tauri::AppHandle,
    src_path: String,
    self_names: Vec<String>,
    selected_sessions: Vec<String>,
    from_dialog: Option<bool>,
) -> Result<qa_distill::DistillOutcome, String> {
    use tauri::Emitter;
    let abs = guard_chat_csv_path(&src_path, from_dialog.unwrap_or(false))?;
    let text = read_chat_csv_text(&abs)?;
    let outcome = chat_csv::parse_chat_csv(&text, &self_names)?;
    let stem = abs
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "chat".into());
    tauri::async_runtime::spawn_blocking(move || {
        let on_progress = |p: qa_distill::DistillProgress| {
            let _ = app.emit("qa-distill-progress", &p);
        };
        qa_distill::run_distill(&outcome.sessions, &selected_sessions, &stem, &on_progress)
    })
    .await
    .map_err(|e| format!("蒸馏线程异常: {e}"))?
}

// A30-D12(老板 9/3 拍板): 语义缓存 UI 命令 — 概况/清空 (商家改价保底)
#[tauri::command]
fn cache_stats() -> semantic_cache::CacheStats { semantic_cache::stats() }

#[tauri::command]
fn cache_clear() -> usize { semantic_cache::clear_all() }

/// 9/20 老板拍板(排障地基): 最近处理记录 —— "这条消息为什么没回"在库里能查。
///   数据源 history.db 的 msg_trace 表 (每轮 process_once 结束都写一行, 成功也写)。
///   只读, 无副作用; 前端「最近处理记录」直接展示。
#[tauri::command]
async fn trace_recent(limit: Option<usize>) -> Result<Vec<crate::history_store::MsgTrace>, String> {
    let n = limit.unwrap_or(50).min(300);
    crate::history_store::HISTORY.trace_recent(n)
}

// ══ 11/29 (老板令·极简版): 消息处理记录一条列表 = 过程结果 + AI 回答(可改/可存知识库) ══
#[tauri::command]
fn feed_log(limit: Option<usize>) -> Result<Vec<crate::history_store::FeedEntry>, String> {
    let n = limit.unwrap_or(200).min(2000);
    crate::history_store::HISTORY.feed_entries(n)
}

/// 人工优化某条 AI 回答 (只改留档, 不改已发出的消息; 想影响以后就再存知识库)
#[tauri::command]
fn feed_update_reply(id: i64, reply: String) -> Result<usize, String> {
    crate::history_store::HISTORY.update_reply(id, &reply)
}

/// 把一张看板卡的问答存进手写知识库 (同题覆盖; 存完后续回复立即参考)
#[tauri::command]
fn feed_save_kb(q: String, a: String) -> Result<kb::KbEntry, String> {
    kb::kb_general_add(q, a)
}

/// 11/29 (老板令): 一键汇总当天"待确认"回答 (置信度低) → 可入库的知识条目建议。
///   线程里调 LLM (秒级阻塞不能占主线程), 结果经 "feed-summary" 事件回前端;
///   只给建议, **绝不自动写知识库** —— 老板逐条改完点「保存并存入知识库」才落库。
///   事件 payload: {ok:true, text, count} 或 {ok:false, error}。
#[tauri::command]
fn feed_summary(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let payload = match crate::feed_summary::summarize_today() {
            Ok((text, count)) => serde_json::json!({ "ok": true, "text": text, "count": count }),
            Err(e) => {
                crate::runtime_log::warn(&format!("[feed] 一键汇总失败: {}", e));
                serde_json::json!({ "ok": false, "error": e })
            }
        };
        let _ = app.emit("feed-summary", payload);
    });
}

// A16(老板 9/3 拍板): 套包条目编辑命令 (前端契约: entries(industry)→KbEntry[], entry_edit/add→1, entry_delete→删除数)
// 写回 industry_x.json: 原子写 + .kwbak 备份 + 回读校验; 激活中的包同步刷新内存立即生效
#[tauri::command]
fn kb_pack_entries(industry: String) -> Result<Vec<kb::KbEntry>, String> {
    kb_pack::entry_list(industry)
}

#[tauri::command]
fn kb_pack_entry_edit(industry: String, q: String, new_a: String, new_keywords: Vec<String>) -> Result<usize, String> {
    kb_pack::entry_edit(industry, q, new_a, new_keywords)
}

#[tauri::command]
fn kb_pack_entry_add(industry: String, q: String, a: String, keywords: Vec<String>, category: Option<String>) -> Result<usize, String> {
    kb_pack::entry_add(industry, q, a, keywords, category)
}

#[tauri::command]
fn kb_pack_entry_delete(industry: String, q: String) -> Result<usize, String> {
    kb_pack::entry_delete(industry, q)
}

// A19(老板 9/3 拍板 方案卡模型): 人设是方案的属性 — 换风格/恢复默认/通用方案人设/状态查询
// v5.8.4: 三条人设命令全改 async — 都写 persona.json/pack_state.json, 不再占界面线程
#[tauri::command(async)]
fn kb_pack_set_persona(industry: String, preset_id: String) -> Result<(), String> {
    kb_pack::set_persona(industry, preset_id)
}

#[tauri::command(async)]
fn kb_pack_reset_persona(industry: String) -> Result<(), String> {
    kb_pack::reset_persona(industry)
}

#[tauri::command(async)]
fn kb_pack_set_generic_persona(preset_id: String) -> Result<(), String> {
    kb_pack::set_generic_persona(preset_id)
}

#[tauri::command]
fn kb_pack_state_info() -> kb_pack::PackStateInfo {
    kb_pack::state_info()
}

// A24(老板 9/3): 一键收集运行日志供反馈 — runtime.log + 最新调试截图 归集到 report 目录
// v5.9.16: 拷 10 张大调试截图 = 秒级磁盘 IO, offload 出主线程 (9/20 冻死复盘全面扫查)。
#[tauri::command]
async fn report_pack() -> Result<std::collections::HashMap<String, String>, String> {
    tauri::async_runtime::spawn_blocking(report_pack_impl)
        .await
        .map_err(|e| format!("join: {e}"))?
}

fn report_pack_impl() -> Result<std::collections::HashMap<String, String>, String> {
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let dir = crate::screenshot::data_path("report").join(format!("report_{}", ts));
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建反馈目录失败: {}", e))?;
    let mut files = 0usize;
    let log = crate::screenshot::data_path("runtime.log");
    if log.is_file() {
        std::fs::copy(&log, dir.join("runtime.log")).map_err(|e| format!("复制日志失败: {}", e))?;
        files += 1;
    }
    // 9/28 审计 P1-3: 反馈包**不再收集调试截图**。旧版拷最新 10 张 debug*.png
    //   (unread_jumper 全屏/角标裁剪、taskbar_actuator 整条任务栏 4 倍放大) —— 那些是
    //   客户微信窗口的完整像素, 含其他会话与联系人列表, 客户主动外发即把第三方会话
    //   连带泄露 (个保法意义的对外提供)。日志已足够排障 (含失败原因/时间线), 截图留本机。
    let info = format!(
        "微客AI助手 问题反馈包\n时间: {}\n版本: {}\n收集文件数: {}\n说明: 由用户在设置页主动触发收集",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        env!("CARGO_PKG_VERSION"),
        files
    );
    let _ = std::fs::write(dir.join("信息.txt"), info);
    let mut out = std::collections::HashMap::new();
    out.insert("dir".to_string(), dir.to_string_lossy().to_string());
    out.insert("files".to_string(), files.to_string());
    crate::runtime_log::info(&format!("[report] 用户收集反馈包: {} 个文件", files));
    Ok(out)
}

// A24: 用资源管理器打开反馈文件夹 (用户把文件拖进邮件)
#[tauri::command]
fn open_report_dir(dir: String) -> Result<(), String> {
    let expected = crate::screenshot::data_path("report");
    if !dir.starts_with(expected.to_string_lossy().as_ref()) {
        return Err("仅允许打开反馈目录".into());
    }
    if !std::path::Path::new(&dir).is_dir() {
        return Err("目录不存在".into());
    }
    std::process::Command::new("explorer")
        .arg(&dir)
        .spawn()
        .map_err(|e| format!("打开目录失败: {}", e))?;
    Ok(())
}

// A24: 打开系统邮件客户端, 预填收件人(技术支持邮箱)与主题
#[allow(deprecated)] // shell.open 仍用 v2 API: opener 插件未引入, 行为无回归风险 (只开 mailto/https 白名单 URL)
#[tauri::command]
fn open_feedback_mailto(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_shell::ShellExt;
    fn uri_encode(s: &str) -> String {
        let mut out = String::new();
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
                _ => out.push_str(&format!("%{:02X}", b)),
            }
        }
        out
    }
    let ver = env!("CARGO_PKG_VERSION");
    let url = format!(
        "mailto:22109906@qq.com?subject={}&body={}",
        uri_encode(&format!("微客AI助手 v{} 问题反馈", ver)),
        uri_encode("您好, 我在使用中遇到问题:\n\n(请在这里描述问题现象)\n\n日志反馈包位置见软件提示, 请把其中的文件添加为附件。"),
    );
    app.shell().open(url, None::<tauri_plugin_shell::open::Program>).map_err(|e| format!("打开邮件客户端失败: {}", e))
}

/// v5.8.16 (老板 9/14 客户反馈"下载很慢一直下载中"): 用系统默认浏览器打开升级包直链。
///   客户端内下载慢/被代理拦时, 给客户一条"复制到浏览器/下载工具"的兜底通道。
///   安全: URL 先过版本源白名单 (https + dingdang.asia / shaicheck.asia) ——
///   这条命令不能变成"打开任意网址"的跳板 (前端传参也算不可信输入)。
#[allow(deprecated)] // shell.open 仍用 v2 API: opener 插件未引入, 行为无回归风险 (只开 mailto/https 白名单 URL)
#[tauri::command]
fn open_update_download_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_shell::ShellExt;
    crate::updater::validate_download_url(&url)?;
    app.shell()
        .open(url, None::<tauri_plugin_shell::open::Program>)
        .map_err(|e| format!("打开浏览器失败: {}", e))
}

/// v5.9.11 (客户实报"语音开关灰着点不动, 找不到虚拟声卡怎么装"):
///   打开 VB-Cable 官方下载页。**不接受前端传 URL** —— 地址硬编码在这条命令里,
///   前端无参调用即可 (对比 open_update_download_url 收 URL 参数+白名单校验:
///   这里连参数都不收, 从根上杜绝"变成打开任意网址的跳板")。
#[allow(deprecated)] // 与 open_update_download_url 同款: shell.open v2 API, 行为无回归风险
#[tauri::command]
fn open_vbcable_download(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_shell::ShellExt;
    app.shell()
        .open(
            "https://vb-audio.com/Cable/",
            None::<tauri_plugin_shell::open::Program>,
        )
        .map_err(|e| format!("打开浏览器失败: {}", e))
}

// v5.8.4: 改 async — 走线程池, 不再占界面线程 (这条含读盘兜底)
// P1-7 (12-04 双线拆档): target 可选 ("weixin" 默认 / "wecom") — 旧调用点零改动,
//   前端名单页加线切换后按线读写各自文件 (whitelist.json / whitelist_wecom.json)。
#[tauri::command(async)]
fn wl_get(target: Option<String>) -> Vec<String> {
    let t = target
        .as_deref()
        .and_then(|s| s.parse::<crate::target::Target>().ok())
        .unwrap_or(crate::target::Target::Weixin);
    // v5.2.1 兜底: 拿到空时自动从对应线文件加载 (防 setup 线程时序竞争)
    let cur = whitelist::get_whitelist_for(t);
    if cur.is_empty() {
        let p = wl_path_for(t);
        if let Err(e) = whitelist::wl_load_for(t, p.to_string_lossy().as_ref()) {
            eprintln!("[wl_get] 兜底加载失败: {}", e);
        }
        return whitelist::get_whitelist_for(t);
    }
    cur
}

/// P1-7: 按线名单文件路径 (个微沿用既有文件名, 零迁移)
fn wl_path_for(t: crate::target::Target) -> std::path::PathBuf {
    match t {
        crate::target::Target::Weixin => screenshot::data_path("whitelist.json"),
        crate::target::Target::WeCom => screenshot::data_path("whitelist_wecom.json"),
    }
}

fn bl_path_for(t: crate::target::Target) -> std::path::PathBuf {
    match t {
        crate::target::Target::Weixin => screenshot::data_path("blacklist.json"),
        crate::target::Target::WeCom => screenshot::data_path("blacklist_wecom.json"),
    }
}

// v5.8.4 (老板 9/12 报"改人设/白名单时软件卡死"): 这条命令改 async。
//   根因: 默认 #[tauri::command] 走 Tauri 的 body_blocking, 在 IPC 回调里**同线程直接调用**
//   → 占住界面线程 (窗口停止泵消息 = 白屏卡死)。这条命令要写盘, 必须挪出界面线程。
#[tauri::command(async)]
fn wl_save(list: Vec<String>, target: Option<String>) -> Result<String, String> {
    let t = target
        .as_deref()
        .and_then(|s| s.parse::<crate::target::Target>().ok())
        .unwrap_or(crate::target::Target::Weixin);
    let path = wl_path_for(t);
    let p = path.to_string_lossy().to_string();
    whitelist::wl_save_for(t, p.clone(), list)?;
    // P10 (老板 8/30 15:56 拍板 B): 保存后立刻热重载内存中的白名单
    //   根因: 启动时只 wl_load 一次, 文件改了内存不生效 → 保存后必须重启 bot, 太蠢
    //   v5.8.4 (老板 9/12 "锁的问题一并解决") 改成单一真源 + 代际号:
    //     保存方只做"写盘 + 刷新模块级 WHITELIST"(代际号 +1), **不再碰 PIPELINE 锁**。
    //     回复轮在步骤7 自己检查代际号, 变了才重读 (reply_pipeline::sync_whitelist_if_stale)
    //     → 名单改动下一轮生效, 而"保存设置"与"回复轮次"之间再没有任何锁交叉。
    if let Err(e) = whitelist::wl_load_for(t, &p) {
        crate::runtime_log::warn(&format!("[wl_save] 热重载失败: {}", e));
    } else {
        crate::runtime_log::warn(&format!(
            "[wl_save] {}线白名单已保存并热重载 (代际 {}), 回复轮下一轮自动读到",
            t.key(),
            whitelist::generation_for(t)
        ));
    }
    Ok(p)
}

// = P12-A/B (老板 8/30 18:59 拍板 A+B+C): 业务规则 commands =
//   数据结构对齐前端 App.svelte 里 localStorage 的 rules (keyword + strict_whitelist + time_window)
//   修复: 后端 reply_pipeline 步骤 0.6 直接读 RULES 内存, 命中关键词跳过 LLM 节省 token
// v5.8.4: 改 async — 走线程池 (读盘 + 热重载内存)
// P2-12 (12-04 盘查修复): rules 按线拆档接线 —— rules.rs 早有 RULES_WECOM 双档
//   (pipeline 消费端已按 round_target 读), 但命令层/启动加载从不碰企微档,
//   用户界面配的永远是 rules.json (个微)。target 可选, 缺省个微 = 旧调用零改动。
#[tauri::command(async)]
fn rules_get(target: Option<String>) -> rules::RulesConfig {
    match parse_line_opt(target) {
        Some(crate::target::Target::WeCom) => rules::rules_get_for(crate::target::Target::WeCom),
        _ => rules::rules_get(),
    }
}

/// 命令层可选线参数 ("wecom" 才认, 其余一律个微 — 与旧行为兼容)
fn parse_line_opt(target: Option<String>) -> Option<crate::target::Target> {
    target.as_deref().and_then(|s| s.parse::<crate::target::Target>().ok())
}

fn rules_path_for(t: crate::target::Target) -> std::path::PathBuf {
    match t {
        crate::target::Target::Weixin => screenshot::data_path("rules.json"),
        crate::target::Target::WeCom => screenshot::data_path("rules_wecom.json"),
    }
}

// v5.8.4: 改 async — 走线程池 (写盘 + 热重载内存)
#[tauri::command(async)]
fn rules_save(rules_cfg: rules::RulesConfig, target: Option<String>) -> Result<String, String> {
    let t = parse_line_opt(target).unwrap_or(crate::target::Target::Weixin);
    let path = rules_path_for(t);
    let p = path.to_string_lossy().to_string();
    rules::rules_save_for(t, &p, rules_cfg)?;
    crate::runtime_log::info(&format!("[rules_save] {}线规则已保存到 {} 并热重载到内存", t.key(), p));
    Ok(p)
}

// = v5.9.42 (老板 9/28 拍板): 定时主动发送 commands =
// 全部 async: 保存类要写盘, 试发要走完整发送链 (十几秒) — 一律不得占界面线程 (9/12 卡死教训)
#[tauri::command(async)]
fn sched_list() -> Vec<scheduled::SchedTask> {
    scheduled::list()
}

#[tauri::command(async)]
fn sched_save(task: scheduled::SchedTask) -> Result<scheduled::SchedTask, String> {
    scheduled::save(task)
}

#[tauri::command(async)]
fn sched_delete(id: String) -> Result<bool, String> {
    scheduled::delete(&id).map(|_| true)
}

#[tauri::command(async)]
fn sched_toggle(id: String, enabled: bool) -> Result<scheduled::SchedTask, String> {
    scheduled::toggle(&id, enabled)
}

#[tauri::command(async)]
fn sched_names_get() -> Vec<String> {
    scheduled::names_list()
}

#[tauri::command(async)]
fn sched_names_save(names: Vec<String>) -> Result<bool, String> {
    scheduled::names_save(names).map(|_| true)
}

/// 可选目标候选 = 白名单 ∪ 定时发送名单 ∪ 联系人画像 (去重排序)
#[tauri::command(async)]
fn sched_contacts() -> Vec<String> {
    scheduled::contacts_candidates()
}

/// 试发到「文件传输助手」(老板拍板 ④): 走完整发送链, 可能十几秒, 前端防连点
#[tauri::command(async)]
fn sched_test_send(texts: Vec<String>) -> Result<String, String> {
    scheduled::test_send(texts)
}

/// 定时发送执行流水 (msg_trace 里 outcome 以 scheduled_ 开头的行)
#[tauri::command(async)]
fn sched_runs(limit: usize) -> Vec<history_store::MsgTrace> {
    scheduled::recent_runs(limit)
}

// = v5.3 (老板 8/25 17:45+ 拍板): 黑名单 tauri commands =
#[tauri::command]
fn bl_load(path: String) -> Result<String, String> {
    let safe = guard_local_path(&path)?;
    whitelist::bl_load(safe.to_string_lossy().as_ref())?;
    Ok("blacklist loaded".to_string())
}

#[tauri::command]
fn bl_get(target: Option<String>) -> Vec<String> {
    // P1-7: 按线读 (企微落 blacklist_wecom.json)
    let t = target
        .as_deref()
        .and_then(|s| s.parse::<crate::target::Target>().ok())
        .unwrap_or(crate::target::Target::Weixin);
    // v5.2.1 同 wl_get 兜底逻辑: 拿到空时自动加载
    let cur = whitelist::bl_get_for(t);
    if cur.is_empty() {
        let p = bl_path_for(t);
        if let Err(e) = whitelist::bl_load_for(t, p.to_string_lossy().as_ref()) {
            eprintln!("[bl_get] 兜底加载失败: {}", e);
        }
        return whitelist::bl_get_for(t);
    }
    cur
}

#[tauri::command]
fn bl_save(list: Vec<String>, target: Option<String>) -> Result<String, String> {
    let t = target
        .as_deref()
        .and_then(|s| s.parse::<crate::target::Target>().ok())
        .unwrap_or(crate::target::Target::Weixin);
    let path = bl_path_for(t);
    let p = path.to_string_lossy().to_string();
    whitelist::bl_save_for(t, p.clone(), list)?;
    Ok(p)
}

#[tauri::command]
fn bl_check(chat_title: String) -> bool {
    whitelist::is_in_blacklist(&chat_title)
}

// = 2026-12-04 老板令: 人工接待状态机 tauri commands =
/// 待人工名单 (前端面板; Entry 已 Serialize)
#[tauri::command]
fn manual_pending_list() -> Vec<crate::manual_takeover::PendingEntry> {
    crate::manual_takeover::list()
}

/// 「AI 继续接待」: 移除该联系人待人工状态, 恢复自动回复。
///   2026-12-04 老板令: 可带人工总结 (note) — 写入对话上下文 (bot_reply 通道,
///   recent_bot_replies 会喂进 prompt), AI 接着聊不留空档; 忽略则 note=None。
///   12-04 盘查 P1-8 修复 (老板令): 写库改用**显式 line** (save_for_target) ——
///   旧版调 save() 读全局 round_target(), 而本命令跑在 UI 线程不持 PROCESS_LOCK,
///   无轮次在钉线时恒返回 Weixin → 企微联系人的老板总结被记成 weixin (id=2277 实锤)。
#[tauri::command]
fn manual_pending_resume(line: String, name: String, note: Option<String>) -> bool {
    if let Some(n) = note.as_deref() {
        let t = n.trim();
        if !t.is_empty() {
            let _ = crate::history_store::HISTORY.save_for_target(
                &line,
                &name,
                "（人工接待中，老板亲自回复过）",
                t,
                "manual_resume",
            );
            crate::runtime_log::info(&format!(
                "[manual] 人工总结已入上下文: {}·{} ({}字)",
                line,
                name,
                t.chars().count()
            ));
        }
    }
    let removed = crate::manual_takeover::remove(&line, &name);
    if removed {
        crate::runtime_log::info(&format!("[manual] AI 继续接待: {}·{}", line, name));
    }
    removed
}

/// 恢复对话框参考区: AI 让位期间记录的客户消息 (从新到旧, 最多 8 条, 老板可复制)
///   12-04 盘查 P1-8 修复: 加 line 参数按线过滤 —— 旧版只按 name, 双线同名人的让位
///   消息混进同一个对话框 (老板照着复制 = 直接串线)。
#[tauri::command]
fn manual_hold_msgs(line: String, name: String, limit: Option<usize>) -> Vec<String> {
    crate::history_store::HISTORY
        .load_hold_msgs(&name, &line, limit.unwrap_or(8))
        .unwrap_or_default()
}

/// 语音播报开关 (前端 localStorage 持久化, 此处只回默认值)
#[tauri::command]
fn manual_voice_enabled() -> bool {
    true
}

#[tauri::command]
fn set_my_nickname(nickname: String) -> Result<String, String> {
    whitelist::set_my_nickname(nickname.clone());
    // 持久化到 data/config.json my_nickname 字段
    // 安全审计修复 (9/8): 读失败/解析失败一律中止写入 — 旧实现从 {} 起步整写,
    //   config.json 被占用的瞬间读空 → 12 键配置被清成骨架 → ai.endpoint 丢失 → 登录闪退
    let path = screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config.json: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config.json: {} (拒绝写入防止丢配置)", e))?;
    v["my_nickname"] = serde_json::Value::String(nickname.clone());
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config.json: {}", e))?;
    Ok(nickname)
}

#[tauri::command]
fn get_my_nickname() -> String {
    whitelist::get_my_nickname()
}

// = A27 (老板拍板 D8): 回复节奏挡位 natural/fast = (set_my_nickname 同款 config.json 持久化)
#[tauri::command]
fn set_reply_pace(pace: String) -> Result<String, String> {
    let normalized = crate::reply_pace::set_pace(&pace).to_string();
    // 持久化到 data/config.json reply_pace 字段 (重启后 PACE Lazy 自动恢复)
    // 安全审计修复 (9/8): 读失败/解析失败一律中止写入 (同 set_my_nickname, 防清空配置)
    let path = screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config.json: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config.json: {} (拒绝写入防止丢配置)", e))?;
    v["reply_pace"] = serde_json::Value::String(normalized.clone());
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config.json: {}", e))?;
    Ok(normalized)
}

#[tauri::command]
fn get_reply_pace() -> String {
    crate::reply_pace::get_pace().to_string()
}

// v5.9.84 (老板拍板 3 档模式选择器): 全托管 / 人机协作 / 人工草稿。
//   前端切换 → set_reply_mode 写 config.json (先读改写成功再更新内存态, 防内存与落盘分叉)
//   并同步写入兼容字段 auto_send (Draft=false, 其余=true), 降级回旧版也不丢设置。
#[tauri::command]
fn get_reply_mode() -> String {
    crate::settings::reply_mode().as_str().to_string()
}

#[tauri::command]
fn set_reply_mode(mode: String) -> Result<String, String> {
    let parsed = crate::settings::ReplyMode::from_str(&mode)
        .ok_or_else(|| format!("无效接待模式: {}", mode))?;
    let path = screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config.json: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config.json: {} (拒绝写入防止丢配置)", e))?;
    v["reply_mode"] = serde_json::Value::String(parsed.as_str().to_string());
    v["auto_send"] = serde_json::Value::Bool(parsed != crate::settings::ReplyMode::Draft);
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config.json: {}", e))?;
    crate::settings::set_reply_mode(parsed);
    Ok(parsed.as_str().to_string())
}

// v5.9.25 兼容命令: 保留给内部/脚本调用, 同款先读改写再置内存态
#[tauri::command]
fn get_auto_send() -> bool {
    crate::settings::auto_send()
}

#[tauri::command]
fn set_auto_send(on: bool) -> Result<bool, String> {
    let target = if on {
        crate::settings::ReplyMode::Collab
    } else {
        crate::settings::ReplyMode::Draft
    };
    let path = screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config.json: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config.json: {} (拒绝写入防止丢配置)", e))?;
    v["auto_send"] = serde_json::Value::Bool(on);
    v["reply_mode"] = serde_json::Value::String(target.as_str().to_string());
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config.json: {}", e))?;
    crate::settings::set_auto_send(on);
    Ok(on)
}

// = 12-04 老板拍板「拆条做成开关, 默认关」: 真开关三件套之三 (命令+落盘, 进程态在 settings)。
//   开 = 25~90 字回复拆 2 条气泡连发 (拟人); 关 (默认) = 一问一答单条直发 (最快)。
//   计费不变: 拆条只是显示层, 一次 LLM 调用仍记 1 条 — 老板令 UI 必须注明
//   "回答 1 个问题只扣 1 条" (App.svelte 回复节奏卡)。
#[tauri::command]
fn get_split_bubbles() -> bool {
    crate::settings::split_bubbles()
}

#[tauri::command]
fn set_split_bubbles(on: bool) -> Result<bool, String> {
    crate::settings::set_split_bubbles(on);
    // 持久化到 data/config.json split_bubbles 字段 (读失败/解析失败一律中止写入 — 同 set_auto_send 防清配置)
    let path = screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config.json: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config.json: {} (拒绝写入防止丢配置)", e))?;
    v["split_bubbles"] = serde_json::Value::Bool(on);
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config.json: {}", e))?;
    Ok(on)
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
            // A30-6 计量面板: 成本工程指标
            "cache_hits": s.today.cache_hits,
            "cache_puts": s.today.cache_puts,
            "smalltalk_hits": s.today.smalltalk_hits,
            "llm_calls": s.today.llm_calls,
            "cache_size": crate::semantic_cache::stats().count,
            // A41 (老板 9/5 拍板): 今日累计面板 — 真实 AI 回复 (计费口径) + KB 热力图
            "llm_replies": s.today.llm_replies,
            "kb_hit_map": crate::stats::today_kb_hit_map(),
            // A30-6 完整版: 真 token 累计 (开发侧对账, 不进 UI)
            "llm_prompt_tokens": s.today.llm_prompt_tokens,
            "llm_completion_tokens": s.today.llm_completion_tokens,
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

// v5.8.4: 这两条要发 HTTP, 一律出界面线程 (网络卡住时不能连累窗口)
#[tauri::command(async)]
fn updater_check(url: String) -> Result<serde_json::Value, String> {
    let info = updater::check_update(&url)?;
    Ok(serde_json::to_value(info).map_err(|e| e.to_string())?)
}

// v5.7.0 (老板 9/7 拍板): 默认 URL 自检 (前端不用传 url, 走内置白名单)
#[tauri::command]
fn get_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command(async)]
fn updater_check_default() -> Result<serde_json::Value, String> {
    let info = updater::check_update(&updater::default_version_url())?;
    // 9/21 降级事故: 云源版本 ≤ 本地时也原样返回 (前端只把它当"已是最新"处理,
    //   不再展示「立即更新」; 这里不加 Err 以免设置页显示"检查失败"吓人)
    Ok(serde_json::to_value(info).map_err(|e| e.to_string())?)
}

// v5.7.0: 返回启动自检缓存 (data/pending_update.json), 前端启动后读
#[tauri::command]
fn updater_get_cached_update() -> Option<serde_json::Value> {
    updater::read_cached_update().map(|i| serde_json::to_value(i).unwrap_or(serde_json::Value::Null))
}

// v5.7.0: 用户在设置页点"立即更新"调用 — 下载 + SHA256 校验 + 静默 NSIS 装
//   装完 NSIS 会拉起新 exe --update, 当前进程返回 ok 前台弹"即将重启升级"
//
// v5.8.4 (老板 9/12 "软件更新,软件卡死了"): 这条命令改 async。
//   它是整个应用里最长的同步操作 (拉 version.json + 下载 35MB + 解压 + 等 NSIS 装完),
//   默认命令走 body_blocking = 在界面线程上直接跑 → 下载多久窗口就卡多久。
//   实证 9/12 22:00: 界面 10+ 分钟无响应, 而 %TEMP%\WeikeAI-update-5.8.4.zip 还在慢慢涨,
//   原因是下载吃了系统代理 (127.0.0.1:2080) 只有 43~51 KB/s (直连实测 20+ MB/s),
//   叠加"同步命令占界面线程"→ 用户看到的就是"点更新, 软件卡死"。
//   现在: 命令出界面线程; 下载直连优先+超时兜底 (见 updater.rs)。
// 9/21 降级事故闸: 用户点「立即更新」前最后的一道方向核验 —
//   目标版本必须真比本地新才放行下载+静默装, 否则拒绝 (旧版判据只有前端 confirm,
//   version.json 落后期间旧缓存会指挥新装版"升级"回旧版)
#[tauri::command(async)]
async fn updater_download_and_install_guarded(
    app: tauri::AppHandle,
    version_info: serde_json::Value,
) -> Result<String, String> {
    let candidate = version_info
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let local = env!("CARGO_PKG_VERSION");
    if candidate.is_empty() || !crate::updater::is_newer(&candidate, local) {
        return Err(format!(
            "云端版本 v{} 不比当前 v{} 新, 已阻止更新 (防降级安装; 确需重装请到官网手动下载)",
            candidate, local
        ));
    }
    updater_download_and_install_inner(app, version_info)
}

/// 9/28 审计 P1-1: 更新"重拉失败"回退分支的唯一入口。
///   面板缓存 / data/pending_update.json 都是**本地可写文件** —— 旧实现直接
///   serde_json::from_value 就用, 等于在"拉不到 version.json + 用户点更新"这条双故障
///   路径上悄悄绕过 5.9.24 拍板的 Ed25519 fail-closed 闸 (本机恶意程序可伪造一份
///   sha/url 自洽的清单, 静默升级线程照收)。现在: 解析后**必须重跑 verify_manifest_sig**;
///   无签名/签名错 = 拒绝安装 (宁可不更新也不装未验签清单)。5.9.24 前的无 sig 存量缓存
///   同样被拒 —— 下次联网自检会经 check_update 重新写入带 sig 的缓存, 不构成存量失联。
fn fallback_manifest(version_info: serde_json::Value) -> Result<crate::updater::VersionInfo, String> {
    let info: crate::updater::VersionInfo =
        serde_json::from_value(version_info).map_err(|e| format!("invalid version_info: {}", e))?;
    crate::updater::verify_manifest_sig(&info).map_err(|e| {
        crate::runtime_log::warn(&format!("[updater] 缓存清单验签拒绝: {}", e));
        format!("缓存更新清单验签失败, 拒绝安装 (宁可不更新): {}", e)
    })?;
    Ok(info)
}

// 终审 9/22: 不再是 command (已撤出注册表) — 只供 guarded 版内部调用。
//   曾是可被 invoke 直调的无方向闸下载入口, 是 9/21 降级闸唯一后门。
fn updater_download_and_install_inner(
    app: tauri::AppHandle,
    version_info: serde_json::Value,
) -> Result<String, String> {
    // v5.7.2 hardening: 前端传入的可能是面板上的陈旧缓存 (云端已换包时 SHA 对不上),
    //   下载前强制重新拉一次 version.json, 拉取失败才退回前端传入的信息
    let info: crate::updater::VersionInfo = match updater::check_update(&updater::default_version_url()) {
        Ok(fresh) => {
            if fresh.sha256 != serde_json::from_value::<serde_json::Value>(version_info.clone())
                .ok()
                .and_then(|v| v.get("sha256").and_then(|s| s.as_str()).map(|s| s.to_string()))
                .unwrap_or_default()
            {
                crate::runtime_log::info("[updater] 面板缓存与云端不一致, 已用云端最新信息");
            }
            fresh
        }
        Err(e) => {
            crate::runtime_log::warn(&format!("[updater] 重拉 version.json 失败 ({}), 用面板缓存", e));
            fallback_manifest(version_info)?
        }
    };
    // 9/22 审计【中】: 重拉到的 fresh 版本不许绕过方向闸 —— 与 guarded 同口径复检,
    //   把"服务端回滚 / 两次请求间换包 → 本地新版被覆盖回旧版"这条路堵死。
    ensure_fresher_than_local(&info.version, env!("CARGO_PKG_VERSION"))?;
    let zip_path = updater::download_and_verify(&info)?;
    let inst_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    updater::silent_install(&zip_path, &inst_dir)?;
    // 写缓存: NSIS 装完调 ExecShell "$INSTDIR\wechat-ai-bot.exe" --update
    updater::write_cached_update(&info)?;
    // v5.9.5 (老板 9/17 晚 · "更新一直停在正在校验"根因): NSIS 已在跑, 但本进程还锁着
    //   wechat-ai-bot.exe —— 不退出的话 NSIS 会在**隐藏的"文件被占用"对话框**上死等 (隔离实验实证)。
    //   这里延迟 ~1.5s 触发优雅退出: 留出窗口把"正在安装"这一帧渲染给用户看;
    //   退出走既有 app.exit(0) (含全部清理), run-state 正常置 clean=1, 不算异常退出。
    //   NSI 段首另有 taskkill 兜底 (优雅退出若被打断, 安装仍能完成)。
    {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            crate::runtime_log::info(
                "[updater] 让位升级: 本进程优雅退出, 释放 exe 锁给安装程序 (随后由安装器自动拉起)",
            );
            app.exit(0);
        });
    }
    Ok(zip_path.to_string_lossy().to_string())
}

/// v5.8.16 (老板 9/14 客户反馈"下载很慢一直下载中"): 下载进度查询。
///   下载跑在阻塞线程里, 界面靠 "updater-progress" 事件实时刷新;
///   这个命令是**轮询兜底** —— 事件可能早于弹窗挂载 (或组件重挂) 而丢, 轮询能补齐。
#[tauri::command]
fn updater_progress() -> Option<crate::updater::DownloadProgress> {
    crate::updater::download_progress()
}

// v5.7.0: 用户点"下次再说"或更新完成后清缓存
#[tauri::command]
fn updater_clear_cached_update() -> Result<(), String> {
    updater::clear_cached_update()
}

// v5.7.0: 启动时异步自检 (老板 9/7 拍板: 启动自检不阻塞 UI, 有更新写缓存, 启动后用户点设置页按钮才显示)
fn spawn_startup_update_check() {
    std::thread::spawn(|| {
        let local_version = env!("CARGO_PKG_VERSION");
        crate::runtime_log::info(&format!(
            "[updater] 启动自检 (本地 v{}, 后台)",
            local_version
        ));
        let result = updater::check_update(&updater::default_version_url());
        match result {
            Ok(info) => {
                if updater::is_newer(&info.version, local_version) {
                    crate::runtime_log::info(&format!(
                        "[updater] 启动自检: 发现新版本 v{} (本地 v{})",
                        info.version, local_version
                    ));
                    if let Err(e) = updater::write_cached_update(&info) {
                        crate::runtime_log::warn(&format!("[updater] 写缓存失败: {}", e));
                    }
                } else {
                    // 9/21 降级事故配套: 云源版本 ≤ 本地时, 顺手清掉 pending 缓存 —
                    //   否则旧缓存 (云源落后期间写入的) 会挂在前端横幅, 而旧判据只比
                    //   "版本号不同"不比方向, 一点「立即更新」就把新装版覆盖回旧版
                    if updater::read_cached_update().is_some() {
                        let _ = updater::clear_cached_update();
                        crate::runtime_log::info("[updater] 启动自检: 云源版本不比本地新, 已清旧版升级缓存 (防降级误装)");
                    }
                    crate::runtime_log::info(&format!(
                        "[updater] 启动自检: 已是最新 v{}",
                        local_version
                    ));
                }
            }
            Err(e) => {
                // 启动自检失败 = 不打扰用户, 只记 log
                crate::runtime_log::info(&format!("[updater] 启动自检失败 (非阻塞): {}", e));
            }
        }
    });
}

/// v5.9.29 (老板 9/24 拍板"全部修复" #4): 静默自动升级 — 治"改进发不出去"的系统性死锁。
///   旧行为: 启动自检发现新版 → 只挂横幅, 下载安装要**人点** → 不会点的存量客户
///   永远停在旧版 (王某机实录: 新版的兜底/提醒他机器上一个都没收到)。
///   安全口径与手动链完全一致, 不开新攻击面:
///   ① check_update 已 Ed25519 验签 fail-closed; 下载链 SHA256 校验 + 域名钉死;
///   ② 方向闸 is_newer (云端回滚/落后 → 清缓存绝不当降级通道);
///   ③ 只在 **引擎停止 + 无人工轮次进行中** 时动手, 干活时段碰到就 60s 后再看;
///   ④ 每进程一生尝试一次, 失败静默 (下次开机自检自然重来), 不弹窗不打扰;
///   ⑤ 90s 起步延迟 (装机/keepalive 的瞬时起停先落定); 成功后 inner 已安排
///      优雅退出让位 → NSIS /S → --update 拉起新版 (全是 5.9.5 既有链)。
fn spawn_auto_upgrade() {
    std::thread::spawn(|| {
        use std::sync::atomic::{AtomicBool, Ordering};
        static TRIED: AtomicBool = AtomicBool::new(false);
        std::thread::sleep(std::time::Duration::from_secs(90));
        // 12h 值守窗 (60s/拍), 之后收工 — 开机链/keepalive 会再拉起来
        for tick in 0..720u32 {
            // 每 30min 刷一次云源: 长挂机不能只靠开机那一次自检
            if tick % 30 == 0 {
                if let Ok(i) = updater::check_update(&updater::default_version_url()) {
                    if updater::is_newer(&i.version, env!("CARGO_PKG_VERSION")) {
                        let _ = updater::write_cached_update(&i);
                    } else {
                        let _ = updater::clear_cached_update();
                    }
                }
            }
            let info = match updater::read_cached_update() {
                Some(i) => i,
                None => {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                    continue;
                }
            };
            if !updater::is_newer(&info.version, env!("CARGO_PKG_VERSION")) {
                let _ = updater::clear_cached_update();
                std::thread::sleep(std::time::Duration::from_secs(60));
                continue;
            }
            if crate::core_trigger::is_running() || crate::main_loop::manual_round_active() {
                std::thread::sleep(std::time::Duration::from_secs(60));
                continue; // 正在干活 (或刚要开工) → 不打断
            }
            if TRIED.swap(true, Ordering::SeqCst) {
                return;
            }
            let app = match APP_HANDLE.lock().unwrap().clone() {
                Some(a) => a,
                None => {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                    continue;
                }
            };
            crate::runtime_log::warn(&format!(
                "[updater] 静默自动升级开始: v{} → v{} (引擎空闲窗口)",
                env!("CARGO_PKG_VERSION"),
                info.version
            ));
            let vi = match serde_json::to_value(&info) {
                Ok(v) => v,
                Err(e) => {
                    crate::runtime_log::warn(&format!("[updater] 自动升级序列化失败 (静默): {}", e));
                    return;
                }
            };
            if let Err(e) = updater_download_and_install_inner(app, vi) {
                crate::runtime_log::warn(&format!("[updater] 自动升级失败 (静默, 下次开机再试): {}", e));
            }
            return; // 成功 = inner 已排退出重启; 失败 = 同样静默收工
        }
    });
}

// v5.7.0: 检测命令行 --update 标志 — NSIS 装完后拉起新进程时传入
//   当前进程退出, NSIS 覆盖 exe, 新进程启动检测到 pending_update.json 写 log + 不再提示
fn handle_self_update_cli_flag() {
    if updater::should_self_update() {
        crate::runtime_log::info("[updater] 启动带 --update 标志 (NSIS 升级回调), 清理 pending 缓存");
        let _ = updater::clear_cached_update();
    }
}

// ====== Phase A: 双 KB (通用 + 自动) ======
// A16(老板 9/3): kb_search_unified 命令已删 (死代码, 前端零调用, HANDOVER §5.2)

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
    let safe = guard_local_path(&path)?;
    crate::kb::kb_auto_load(safe.to_string_lossy().as_ref())
}

/// 保存自动 KB 文件
#[tauri::command]
fn kb_auto_save(path: String) -> Result<(), String> {
    let safe = guard_local_path(&path)?;
    crate::kb::kb_auto_save(safe.to_string_lossy().as_ref())
}

// ============ A40: 词库坐标检索 (embedding) ============

/// 向量索引条目总数 (前端资料页状态显示)
#[tauri::command]
fn kb_embed_count() -> i64 {
    crate::kb_embedding::count_indexed()
}

/// 重建向量索引 (老板可手工触发; 后台线程慢慢算, 不阻塞 UI)
/// v5.9.37: 同改批量 (32 条/批), 与启动 backfill 同一速度级
#[tauri::command]
fn kb_embed_rebuild() -> Result<(), String> {
    std::thread::spawn(|| {
        crate::kb_embedding::clear_all();
        let _ = crate::kb_embedding::backfill_batch(None);
        crate::runtime_log::info("[kb_embed] 重建索引完成 (batch)");
    });
    Ok(())
}

/// 测试问题 → embedding top-K 候选 (前端调试面板用)
/// v5.9.16: query 向量化走 reqwest::blocking 网络, offload 出主线程。
#[tauri::command]
async fn kb_embed_search(query: String) -> Result<Vec<crate::kb_embedding::EmbedMatch>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if query.trim().is_empty() {
            return vec![];
        }
        if query.len() > 2048 {
            return vec![];
        }
        crate::kb_embedding::search(&query)
    })
    .await
    .map_err(|e| format!("join: {e}"))
}

// ============ F1/F2/F4 (老板 9/8 拍板): 会话导出 / KB 时效 / KB 冲突 ============

/// F1: 导出全部会话历史 → data/exports/history_YYYYMMDD_HHMMSS.csv (UTF-8 BOM), 返回绝对路径
/// 终审 9/22: 全表 (上限 20 万行) 读出+拼串不许占主线程 → spawn_blocking
#[tauri::command]
async fn history_export_csv() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| crate::history_store::HISTORY.export_csv())
        .await
        .unwrap_or_else(|e| Err(format!("后台任务异常: {e}")))
}

/// F1: 用资源管理器打开导出目录 (open_report_dir 同款实现)
#[tauri::command]
fn open_exports_dir() -> Result<(), String> {
    let dir = crate::screenshot::data_path("exports");
    if !dir.is_dir() {
        return Err("导出目录不存在".into());
    }
    std::process::Command::new("explorer")
        .arg(&dir)
        .spawn()
        .map_err(|e| format!("打开目录失败: {}", e))?;
    Ok(())
}

/// F2: KB 时效 — 超过 30 天未核对的条目数 (manual + auto, 行业包不参与)
#[tauri::command]
fn kb_stale_count() -> u64 {
    crate::kb::kb_stale_count()
}

/// F2: 一键核对全部过期条目 (checked_at=now), 返回处理条数
#[tauri::command]
fn kb_stale_ack_all() -> usize {
    crate::kb::kb_stale_ack_all()
}

/// F4: KB 冲突列表 (ts 降序)
#[tauri::command]
fn kb_conflict_list() -> Vec<serde_json::Value> {
    crate::kb::kb_conflict_list()
}

/// F4: 解决冲突 — action ∈ keep_new(删旧条目)/keep_old(删新增条目)/keep_both(仅删记录), 返回剩余冲突数
#[tauri::command]
fn kb_conflict_resolve(id: String, action: String) -> Result<usize, String> {
    crate::kb::kb_conflict_resolve(&id, &action)
}

// ============ A41 (老板 9/5 拍板): 规则页"测试输入"演练 ============
/// 模拟客户消息 → 走真实 KB 检索链路 (关键词双路 + embedding), 但:
///   不调 LLM / 不发微信 / 不计费 / 不进统计 — 商家配置后自助验证效果
#[tauri::command]
fn kb_dry_run(query: String) -> serde_json::Value {
    let q = query.trim();
    if q.is_empty() || q.len() > 2048 {
        return serde_json::json!({ "mode": "invalid", "message": "请输入 1-2048 字的模拟消息" });
    }
    let entries = crate::kb::kb_entries_snapshot();
    let matches = crate::kb_matcher::KbMatcher::search(&entries, q, 5);
    // 先取候选列表 (build 会 move matches)
    let candidates: Vec<serde_json::Value> = matches.iter().take(5).map(|m| serde_json::json!({
        "q": m.entry.question,
        "a": m.entry.answer,
        "score": m.score,
        "reason": crate::kb_context_builder::KbContextBuilder::get_reason_name(m.reason),
        "source_ref": m.entry.kb_source_ref,
    })).collect();
    let ctx = crate::kb_context_builder::KbContextBuilder::build(matches);
    let top = ctx.top_match.as_ref();
    serde_json::json!({
        "mode": format!("{:?}", ctx.mode),
        "reason_name": match top { Some(m) => crate::kb_context_builder::KbContextBuilder::get_reason_name(m.reason).to_string(), None => "无".to_string() },
        "top_score": top.map(|m| m.score).unwrap_or(0.0),
        "top_q": top.map(|m| m.entry.question.clone()).unwrap_or_default(),
        "top_a": top.map(|m| m.entry.answer.clone()).unwrap_or_default(),
        "candidates": candidates,
        "kb_total": entries.len(),
    })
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
#[tauri::command(async)]
fn llm_summarize_to_kb(text: String, source: String, source_ref: String) -> Result<crate::kb::KbEntry, String> {
    crate::ai::llm_summarize_to_kb(&text, &source, &source_ref)
}

// ====== Phase C: 媒体素材库 ======

/// 加载素材索引
#[tauri::command]
fn media_load() -> Result<usize, String> {
    crate::media::media_load()
}

/// 列出素材 (A33 双库: purpose = "learn" 学习库 / "send" 发送库)
#[tauri::command]
fn media_list(purpose: String) -> Vec<crate::media::MediaItem> {
    match purpose.as_str() {
        "send" => crate::media::media_list_send(),
        _ => crate::media::media_list(),
    }
}

/// 上传素材 (A33 双库: learn = 抽卡学习; send = 只登记不学习, 供自动外发)
/// 表情包上传已随功能整体移除 (9/11 老板拍板)
#[tauri::command]
fn media_upload(
    src_path: String,
    purpose: String,
    desc: Option<String>,
    from_dialog: Option<bool>,
) -> Result<crate::media::MediaItem, String> {
    // 9/22 审计【高】+ v5.9.38 拆来源: 系统对话框挑的文件 = 用户已授权 (from_dialog=true
    //   放行程序目录外但仍过扩展名/symlink 闸); 字符串路径维持原三重闸。
    //   Option 兼容老前端 (None = false = 原闸)。
    let safe = guard_media_upload_path(&src_path, from_dialog.unwrap_or(false))?;
    let src = safe.to_string_lossy().to_string();
    match purpose.as_str() {
        "send" => crate::media::media_upload_send(&src, desc.as_deref().unwrap_or("")),
        _ => crate::media::media_upload(&src),
    }
}

/// A33: 改发送素材的场景说明 (AI 匹配客户索要请求的依据)
#[tauri::command]
fn media_send_set_desc(source_ref: String, desc: String) -> Result<(), String> {
    crate::media::media_send_set_desc(&source_ref, &desc)
}

/// v5.38.8 (老板 9/10 拍板 A): 设置泛化索要的兜底素材 (客户只说"发个图片看看"没点名时发它)
#[tauri::command]
fn media_set_default(source_ref: String) -> Result<(), String> {
    crate::media::media_set_default(&source_ref)
}

/// v5.6.1 (老板 9/7 ②): AI 总结发送素材的场景说明 (前端弹窗预填, 用户核实修改)
/// v5.9.16: 内部 = 资料解析 + ai_call 网络等待, offload 出主线程。
#[tauri::command]
async fn media_send_suggest_desc(source_ref: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::media::media_send_suggest_desc(&source_ref))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// M2: 额度面板数据 (横幅/仪表盘/套餐页共用)
/// A37 (修卡死): 改 async 命令, 工作移到 tokio runtime 不阻塞 webview 主线程 → 前端 $effect 60s 轮询不会再卡 UI
#[tauri::command]
async fn limits_status() -> serde_json::Value {
    crate::limits::status_json()
}

/// M2: 确认额度提醒 (warn/block 每周期只提示一次)
/// A37 (修卡死): async + 内部 persist 拆到 spawn, 不再持锁同步 fs::write
#[tauri::command]
async fn limits_ack(kind: String) {
    crate::limits::ack(&kind);
}

/// 老板 9/6 需求「额度按钮→详情」: 云端实时账本 (权威), 与本地周门禁账本分开
#[tauri::command]
async fn cloud_quota_fetch() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::limits::cloud_quota_fetch_impl)
        .await
        .map_err(|e| format!("join: {e}"))?
}

// ====== P2 公众号模块 (9/30 老板令「打包装机我测试」; 云端契约 docs/gzh-p1-contract-20260930.md) ======
//   全走 auth 网关 JWT (with_token_retry 自愈), blocking 网络统一 spawn_blocking (同 cloud_quota_fetch 形态)

#[tauri::command]
async fn gzh_tenants_list() -> Result<Vec<serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(crate::gzh::tenants_list)
        .await
        .map_err(|e| format!("join: {e}"))?
}

#[tauri::command]
async fn gzh_industries() -> Result<Vec<serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(crate::gzh::industries)
        .await
        .map_err(|e| format!("join: {e}"))?
}

#[tauri::command]
async fn gzh_published(tenant_id: i64) -> Result<Vec<serde_json::Value>, String> {
    tauri::async_runtime::spawn_blocking(move || crate::gzh::published(tenant_id))
        .await
        .map_err(|e| format!("join: {e}"))?
}

#[tauri::command]
async fn gzh_kb_sync(
    tenant_id: i64,
    entries: Vec<serde_json::Value>,
    remove_ids: Vec<i64>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::gzh::kb_sync(tenant_id, entries, remove_ids))
        .await
        .map_err(|e| format!("join: {e}"))?
}

#[tauri::command]
async fn gzh_tenant_save(
    id: Option<i64>,
    name: String,
    original_id: String,
    msg_token: String,
    appid: String,
    appsecret: String,
    config: serde_json::Value,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::gzh::tenant_save(id, name, original_id, msg_token, appid, appsecret, config)
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

#[tauri::command]
async fn gzh_tenant_delete(id: i64) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::gzh::tenant_delete(id))
        .await
        .map_err(|e| format!("join: {e}"))?
}

/// v5.9.52 网页控制台免登录跳转: 签发一次性票, 前端拿返回的 url 开系统浏览器
#[tauri::command]
async fn gzh_web_ticket() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::gzh::web_ticket)
        .await
        .map_err(|e| format!("join: {e}"))?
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

/// 老板手动编辑/清空 AI 画像 (9/20 手动挡: ai_profile 唯一写入口, 空串=清空)
#[tauri::command]
fn profile_set_ai(chat_id: String, ai_profile: String) -> Result<crate::profile::Profile, String> {
    crate::profile::profile_set_ai(&chat_id, ai_profile)
}

/// AI 起草画像 (9/20 手动挡): 线程里同步生成, 结果经 "profile-draft" 事件回前端当草稿,
///   **不直接落盘** —— 老板检查后点保存 (profile_set_ai) 才生效。
///   事件 payload: {chat_id, ok, draft} 或 {chat_id, ok:false, error}。
///   旧实现的静默失败 (Err 直接 return, 前端却提示"已触发") 一并根除: 失败也发事件。
#[tauri::command]
fn profile_generate_ai(app: tauri::AppHandle, chat_id: String) {
    std::thread::spawn(move || {
        let payload = match crate::profile::profile_generate_draft(&chat_id) {
            Ok(draft) => serde_json::json!({ "chat_id": chat_id, "ok": true, "draft": draft }),
            Err(e) => {
                crate::runtime_log::warn(&format!("[profile] 画像草稿生成失败: {}", e));
                serde_json::json!({ "chat_id": chat_id, "ok": false, "error": e })
            }
        };
        let _ = app.emit("profile-draft", payload);
    });
}

/// v5.18 (老板 8/31 18:35+ 拍板): 手动删除联系人 (侧栏联系人菜单)
#[tauri::command]
fn profile_delete(chat_id: String) -> Result<(), String> {
    crate::profile::profile_delete(&chat_id)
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

/// v5.4.1 老板 8/27 21:00+ P0 拍板: run_now 5s 节流 (避免反复点击压垮微信)
/// runtime.log 实测: 老板 59 秒内点 5 次 → 5 次 process_once × 7s = 35s 持续抢占 + OCR
/// 微信 19:57:50 进程列表变空 → 卡死。本节流让前端的按钮在 5s 内变灰。
static LAST_RUN_NOW_WEIXIN_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static LAST_RUN_NOW_WECOM_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// 立即回复冷却按端分桶: 个微刚点过不能挡住企微的手动轮 (双端并发监控要求)。
fn run_now_slot(t: crate::target::Target) -> &'static std::sync::atomic::AtomicI64 {
    match t {
        crate::target::Target::Weixin => &LAST_RUN_NOW_WEIXIN_MS,
        crate::target::Target::WeCom => &LAST_RUN_NOW_WECOM_MS,
    }
}

/// 前端可选 target → 内部 Target; 缺省个微 (单端老客户端零回归)。
fn parse_optional_target(t: Option<String>) -> Result<crate::target::Target, String> {
    match t {
        None => Ok(crate::target::Target::Weixin),
        Some(s) => s.parse::<crate::target::Target>(),
    }
}

/// 企微功能门禁 (C21: 标准版灰显, 专业版/畅享版才可用)。
fn ensure_wecom_allowed(t: crate::target::Target) -> Result<(), String> {
    if t == crate::target::Target::WeCom && !crate::limits::wecom_feature_enabled() {
        return Err("企业微信自动回复需要专业版及以上套餐，请先升级后再试。".to_string());
    }
    Ok(())
}

/// 立即回复: 手动触发一次完整链路 (对标老款 RunNow)
/// 老板 8/25 13:28+ 拍板: 点击立即回复 → 先激活微信窗口 (拉到前台), 再走 pipeline
/// v5.4.1 老板 8/27 21:00+ P0: 加 5s 节流, 防止老板反复点击压垮微信
#[tauri::command]
fn run_now(target: Option<String>) -> Result<String, String> {
    let target = parse_optional_target(target)?;
    ensure_wecom_allowed(target)?;
    let slot = run_now_slot(target);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let prev_ms = slot.load(std::sync::atomic::Ordering::SeqCst);
    let elapsed_ms = now_ms.saturating_sub(prev_ms);
    const COOLDOWN_MS: i64 = 5000;
    if elapsed_ms < COOLDOWN_MS {
        let remain = (COOLDOWN_MS - elapsed_ms) / 1000 + 1;
        crate::runtime_log::warn(&format!(
            "[run_now] 冷却中, 还需 {}s (prev={}ms now,={}ms)",
            remain, prev_ms, now_ms
        ));
        return Err(format!("立即回复冷却中, 还需 {} 秒", remain));
    }
    slot.store(now_ms, std::sync::atomic::Ordering::SeqCst);
    let label = target.display_name().to_string();
    std::thread::spawn(move || {
        // 0+1) 前置检查 + 统一门卫 — v5.4.4 (老板 8/29 15:30+ 最优方案)
        //    find 失败 = 微信未运行 → 中止; prepare 失败 (托盘/激活失败) → 中止
        //    门卫保证: 链路开始时微信必定 前台+可见+非最小化, 后续点击安全
        let hwnd = match crate::watcher::find_target_main_window(target) {
            Some(h) => h,
            None => {
                crate::runtime_log::warn(&format!("[run_now] {}未运行, 中止", label));
                crate::status::STATUS.publish_for(target, crate::status::BotStage::Skipped, "", format!("{}未运行, 无法立即回复", label));
                return;
            }
        };
        if let Err(e) = crate::taskbar_actuator::prepare_wechat_foreground(hwnd) {
            crate::runtime_log::warn(&format!("[run_now] 门卫未通过: {} (中止)", e));
            // v5.9.8 (老板 9/18 令): 事件流禁英文 — 错误串带英文字母就用人话替代
            let shown = if e.chars().any(|c| c.is_ascii_alphabetic()) {
                format!("{}窗口暂时无法激活, 请确认已打开, 稍后自动重试", label)
            } else {
                format!("无法激活{}窗口: {}", label, e)
            };
            crate::status::STATUS.publish_for(target, crate::status::BotStage::Skipped, "", shown);
            return;
        }
        // 2) 完整链路 (v5.30 老板 8/31 23:06+ 拍 A: 立即回复传 manual=true → 1 轮不回两句话)
        match crate::main_loop::process_once_for(true, target) {
            Ok((chat, reply)) => {
                crate::runtime_log::info(&format!("[run_now] 立即回复完成: {} → {}", chat, reply));
                // 写最近记录 (Phase E 画像 touch + 记录)
                crate::profile::profile_touch(&crate::target::chat_id_for(target, &chat));
            }
            Err(e) => crate::runtime_log::warn(&format!("[run_now] 立即回复结束: {}", e)),
        }
    });
    Ok("已触发立即回复".into())
}

/// v5.4.1 老板 8/27 21:00+ P0: 前端轮询 cooldown, 按钮 5s 内变灰
/// 返回 cooldown_remaining_ms (距下次可点)
#[tauri::command]
fn run_now_cooldown_ms(target: Option<String>) -> i64 {
    let target = match parse_optional_target(target) {
        Ok(t) => t,
        Err(_) => crate::target::Target::Weixin,
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let prev_ms = run_now_slot(target).load(std::sync::atomic::Ordering::SeqCst);
    let elapsed_ms = now_ms.saturating_sub(prev_ms);
    const COOLDOWN_MS: i64 = 5000;
    if elapsed_ms < COOLDOWN_MS { COOLDOWN_MS - elapsed_ms } else { 0 }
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
    // 安全审计修复 (9/8): 读失败/解析失败一律中止写入, 防清空配置
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config: {} (拒绝写入防止丢配置)", e))?;
    v["close_behavior"] = serde_json::Value::String(behavior.clone());
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config: {}", e))?;
    crate::runtime_log::info(&format!("[close] 用户偏好已保存: {}", behavior));
    Ok(behavior)
}

/// 前端弹窗选择后执行动作 (action: "minimize" | "exit")
/// v5.3.6 DEBUG (老板 8/26 21:33+ 拍板): 强制让光标移到 row1 位置, 老板肉眼确认命中
/// 12-01 安全审计: 排障命令只保留在测试版。
/// 12-02 复核审计: 整条命令 (含 wrapper + 注册项) 用 #[cfg(debug_assertions)] 彻底编译掉,
///   正式包 invoke_handler 里不存在该命令, 本机页面/脚本无法唤起任何调试动作。
#[cfg(debug_assertions)]
#[tauri::command]
fn debug_force_row1_click() -> Result<String, String> {
    let rect = crate::calibrate::find_wechat_window().ok_or_else(|| {
        crate::runtime_log::warn("[debug_force_row1_click] 找不到微信窗口");
        "找不到微信窗口".to_string()
    })?;
    let win_left = rect.left;
    let win_top = rect.top;
    // R3 (9/29): 与 switch_to_unread 真链完全同源 — 内缩 60 与 y 全过 scaled_cur
    //   (K5 落地后此命令若仍用裸常量, 高 DPI 排障命中点与真链不一致会误导下次 DPI 事故定位)
    let row_x = win_left + crate::roi_detector::chat_list_left_cur() - crate::roi_detector::scaled_cur(60);
    let row_y = win_top + crate::roi_detector::scaled_cur(crate::unread_jumper::ROW1_DY_FOR_DEBUG);
    let tab_x = win_left + crate::roi_detector::scaled_cur(crate::unread_jumper::GREEN_CIRCLE_DX_FOR_DEBUG);
    let tab_y = win_top + crate::roi_detector::scaled_cur(crate::unread_jumper::GREEN_CIRCLE_DY_FOR_DEBUG);
    let summary = format!(
        "WEIXIN rect=({},{})-({},{}) {}x{} | win_left={} win_top={} | green_dot_screen=({},{}) row1_screen=({},{}) | 已点击 row1 (v5.3.6 debug auto)",
        rect.left, rect.top, rect.right, rect.bottom, rect.width, rect.height,
        win_left, win_top, tab_x, tab_y, row_x, row_y
    );
    crate::runtime_log::info(&format!("[debug_force_row1_click] {}", summary));
    // v0.3.5 零注入改造: debug 排障命令与生产链同通道 (PostMessage), 不再产生注入事件
    let hwnd = crate::watcher::find_wechat_main_window().ok_or("找不到微信窗口")?;
    crate::zero_inject::post_click_at(hwnd, row_x, row_y)?;
    Ok(summary)
}

#[tauri::command]
fn close_confirm(app: tauri::AppHandle, action: String) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        match action.as_str() {
            "minimize" => {
                // 老板 8/26 20:43+ 拍板: 最小化退到系统托盘 (通知区域), 不是任务栏
                crate::runtime_log::info("[close] 用户选择最小化 (退到系统托盘, 进程保留, 智能监控继续)");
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

// ────────────────────────────────────────────────────────────────────
// v5.6 (老板 8/31 02:14+ 拍板 A): 紧凑面板 + 顶置 + 位置记忆
// ────────────────────────────────────────────────────────────────────

/// v5.6: 窗口位置/大小记忆 (config.json.window_geom {x,y,w,h})
/// startup: 读 geom → 若合法 → 设位置/大小
/// 每次 move/resize: 写 geom
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct WindowGeom {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}

/// v5.37 (9/9 目标模式 R2): 幽灵几何识别 — 窗口最小化时 outer_position=(-32000,-32000)、
///   outer_size=160x28, 旧版 debounce 照写盘 (实测 config.json 被污染), 下次登录
///   set_login_mode_impl(false) 读到它会把窗口捏成 660x480 小方块。
///   判无效条件: 坐标在屏幕外 或 尺寸 < 300x200 (dingdangcs rc38 同款判据)。
fn geom_sane(x: i32, y: i32, w: u32, h: u32) -> bool {
    !(x <= -30000 || y <= -30000 || w < 300 || h < 200)
}

fn read_window_geom() -> Option<WindowGeom> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    let g = v.get("window_geom")?;
    let g = WindowGeom {
        x: g.get("x")?.as_i64()? as i32,
        y: g.get("y")?.as_i64()? as i32,
        w: g.get("w")?.as_u64()? as u32,
        h: g.get("h")?.as_u64()? as u32,
    };
    if !geom_sane(g.x, g.y, g.w, g.h) {
        crate::runtime_log::warn(&format!(
            "[window] 丢弃幽灵 window_geom ({},{}) {}x{}, 回退默认尺寸",
            g.x, g.y, g.w, g.h
        ));
        return None;
    }
    Some(g)
}

fn write_window_geom(geom: &WindowGeom) {
    // v5.6.0 (9/6 老板反馈 "账号密码未自动保存"): 写 config.json 必须与 auth::write_auth_field_to_config
    //   共用同一把锁, 否则窗口 resize 800ms debounce 后写盘, 会把 auth::save_credentials 写完的
    //   phone/password/remember_until 整段覆盖丢 (config.json 永远没 auth 字段).
    let _guard = crate::auth::config_write_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path = crate::screenshot::data_path("config.json");
    // 安全审计修复 (9/8): 读失败/解析失败一律放弃写入 — 此函数由 resize debounce 高频触发,
    //   config.json 被占用瞬间读空 → 从 {} 起步整写 → 12 键配置被清成骨架
    //   (9/8 "登录成功但闪退登录页" 的头号根因: ai.endpoint 被清掉)
    let s = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(_) => return, // 文件暂不可读: 放弃本次几何落盘, 下次 resize 再写
    };
    let mut v: serde_json::Value = match serde_json::from_str(&s) {
        Ok(v) => v,
        Err(_) => return, // 解析失败: 宁可不写也不能覆盖
    };
    v["window_geom"] = serde_json::json!({
        "x": geom.x, "y": geom.y, "w": geom.w, "h": geom.h,
    });
    let _ = std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default());
}

/// v5.6: 顶置切换 (always_on_top) - 运行时启用, 停止时禁用
#[tauri::command]
fn set_always_on_top(window: tauri::Window, on: bool) -> Result<bool, String> {
    window.set_always_on_top(on).map_err(|e| e.to_string())?;
    crate::runtime_log::info(&format!("[window] always_on_top={}", on));
    Ok(on)
}

/// v5.7 (老板 8/31 11:44 反馈): 折叠侧栏时窗口外框同步缩, 不是只让内容区撑满
/// v5.10 (老板 12:45 反馈): minWidth 降到 480, 让用户能拖得更窄
#[tauri::command]
fn set_window_size(window: tauri::Window, width: u32, height: u32) -> Result<(u32, u32), String> {
    // min 480x480 (tauri.conf.json); 用户可能手动 resize 过, 不强制
    let w = width.max(480);
    let h = height.max(480);
    window
        .set_size(tauri::PhysicalSize::new(w, h))
        .map_err(|e| e.to_string())?;
    crate::runtime_log::info(&format!("[window] set_size {}x{}", w, h));
    Ok((w, h))
}

/// v5.6: 当前顶置状态 (前端启动时读)
#[tauri::command]
fn get_always_on_top(window: tauri::Window) -> bool {
    window.is_always_on_top().unwrap_or(false)
}

/// A45 (老板 9/5 反馈"登录页面太大"): 未登录时窗口收成登录小窗, 登录成功再恢复主窗尺寸
/// A45b (老板 9/5 反馈"登录页面太小"): 420 → 640 宽 (与主窗 minWidth 一致, 视觉不突兀)
/// login=true:  640x760 (logical) 居中 — 登录/注册/重置卡 (注册视图最高 ~747px) 放得下
/// login=false: 恢复 window_geom 记忆尺寸 (无记忆 → 默认 1180x860) 居中
/// LOGIN_MODE=true 期间跳过 window_geom 写盘, 防小窗尺寸污染主窗尺寸记忆
static LOGIN_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn set_login_mode_impl(window: &tauri::WebviewWindow, login: bool) {
    use std::sync::atomic::Ordering;
    LOGIN_MODE.store(login, Ordering::SeqCst);
    if login {
        let _ = window.set_min_size(Some(tauri::LogicalSize::new(640.0, 560.0)));
        let _ = window.set_size(tauri::LogicalSize::new(640.0, 760.0));
    } else {
        let _ = window.set_min_size(Some(tauri::LogicalSize::new(640.0, 560.0)));
        // v5.36 (老板 9/9 反馈 "登录后窗口变大了, 不是最小必要窗口"): 9/6 的强制 1180x860
        //   自身就会触发 Resized → 800ms debounce 把它写进 window_geom (实测被污染成
        //   1196x885), 下次启动 apply_saved_geom 又恢复大窗, 死循环。
        //   改为: 有主窗记忆恢复记忆尺寸 (LOGIN_MODE 守卫已保证记忆里不会是登录小窗),
        //   无记忆给最小必要默认 736x739 (9/8 老板手工重置基线)。此后 geom 只反映用户
        //   主动 resize。read_window_geom 的 w/h 是 PhysicalSize (apply_saved_geom 同约定)。
        let g = read_window_geom();
        let (w, h) = match g {
            Some(g) => (g.w.max(660), g.h.max(480)),
            None => (DEFAULT_WIN_W as u32, DEFAULT_WIN_H as u32),
        };
        let _ = window.set_size(tauri::PhysicalSize::new(w, h));
    }
    let _ = window.center();
    crate::runtime_log::info("[window] 启动居中 (A6)");
}

/// v5.7.2 (老板 9/7 拍板"每次打开软件都触发千问录音"根因修复):
///   tao 的 set_focus 抢不到前台时会注入一次 左Alt+KEYEVENTF_EXTENDEDKEY
///   (tao window.rs force_window_active; 带扩展位被全局热键软件判成"右Alt",
///   千问录音热键=右Alt → 每次启动都触发千问开始录音)。
///   本函数用 AttachThreadInput 抢前台, 全程零按键注入, 替代所有 window.set_focus()。
fn focus_window_no_keys(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND as WinHWND;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow, SwitchToThisWindow,
    };
    let _ = window.unminimize();
    let hwnd = match window.hwnd() {
        Ok(h) => h,
        Err(e) => {
            crate::runtime_log::warn(&format!("[window] focus_window_no_keys: 取 hwnd 失败 {}", e));
            return;
        }
    };
    unsafe {
        let h = WinHWND(hwnd.0 as *mut std::ffi::c_void);
        if GetForegroundWindow() == h {
            return;
        }
        // 先直抢 (托盘点击等场景进程持有用户输入 grant, 一次就成功)
        if SetForegroundWindow(h).as_bool() {
            return;
        }
        // 失败 → AttachThreadInput 经典法 (不注任何按键)
        let fg = GetForegroundWindow();
        let fg_tid = GetWindowThreadProcessId(fg, None);
        let cur_tid = GetCurrentThreadId();
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(fg_tid, cur_tid, true).as_bool();
        let _ = SwitchToThisWindow(h, true);
        let _ = SetForegroundWindow(h);
        if attached {
            let _ = AttachThreadInput(fg_tid, cur_tid, false);
        }
    }
    crate::runtime_log::info("[window] focus_window_no_keys (v5.7.2 零按键注入)");
}

#[tauri::command]
fn set_login_mode(window: tauri::WebviewWindow, login: bool) -> Result<(), String> {
    set_login_mode_impl(&window, login);
    Ok(())
}

// 老板 9/8: 物流轨迹查询 (前端手动查件入口, 与主链路同一实现/同一云端代理)
#[tauri::command(async)]
fn express_query(number: String, phone: Option<String>) -> Result<crate::express::ExpressInfo, String> {
    crate::express::express_query_throttled(&number, phone.as_deref())
}

// ══ v5.9.6 天气 (老板 9/17 拍板: 高德 key 放云端, pro/unl 专属, 设置页填所在城市) ══

/// 读所在城市 (设置页回填用)
#[tauri::command]
fn weather_get_city() -> String {
    crate::weather::configured_city()
}

/// 保存所在城市 (设置页输入; 空串 = 关闭天气功能)
#[tauri::command]
fn weather_set_city(city: String) -> Result<(), String> {
    crate::weather::set_configured_city(&city)
}

/// 测试查询 (设置页"试查一下"按钮): 返回云端播报文案, 失败把原因带回去给人看
#[tauri::command(async)]
fn weather_test(offset: Option<u32>) -> Result<String, String> {
    crate::weather::query(offset.unwrap_or(0))
}

/// v5.6: 启动时恢复窗口位置/大小
/// A6(老板 9/2 09:51 拍板 #1): 打开软件窗口必须居中 —
///   旧版恢复上次 x/y, 老板上次拖到右边 (1108,198) 被记住 → 每次打开都贴边
///   改: 只恢复尺寸, 位置每次启动都居中 (拖动仍记忆尺寸, 不再记忆位置)
/// v5.8.11 (老板 9/13 "默认窗口弄一个最优尺寸, 不要那么大, 接近我现在的小窗"):
///   全新安装(无 window_geom 记忆)时的默认主窗尺寸 —— **逻辑像素**, 单一真源。
///   老板机器实测: 屏幕 1920x1080 / 缩放 100% (DPI 96), 他日常用的窗口是 676x778
///   (100% 缩放下物理=逻辑), 故取整为 700x780: 与他现在的窗口接近, 三张统计卡仍一行放得下,
///   且与登录小窗 640x760 几乎无缝 (登录后几乎不跳)。
///   旧默认是 tauri.conf 的 1180x860 —— 在高 DPI 或小屏客户机上几乎铺满屏幕, 客户第一眼就是"又宽又大"。
pub const DEFAULT_WIN_W: f64 = 700.0;
pub const DEFAULT_WIN_H: f64 = 780.0;

/// v5.8.26 (老板 9/16 "1 万台都能稳定运行"标准): 窗口形态兑底。
///
/// 问题: 部分客户机 (125%/150% DPI 缩放 / 多显示器 / Win11) 上, visible:false 创建 +
///   show 的路径会让窗口变成满屏且 decorations 丢失 (无最小化/最大化/关闭钮)。
///   本机无法复现, 不能逐台问客户参数 —— 代码必须自探测自适应。
///
/// 做法 (纯 Win32 实测, 不猜 DPI):
///   1) 用 GetWindowRect 拿窗口真实物理尺寸, 对照当前显示器工作区
///   2) 窗口盖住工作区 ≥92% 宽且 ≥92% 高 (即“近满屏”) → 判定异常
///   3) 异常 → 一次性: set_decorations(true) + 强制回设计尺寸 (按显示器钓鱼) + center
///   4) 正常机器全部条件不命中 → 零动作 (与修复前逐字节等价的行为)
///
/// 钓鱼逻辑与 apply_saved_geom 首启分支同款 (min(90%宽, 700) × min(82%高, 780), 下限 660×480),
///   保证小屏/高 DPI 机器也不会溢出。
fn normalize_window_shape(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND as WinHWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};

    // 已是最大化 → 用户/系统明确意图, 不动 (防止破坏将来“记住最大化”的产品决策)
    if window.is_maximized().unwrap_or(false) {
        crate::runtime_log::info("[window] normalize: 窗口处于最大化 (显式状态), 跳过");
        return;
    }

    let Ok(Some(monitor)) = window.current_monitor() else {
        crate::runtime_log::warn("[window] normalize: 拿不到当前显示器, 跳过");
        return;
    };
    let mon_w = monitor.size().width as i64;
    let mon_h = monitor.size().height as i64;
    if mon_w <= 0 || mon_h <= 0 {
        return;
    }

    let hwnd = WinHWND(window.hwnd().map(|h| h.0).unwrap_or(std::ptr::null_mut()));
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return; // 还没 show 成功, 无从校验
        }
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let win_w = (rect.right - rect.left) as i64;
        let win_h = (rect.bottom - rect.top) as i64;
        if win_w <= 0 || win_h <= 0 {
            return;
        }
        // 近满屏判定: 宽和高同时盖住工作区 92% 以上
        let cover_w = win_w * 100 / mon_w;
        let cover_h = win_h * 100 / mon_h;
        if cover_w < 92 || cover_h < 92 {
            // 正常形态: 不动作 (含 DPI 缩放下物理尺寸放大 — 这是正确行为)
            crate::runtime_log::info(&format!(
                "[window] normalize: 形态正常 (窗口 {}x{} / 屏幕 {}x{}, 覆盖 {}%x{}%), 零动作",
                win_w, win_h, mon_w, mon_h, cover_w, cover_h
            ));
            return;
        }

        // === 异常形态修复路径 (近满屏) ===
        crate::runtime_log::warn(&format!(
            "[window] normalize: 检测到异常近满屏 (窗口 {}x{} / 屏幕 {}x{}, 覆盖 {}%x{}%) → 强制回设计小窗",
            win_w, win_h, mon_w, mon_h, cover_w, cover_h
        ));
    }

    // decorations 兑底 (丢失时找回来; 已在时不动作 — tauri 内部有幂等保护)
    let _ = window.set_decorations(true);
    // 尺寸钓鱼: 与 apply_saved_geom 首启分支同口径, 逻辑像素
    let scale = monitor.scale_factor();
    let sw = mon_w as f64 / scale;
    let sh = mon_h as f64 / scale;
    let w = DEFAULT_WIN_W.min(sw * 0.90).max(660.0);
    let h = DEFAULT_WIN_H.min(sh * 0.82).max(480.0);
    let _ = window.set_size(tauri::LogicalSize::new(w, h));
    let _ = window.center();
    // set_decorations(false→true) 在部分环境会带一次非激活重绘, 重新抢回前台 (零按键)
    focus_window_no_keys(window);
    crate::runtime_log::warn(&format!(
        "[window] normalize: 已兑底为 {:.0}x{:.0} 逻辑像素 + decorations=true + 居中",
        w, h
    ));
}

fn apply_saved_geom(window: &tauri::WebviewWindow) {
    // v5.8.10 (老板 9/13 客户反馈"装好后窗口尺寸不对, 又宽又大"):
    //   全新安装没有 window_geom → 旧代码什么都不做 → 窗口保持 tauri.conf 的 1180x860 **逻辑**像素。
    //   客户若用 1366x768 笔记本 (或 125%/150% 缩放), 这个默认尺寸直接超过屏幕可用区, 观感"又宽又大"。
    //   这里: 没有记忆尺寸时, 按当前显示器缩小到 90% 宽 / 82% 高 以内 (大屏上算法结果仍是原默认值,
    //   小屏上自动收窄; 用户自己拖过之后就走记忆尺寸, 不被反复覆盖)。
    if read_window_geom().is_none() {
        if let Ok(Some(m)) = window.current_monitor() {
            let scale = m.scale_factor();
            let sw = m.size().width as f64 / scale;
            let sh = m.size().height as f64 / scale;
            let w = DEFAULT_WIN_W.min(sw * 0.90).max(660.0);
            let h = DEFAULT_WIN_H.min(sh * 0.82).max(480.0);
            let _ = window.set_size(tauri::LogicalSize::new(w, h));
            // warn 级 (release 也能看到): 客户机上第一手证据就是这行
            crate::runtime_log::warn(&format!(
                "[window] 首启无记忆尺寸: 屏幕 {:.0}x{:.0}(scale={:.2}) → 窗口钳位为 {:.0}x{:.0}",
                sw, sh, scale, w, h
            ));
        }
    }
    if let Some(g) = read_window_geom() {
        if let Ok(monitors) = window.available_monitors() {
            if monitors.into_iter().any(|m| {
                let pos = m.position();
                let size = m.size();
                g.x >= pos.x - 50 && g.x < pos.x + size.width as i32 + 50
                    && g.y >= pos.y - 10 && g.y < pos.y + size.height as i32 + 10
            }) {
                let _ = window.set_size(tauri::PhysicalSize::new(g.w.max(660), g.h.max(480)));
            }
        }
    }
    let _ = window.center();
    crate::runtime_log::info("[window] 启动居中 (A6)");
}

/// v5.9.7 (老板 9/17 拍板): 提权子进程模式 —— `wechat-ai-bot.exe --ime-enable`。
///
/// 谁拉起它: `ime_register::register_ctf_profile_elevated()` 用 runas 拉起。触发点只有两处,
///   都是**用户显式同意之后**才发生 —— 安装完成页的说明窗 / 设置页「启用拟人输入」按钮
///   (v5.9.3 铁律: 运行链绝不自弹 UAC)。
/// 为什么用自己而不是 cmd.exe: 系统 UAC 窗口的标题显示 exe 的 FileDescription, 我们的
///   exe 是「微客AI助手」→ 客户一眼看懂; 旧版显示"Windows 命令处理程序" + 一屏 reg add 命令,
///   客户直接点"否" → 引擎没启用 → **一条回复都发不出去** (9/17 客户实报)。
/// 安全性: 这条路径只写 8 条常量注册表数据 (键路径/值全在 ime_register.rs 常量表里,
///   不收参数/不读文件/不联网/不落脚本), 写完立刻退出 —— 退出码 0=成功, 2=有失败。
/// 时序: 必须在**一切之前** (不通 Tauri、不开窗口、不碰单实例/托盘/数据目录)。
fn maybe_run_ime_elevated_mode() {
    if !std::env::args().any(|a| a == crate::ime_register::IME_ELEVATE_FLAG) {
        return;
    }
    let ok = crate::ime_register::elevated_reg_write();
    std::process::exit(if ok { 0 } else { 2 });
}

/// v5.9.11 (老板 9/18 拍板): VB-CABLE 一键安装的提权子进程模式 —— 同 --ime-enable 家族:
///   只在用户点过「一键安装」且直装被 ACCESS_DENIED 拒掉后才被 runas 拉起 (vbcable_install.rs 顶注)。
///   只装随包驱动 (不收参数/不联网), 装完立刻退出 —— 0=成功, 2=失败。
/// 时序: 与 ime 模式一样, 必须在**一切之前**拦截 (不开窗口/不碰单实例)。
fn maybe_run_vbcable_elevated_mode() {
    if !std::env::args().any(|a| a == crate::vbcable_install::VBCABLE_INSTALL_FLAG) {
        return;
    }
    let ok = crate::vbcable_install::run_elevated_worker();
    std::process::exit(if ok { 0 } else { 2 });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// v5.9.27: 进程级单实例裸互斥体 (见 run() 内注释)。持锁失败 = 已有实例在跑/正在起 →
/// 尽力唤醒老窗口 (FindWindow 按标题, 新启动进程有前台权, SetForegroundWindow 可用),
/// 然后退出。此时 runtime_log 尚未 init, 不写文件日志 (eprintln 因 windows_subsystem 不可见)。
fn early_single_instance_or_exit() {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, SwitchToThisWindow,
    };
    unsafe {
        // 故意泄漏句柄: 持有到进程退出, 生命周期 = 单实例锁生命周期
        let _mutex = CreateMutexW(None, true, windows::core::w!("Local\\WeikeAI.SingleInstance.v1"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let hwnd = FindWindowW(PCWSTR::null(), windows::core::w!("微客AI助手"));
            if let Ok(hwnd) = hwnd {
                if !hwnd.0.is_null() {
                    // 仅唤醒本软件自己的窗口 (单实例), SwitchToThisWindow 不产生跨进程同步消息
                    let _ = SwitchToThisWindow(hwnd, true);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
            std::process::exit(0);
        }
    }
}

pub fn run() {
    // v5.9.92 (老板 12-10 铁令「开软件必须禁止devtools, 防破解」): WebView2 子进程会继承本进程
    //   环境变量, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS 可注入 --remote-debugging-port /
    //   --auto-open-devtools-for-tabs, 绕过 conf 的 devtools:false 从 CDP 摸前端逻辑。
    //   启动第一毫秒清掉, 物理上早于任何 WebView2 子进程 spawn (此刻无线程无窗口)。
    std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    // v5.9.7: 提权子进程模式 (见上) —— 最早拦截, 写完成即退出
    maybe_run_ime_elevated_mode();
    // v5.9.11: VB-CABLE 提权子进程模式 —— 同款最早拦截
    maybe_run_vbcable_elevated_mode();
    // v5.9.27 (老板 9/23 "电脑上开了好几个微客软件"): 进程级单实例裸互斥体。
    //   旧锁 tauri-plugin-single-instance 的互斥在 Tauri 框架 init 深处才拿 (实测 9/23 装机:
    //   两个实例启动只差 1s, 双双还没爬到插件初始化 → 各自建锁双双通过 = 双开)。
    //   内核 mutex 在 run() 第一毫秒占坑 = 串行化点, 窗口期物理为零; 持有到进程退出 (故意不关)。
    //   检测到已有实例: 尽力把老窗口拎到前台, 然后立刻退出 (第二实例不做任何数据读写)。
    //   soak 挂机测试模式豁免 (它本来就要求先退常驻实例, 早期退出会骗过测试判活)。
    if !crate::soak::enabled() {
        early_single_instance_or_exit();
    }
    // v5.7.9 (老板 9/12 "聊天会导致zcode卡死"): bot 是后台自动化, OCR/模板扫描的 CPU 尖峰
    //   不该跟老板前台应用 (ZCode/微信) 抢核 — 整进程降到低于正常优先级, 前台永远先调度。
    //   WER AppHang_ZCode ×5 与 bot 聊天爆发时段吻合 (9/12 02:10/02:17), 此为无副作用缓解。
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS,
        };
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
    }
    // v5.8.13 装机轮真机实证修复 (9/14): 双层 data/data 迁移 (素材/profiles/quota_state)
    //   必须早于一切额度/画像/素材读写。原先挂在启动后台线程里 (OCR 加载之后才走到),
    //   而窗口早已 show, webview 首个额度 invoke 抢先把默认 quota_state.json 写进根层;
    //   迁移按"新层为准"把真账本当旧数据归档 → 客户升级后额度清零 (真机复现, 账本已手工恢复)。
    //   提到 run() 最顶: 此刻无窗口/无线程/无 IPC, 物理上不可能被抢跑。
    //   runtime_log 尚未 init, 但 run() 内早于 init 调 warn 已有先例 (下方 [input] 自检)。
    for line in crate::media::migrate_legacy_data_layer() {
        eprintln!("{}", line);
        crate::runtime_log::warn(&line);
    }
    for line in crate::media::media_migrate_layout() {
        eprintln!("{}", line);
        crate::runtime_log::warn(&line);
    }
    // v5.8.13 装机轮根修 (9/14 真机实证): 额度加载同样必须早于一切消费者 —
    //   webview [p4] 检查/首轮 reply_blocked 会在后台 init 走到第 4.6 步之前调用
    //   roll_if_needed; 若此时 QUOTA 还是内存默认态, 会把零账本落盘覆盖真账本
    //   (完整机理见 limits.rs LOADED 闸注释)。小文件读取, 放这里零成本。
    crate::limits::limits_load();
    // v5.6.1 P0-3 (老板目标模式): 测试挂机模式走纯 headless — 不创建窗口/不碰微信/
    //   不连云端 (端点指向进程内 mock), 挂真实原生服务层 (quota tick/pipeline/看门狗)。
    //   必须在 tauri Builder 之前: 正式实例同标识运行时 WebView2 UDF 被锁, 窗口创建即失败。
    if crate::soak::enabled() {
        crate::soak::run_headless();
        return;
    }
    // v5.8.10 (老板 9/13 客户反馈"装了软件之后 Win+A / 截屏快捷键失灵"):
    //   先把上次运行可能残留的"粘键"清掉 —— 我们抢前台时注入过 Alt, 而 panic=abort 下
    //   一旦在按下/松开之间崩掉, 修饰键会永久停在按下态, 用户系统级快捷键随之失灵。
    //   放在最前面: 越早清越好, 且必须在任何键鼠注入之前。
    crate::input::release_all_modifiers();
    crate::runtime_log::warn("[input] 启动自检: 已补发全部修饰键 KEYUP (清残留粘键)");
    // v5.9.2 同类兜底 (老板 9/17 "语音有气泡没声音"整改): 语音发送期间会把**默认录音设备**
    //   临时切到虚拟声卡, 正常路径由 RAII 还原; 但 panic=abort 下若在录制窗口内崩掉/被强杀,
    //   Drop 不跑 → 客户机默认录音会一直停在虚拟声卡 (对方听不到店主说话)。
    //   这里查上次是否留下还原标记, 有就立刻还原。与上面清粘键同一时机 (越早越好)。
    if let Some(line) = crate::audio_endpoint::restore_if_leftover() {
        crate::runtime_log::warn(&line);
    }
    // v5.7.7: config.json 已移出安装包资源(防升级覆盖用户登录/设置); 全新安装缺失则种子写入默认。
    //   必须在任何 auth/AI 读盘前 (persona_migrate 之前)。
    crate::ai::ensure_config_seed();
    // v5.6.1 (老板 9/7 "基础人设是空的"): 出厂人设迁移必须最先跑 —
    //   AI_CLIENT 是 Lazy, 任何后续代码第一次碰它就会把 persona.json 灌进缓存
    crate::ai::AiClient::persona_migrate_v561();
    // v5.7.0 (老板 9/7 拍板): 启动带 --update 标志 → 清理 pending 缓存 (NSIS 装完回调)
    handle_self_update_cli_flag();
    // v5.7.0: 启动异步自检云端更新 (不阻塞 UI, 写缓存 data/pending_update.json)
    spawn_startup_update_check();
    // 12-06 老板令: 启动补齐企微内置系统号默认黑名单 (缺失/旧档补缺, 用户条目保留)。
    //   main_loop 那份在主循环首帧才走; 这里在 Builder 起跑前先把档落好, 双保险不改写语义。
    {
        let bl_wc = crate::screenshot::data_path("blacklist_wecom.json");
        if !bl_wc.exists() {
            match crate::whitelist::ensure_wecom_default_blacklist(bl_wc.to_string_lossy().as_ref()) {
                Ok(true) => crate::runtime_log::warn("[whitelist] 启动补齐企微内置系统号默认黑名单 (13 号)"),
                Ok(false) => {}
                Err(e) => crate::runtime_log::err(&format!("[whitelist] 企微默认黑名单补齐失败: {e}")),
            }
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())  // A42: 升级场景 Toast 通知真人老板
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // 老板 8/18 11:00+ 拍板 4 大需求 #1: 第二实例通知老实例, 老实例 show + 退
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                focus_window_no_keys(&window);
                let _ = window.unminimize();
            }
        }))
        .plugin(tauri_plugin_shell::init())
        // 老板 8/25 12:33+ 拍板: 点 X 不直接退出, 让用户选最小化/退出 (保存喜好)
        .on_window_event(|window, event| {
            // v5.6: 每次移动/缩放后保存位置 (debounce 到 800ms 避免拖动时疯狂写盘)
            if let tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) = event {
                // A45: 登录小窗模式不写 window_geom, 防小窗尺寸覆盖主窗尺寸记忆
                if LOGIN_MODE.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                use tauri::Manager;
                let label = window.label().to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    if let Some(app) = APP_HANDLE.lock().ok().and_then(|g| g.clone()) {
                        if let Some(w) = app.get_webview_window(&label) {
                            // v5.37: 最小化瞬间 (800ms debounce 窗口期内) outer=(-32000,160x28)
                            //   幽灵值, 拒写 — 双保险 (读侧 geom_sane 也在)
                            if w.is_minimized().unwrap_or(false) {
                                crate::runtime_log::info("[window] 最小化中, 跳过 window_geom 写盘");
                                return;
                            }
                            if let (Ok(pos), Ok(size)) = (w.outer_position(), w.outer_size()) {
                                if !geom_sane(pos.x, pos.y, size.width, size.height) {
                                    crate::runtime_log::warn(&format!(
                                        "[window] 幽灵几何 ({},{}) {}x{}, 拒写 window_geom",
                                        pos.x, pos.y, size.width, size.height
                                    ));
                                    return;
                                }
                                write_window_geom(&WindowGeom {
                                    x: pos.x, y: pos.y, w: size.width, h: size.height,
                                });
                            }
                        }
                    }
                });
            }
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
            // MERGE-20261130 阶段2e: 双端独立监控开关
            monitor_start,
            monitor_stop,
            monitor_lines,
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
            kb_manual_update,
            kb_business_list,
            kb_business_add,
            kb_business_update,
            kb_business_remove,
            kb_business_import_file,
            kb_business_export_to,
            kb_auto_entry_remove,
            kb_auto_entry_update,
            kb_pack_apply,
            kb_pack_unload,
            kb_pack_list_available,
            kb_pack_active,
            kb_pack_entries,
            kb_pack_entry_edit,
            kb_pack_entry_add,
            kb_pack_entry_delete,
            kb_pack_set_persona,
            kb_pack_reset_persona,
            kb_pack_set_generic_persona,
            kb_pack_state_info,
            report_pack,
            open_report_dir,
            open_feedback_mailto,
            open_update_download_url,
            open_vbcable_download,
            kb_suggest_list,
            kb_suggest_adopt,
            kb_suggest_ignore,
            fact_pending_list,
            fact_pending_count,
            fact_confirm,
            fact_edit,
            fact_discard,
            fact_discard_doc,
            chat_csv_scan,
            chat_csv_distill,
            cache_stats,
            cache_clear,
            trace_recent,
            feed_log,
            feed_update_reply,
            feed_save_kb,
            feed_summary,
            sched_list,
            sched_save,
            sched_delete,
            sched_toggle,
            sched_names_get,
            sched_names_save,
            sched_contacts,
            sched_test_send,
            sched_runs,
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
            pay_get_quote,
            pay_get_license,
            referral_summary,
            referral_bind,
            pay_redeem_code,
            pay_get_orders,
            persona_list,
            persona_active,
            persona_set_active,
            persona_save_custom,  // v3.1
            persona_delete_custom,  // v3.1
            vision_describe,
            media_transcribe,
            send_image,
            send_file,
            wl_load,
            wl_get,
            wl_save,
            wl_check,
            rules_get,    // P12-A/B: 业务规则
            rules_save,   // P12-A/B: 业务规则
            bl_load,
            bl_get,
            bl_save,
            bl_check,
            manual_pending_list,   // 2026-12-04 老板令: 人工接待面板
            manual_pending_resume, // 「AI 继续接待」(可带人工总结注入上下文)
            manual_hold_msgs,      // 恢复对话框参考区 (让位期间的客户消息)
            manual_voice_enabled,
            set_my_nickname,
            get_my_nickname,
            // A27 (老板拍板 D8): 回复节奏挡位
            set_reply_pace,
            get_reply_pace,
            set_reply_mode,
            get_reply_mode,
            set_auto_send,
            get_auto_send,
            // 12-04 (老板拍板「拆条做成开关」): 拟人拆条, 默认关
            set_split_bubbles,
            get_split_bubbles,
            stats_get,
            stats_save,
            stats_load,
            updater_check,
            updater_check_default,
            updater_get_cached_update,
            // 终审 9/22: 无方向闸的 updater_download_and_install 已撤出注册表 (9/21 降级闸留过的后门)。
            //   更新只能走 guarded 版 (内含 is_newer 终验), 内部函数改名 _inner 不再是 command。
            updater_download_and_install_guarded,
            updater_progress,
            updater_clear_cached_update,
            get_app_version,
            // A16(老板 9/3): kb_search_unified + 内置 KB 5 命令已删 (内置 KB 整体移除)
            kb_auto_list,
            kb_auto_count,
            kb_auto_load,
            kb_auto_save,
            kb_auto_remove,
            kb_auto_clear,
            // A40: 词库坐标检索
            kb_embed_count,
            kb_embed_rebuild,
            kb_embed_search,
            // A41: 规则页演练 (dry-run 不烧 token)
            kb_dry_run,
            // F1: 会话导出 CSV
            history_export_csv,
            open_exports_dir,
            // F2: KB 时效提醒
            kb_stale_count,
            kb_stale_ack_all,
            // F4: KB 冲突检测
            kb_conflict_list,
            kb_conflict_resolve,
            llm_summarize_to_kb,
            media_load,
            media_list,
            media_upload,
            media_send_set_desc,
            media_send_suggest_desc,
            limits_status,
            cloud_quota_fetch,
            gzh_tenants_list,
            gzh_industries,
            gzh_published,
            gzh_kb_sync,
            gzh_tenant_save,
            gzh_tenant_delete,
            gzh_web_ticket,
            limits_ack,
            media_delete,
            media_set_default,
            profiles_list,
            profile_get,
            profile_set_user,
            profile_set_ai,
            profile_generate_ai,
            profile_delete,
            calibrate_screen,
            check_rect_changed,
            run_now,
            run_now_cooldown_ms,
            bot_status,
            // X 关闭弹窗 (老板 8/25 12:33+ 拍板)
            get_close_behavior,
            set_close_behavior,
            close_confirm,
            // DEBUG 工具 (老板 8/26 21:33+ 拍板; 12-02 复核审计: 正式包整个命令不注册)
            #[cfg(debug_assertions)]
            debug_force_row1_click,
            // 套餐状态 (老板 8/26 12:59 拍板)
            license_status,
            license_refresh,
            // v5.6 紧凑面板 (老板 8/31 02:14+ 拍板 A)
            set_always_on_top,
            get_always_on_top,
            // v5.7 折叠侧栏同步缩窗口
            set_window_size,
            // A45 登录页瘦身: 未登录小窗 / 登录成功恢复主窗
            set_login_mode,
            // 老板 9/8: 物流轨迹查询 (前端手动查件也走同一条云端代理)
            express_query,
            weather_get_city,
            weather_set_city,
            weather_test,
            // v5.9.0 老板 9/16 拍板: 声音复刻 — 录制我的声音 (录音/实时电平/导入/素材回显)
            voice_list_mics,
            voice_record_start,
            voice_record_status,
            voice_record_stop,
            voice_record_cancel,
            voice_import_file,
            voice_material_info,
            voice_enroll,
            voice_say,
            voice_profile_get,
            voice_profile_set,
            ime_status,
            ime_enable,
            ime_repair,
            voice_test_send,
            voice_preview_play,
            voice_cable_available,
            install_vbcable,
            vbcable_pack_present,
            voice_qr_create,
            voice_qr_poll,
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
                focus_window_no_keys(&window);
            }
        }))
        .setup(|app| {
            // v5.6 (老板 8/31 拍板 A): 启动后恢复窗口位置/大小 (config.json.window_geom)
            if let Some(window) = app.get_webview_window("main") {
                apply_saved_geom(&window);
                // A45: 未登录且无有效记住密码 → show 之前先收成登录小窗 (防"先大后小"闪烁)
                let st = crate::auth::auth_status();
                let logged_in = st.get("logged_in").and_then(|v| v.as_bool()).unwrap_or(false);
                let remember_active = st.get("remember_active").and_then(|v| v.as_bool()).unwrap_or(false);
                if !logged_in && !remember_active {
                    set_login_mode_impl(&window, true);
                }
                // A22(老板 9/3): visible=false 启动隐藏, 尺寸恢复完再显示 — 消除"先大后对"闪烁
                let _ = window.show();
                // v5.8.26 (老板 9/16 "1 万台标准"): DPI/环境形态兑底 — show 后校验窗口真实形态。
                //   客户机实证 (9/16): 部分机器 (125%/150% 缩放 / 多显示器 / Win11) show 后窗口
                //   变成满屏且 decorations 丢失 (无最小化/最大化/关闭钮)。机制: tao/wry 在
                //   visible:false 创建 + show 的路径上, WM_DPICHANGED / 缩放重算可把窗口
                //   尺寸重置成屏幕大小; 本兑底不猜根因, 直接用 Win32 实测窗口 rect 对照预期:
                //   覆盖率超阈值或 decorations 丢 → 一次性强制回设计小窗 (700×780 逻辑像素,
                //   按当前显示器可用区钓鱼到 90%/82% 以内)。只在疑似异常时动作, 正常机器零变化。
                normalize_window_shape(&window);
                // v5.7.2: 禁用 tao set_focus (内部注 Alt 触发千问录音), 改零按键抢前台
                focus_window_no_keys(&window);
            }
            // v5.3.2 老板 8/25 18:10+ 拍板: 单实例锁 (双开 EXE 第二次应拒绝, 唤醒已开窗口)
            // tauri-plugin-single-instance: 第二次启动时回调本闭包, 不再创建新 EXE
            let app_handle_for_single = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let _ = app_handle_for_single;
            });

            // v5.2: 存 AppHandle 给 status 转发线程
            *APP_HANDLE.lock().unwrap() = Some(app.handle().clone());
            // v5.9.29 (老板 9/24 拍板): 静默自升级链 (引擎空闲才动手, 一进程一生一次)
            spawn_auto_upgrade();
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

            // v5.38.9 (老板 9/10 "我怕又死机了"): 崩溃现场保全 — 顺序不能变。
            //   ① 先读上轮结论 + 归档上轮 panic 原文 (只做记录, 不动任何业务状态)
            //   ② 再装本轮 panic 钩子 (必须在任何工作线程起来之前)
            //   ⚠ 上一轮 0xc0000005 那种死亡不走 panic 路径, 唯一线索就是 ① 的"未正常退出"结论。
            let crash_dir = crate::screenshot::rel_path("data");
            let prev_marker = crate::crashlog::begin_run(&crash_dir);
            let prev_crash = crate::crashlog::surface_previous(&crash_dir);
            if let Some(msg) = prev_marker {
                crate::runtime_log::err(&format!("[crash] {}", msg));
            }
            if let Some(text) = prev_crash {
                let total = text.lines().filter(|l| !l.trim().is_empty()).count();
                crate::runtime_log::err(&format!(
                    "[crash] 上次运行留下了 panic 现场 (共 {} 行, 已归档 data/crash-archive.log); 以下回灌前 40 行:",
                    total
                ));
                for line in text.lines().filter(|l| !l.trim().is_empty()).take(40) {
                    crate::runtime_log::err(&format!("[crash] {}", line));
                }
            }
            crate::crashlog::install(crash_dir);

            // v5.38.9 自检开关 (只诊断用, 不设变量=零影响): 故意 panic 一次, 验证
            //   "崩溃现场保全"这条链在真机上真的工作 (钩子落盘 → 下次启动报未正常退出 + 回灌原文)。
            //   光靠单测说"应该能行"不够 —— 记忆里那条教训就是"单测全过 ≠ 真机可用"。
            //   设了它进程会真的死掉, 这是验证取证链唯一诚实的办法。
            if std::env::var("WEIKEAI_CRASH_SELFTEST").as_deref() == Ok("panic") {
                crate::runtime_log::err(
                    "[crash] 自检开关 WEIKEAI_CRASH_SELFTEST=panic 已开: 即将在独立线程故意 panic (验证取证链, 非真实故障)",
                );
                std::thread::spawn(|| {
                    panic!("WEIKEAI_CRASH_SELFTEST 故意 panic — 用于验证崩溃现场是否落盘");
                });
            }

            // 9/11 老板拍板·官方表情指令真机探测: WEIKEAI_EMOJI_PROBE=1 → 只向「文件传输助手」
            //   逐个发候选指令, OCR 读回判转换, 白名单写 data/emoji_whitelist.json 后退出。
            //   红线前置: 微信前台 + 当前会话 OCR 复核=文件传输助手, 否则中止不乱发。
            //   注意: 需先退出常驻微客AI 再跑 (单实例互斥 + 防双进程抢微信窗口)。
            if std::env::var("WEIKEAI_EMOJI_PROBE").as_deref() == Ok("1") {
                crate::runtime_log::err(
                    "[emoji-probe] 探测模式 (WEIKEAI_EMOJI_PROBE=1): 只向「文件传输助手」发测试指令",
                );
                crate::emoji_codes::run_probe_and_exit();
            }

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
                                focus_window_no_keys(&w);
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
                                    focus_window_no_keys(&w);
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

                // v5.8.4 (老板 9/12 "任务栏图标不对"+历史残留快捷方式): 一次性维护
                //   清掉指向旧安装位/诊断位/测试位的开始菜单快捷方式 + 托盘图标提为任务栏常显
                //   放在后台线程第一件事, 不挡启动; 幂等; 失败只记 WARN
                crate::legacy_cleanup::run_once();

                // v5.4.4 (老板 8/29 14:10+ 铁令): 删除"启动后 6s 自动 row1 click"调试代码
                //   无新消息也点击微信窗口会把微信弹到前台 (违反"没有新消息触发不允许激活微信")
                //   且点击内部窗口是任务栏点击之外的激活方法 (违反"只允许点击任务栏图标")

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
                // A29: pending 事实卡 (核对向导数据源)
                crate::fact_card::pending_load();
                // A30-D12: 语义缓存加载 (过期条目启动即清)
                crate::semantic_cache::load();

                // A16(老板 9/3 拍板): 内置 KB (goutoujunshi 38 + business 25 / kb_unified.json) 不再加载,
                //   data/kb_unified.json 文件保留在磁盘上不删 (可随时回滚 git/备份)
                // A13(老板 9/2 拍板 A): 行业 KB 套包 — base 常驻 + pack_state.json 恢复激活包
                //   错误已在 boot 内部处理 (一切失败只 warn, 不阻塞启动)
                crate::kb_pack::boot();
                // 大脑上云 (v5.9.19, 老板 9/20 拍板): DPAPI 缓存回放 + 云端配置/语料后台刷新。
                //   必须在 kb_pack::boot 之后 (语料落盘重载要覆盖 dir 初载); 决策模式随取随判。
                crate::cloud_brain::init();
                // A13-2(老板 9/3 拍板): 未命中成长闭环候选加载 (失败只 warn, 不阻塞)
                crate::kb_suggest::boot();
                // v5.5.4: 额度结算降级为 30 分钟后台 tick (回复链路零锁, 老板令: 多发几十条无所谓)
                crate::limits::quota_tick_once();
                crate::limits::start_quota_tick();
                // v5.9.91 (老板 12-08 拍板): 行为统计心跳上报 — 当日 fires/replies/kb_hits 每 30 分钟
                //   POST /api/heartbeat 落 Heartbeats 表 (修该表自建成以来 0 行、运营看不到客户用量)
                crate::heartbeat::start_heartbeat_tick();
                // v5.9.42 定时主动发送: 任务装载 + 错过标记 (老板拍板: 不补发) + 30s 扫描线程
                crate::scheduled::boot();
                // v5.5.5: 客户机首启自注册「微客 AI 输入」(幂等, 后台线程不阻塞)
                crate::ime_register::boot_register();

                // A44 (商业发布审计): 用户数据每日自动备份 — 商业产品丢 KB/配置是大事故
                //   备份 data/{kb_general,kb_auto,persona,rules,stats}.json → data/backup/YYYY-MM-DD/
                //   保留最近 7 份, 更早的启动时清理; 失败只 warn 不阻塞
                {
                    let files = ["kb_general.json", "kb_auto.json", "persona.json", "rules.json", "stats.json"];
                    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
                    let backup_dir = crate::screenshot::data_path(&format!("backup/{}", date));
                    let mut backed = 0usize;
                    for f in files {
                        let src = crate::screenshot::data_path(f);
                        if src.exists() {
                            let _ = std::fs::create_dir_all(&backup_dir);
                            if std::fs::copy(&src, backup_dir.join(f)).is_ok() { backed += 1; }
                        }
                    }
                    // 清理 7 天前的备份目录
                    if let Ok(rd) = std::fs::read_dir(crate::screenshot::data_path("backup")) {
                        let cutoff = chrono::Local::now() - chrono::Duration::days(7);
                        for entry in rd.flatten() {
                            if let Some(name) = entry.file_name().to_str() {
                                if chrono::NaiveDate::parse_from_str(name, "%Y-%m-%d")
                                    .map(|d| d.and_hms_opt(0,0,0).map(|t| t.and_utc().timestamp() < cutoff.timestamp()).unwrap_or(false))
                                    .unwrap_or(false) {
                                    let _ = std::fs::remove_dir_all(entry.path());
                                }
                            }
                        }
                    }
                    if backed > 0 {
                        crate::runtime_log::warn(&format!("[backup] 每日备份 OK: {} 份 → data/backup/{}", backed, date));
                    }
                }

                // A40 (老板 9/4 拍板): 词库坐标检索初始化 + 后台 backfill
                //   老板拍板: 双路并行取高分, 关键词 + embedding 都跑, 较高分胜出
                //   embedding 走云端 DashScope text-embedding-v3 (客户端零 key)
                //   降级: 远程失败/超时静默返空, 上层走纯关键词
                crate::kb_embedding::ensure_table();
                // 后台线程 backfill (v5.9.37 老板拍板 1+3): 改**批量**嵌入 (32 条/批,
                //   云端本就支持), 108 次请求撞限流的 11 分钟 → 4 次请求秒级完成;
                //   每批 emit 进度事件, 前端显示"词库同步中 (不影响使用)"。
                std::thread::spawn(|| {
                    let app = APP_HANDLE.lock().unwrap().clone();
                    let app2 = app.clone(); // 闭包一份, 完成事件用另一份
                    let progress: crate::kb_embedding::BackfillProgress = Box::new(move |done, total| {
                        if let Some(h) = &app {
                            let _ = h.emit("kb_backfill_progress", serde_json::json!({
                                "done": done, "total": total,
                            }));
                        }
                    });
                    let (total, done) = crate::kb_embedding::backfill_batch(Some(&progress));
                    if let Some(h) = &app2 {
                        let _ = h.emit("kb_backfill_progress", serde_json::json!({
                            "done": done, "total": total, "finished": true,
                        }));
                    }
                    crate::runtime_log::info(&format!(
                        "[init] A40 embedding backfill done: {}/{} (batch)",
                        done, total
                    ));
                });

                // A13(老板 9/2 19:38 拍板): few-shot 加载整体删除 (模块已删)
                // v5.35.1 (老板 9/1 12:53+ 铁令): 不再在客户端持有 key, 全部走云端代理
                //   删除 v5.35 的 key_pool 加载 (key_pool.rs 已删, 不再调 load_from_config)

                // v5.34.1 (老板 9/1 11:46+ 拍 A): init 全部完成后 emit "kb_ready" 事件
                //   旧版: 前端 onMount → loadKb() → invoke("kb_builtin_list") 早于后端 init → 拿到空 list → UI 永远显示 0
                //   修: 后端 init 完 emit 事件 → 前端 listen 自动 refreshKb() → UI 立刻显示 38+25
                if let Some(app_handle) = APP_HANDLE.lock().unwrap().clone() {
                    let _ = app_handle.emit("kb_ready", ());
                    crate::runtime_log::info("[init] 已 emit 'kb_ready' 事件 → 前端 refreshKb");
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
                // P1-7 (12-04 双线拆档): 企微线独立名单 (文件不存在 = 正常空档, 只记 info)
                {
                    let t = crate::target::Target::WeCom;
                    let wlp = crate::screenshot::data_path("whitelist_wecom.json");
                    match crate::whitelist::wl_load_for(t, wlp.to_string_lossy().as_ref()) {
                        Ok(()) => crate::runtime_log::info(&format!("[init] 白名单·企微 loaded: {}", wlp.display())),
                        Err(e) if wlp.exists() => crate::runtime_log::warn(&format!("[init] 白名单·企微 FAIL: {}", e)),
                        Err(_) => crate::runtime_log::info("[init] 白名单·企微 无档案 (首启空档)"),
                    }
                    let blp = crate::screenshot::data_path("blacklist_wecom.json");
                    match crate::whitelist::bl_load_for(t, blp.to_string_lossy().as_ref()) {
                        Ok(()) => crate::runtime_log::info(&format!("[init] 黑名单·企微 loaded: {}", blp.display())),
                        Err(e) if blp.exists() => crate::runtime_log::warn(&format!("[init] 黑名单·企微 FAIL: {}", e)),
                        Err(_) => crate::runtime_log::info("[init] 黑名单·企微 无档案 (首启空档)"),
                    }
                }

                // 2026-12-04 老板令: 人工接待状态机回填 (重启不丢待人工名单)
                if let Err(e) = crate::manual_takeover::load() {
                    crate::runtime_log::warn(&format!("[init] manual_pending 回填失败(不算致命): {}", e));
                }

                // 4) 素材索引 (OCR+PDF+LLM 总结 后可发图发文件)
                //    v5.8.13 装机轮修复: 双层 data/data 迁移 (素材/profiles/quota) 已提到
                //    run() 最顶 (先于窗口/线程/IPC, 根因注释见彼处) — 此处只做加载
                match crate::media::media_load() {                    Ok(n) => {
                        eprintln!("[init] 素材 loaded: {} items", n);
                        crate::runtime_log::info(&format!("[init] 素材 loaded: {} items", n));
                    }
                    Err(e) => {
                        eprintln!("[init] 素材 FAIL: {}", e);
                        crate::runtime_log::err(&format!("[init] 素材 FAIL: {}", e));
                    }
                }

                // 4.5) A33 双库: 发送库索引 (只登记不学习, 供 [SEND_FILE] 外发)
                match crate::media::media_send_load() {
                    Ok(n) => {
                        crate::runtime_log::info(&format!("[init] 发送库 loaded: {} items", n));
                    }
                    Err(e) => {
                        crate::runtime_log::err(&format!("[init] 发送库 FAIL: {}", e));
                    }
                }

                // 4.7) v5.38.8: 素材库对账 (名字/默认标记/文件在位/绝对路径) — WARN 级, release 可观测:
                //   老板真机上一眼看出"库里有几张图、叫什么、文件是不是真在", 不再出现
                //   "UI 看着有、bot 那边没有"的扯皮
                for line in crate::media::media_reconcile_report() {
                    crate::runtime_log::warn(&line);
                }

                // 4.6) M2 分层限额: 额度状态加载 — v5.8.13 装机轮已提到 run() 最顶
                //    (先于窗口/线程/IPC; 根因与机理见 run() 顶部及 limits.rs LOADED 闸注释)

                // 4.7) v5.8.9 根治"history 表无限增长": 启动后台线程按保留策略裁一次
                //      (缺省 365 天 / 20 万行; config.json 可覆盖, 都设 0 = 不裁)
                //      放后台线程: VACUUM 可能耗时, 绝不拖慢启动
                let _ = std::thread::Builder::new()
                    .name("history-prune".into())
                    .spawn(|| {
                        std::thread::sleep(std::time::Duration::from_secs(20)); // 让启动流程先跑完
                        crate::history_store::HISTORY.maintenance_prune();
                        // v5.9.13 (老板 9/19 令): 启动自愈 — 场景性碎片教材清池
                        //   ("这图19:13是电脑版微信界面…" 家族, 判据见 ai::textbook_junk_hit;
                        //   升级到本版即自动清, 两台 AI 互聊留下的脏教材不再等人工)
                        match crate::history_store::HISTORY.purge_junk_textbook() {
                            Ok((0, total)) => crate::runtime_log::warn(&format!(
                                "[history_store] 教材垃圾检查完成: 0 / {} 条命中指纹, 无需清理",
                                total
                            )),
                            Ok((n, total)) => crate::runtime_log::warn(&format!(
                                "[history_store] 教材垃圾已清: {}/{} 条 (这图/配图/撤回/时间戳叙述类)",
                                n, total
                            )),
                            Err(e) => {
                                crate::runtime_log::warn(&format!("[history_store] 教材垃圾清理失败: {}", e))
                            }
                        }
                    });

                // 5) 联系人画像加载 (v3.1 老板 8/28 拍"完整全部执行并检验")
                match crate::profile::profiles_load() {
                    Ok(n) => {
                        eprintln!("[init] 联系人画像 loaded: {} profiles", n);
                        crate::runtime_log::info(&format!("[init] 联系人画像 loaded: {} profiles", n));
                    }
                    Err(e) => {
                        eprintln!("[init] 联系人画像 FAIL: {}", e);
                        crate::runtime_log::err(&format!("[init] 联系人画像 FAIL: {}", e));
                    }
                }

                // 6) v5.9.7 (老板 9/17 铁令, 客户实报"还在安装的时候就开始点击微信了"):
                //    **绝不自动启动智能监控**。旧版这里(以及下面那段 15s 守护线程)只要发现微信进程
                //    就自动把监控拉起来 —— 于是"装完自动启动的软件"在用户还没登录、还没点「开始运行」
                //    的时候就开始读屏/点微信/回消息, 客户直接炸毛。
                //    现在的口径 (与界面帮助页写的一致): 每次打开软件都要用户**自己点「开始运行」**,
                //    软件才动一个字节; 不点 = 纯静态程序 (只加载素材/知识库)。
                //   版本号取编译期常量 (v5.9.11 修): 原先是硬编码 "v5.9.10", 每出一个版本
                //   这行日志就跟实际版本对不上, 排查时容易被误导成"装的还是旧版"。
                crate::runtime_log::warn(&format!(
                    "[init] v{}: 不自动启动监控 — 等用户登录后手动点「开始运行」(老板 9/17 铁令)",
                    env!("CARGO_PKG_VERSION")
                ));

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

                // 1) 智能监控线程 (poll + COM)
                eprintln!("[WechatAIBot-Rust] 停止智能监控...");
                if let Err(e) = event_source::try_stop() {
                    eprintln!("[WechatAIBot-Rust] 智能监控 stop 失败: {}", e);
                    crate::runtime_log::warn(&format!("[shutdown] 智能监控 stop 失败: {}", e));
                } else {
                    crate::runtime_log::info("[shutdown] 智能监控已停止");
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

                // 5) v5.38.9: 打"正常退出"标 — 下次启动就不报"上轮未正常退出"。
                //    放在清理最后: 前面任何一步崩掉/挂掉都不该被记成正常退出。
                crate::crashlog::mark_clean_exit_here();

                eprintln!("[WechatAIBot-Rust] 退出清理完成");
                crate::runtime_log::info("[shutdown] 退出清理完成");
            }
        });
}

// ===== v5.6.1 P0-1 (老板目标模式 9/7): invoke 参数校验单测 (发送库末闸) =====
#[cfg(test)]
mod send_gate_tests {
    use super::*;

    #[test]
    fn guard_local_path_confines_to_program_dir() {
        // P1-15 回归: kb_load/kb_auto_*/wl_load/bl_load 这些吃"任意路径"的命令必须被收口。
        //   原实现直接把调用方给的路径交给 fs::read/write → webview 侧可读任意文件、
        //   在任意可写位置落 JSON。现在只允许程序目录内, 且拒 `..`。
        // 前端真实调用的就是这条相对路径, 必须放行 (否则会把功能改坏)
        assert!(guard_local_path("data/kb_general.json").is_ok(), "data/ 相对路径必须放行");
        // 穿越
        assert!(guard_local_path("data/../../../../Windows/System32/config/SAM").is_err(), ".. 必须拒");
        // 目录外的绝对路径
        assert!(guard_local_path(r"C:\Windows\System32\drivers\etc\hosts").is_err(), "程序目录外绝对路径必须拒");
        // 空
        assert!(guard_local_path("   ").is_err(), "空路径必须拒");
    }

    #[test]
    fn test_gate_rejects_absolute_path_outside_data_dir() {
        // 系统目录任意 exe → 不在数据目录内, 必须拒绝
        let r = gate_sendable_path(r"C:\Windows\System32\cmd.exe");
        assert!(r.is_err(), "数据目录外路径必须拒绝: {:?}", r);
    }

    #[test]
    fn test_gate_rejects_traversal() {
        // 相对路径含 '..' → 防穿越拒绝 (在在册检查之前)
        let r = gate_sendable_path("data/media_send/../../secret.txt");
        assert!(r.is_err(), "含 '..' 路径必须拒绝: {:?}", r);
    }

    #[test]
    fn test_gate_rejects_unregistered_send_library_item() {
        // 路径在发送库目录内但不在册 (测试进程旁无 index.json) → 末闸拒绝
        let r = gate_sendable_path("data/media_send/never_uploaded.png");
        assert!(r.is_err(), "不在册素材必须拒绝: {:?}", r);
    }
}

// ===== 9/22 安全审计 4 项修复的单测: media_upload / ocr_init / voice_import_file 路径收口 + 更新器防降级复检 =====
#[cfg(test)]
mod path_guard_audit_tests {
    use super::*;

    // ---------- ① media_upload (高) ----------
    #[test]
    fn media_upload_guard_allows_in_dir_allowed_ext() {
        // 程序目录内 + 白名单扩展名 → 放行 (前端真实走 data/ 相对路径, 不能改坏功能)
        assert!(
            guard_media_upload_path("data/kb_general_upload_probe_922.pdf", false).is_ok(),
            "data/ 相对路径 + .pdf 必须放行"
        );
        assert!(
            guard_media_upload_path("data/media_upload_probe_922.png", false).is_ok(),
            "图片扩展名必须放行"
        );
    }

    #[test]
    fn media_upload_guard_rejects_traversal_and_outside_dir() {
        // 穿越
        let r = guard_media_upload_path("data/../../../../Windows/System32/drivers/etc/hosts", false);
        assert!(r.is_err(), ".. 穿越必须拒: {:?}", r);
        // 程序目录外绝对路径 (webview 失陷指到系统文件 → 任意文件外传原语)
        let r = guard_media_upload_path(r"C:\Windows\System32\drivers\etc\hosts", false);
        assert!(r.is_err(), "程序目录外绝对路径必须拒: {:?}", r);
        // 空
        assert!(guard_media_upload_path("   ", false).is_err(), "空路径必须拒");
        // 错误文案是友好版 (不透出内部目录语义)
        let e = guard_media_upload_path(r"C:\Windows\win.ini", false).unwrap_err();
        assert!(e.contains("出于安全考虑"), "错误应为友好提示: {}", e);
    }

    #[test]
    fn media_upload_guard_rejects_non_whitelisted_extension() {
        // 目录内但扩展名不在 media.rs 支持面并集 → 拒 (双库都不认的类型没有正当上传理由)
        let r = guard_media_upload_path("data/evil_not_allowed_922.json", false);
        assert!(r.is_err(), ".json 必须拒: {:?}", r);
        let e = guard_media_upload_path("data/evil_not_allowed_922.json", false).unwrap_err();
        assert!(e.contains("不支持的文件类型"), "错误应指明类型问题: {}", e);
        // 无扩展名同样拒
        let r = guard_media_upload_path("data/no_extension_probe_922", false);
        assert!(r.is_err(), "无扩展名必须拒: {:?}", r);
        // exe 本体即便在程序目录内也拒 (白名单外)
        let r = guard_media_upload_path("WechatAIBot.exe", false);
        assert!(r.is_err(), ".exe 必须拒 (白名单外): {:?}", r);
    }

    // ---------- v5.9.38 来源拆分: 系统对话框挑的文件 = 用户已授权 ----------
    #[test]
    fn media_upload_dialog_source_allows_outside_dir_whitelisted_ext() {
        // 客户实报 9/27: 从桌面/下载挑 xlsx 被旧闸拒。对话框来源必须放行程序目录外
        // 白名单扩展名 (扩展名闸仍然生效)。
        assert!(
            guard_media_upload_path(r"C:\Users\someone\Desktop\价格表.xlsx", true).is_ok(),
            "对话框来源的桌面 xlsx 必须放行"
        );
        assert!(
            guard_media_upload_path(r"C:\Users\someone\Downloads\说明.pdf", true).is_ok(),
            "对话框来源的下载目录 pdf 必须放行"
        );
    }

    #[test]
    fn media_upload_dialog_source_still_rejects_traversal_and_bad_ext() {
        // 对话框来源不是免检: .. 穿越与白名单外扩展名照样拒
        let r = guard_media_upload_path(r"C:\data\..\..\Windows\win.ini", true);
        assert!(r.is_err(), "对话框来源 .. 穿越必须拒: {:?}", r);
        let r = guard_media_upload_path(r"C:\Users\someone\Desktop\evil.exe", true);
        assert!(r.is_err(), "对话框来源 .exe 必须拒: {:?}", r);
        let e = r.unwrap_err();
        assert!(e.contains("不支持的文件类型"), "错误应指明类型: {}", e);
    }

    // ---------- 聊天 CSV 导入守卫 (老板 12-05 两段式蒸馏; 白名单只有 csv) ----------
    #[test]
    fn chat_csv_guard_allows_csv_from_dialog_and_data_dir() {
        assert!(
            guard_chat_csv_path(r"C:\Users\someone\Desktop\wecom-20261205.csv", true).is_ok(),
            "对话框来源的桌面 csv 必须放行"
        );
        assert!(
            guard_chat_csv_path("data/chats/export.csv", false).is_ok(),
            "data/ 相对路径 csv 必须放行"
        );
    }

    #[test]
    fn chat_csv_guard_rejects_non_csv_and_traversal() {
        // 白名单只有 csv: exe/json/txt 一律拒 (与 media 闸各自独立)
        for bad in ["evil.exe", "notes.txt", "data/e.json", "no_ext"] {
            let dialog_path = format!(r"C:\Users\someone\Desktop\{}", bad);
            let r = guard_chat_csv_path(&dialog_path, true);
            assert!(r.is_err(), "{} 必须拒: {:?}", bad, r);
            assert!(r.unwrap_err().contains("CSV"), "错误应指明只收 CSV");
        }
        // 对话框来源也拒 .. 穿越
        let r = guard_chat_csv_path(r"C:\data\..\..\Windows\win.ini", true);
        assert!(r.is_err(), ".. 穿越必须拒: {:?}", r);
        // 非对话框来源程序目录外一律拒 (同 media 闸 9/22 口径)
        assert!(guard_chat_csv_path(r"C:\Users\someone\Desktop\chat.csv", false).is_err());
        // 错误文案是友好版
        let e = guard_chat_csv_path(r"C:\Windows\win.ini", false).unwrap_err();
        assert!(e.contains("出于安全考虑"), "错误应为友好提示: {}", e);
    }

    #[test]
    fn media_upload_non_dialog_source_outside_dir_still_rejected() {
        // 字符串拼接路径 (非对话框) 维持 9/22 原闸: 程序目录外一律拒 (防失陷 webview 乱指)
        let r = guard_media_upload_path(r"C:\Users\someone\Desktop\价格表.xlsx", false);
        assert!(r.is_err(), "非对话框来源程序目录外必须拒: {:?}", r);
        let e = r.unwrap_err();
        assert!(e.contains("出于安全考虑"), "错误应为友好提示: {}", e);
    }

    #[test]
    fn media_upload_guard_rejects_symlink() {
        // 文件本体是符号链接、目标在目录外: ①的父目录检查看不出来 → ③显式拒。
        // Windows 建符号链接要管理员/开发者模式, 没权限就跳过 (不能让 CI 红)。
        let data_dir = crate::screenshot::data_path("");
        let _ = std::fs::create_dir_all(&data_dir);
        let link = data_dir.join("symlink_probe_922.txt");
        let real = std::env::current_exe().unwrap(); // 真实存在的文件当链接目标
        let _ = std::fs::remove_file(&link);
        if std::os::windows::fs::symlink_file(&real, &link).is_err() {
            eprintln!("[skip] 无符号链接权限, 跳过 media_upload_guard_rejects_symlink");
            return;
        }
        let rel = "data/symlink_probe_922.txt";
        let r = guard_media_upload_path(rel, false);
        let e = r.as_ref().err().cloned();
        let _ = std::fs::remove_file(&link);
        assert!(r.is_err(), "符号链接文件必须拒: {:?}", r);
        let e = e.expect("符号链接必须返回错误");
        assert!(e.contains("链接"), "错误应提示是链接: {}", e);
    }

    // ---------- ② ocr_init (中) ----------
    #[test]
    fn ocr_models_dir_guard_allows_data_models() {
        // boot 初始化线程固定传 data_path("models"), 必须放行
        assert!(guard_ocr_models_dir("data/models").is_ok(), "data/models 必须放行");
    }

    #[test]
    fn ocr_models_dir_guard_rejects_traversal_and_outside_dir() {
        let r = guard_ocr_models_dir("data/../../../../evil_models");
        assert!(r.is_err(), ".. 穿越必须拒: {:?}", r);
        let r = guard_ocr_models_dir(r"C:\evil\onnx_models");
        assert!(r.is_err(), "程序目录外绝对路径必须拒: {:?}", r);
        assert!(guard_ocr_models_dir("").is_err(), "空目录必须拒");
    }

    // ---------- ③ voice_import_file (高) ----------
    #[test]
    fn voice_import_guard_allows_voice_dir() {
        // 真实录音目录 data\voice 内 → 放行 (文件不必存在, 校验的是父目录)
        assert!(
            guard_voice_import_path("data/voice/import_probe_922.wav").is_ok(),
            "data/voice/ 内路径必须放行"
        );
    }

    #[test]
    fn voice_import_guard_rejects_outside_voice_dir() {
        // 程序目录内但不在 data\voice → 拒 (任意程序目录文件读原语同样要收)
        let r = guard_voice_import_path("data/media/import_probe_922.wav");
        assert!(r.is_err(), "data\\voice 外必须拒: {:?}", r);
        // 错误带操作提示 (HINT)
        let e = guard_voice_import_path("data/config.json").unwrap_err();
        assert!(e.contains("data\\voice"), "错误应提示放进 data\\voice: {}", e);
    }

    #[test]
    fn voice_import_guard_rejects_traversal_and_outside_program_dir() {
        let r = guard_voice_import_path("data/voice/../../../Windows/win.ini");
        assert!(r.is_err(), ".. 穿越必须拒: {:?}", r);
        let r = guard_voice_import_path(r"C:\Users\Public\secret.wav");
        assert!(r.is_err(), "程序目录外绝对路径必须拒: {:?}", r);
        assert!(guard_voice_import_path("   ").is_err(), "空路径必须拒");
    }

    // ---------- ③.5 缓存清单回退必须重验签 (9/28 审计 P1-1) ----------
    #[test]
    fn fallback_manifest_requires_valid_sig() {
        use serde_json::json;
        let live = json!({
            "version": "5.9.23",
            "url": "https://dingdang.asia/microai/downloads/WeikeAI-v5.9.23-setup.zip",
            "changelog": "",
            "sha256": "35f7fcee4f8b79ae94a97cb42d1cbfe4b5bcf8a805d7c0da845ad064eacbbca6",
            "mandatory": false,
            "sig": "c5bq1A44Xlrozn3XfqXvVdyNYpb1qqVaVo7Wfq6yUYb45rKC57XRkVBUjtSRr/M7IVv/Ju/5Eck0fJK9GcgqBw=="
        });
        assert!(fallback_manifest(live.clone()).is_ok(), "线上真清单对必须放行 (公钥配对回归)");
        // 无 sig (攻击者手写 / 5.9.24 前存量) = 拒
        let mut nosig = live.clone(); nosig["sig"] = json!("");
        assert!(fallback_manifest(nosig).is_err(), "无签名缓存必须拒");
        // sha 被换而 sig 照抄 = 拒
        let mut forged = live.clone(); forged["sha256"] = json!("0000000000000000000000000000000000000000000000000000000000000000");
        assert!(fallback_manifest(forged).is_err(), "伪造 sha+真 sig 错配必须拒");
        // 结构不合 (缺字段) = from_value 拒
        assert!(fallback_manifest(json!({"url":"x"})).is_err(), "非法结构必须拒");
    }

        // ---------- ④ 更新器防降级复检 (中) ----------
    #[test]
    fn fresh_version_check_blocks_downgrade_and_equal() {
        let local = env!("CARGO_PKG_VERSION");
        // 比本地旧 → 拒 (服务端回滚场景)
        let e = ensure_fresher_than_local("0.0.1", local).unwrap_err();
        assert!(e.contains("不比当前"), "错误文案须与 guarded 方向闸一致: {}", e);
        assert!(e.contains("防降级"), "错误文案须含防降级说明: {}", e);
        // 与本地相同 → 拒 (同版本重装无新信息, 与 guarded 口径一致)
        assert!(ensure_fresher_than_local(local, local).is_err(), "同版本必须拒");
        // 空版本 (接口回脏数据) → is_newer=false → 拒
        assert!(ensure_fresher_than_local("", local).is_err(), "空远程版本必须拒");
        // 明显更大的版本 → 放行
        assert!(
            ensure_fresher_than_local("9999.0.0", local).is_ok(),
            "更高版本必须放行"
        );
    }
}

#[cfg(test)]
mod geom_sane_tests {
    use super::*;

    #[test]
    fn test_ghost_minimized_rect_rejected() {
        // 9/9 实测污染值: 最小化 → (-32000,-32000) 160x28
        assert!(!geom_sane(-32000, -32000, 160, 28), "幽灵矩形必须判无效");
        assert!(!geom_sane(100, 100, 160, 28), "尺寸过小必须判无效");
    }

    #[test]
    fn test_normal_rects_accepted() {
        assert!(geom_sane(622, 130, 752, 778));
        assert!(geom_sane(590, 140, 736, 739));
        assert!(geom_sane(-8, -8, 1936, 1048), "最大化负坐标是正常的");
    }
}
