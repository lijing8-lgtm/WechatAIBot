//! 语音发送链 (v5.9.0) — AI 文字回复 → TTS 音频 → 微信语音消息
//!
//! 9/16 PoC 全链实测通过 (D:\build_tmp\wx-voice-send.ps1, 文件传输助手 9 秒语音,
//! 微信自带"转文字"与喂入文本逐字一致)。本模块把同一条时序移植进 Rust:
//!   点输入框(拿焦点) → 右Alt按下(微信开始录音) → TTS 定向播进虚拟声卡 →
//!   右Alt松开(微信自动发送) → 补一次 KEYUP(防粘键)。
//!
//! 三条纪律 (9/16 老板明令 + 既有发送链纪律):
//!   1. **绝不切系统默认音频设备**。TTS 走 cpal 定向播进 CABLE Input (VB-Cable 的播放侧),
//!      微信从 CABLE Output (录音侧) 拿声音 —— 全程零默认设备切换, 老板电脑照常有声。
//!   2. 复用文字发送链同款安全闸: 必须微信前台 + ForegroundScope 作用域, 宁可不发不乱点。
//!   3. 右Alt 无论成败**必须补 KEYUP** (v5.8.13 修饰键残留教训; 千问录音事故就是右Alt)。

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const VK_RMENU: u16 = 0xA5;
const KEYEVENTF_EXTENDEDKEY: KEYBD_EVENT_FLAGS = KEYBD_EVENT_FLAGS(0x0001);
const KEYUP_FLAG: KEYBD_EVENT_FLAGS = KEYBD_EVENT_FLAGS(0x0002);

// 时序常量: 全部来自 9/16 实测通过的 PoC 参数, 未实测前不许改
const CLICK_SETTLE_MS: u64 = 450; // 点完输入框等焦点稳 (PoC: 120+40+点击+450)
const ALT_DOWN_LEAD_MS: u64 = 600; // 右Alt按下后等微信真正进入录音态
const ALT_TAIL_MS: u64 = 1200; // 播完再按住一会儿, 防尾字被截
const ALT_RELEASE_SETTLE_MS: u64 = 700; // 松开后等微信走发送流程
/// v5.9.2: 默认录音设备切到虚拟声卡后, 等 Windows/微信重新枚举端点。
///   实测切完立刻录音会有约 300-500ms 的端点重绑窗口, 这期间微信可能仍抓旧端点。
const CAPTURE_SWITCH_SETTLE_MS: u64 = 600;
/// v5.9.2: 虚拟声卡**录音侧**的名字片段 (VB-Cable 的录音端叫 "CABLE Output")。
const CABLE_CAPTURE_MATCH: &str = "CABLE Output";

// ==================== 定向播放 ====================
/// 找虚拟声卡的**播放侧**设备名 (CABLE In / VB-Audio)。找不到 = 客户机没装 VB-Cable,
/// 上层据此把语音开关降级并弹引导卡, 绝不 fallback 到默认设备出声 (那会让 AI 的话外放)。
pub fn find_cable_output_device() -> Option<String> {
    let host = cpal::default_host();
    let mut fallback_spdif = None;
    if let Ok(devs) = host.output_devices() {
        for d in devs {
            let name = d.name().unwrap_or_default();
            let lower = name.to_lowercase();
            if lower.contains("cable") || lower.contains("vb-audio") {
                return Some(name);
            }
            // 有些驱动把虚拟口叫 "SPDIF"/"Virtual Out", 备而不用 (第一优先仍是 CABLE)
            if fallback_spdif.is_none() && (lower.contains("virtual") || lower.contains("speaker virtual")) {
                fallback_spdif = Some(name);
            }
        }
    }
    fallback_spdif
}

struct PlayerState {
    queue: Mutex<VecDeque<f32>>,
    consumed: AtomicUsize,
    total: AtomicUsize,
}

/// v5.9.9 (老板 9/18 实测"语音开头 2-3 秒静音"): 预热式播放器。
///   旧序 = 按下录音键之后才 build_output_stream + play() — WASAPI 建流 + 虚拟声卡上电
///   要 1~2 秒, 微信从按键那一刻就在录音 → 开头实实在在录进 1~2 秒静音 + 600ms 前导。
///   修法: 按键**之前**就把流建好并跑起来 (回调从空队列取, 先输出静音),
///   按键后推入样本毫秒级出声 —— 建流冷启动整段藏在录音窗口之外, 开头只剩设计前导。
///   ⚠ 时序: prepare 会等回调真实开始跑 (最多 2s) 才返回, 保证返回即"热"。
pub struct PreparedPlayer {
    _stream: cpal::Stream,
    state: Arc<PlayerState>,
    dev_rate: u32,
    dev_ch: usize,
}

impl PreparedPlayer {
    /// 建流 + 启动 + 等回调真实运行 (虚拟声卡上电)。全程只碰指定播放设备, 不碰系统默认。
    pub fn prepare(device_name: &str) -> Result<PreparedPlayer, String> {
        let host = cpal::default_host();
        let mut device = None;
        if let Ok(devs) = host.output_devices() {
            for d in devs {
                if d.name().map(|n| n == device_name).unwrap_or(false) {
                    device = Some(d);
                    break;
                }
            }
        }
        let device = device.ok_or_else(|| format!("播放设备不在了: {device_name}"))?;
        let cfg = device
            .default_output_config()
            .map_err(|e| format!("播放设备不可用: {e}"))?;
        let dev_rate = cfg.sample_rate().0;
        let dev_ch = cfg.channels() as usize;

        let st = Arc::new(PlayerState {
            queue: Mutex::new(VecDeque::new()),
            consumed: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
        });
        let st2 = st.clone();
        let stream = device
            .build_output_stream(
                &cfg.clone().into(),
                move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    let mut q = st2.queue.lock();
                    for frame in out.chunks_mut(dev_ch) {
                        let v = q.pop_front().unwrap_or(0.0);
                        st2.consumed.fetch_add(1, Ordering::Relaxed);
                        for c in frame.iter_mut() {
                            *c = v;
                        }
                    }
                },
                |e| crate::runtime_log::warn(&format!("[voice-out] 预热流错误: {e}")),
                None,
            )
            .map_err(|e| format!("建播放流失败: {e}"))?;
        stream.play().map_err(|e| format!("启动播放失败: {e}"))?;

        // 等回调真的在跑 (虚拟声卡上电完成) — 最多 2s, 这是冷启动的最后一环
        let t0 = std::time::Instant::now();
        let mut hot = false;
        while t0.elapsed() < Duration::from_millis(2000) {
            std::thread::sleep(Duration::from_millis(100));
            if st.consumed.load(Ordering::Relaxed) > 0 {
                hot = true;
                break;
            }
        }
        if !hot {
            return Err("虚拟声卡未就绪 (预热超时), 本次发送未出声".into());
        }
        crate::runtime_log::warn(&format!(
            "[voice-out] 播放流预热完成 ({}ms): {}Hz x{}ch",
            t0.elapsed().as_millis(),
            dev_rate,
            dev_ch
        ));
        Ok(PreparedPlayer {
            _stream: stream,
            state: st,
            dev_rate,
            dev_ch,
        })
    }

    /// 推入 wav 并阻塞到播完, 返回实际播放秒数。调用时机: 右Alt按下且微信进入录音态之后。
    pub fn play_blocking(&self, wav_path: &str) -> Result<f64, String> {
        let (samples, sr) = crate::voice::read_wav_mono(wav_path)?;
        if samples.is_empty() {
            return Err("音频是空的".into());
        }
        let play: Vec<f32> = crate::voice::resample(&samples, sr, self.dev_rate);
        let total = play.len();
        {
            let mut q = self.state.queue.lock();
            q.clear();
            // consumed 归零 = "我推入的样本被消费了多少" 从此刻起算 (预热期间的计数作废)
            self.state.consumed.store(0, Ordering::Relaxed);
            q.extend(play.iter().copied());
        }
        let t0 = std::time::Instant::now();
        // 超时 = 音频时长 + 10s 兜底 (防队列卡死永久占用发送线程)
        let budget = Duration::from_secs((total as u64 / self.dev_rate as u64) + 10);
        loop {
            if self.state.consumed.load(Ordering::Relaxed) >= total {
                break;
            }
            if t0.elapsed() > budget {
                crate::runtime_log::warn("[voice-out] 播放超时兜底中断");
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(total as f64 / self.dev_rate as f64)
    }
}

/// 把 wav 定向播进指定设备 (不改系统默认), 阻塞到播完, 返回实际播放秒数。
/// 自己重采样到设备原生采样率 —— 不赌 cpal/WASAPI 的协商行为, 播放速度永远正确。
/// 用途: 试听 / 探针 (播完即返回)。**发送链已改走 PreparedPlayer 预热** (见其文档)。
pub fn play_wav_to_device(wav_path: &str, device_name: &str) -> Result<f64, String> {
    let (samples, sr) = crate::voice::read_wav_mono(wav_path)?;
    if samples.is_empty() {
        return Err("音频是空的".into());
    }

    let host = cpal::default_host();
    let mut device = None;
    if let Ok(devs) = host.output_devices() {
        for d in devs {
            if d.name().map(|n| n == device_name).unwrap_or(false) {
                device = Some(d);
                break;
            }
        }
    }
    let device = device.ok_or_else(|| format!("播放设备不在了: {device_name}"))?;
    let cfg = device
        .default_output_config()
        .map_err(|e| format!("播放设备不可用: {e}"))?;
    let dev_rate = cfg.sample_rate().0;
    let dev_ch = cfg.channels() as usize;
    let play: Vec<f32> = crate::voice::resample(&samples, sr, dev_rate);

    let st = Arc::new(PlayerState {
        queue: Mutex::new(play.iter().copied().collect()),
        consumed: AtomicUsize::new(0),
        total: AtomicUsize::new(play.len()),
    });
    let st2 = st.clone();
    let stream = device
        .build_output_stream(
            &cfg.clone().into(),
            move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let mut q = st2.queue.lock();
                for frame in out.chunks_mut(dev_ch) {
                    let v = q.pop_front().unwrap_or(0.0);
                    st2.consumed.fetch_add(1, Ordering::Relaxed);
                    for c in frame.iter_mut() {
                        *c = v;
                    }
                }
            },
            |e| crate::runtime_log::warn(&format!("[voice-out] 播放流错误: {e}")),
            None,
        )
        .map_err(|e| format!("建播放流失败: {e}"))?;
    stream.play().map_err(|e| format!("启动播放失败: {e}"))?;

    let total = st.total.load(Ordering::Relaxed);
    let t0 = std::time::Instant::now();
    // 超时 = 音频时长 + 10s 兜底 (防队列卡死永久占用发送线程)
    let budget = Duration::from_secs((total as u64 / dev_rate as u64) + 10);
    loop {
        let c = st.consumed.load(Ordering::Relaxed);
        if c >= total {
            break;
        }
        if t0.elapsed() > budget {
            crate::runtime_log::warn("[voice-out] 播放超时兜底中断");
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(stream);
    let secs = total as f64 / dev_rate as f64;
    Ok(secs)
}

// ==================== 右Alt 时序 (PoC 1:1) ====================
fn ralt_event(down: bool) -> INPUT {
    let mut i = INPUT::default();
    i.r#type = INPUT_KEYBOARD;
    i.Anonymous.ki = KEYBDINPUT {
        wVk: VIRTUAL_KEY(VK_RMENU),
        dwFlags: if down {
            KEYEVENTF_EXTENDEDKEY
        } else {
            KEYEVENTF_EXTENDEDKEY | KEYUP_FLAG
        },
        ..Default::default()
    };
    i
}

fn ralt(down: bool) -> Result<(), String> {
    let mut ev = [ralt_event(down)];
    let n = unsafe { SendInput(&mut ev, std::mem::size_of::<INPUT>() as i32) };
    if n != 1 {
        return Err("SendInput 注入右Alt失败 (桌面不可用?)".into());
    }
    Ok(())
}

/// 完整语音发送: 前置条件由调用方保证 (微信前台 + 素材已合成)。
/// 任何一步失败都会补 KEYUP 再返回 Err —— 绝不让右Alt粘住 (千问录音事故教训)。
/// 9/20 老板拍板: 增 anchor_title/roi —— 按下录音键与文字链的回车等价 (不可撤销外发),
///   按键前复核会话未被切走; anchor_title 为空 (探针/直接调用) 时跳过复核, 保持旧行为。
pub fn send_voice_message(
    hwnd: windows::Win32::Foundation::HWND,
    wav_path: &str,
    anchor_title: &str,
    roi_left: i32,
    roi_right: i32,
) -> Result<f64, String> {
    // 前台双保险: 调用方已 arm ForegroundScope, 这里再核一次 (PoC 同款)
    if unsafe { GetForegroundWindow() } != hwnd {
        return Err("微信不在前台, 中止语音发送".into());
    }
    // v5.38.9 同款纪律: 从点击这一刻起登记"只能进 hwnd"作用域 (防中途切窗后注入串窗)
    let _fg = crate::input::ForegroundScope::arm(hwnd);
    let rect = unsafe {
        let mut r = std::mem::zeroed();
        let ok = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut r);
        if !ok.is_ok() {
            return Err("取微信窗口尺寸失败".into());
        }
        r
    };
    let input_x = rect.right - 100;
    let input_y = rect.bottom - 100;

    // 0) v5.9.9: 先解析目标 + **预热播放流** — 把 WASAPI 建流/虚拟声卡上电的 1~2 秒
    //    从"录音窗口内"挪到"按下录音键之前", 根治老板 9/18 实测的"语音开头 2-3 秒静音"。
    let dev_name = find_cable_output_device().ok_or("未检测到虚拟声卡 (VB-Cable), 请先安装")?;
    let player = PreparedPlayer::prepare(&dev_name)?;

    // 1) 点输入框拿焦点 (与文字发送链同款坐标纪律: 右下角偏移 100,100)
    crate::input::click_at(input_x, input_y)?;
    std::thread::sleep(Duration::from_millis(CLICK_SETTLE_MS));

    // 2) v5.9.2 根治"语音有气泡没声音": 微信「按住说话」是从**系统默认录音设备**取音的,
    //    所以必须在按右Alt之前把默认录音临时切到虚拟声卡的录音侧 (CABLE Output)。
    //    PoC (9/16) 里本来有这步, 移植时漏了 → 声音播进了虚拟声卡、微信却录的麦克风 = 静音。
    //    只切录音、绝不碰播放 (老板 9/16 铁律); RAII 保证任何路径都还原。
    let mut cap_scope = match crate::audio_endpoint::CaptureScope::arm(CABLE_CAPTURE_MATCH) {
        Ok(s) => s,
        Err(e) => {
            return Err(format!("切换录音设备失败 (语音未发出): {e}"));
        }
    };
    std::thread::sleep(Duration::from_millis(CAPTURE_SWITCH_SETTLE_MS));

    // 3) 右Alt按下 → 微信开始录音
    //    9/20 老板拍板: 按键前**最后复核会话** —— 合成 (~秒级) 期间老板可能已点开别的会话,
    //      前台校验只比窗口 (不认会话), 录出来的语音会落进别人那儿。
    //      口径与文字链一致: 只有**读到了标题且与锚点不同**才拦 (确定性证据);
    //      读不到 (抖动) 放行 —— 上层拿 Err 会降级发文字, 但"读不到"不该触发降级 (永不丢单)。
    if !anchor_title.trim().is_empty() {
        let now = crate::watcher::reidentify_chat_title_band(hwnd, roi_left, roi_right);
        let now = now.trim().to_string();
        if !now.is_empty() && now != "?" && now != anchor_title.trim() {
            cap_scope.restore();
            return Err(format!(
                "录音前会话复核未通过 (原 '{}' → 现 '{}'), 语音未发送",
                anchor_title, now
            ));
        }
    }
    ralt(true)?;
    std::thread::sleep(Duration::from_millis(ALT_DOWN_LEAD_MS));
    // v5.9.9: 推样本进已预热的流 — 毫秒级出声, 不再有建流静音
    let hold_start = std::time::Instant::now();
    let played = match player.play_blocking(wav_path) {
        Ok(s) => s,
        Err(e) => {
            let _ = ralt(false);
            let _ = ralt(false); // 双保险
            return Err(e);
        }
    };
    // v5.9.14: 播放时长 <1s = 微信多半提示"说话时间太短"直接丢条 — 与其发一条
    //   大概率被微信丢弃的语音, 不如当场转 Err 降级文字 (调用方永不丢单)。
    if played < 1.0 {
        let _ = ralt(false);
        cap_scope.restore();
        return Err(format!("合成音频播放仅 {:.1}s (<1s), 微信会判'说话时间太短'丢弃 — 拒发降文字", played));
    }
    std::thread::sleep(Duration::from_millis(ALT_TAIL_MS));

    // 4) 松开前核前台: 录制中途用户切窗的话, 微信已自行取消录音 —— 此时绝不能报成功,
    //    必须返回 Err 让上层降级文字 (保 100% 必回; 真机踩过: 误报成功 = 这条回复凭空丢)。
    //    无论走哪条路都先补 KEYUP, 防粘键。
    let fg_ok = unsafe { GetForegroundWindow() } == hwnd;
    ralt(false)?;
    // 4.5) v5.9.2 录音已结束 → 立刻还原默认录音设备 (老板 9/16: "必须只在录音的时候
    //      调用虚拟声卡, 录完音恢复")。放在松开之后、settle 之前: 微信已拿到音频数据,
    //      此刻还原不会影响这条语音; 而尽早还原能让老板的麦克风尽快回到正常状态。
    cap_scope.restore();
    std::thread::sleep(Duration::from_millis(ALT_RELEASE_SETTLE_MS));
    let _ = ralt(false);
    if !fg_ok {
        return Err("录制中途微信失去前台 (用户切窗), 语音未发出".into());
    }
    // v5.9.14: 成功也留痕 — 旧版这行是 info, release 下是空操作, "语音到底发没发、
    //   发了多长"完全不可见 (9/19 晚排障实锤盲区)。一轮语音至多一行, 不是刷屏源。
    crate::runtime_log::warn(&format!(
        "[voice-out] 语音已发送: 播放{played:.1}s 按住{:.1}s",
        hold_start.elapsed().as_secs_f64()
    ));
    Ok(played)
}

/// 回复链入口: 判定资格 → 合成 → 发送。返回 Err 时调用方**必须降级发文字** (永不丢单)。
/// 9/20 老板拍板: 增 anchor_title/roi 参数 —— 语音链的"按下录音键"与文字链的"回车"等价
///   (都是不可撤销的外发动作), 且它前面还压着 TTS 合成(≤40s)+播放(≤30s), 窗口更长:
///   必须在按键前复核会话没被切走。anchor_title 为空 (探针/测试调用) 时跳过复核。
pub fn try_send_voice_reply(
    hwnd: windows::Win32::Foundation::HWND,
    text: &str,
    anchor_title: &str,
    roi_left: i32,
    roi_right: i32,
) -> Result<f64, String> {
    if !crate::voice::voice_reply_eligible(text) {
        return Err("voice_not_eligible".into());
    }
    let t0 = std::time::Instant::now();
    let synth = crate::voice::synthesize(text)?;
    let path = synth["path"].as_str().ok_or("synth 返回缺 path")?;
    // v5.9.14 (老板 9/19 晚实报"提示语音过短没发成"): 合成产物先验时长 —
    //   微信「按住说话」松开 <1s 会提示"说话时间太短"并丢弃, 而旧代码只看
    //   play_blocking 是否 Err, 极短 wav 会走完全程误报成功 (release 里成功
    //   路径只有 info = 零日志, 排障两眼黑)。<1s 直接拒发降文字, 永不丢单。
    let (samples, sr) = crate::voice::read_wav_mono(path)?; // 空文件/坏文件这里就会 Err
    let wav_secs = samples.len() as f64 / (sr as f64).max(1.0);
    crate::runtime_log::warn(&format!(
        "[voice-out] 合成完成 {}B wav ≈{:.1}s (耗时{}ms) — 开始发送",
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        wav_secs,
        t0.elapsed().as_millis()
    ));
    if wav_secs < 1.0 {
        return Err(format!("合成音频过短 ({:.1}s), 拒发降文字 (防微信'说话时间太短'丢条)", wav_secs));
    }
    send_voice_message(hwnd, path, anchor_title, roi_left, roi_right)
}
