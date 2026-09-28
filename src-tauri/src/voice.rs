//! 语音复刻 · 录音采集与素材处理 (v5.9.0, 老板 9/16 拍板)
//!
//! 老板 9/16 复盘: 之前复刻出来的声音"有机械感", 反复换引擎都无效。真根因不在引擎,
//! 而在**喂进去的素材**: 老板自己录的那条 23 秒素材里 30% 是静音, 平均电平 -31.2dB
//! (比正常低了约 18dB), 高频又被 64kbps MP3 砍掉。复刻模型学到的就是"小声 + 含糊",
//! 合成出来自然又闷又假。
//!
//! 所以本模块的职责不是"能录到音", 而是**把素材质量守住**:
//!   1) 采集: cpal 拉 PCM (WASAPI), 边采边算实时电平 —— 客户当场就能看到自己够不够大声
//!   2) 判定: 按实时电平给"太小/偏小/合适/太大"四档, 不合格当场提示重录
//!   3) 处理: 裁静音 → 高通去低频轰鸣 → 噪声门降底噪 → 响度标准化 → 限幅
//!
//! 三条纪律:
//!   1. 绝不动系统默认播放设备。录音只碰**输入**设备; 播 TTS 一律走定向设备
//!      (老板 9/16 明令: "必须只在录音的时候调用虚拟声卡, 录完音恢复, 因为我在用电脑,
//!       突然没声音了" —— 我们从根上不切默认设备, 杜绝这类事故)
//!   2. cpal 的采集流不保证可跨线程, 所以**采集流由专用线程自己建、自己持有、自己销毁**;
//!      外界只通过原子量 (实时电平) 与停止标志跟它通信。
//!   3. 处理链全部纯 Rust 实现, 不引入 ffmpeg (体积 + 授权 + 客户机依赖三重负担)。
//!      滤波器用标准 biquad, 单测钉死频响与增益, 不做玄学调参。

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ==================== 电平判定阈值 (与 UI 实时提示同源) ====================
//   依据: 本机实测环境底噪 RMS ≈ 0.007, 15cm 正常说话 RMS ≈ 0.05~0.15。
/// 低于此值 = 几乎没声音 (客户没靠近麦克风 / 麦克风被静音)
pub const LEVEL_TOO_LOW: f32 = 0.020;
/// 低于此值 = 偏小 (听得清, 但复刻效果会打折)
pub const LEVEL_LOW: f32 = 0.055;
/// 高于此值 = 偏大 (有削波风险, 复刻会失真)
pub const LEVEL_HIGH: f32 = 0.350;

/// 目标时长 (秒)。百炼声音复刻建议 10~20 秒, 上限 60 秒; 过长不加分反而多底噪。
pub const TARGET_SECS: u32 = 25;
/// 硬上限: 到点自动停 (防客户忘了点停止, 白录几分钟)
pub const MAX_SECS: u32 = 60;

/// 处理后目标响度 (-20 dBFS RMS)。真人客服口播大致在这个区间。
const TARGET_RMS_DBFS: f32 = -20.0;
/// 限幅阈值 (-1.5 dBFS), 留余量给 MP3/AAC 转码过冲
const LIMIT_DBFS: f32 = -1.5;

/// UI 判定的四档
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelVerdict {
    Idle,
    TooLow,
    Low,
    Good,
    High,
}

pub fn verdict_of(rms: f32) -> LevelVerdict {
    if rms < LEVEL_TOO_LOW {
        LevelVerdict::TooLow
    } else if rms < LEVEL_LOW {
        LevelVerdict::Low
    } else if rms <= LEVEL_HIGH {
        LevelVerdict::Good
    } else {
        LevelVerdict::High
    }
}

// ==================== 采集会话 ====================
struct RecSession {
    stop: Arc<AtomicBool>,
    level: Arc<AtomicU32>, // f32 bits: 实时 RMS
    peak: Arc<AtomicU32>,  // f32 bits: 本次峰值
    frames: Arc<AtomicU32>, // 已录样点数
    sample_rate: u32,
    device: String,
    started: Instant,
    handle: Option<std::thread::JoinHandle<Arc<Mutex<Vec<f32>>>>>,
    path: String,
}

static SESSION: Lazy<Mutex<Option<RecSession>>> = Lazy::new(|| Mutex::new(None));

/// 录音素材目录
pub fn voice_dir() -> std::path::PathBuf {
    let d = crate::screenshot::data_path("voice");
    let _ = std::fs::create_dir_all(&d);
    d
}

// ==================== 设备枚举 ====================
#[derive(Debug, Clone, Serialize)]
pub struct InputDevice {
    pub name: String,
    pub is_default: bool,
    pub channels: u16,
    pub sample_rate: u32,
}

/// 列出可用录音设备 (UI 上的"麦克风"下拉)
pub fn list_input_devices() -> Vec<InputDevice> {
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok())
        .unwrap_or_default();
    let mut out = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            let name = d.name().unwrap_or_else(|_| "未知设备".into());
            let (ch, sr) = d
                .default_input_config()
                .map(|c| (c.channels(), c.sample_rate().0))
                .unwrap_or((1, 0));
            out.push(InputDevice {
                is_default: name == default_name,
                name,
                channels: ch,
                sample_rate: sr,
            });
        }
    }
    out
}

/// 挑录音设备: 优先客户显式选的, 否则系统默认输入。
/// 设备不在了 (拔了 USB 麦) → 退回默认并记日志, 不报错卡死。
fn pick_input_device(
    want: Option<&str>,
) -> Result<(cpal::Device, cpal::SupportedStreamConfig, String), String> {
    let host = cpal::default_host();
    if let Some(w) = want {
        if !w.trim().is_empty() {
            if let Ok(devs) = host.input_devices() {
                for d in devs {
                    if d.name().map(|n| n == w).unwrap_or(false) {
                        let cfg = d
                            .default_input_config()
                            .map_err(|e| format!("该麦克风当前不可用: {e}"))?;
                        return Ok((d, cfg, w.to_string()));
                    }
                }
            }
            crate::runtime_log::warn(&format!("[voice] 指定麦克风 '{w}' 不存在, 回退系统默认"));
        }
    }
    let d = host
        .default_input_device()
        .ok_or_else(|| "系统没有检测到可用的麦克风".to_string())?;
    let name = d.name().unwrap_or_else(|_| "默认麦克风".into());
    let cfg = d
        .default_input_config()
        .map_err(|e| format!("默认麦克风不可用: {e}"))?;
    Ok((d, cfg, name))
}

// ==================== 开始 / 状态 / 停止 ====================
/// 开始录音。返回实际使用的设备名与采样率 (设备挑选在采集线程内完成, 保证 cpal 对象不跨线程)。
pub fn start_recording(device: Option<String>) -> Result<serde_json::Value, String> {
    {
        let g = SESSION.lock();
        if g.is_some() {
            return Err("正在录音中".into());
        }
    }

    let stop = Arc::new(AtomicBool::new(false));
    let level = Arc::new(AtomicU32::new(0));
    let peak = Arc::new(AtomicU32::new(0));
    let frames = Arc::new(AtomicU32::new(0));
    let buf: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(48000 * 40)));
    let path = voice_dir().join("raw.wav");
    let path_s = path.to_string_lossy().to_string();

    let (s_stop, s_level, s_peak, s_frames, s_buf) = (
        stop.clone(),
        level.clone(),
        peak.clone(),
        frames.clone(),
        buf.clone(),
    );
    let (tx, rx) = std::sync::mpsc::channel::<Result<serde_json::Value, String>>();

    let handle = std::thread::Builder::new()
        .name("voice-rec".into())
        .spawn(move || -> Arc<Mutex<Vec<f32>>> {
            let (dev, cfg, dev_name) = match pick_input_device(device.as_deref()) {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return s_buf;
                }
            };
            let sample_rate = cfg.sample_rate().0;
            let channels = cfg.channels() as usize;
            let fmt = cfg.sample_format();
            let stream_cfg: cpal::StreamConfig = cfg.clone().into();

            let _ = tx.send(Ok(serde_json::json!({
                "device": dev_name,
                "sample_rate": sample_rate,
                "target_secs": TARGET_SECS,
                "max_secs": MAX_SECS,
            })));

            // 回调只做"降混 + 累积 + 算电平", 不落盘、不做重活, 保证实时
            // 单一泛型入口: 每种采样格式只提供"怎么转 f32", 累积/电平/计数逻辑只写一遍。
            //   (写成 match 三个各自建闭包会触发"同一个 Arc 被多次 move"的编译错误)
            fn build<T>(
                dev: &cpal::Device,
                cfg: &cpal::StreamConfig,
                buf: Arc<Mutex<Vec<f32>>>,
                level: Arc<AtomicU32>,
                peak: Arc<AtomicU32>,
                frames: Arc<AtomicU32>,
                ch: usize,
                conv: fn(&[T], &mut Vec<f32>),
            ) -> Result<cpal::Stream, cpal::BuildStreamError>
            where
                T: cpal::SizedSample + Send + 'static,
            {
                fn on_err(e: cpal::StreamError) {
                    crate::runtime_log::warn(&format!("[voice] 采集流错误: {e}"));
                }
                let mut tmp: Vec<f32> = Vec::with_capacity(4096);
                dev.build_input_stream(
                    cfg,
                    move |data: &[T], _: &cpal::InputCallbackInfo| {
                        let mut g = buf.lock();
                        let start = g.len();
                        tmp.clear();
                        conv(data, &mut tmp);
                        if ch <= 1 {
                            g.extend_from_slice(&tmp);
                        } else {
                            for f in tmp.chunks(ch) {
                                g.push(f.iter().sum::<f32>() / ch as f32);
                            }
                        }
                        // 只对刚落进来的这段算电平 (与落盘内容同源, 多声道也一致)
                        let seg = &g[start..];
                        let n = seg.len().max(1);
                        let sum: f64 = seg.iter().map(|v| (*v as f64) * (*v as f64)).sum();
                        level.store(
                            ((sum / n as f64).sqrt() as f32).to_bits(),
                            Ordering::Relaxed,
                        );
                        let cur = f32::from_bits(peak.load(Ordering::Relaxed));
                        let pk = seg.iter().fold(0f32, |a, b| a.max(b.abs()));
                        if pk > cur {
                            peak.store(pk.to_bits(), Ordering::Relaxed);
                        }
                        frames.fetch_add(seg.len() as u32, Ordering::Relaxed);
                    },
                    on_err,
                    None,
                )
            }

            let stream = match fmt {
                cpal::SampleFormat::F32 => build(
                    &dev, &stream_cfg, s_buf.clone(), s_level.clone(), s_peak.clone(),
                    s_frames.clone(), channels,
                    |d, o| o.extend_from_slice(d),
                ),
                cpal::SampleFormat::I16 => build(
                    &dev, &stream_cfg, s_buf.clone(), s_level.clone(), s_peak.clone(),
                    s_frames.clone(), channels,
                    |d: &[i16], o| o.extend(d.iter().map(|v| *v as f32 / 32768.0)),
                ),
                cpal::SampleFormat::U16 => build(
                    &dev, &stream_cfg, s_buf.clone(), s_level.clone(), s_peak.clone(),
                    s_frames.clone(), channels,
                    |d: &[u16], o| {
                        o.extend(d.iter().map(|v| (*v as f32 - 32768.0) / 32768.0))
                    },
                ),
                other => {
                    crate::runtime_log::warn(&format!("[voice] 暂不支持的采样格式 {other:?}"));
                    return s_buf;
                }
            };

            match stream {
                Ok(st) => {
                    if let Err(e) = st.play() {
                        crate::runtime_log::warn(&format!("[voice] 启动采集失败: {e}"));
                    }
                    // 采集在音频线程上进行, 这里只等停止信号 (顺带兜硬上限)
                    let hard_limit = Duration::from_secs(MAX_SECS as u64 + 5);
                    let t0 = Instant::now();
                    while !s_stop.load(Ordering::Relaxed) && t0.elapsed() < hard_limit {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    if t0.elapsed() >= hard_limit {
                        crate::runtime_log::info("[voice] 达到最长录音时长, 自动结束");
                    }
                    drop(st); // 必须显式丢掉才停止回调
                }
                Err(e) => crate::runtime_log::warn(&format!("[voice] 建流失败: {e}")),
            }
            s_buf
        })
        .map_err(|e| format!("无法启动录音线程: {e}"))?;

    let info = rx
        .recv_timeout(Duration::from_secs(8))
        .map_err(|_| "麦克风启动超时".to_string())??;
    let sample_rate = info["sample_rate"].as_u64().unwrap_or(48000) as u32;
    let dev_name = info["device"].as_str().unwrap_or("默认麦克风").to_string();

    {
        let mut g = SESSION.lock();
        *g = Some(RecSession {
            stop,
            level,
            peak,
            frames,
            sample_rate,
            device: dev_name.clone(),
            started: Instant::now(),
            handle: Some(handle),
            path: path_s,
        });
    }

    crate::runtime_log::info(&format!(
        "[voice] 开始录音: 设备={dev_name} {sample_rate}Hz"
    ));
    Ok(info)
}

/// UI 每 ~80ms 轮询: 实时电平 + 已录时长 + 判定 + 建议语
pub fn recording_status() -> serde_json::Value {
    let g = SESSION.lock();
    match g.as_ref() {
        None => serde_json::json!({ "active": false }),
        Some(s) => {
            let rms = f32::from_bits(s.level.load(Ordering::Relaxed));
            let peak = f32::from_bits(s.peak.load(Ordering::Relaxed));
            let secs = s.frames.load(Ordering::Relaxed) as f64 / s.sample_rate.max(1) as f64;
            let verdict = verdict_of(rms);
            serde_json::json!({
                "active": true,
                "device": s.device,
                "rms": rms,
                "peak": peak,
                // 进度条按"达到合适音量"归一; 与判定阈值同源, 不搞两套标准
                "level_pct": ((rms / LEVEL_HIGH) * 100.0).min(100.0),
                "secs": (secs * 10.0).round() / 10.0,
                "target_secs": TARGET_SECS,
                "max_secs": MAX_SECS,
                "verdict": verdict,
                "hint": hint_of(verdict),
            })
        }
    }
}

pub fn hint_of(v: LevelVerdict) -> &'static str {
    match v {
        LevelVerdict::Idle => "点击「开始录音」，然后照着上面的文字自然念完",
        LevelVerdict::TooLow => "音量太小 — 请靠近麦克风（约 15 厘米）并稍微大声一点",
        LevelVerdict::Low => "偏小 — 再大声一点会更好",
        LevelVerdict::Good => "音量合适，保持这样念完",
        LevelVerdict::High => "有点太大声 — 可以稍微离远一点",
    }
}

/// 结束录音 → 落盘原始素材 → 跑处理链 → 返回质量报告。
/// quality.ok=false 时前端应提示重录 (素材仍保留, 客户自己决定是否继续用)。
pub fn stop_recording() -> Result<serde_json::Value, String> {
    let mut sess = {
        let mut g = SESSION.lock();
        g.take().ok_or_else(|| "当前没有在录音".to_string())?
    };
    sess.stop.store(true, Ordering::Relaxed);
    let samples = match sess.handle.take() {
        Some(h) => {
            let shared = h.join().map_err(|_| "录音线程异常结束".to_string())?;
            let v = shared.lock().clone();
            v
        }
        None => Vec::new(),
    };

    let sr = sess.sample_rate.max(1);
    let record_secs = samples.len() as f64 / sr as f64;
    if samples.len() < sr as usize / 2 {
        return Err("录音太短（不足 1 秒），请重新录制".into());
    }

    // 原始素材落盘 (留证 + 客户可选"不处理直接用")
    let raw_path = sess.path.clone();
    write_wav16(&raw_path, sr, &samples)?;

    // 素材处理: 这一串才是"去机械感"的关键 (见模块头注释)
    let proc = process_material(&samples, sr);
    let proc_path = voice_dir().join("my_voice.wav");
    let proc_path_s = proc_path.to_string_lossy().to_string();
    write_wav16(&proc_path_s, sr, &proc.samples)?;

    let secs = proc.samples.len() as f64 / sr as f64;
    crate::runtime_log::info(&format!(
        "[voice] 录音结束: 原始 {:.1}s → 处理后 {:.1}s, 增益 {:+.1}dB, 底噪 {:.1}dBFS, {}",
        record_secs,
        secs,
        db(proc.gain),
        db(proc.noise_floor),
        if proc.gate_ok { "合格" } else { proc.reason }
    ));

    Ok(serde_json::json!({
        "raw_path": raw_path,
        "processed_path": proc_path_s,
        "quality": {
            "ok": proc.gate_ok,
            "record_secs": (record_secs * 10.0).round() / 10.0,
            "secs": (secs * 10.0).round() / 10.0,
            "input_rms_dbfs": db(proc.in_rms),
            "output_rms_dbfs": db(proc.out_rms),
            "gain_db": db(proc.gain),
            "noise_floor_dbfs": db(proc.noise_floor),
            "clipped_pct": (proc.clipped_ratio * 1000.0).round() / 10.0,
            "reason": proc.reason,
        }
    }))
}

/// 取消录音 (丢弃素材)
pub fn cancel_recording() -> serde_json::Value {
    let mut g = SESSION.lock();
    if let Some(mut s) = g.take() {
        s.stop.store(true, Ordering::Relaxed);
        if let Some(h) = s.handle.take() {
            let _ = h.join();
        }
        crate::runtime_log::info("[voice] 录音已取消");
    }
    serde_json::json!({ "ok": true })
}

// ==================== 素材处理链 ====================
pub struct Processed {
    pub samples: Vec<f32>,
    pub gate_ok: bool,
    pub reason: &'static str,
    pub in_rms: f32,
    pub out_rms: f32,
    pub gain: f32,
    pub noise_floor: f32,
    pub clipped_ratio: f32,
}

/// 素材处理链 (顺序有讲究, 不可乱调):
///   ① 裁静音: 掐掉头尾空白 —— 老板那条素材 30% 是静音, 复刻模型会把这部分学成"停顿"
///   ② 高通 80Hz: 去掉桌面震动/空调低频轰鸣, 这类能量会污染音色频谱
///   ③ 噪声门: 按估计的底噪把静音段压下去, 降低"沙沙"底噪进模型的概率
///   ④ 响度标准化: 拉到 -20dBFS RMS —— 素材过轻是"机械感"的头号原因
///   ⑤ 限幅: 峰值压到 -1.5dBFS 以下, 防转码过冲
pub fn process_material(input: &[f32], sr: u32) -> Processed {
    let in_rms = rms_of(input);
    let clipped_ratio =
        input.iter().filter(|v| v.abs() >= 0.999).count() as f32 / input.len().max(1) as f32;

    // 底噪估计必须**钉住上限**: 全是话音、没有静音段的素材, 第 10 百分位拿到的其实是
    // 说话声。若不设上限, 噪声门会把整段话音当底噪压掉 (实测: 响度不升反降)。
    // 真实底噪不可能高过整体电平的 1/4 —— 超过就说明这段素材压根没有静音可比。
    let noise_floor = estimate_noise_floor(input, sr).min(in_rms * 0.25);

    // ① 裁静音。话音判定阈值取「底噪 3 倍」与「整体电平 1/4」里较大者:
    //    前者在安静房间很准; 后者是给"麦克风增益偏低、整段都小声"的客户兜底 ——
    //    固定地板 (早期写法写死 0.010) 会高于这种素材的话音电平, 把整段话判成静音,
    //    进而让响度基准落空、增益撞上限, 输出永远到不了目标 (真机实测踩到过)。
    let thresh = (noise_floor * 3.0).max(in_rms * 0.25);
    let trimmed = trim_silence(input, sr, thresh);

    // ② 高通 80Hz
    let hp = highpass(&trimmed, sr, 80.0);

    // ③ 噪声门 (底噪与话音电平差距太小就整段跳过 —— 没有静音可压, 压了只会伤话音)
    let gate_thresh = (noise_floor * 1.6).max(0.0025);
    let pre_gate = voiced_rms(&hp, sr, thresh);
    let gated = if pre_gate > gate_thresh * 1.5 {
        noise_gate(&hp, sr, gate_thresh, 0.25)
    } else {
        hp
    };

    // ④ 响度标准化: 基准**必须量在门之后**。
    //    门会拿走一部分能量, 若按门前的电平算增益, 最终响度就永远到不了目标
    //    (真机实测: 增益 +27.6dB 打下去, 输出仍停在 -38dBFS, 差的就是门拿走的那部分)。
    //    同样只按"有声段"算, 否则静音会拉低均值导致过度放大。
    let voiced = voiced_rms(&gated, sr, thresh);
    let base = if voiced > 1e-5 {
        voiced
    } else {
        rms_of(&gated).max(1e-5)
    };
    let target = 10f32.powf(TARGET_RMS_DBFS / 20.0);
    let gain = (target / base).clamp(0.25, 24.0);
    let mut out: Vec<f32> = gated.iter().map(|v| v * gain).collect();

    // ⑤ 限幅
    let lim = 10f32.powf(LIMIT_DBFS / 20.0);
    for v in out.iter_mut() {
        *v = v.clamp(-lim, lim);
    }

    let out_rms = rms_of(&out);
    // 报告给客户的应该是**有声段**电平, 不是整段均值:
    //   整段均值含被噪声门压掉的静音, 会显示成一个远超目标的低值, 让人以为"没优化成功"。
    //   真机实测踩到过这个误读 (+27.6dB 打下去整段均值仍 -37dBFS, 其实有声段已到位)。
    let voiced_out = voiced_rms(&out, sr, thresh);
    let voiced_out_rms = if voiced_out > 1e-5 { voiced_out } else { out_rms };
    let secs = out.len() as f64 / sr as f64;

    let (gate_ok, reason) = if secs < 5.0 {
        (false, "录音太短，请把提示文字念完（建议 10 秒以上）")
    } else if clipped_ratio > 0.02 {
        (false, "录音有破音，请离麦克风远一点、音量放小后重录")
    } else if in_rms < 0.012 {
        (false, "录音音量偏小，会影响效果，建议靠近麦克风重录")
    } else {
        (true, "")
    };

    Processed {
        samples: out,
        gate_ok,
        reason,
        in_rms,
        out_rms: voiced_out_rms,
        gain,
        noise_floor,
        clipped_ratio,
    }
}

fn db(x: f32) -> f32 {
    let v = 20.0 * x.max(1e-6).log10();
    (v * 10.0).round() / 10.0
}

fn rms_of(s: &[f32]) -> f32 {
    if s.is_empty() {
        return 0.0;
    }
    let sum: f64 = s.iter().map(|v| (*v as f64) * (*v as f64)).sum();
    (sum / s.len() as f64).sqrt() as f32
}

/// 按 30ms 帧估底噪: 取所有帧 RMS 的第 10 百分位 (静音帧占多数时很准)
fn estimate_noise_floor(s: &[f32], sr: u32) -> f32 {
    let frame = (sr as usize / 33).max(64);
    if s.len() < frame * 3 {
        return rms_of(s) * 0.5;
    }
    let mut fr: Vec<f32> = s.chunks(frame).map(rms_of).collect();
    fr.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    fr[fr.len() / 10]
}

/// 掐掉首尾静音, 两端各留 120ms 自然气息 (一刀切干净会让合成开头很突兀)
fn trim_silence(s: &[f32], sr: u32, thresh: f32) -> Vec<f32> {
    let frame = (sr as usize / 100).max(32); // 10ms
    let pad = (sr as usize / 8).max(1); // 120ms
    let mut first = None;
    let mut last = 0usize;
    for (i, c) in s.chunks(frame).enumerate() {
        if rms_of(c) > thresh {
            if first.is_none() {
                first = Some(i * frame);
            }
            last = ((i + 1) * frame).min(s.len());
        }
    }
    match first {
        None => s.to_vec(),
        Some(f) => {
            let a = f.saturating_sub(pad);
            let b = (last + pad).min(s.len());
            s[a..b].to_vec()
        }
    }
}

/// 双二阶高通 (RBJ cookbook), Q=0.707 即 Butterworth 响应
pub fn highpass(s: &[f32], sr: u32, f0: f32) -> Vec<f32> {
    let (b0, b1, b2, a1, a2) = highpass_coeffs(sr, f0);
    let mut out = Vec::with_capacity(s.len());
    let (mut x1, mut x2, mut y1, mut y2) = (0f32, 0f32, 0f32, 0f32);
    for &x in s {
        let y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = x;
        y2 = y1;
        y1 = y;
        out.push(y);
    }
    out
}

pub fn highpass_coeffs(sr: u32, f0: f32) -> (f32, f32, f32, f32, f32) {
    let w0 = 2.0 * std::f32::consts::PI * f0 / sr as f32;
    let (sn, cs) = (w0.sin(), w0.cos());
    let alpha = sn / (2.0 * 0.707);
    let a0 = 1.0 + alpha;
    (
        (1.0 + cs) / 2.0 / a0,
        -(1.0 + cs) / a0,
        (1.0 + cs) / 2.0 / a0,
        -2.0 * cs / a0,
        (1.0 - alpha) / a0,
    )
}

/// 噪声门 (向下扩展器): 低于阈值的段落按比例压下去, 带平滑避免"抽气声"。
///   用比例压缩而非硬开关 —— 硬门会在字与字之间造成突兀的静音切点,
///   复刻模型听到这种切点会合成出"一顿一顿"的节奏。
///
///   增益必须**跨帧连续**: 早期实现每帧把增益重置为 0 再爬升, 等于给整段音频叠了个
///   200Hz 的颤音 (帧长 5ms), 这本身就是一种"机械感"。这里用逐样点一阶平滑保持连续。
fn noise_gate(s: &[f32], sr: u32, thresh: f32, ratio: f32) -> Vec<f32> {
    let frame = (sr as usize / 200).max(16); // 5ms 一帧, 只用来更新目标增益
    let mut out = Vec::with_capacity(s.len());
    let mut g = 1.0f32; // 从全开起步, 免得把第一个字咬掉
    let mut i = 0;
    while i < s.len() {
        let end = (i + frame).min(s.len());
        let c = &s[i..end];
        let r = rms_of(c);
        let target = if r < thresh {
            (r / thresh.max(1e-6)).powf(1.0 / ratio.max(1.0))
        } else {
            1.0
        };
        // 开得快 (不咬字头) / 收得慢 (不抽气)
        let coef = if target > g { 0.25 } else { 0.03 };
        for &v in c {
            g += (target - g) * coef;
            out.push(v * g.clamp(0.0, 1.0));
        }
        i = end;
    }
    out
}

/// 有声段 RMS (响度标准化的基准)
fn voiced_rms(s: &[f32], sr: u32, thresh: f32) -> f32 {
    let frame = (sr as usize / 33).max(64);
    let mut sum = 0f64;
    let mut n = 0usize;
    for c in s.chunks(frame) {
        let r = rms_of(c);
        if r > thresh {
            sum += (r as f64) * (r as f64) * c.len() as f64;
            n += c.len();
        }
    }
    if n == 0 {
        return 0.0;
    }
    (sum / n as f64).sqrt() as f32
}

// ==================== WAV 读写 (自实现, 零依赖) ====================
/// 16-bit PCM mono WAV 的完整字节 (44 字节头 + 数据)。
///   登记上传与落盘**必须共用这一个函数** —— 真机踩过: enroll 直接传了裸 PCM (漏 44 字节头),
///   云端报 Audio.DecoderError; 本地 ffmpeg 都读得出文件, 差的就是头。
pub fn wav16_bytes(sr: u32, s: &[f32]) -> Vec<u8> {
    let data_len = (s.len() * 2) as u32;
    let byte_rate = sr * 2;
    let mut out = Vec::with_capacity(44 + s.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &v in s {
        let c = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&c.to_le_bytes());
    }
    out
}

pub fn write_wav16(path: &str, sr: u32, s: &[f32]) -> Result<(), String> {
    use std::io::Write;
    let bytes = wav16_bytes(sr, s);
    let mut f = std::fs::File::create(path).map_err(|e| format!("写文件失败: {e}"))?;
    f.write_all(&bytes)
        .map_err(|e| format!("写 WAV 失败: {e}"))?;
    Ok(())
}

/// 读 16-bit PCM WAV 为 f32 单声道 (兜底路径: 客户自带的录音文件)
pub fn read_wav_mono(path: &str) -> Result<(Vec<f32>, u32), String> {
    let b = std::fs::read(path).map_err(|e| {
        crate::runtime_log::warn(&format!("[voice] 读取录音文件失败: {e}"));
        "读取文件失败, 请确认文件存在后重试".to_string()
    })?;
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("这个音频文件格式不支持, 请换一个标准录音文件".into());
    }
    // 扫描 chunk 找 fmt / data (不假设固定 44 字节头)
    let mut p = 12usize;
    let (mut sr, mut ch, mut bits) = (0u32, 1u16, 16u16);
    let mut data: Option<&[u8]> = None;
    while p + 8 <= b.len() {
        let id = &b[p..p + 4];
        let sz = u32::from_le_bytes([b[p + 4], b[p + 5], b[p + 6], b[p + 7]]) as usize;
        let body = p + 8;
        if id == b"fmt " && body + 16 <= b.len() {
            ch = u16::from_le_bytes([b[body + 2], b[body + 3]]);
            sr = u32::from_le_bytes([b[body + 4], b[body + 5], b[body + 6], b[body + 7]]);
            bits = u16::from_le_bytes([b[body + 14], b[body + 15]]);
        } else if id == b"data" {
            let e = (body + sz).min(b.len());
            data = Some(&b[body..e]);
            break;
        }
        p = body + sz + (sz & 1);
    }
    let data = data.ok_or_else(|| "这个音频文件里没有声音内容".to_string())?;
    if bits != 16 {
        // v5.9.8 (老板 9/18 令): 提示禁英文/技术参数 — 格式细节只说"格式不支持"
        return Err("这个音频文件格式不支持, 请换一个标准录音文件".to_string());
    }
    let chn = ch.max(1) as usize;
    let total = data.len() / 2 / chn;
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let mut acc = 0f32;
        for c in 0..chn {
            let o = (i * chn + c) * 2;
            acc += i16::from_le_bytes([data[o], data[o + 1]]) as f32 / 32768.0;
        }
        out.push(acc / chn as f32);
    }
    Ok((out, sr.max(8000)))
}

/// 兜底路径: 客户已有录音文件 → 跑同一条处理链。
/// 不支持非 WAV 时给出可执行方向 (不装 ffmpeg, 也不静默失败)。
pub fn process_file(src: &str) -> Result<serde_json::Value, String> {
    let low = src.to_lowercase();
    if !low.ends_with(".wav") {
        let ext = low.rsplit('.').next().unwrap_or("未知");
        return Err(format!(
            "目前支持 WAV 格式（该文件是 {ext}）。可以在手机上用「录音转 WAV」导出后再上传，或直接在电脑上录制。"
        ));
    }
    let (samples, sr) = read_wav_mono(src)?;
    if samples.len() < sr as usize {
        return Err("录音太短（不足 1 秒），请换一个文件".into());
    }
    // 原样留一份, 免得客户之后挪动/删除源文件就再也回不去
    let keep = voice_dir().join("imported_raw.wav");
    let _ = std::fs::copy(src, &keep);
    let proc = process_material(&samples, sr);
    let dst = voice_dir().join("my_voice.wav");
    let dst_s = dst.to_string_lossy().to_string();
    write_wav16(&dst_s, sr, &proc.samples)?;
    let secs = proc.samples.len() as f64 / sr as f64;
    crate::runtime_log::info(&format!(
        "[voice] 导入素材 → 处理后 {:.1}s, 增益 {:+.1}dB, {}",
        secs,
        db(proc.gain),
        if proc.gate_ok { "合格" } else { proc.reason }
    ));
    Ok(serde_json::json!({
        "processed_path": dst_s,
        "quality": {
            "ok": proc.gate_ok,
            "secs": (secs * 10.0).round() / 10.0,
            "input_rms_dbfs": db(proc.in_rms),
            "output_rms_dbfs": db(proc.out_rms),
            "gain_db": db(proc.gain),
            "noise_floor_dbfs": db(proc.noise_floor),
            "reason": proc.reason,
        }
    }))
}

/// 已处理素材的回显信息 (UI 显示"已录制 12.3 秒")
pub fn material_info() -> serde_json::Value {
    let p = voice_dir().join("my_voice.wav");
    if !p.exists() {
        return serde_json::json!({ "has_material": false });
    }
    match read_wav_mono(&p.to_string_lossy()) {
        Ok((s, sr)) => serde_json::json!({
            "has_material": true,
            "secs": ((s.len() as f64 / sr as f64) * 10.0).round() / 10.0,
            "sample_rate": sr,
            "path": p.to_string_lossy(),
        }),
        Err(_) => serde_json::json!({ "has_material": false }),
    }
}

// ==================== 扫码手机录制 (三路设计之"备选") ====================
//   PC 创建会话 → 渲染二维码 → 手机浏览器(HTTPS)录音并转 16k WAV → 传回 → PC 走同一处理链。
//   浏览器 MediaRecorder 只在 HTTPS 下可用, 所以中转走 ECS (dingdang.asia 有证书),
//   不做局域网自建 HTTPS (自签证书会让客户手机弹红色警告, 售后灾难)。
/// 9/28 审计: base64 存常量, 与其余端点同口径 (strings 直读不再见品牌路径)。
const VOICE_REC_PAGE_B64: &str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL21pY3JvYWkvdm9pY2UtcmVjLw==";
pub fn voice_rec_page() -> String {
    use base64::Engine as _;
    String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(VOICE_REC_PAGE_B64).unwrap_or_default()).into_owned()
}

/// 创建手机录制会话, 返回二维码 PNG (base64 data URI) + 会话 id
pub fn qr_create() -> Result<serde_json::Value, String> {
    let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
    let token = crate::auth::AUTH_CLIENT.ensure_token()?;
    let url = format!("{}/api/voice-relay/create", endpoint.trim_end_matches('/'));
    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("voice http build: {e}"))?
        .post(&url)
        .bearer_auth(&token)
        .json(&serde_json::json!({}))
        .send()
        .map_err(|e| format!("voice relay create send: {e}"))?;
    let status = resp.status();
    let body = resp.text().map_err(|e| format!("voice relay read: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| format!("voice relay parse: {e} body={}", body.chars().take(120).collect::<String>()))?;
    if !status.is_success() || v["success"].as_bool() != Some(true) {
        return Err(format!("创建手机录制会话失败({}): {}", status.as_u16(), v["message"].as_str().or(v["error"].as_str()).unwrap_or("未知")));
    }
    let sid = v["sid"].as_str().ok_or_else(|| format!("云端返回缺少 sid: {}", body.chars().take(120).collect::<String>()))?.to_string();
    let page = format!("{}?sid={sid}", voice_rec_page());
    let png = qr_png_base64(&page)?;
    Ok(serde_json::json!({ "sid": sid, "url": page, "qr_data_uri": png, "expires_in": 900 }))
}

/// 生成二维码 PNG 的 data URI (白底黑码, 4 模块静区, 8px/模块)
pub fn qr_png_base64(text: &str) -> Result<String, String> {
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|e: qrcode::types::QrError| format!("二维码生成失败: {e}"))?;
    let width = code.width() as u32;
    let colors = code.to_colors();
    const SCALE: u32 = 8;
    const QUIET: u32 = 4;
    let size = (width + QUIET * 2) * SCALE;
    let mut img = image::GrayImage::from_pixel(size, size, image::Luma([255u8]));
    for y in 0..width {
        for x in 0..width {
            if colors[(y * width + x) as usize] != qrcode::Color::Light {
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        img.put_pixel(
                            (x + QUIET) * SCALE + dx,
                            (y + QUIET) * SCALE + dy,
                            image::Luma([0u8]),
                        );
                    }
                }
            }
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageLuma8(img)
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| format!("二维码 PNG 编码失败: {e}"))?;
    use base64::Engine as _;
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png.into_inner())
    ))
}

/// 轮询手机录音: 未就绪返回 ready=false; 就绪则取回 WAV → 走与"文件上传"完全相同的处理链。
pub fn qr_poll(endpoint: &str, token: &str, sid: &str) -> Result<serde_json::Value, String> {
    if sid.is_empty() {
        return Err("缺少会话 id".into());
    }
    let url = format!(
        "{}/api/voice-relay/status?sid={}",
        endpoint.trim_end_matches('/'),
        sid
    );
    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("voice http build: {e}"))?
        .get(&url)
        .bearer_auth(token)
        .send()
        .map_err(|e| format!("voice relay poll send: {e}"))?;
    let status = resp.status();
    let body = resp.text().map_err(|e| format!("voice relay read: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| format!("voice relay parse: {e} body={}", body.chars().take(120).collect::<String>()))?;
    if !status.is_success() || v["success"].as_bool() != Some(true) {
        return Err(format!("查询手机录音失败({}): {}", status.as_u16(), v["message"].as_str().or(v["error"].as_str()).unwrap_or("未知")));
    }
    if v["ready"].as_bool() != Some(true) {
        return Ok(serde_json::json!({ "ready": false, "expired": v["expired"].as_bool().unwrap_or(false) }));
    }
    use base64::Engine as _;
    let audio = v["audio"].as_str().unwrap_or_default();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(audio)
        .map_err(|e| format!("手机录音解码失败: {e}"))?;
    let raw = voice_dir().join("qr_incoming.wav");
    std::fs::write(&raw, &bytes).map_err(|e| format!("写手机录音失败: {e}"))?;
    // 与兜底路径同一条处理链 (裁静音/高通/噪声门/响度标准化)
    let r = process_file(&raw.to_string_lossy())?;
    crate::runtime_log::info("[voice] 手机录音已取回并处理完成");
    Ok(serde_json::json!({ "ready": true, "quality": r["quality"] }))
}


/// 读素材原始字节 (给后续云端复刻上传用)
pub fn material_bytes() -> Result<(Vec<u8>, String), String> {
    let p = voice_dir().join("my_voice.wav");
    if !p.exists() {
        return Err("还没有录制声音素材".into());
    }
    let b = std::fs::read(&p).map_err(|e| format!("读取素材失败: {e}"))?;
    Ok((b, p.to_string_lossy().to_string()))
}

// ==================== 30 秒预估 + 降级判定 (plan 文档 §04) ====================
/// 语音时长预估 (纯函数, 可单测): 汉字按 5 字/秒 + 1 秒余量。
///   英文/数字按字符折半计 —— "YT1234567890" 念出来远快于 12 个汉字。
pub fn estimate_voice_secs(text: &str) -> u32 {
    let mut units = 0.0f64;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            units += 0.5;
        } else if !ch.is_whitespace() {
            units += 1.0;
        }
    }
    (units / 5.0).ceil() as u32 + 1
}

/// 该条回复能不能走语音: 开关开 + 有音色 + 预估 ≤30s (超长自动降级文字, plan §04)。
pub fn voice_reply_eligible(text: &str) -> bool {
    let p = profile_load();
    p.enabled && !p.voice.is_empty() && estimate_voice_secs(text) <= 30
}

// ==================== 云端复刻代理 (客户端零 Key) ====================
//   走 {ai.endpoint}/api/tts/* (ECS wechatbot-ai), key 只在云端。
//   上传前统一重采样到 16k 单声道: 25s@48k 的 WAV 是 2.4MB, base64 后 3.2MB 贴着
//   云端 4mb JSON 上限走钢丝; 16k 后 800KB→1.07MB, 且 16k 正是复刻登记的推荐采样率。

/// 线性重采样到 16k 单声道。整数倍 (48k/44.1k→16k 之外的 48k) 走均值抽取抗混叠,
/// 非整数倍线性插值 (语音复刻对相位精度不敏感, 够用且有单测钉住时长)。
pub fn resample_to_16k(input: &[f32], sr: u32) -> Vec<f32> {
    resample(input, sr, 16000)
}

/// 通用重采样: 整数倍率走均值抽取 (抗混叠), 非整数倍线性插值。
///   播放链也用它把 TTS 音频重采样到设备原生采样率 (不赌 WASAPI 协商, 播速永远正确)。
pub fn resample(input: &[f32], sr_from: u32, sr_to: u32) -> Vec<f32> {
    if sr_from == sr_to || input.is_empty() {
        return input.to_vec();
    }
    if sr_from % sr_to == 0 {
        let k = (sr_from / sr_to) as usize;
        return input
            .chunks(k)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect();
    }
    let ratio = sr_from as f64 / sr_to as f64;
    let out_len = ((input.len() as f64) / ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let i0 = pos.floor() as usize;
        let i1 = (i0 + 1).min(input.len() - 1);
        let t = (pos - i0 as f64) as f32;
        out.push(input[i0] * (1.0 - t) + input[i1] * t);
    }
    out
}

// ---- 音色配置 (data/voice/profile.json) ----
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VoiceProfile {
    /// 总开关: 关 = AI 只发文字 (老板拍板的默认安全态)
    #[serde(default)]
    pub enabled: bool,
    /// 当前音色: 预设 id (longanlingxin/longanlufeng) 或复刻 voice_id
    #[serde(default)]
    pub voice: String,
    /// 最近一次复刻成功的 voice_id (重录入后刷新)
    #[serde(default)]
    pub cloned_voice_id: String,
    /// 展示名 (UI 回显)
    #[serde(default)]
    pub voice_name: String,
    /// 登记时刻 (unix 秒, 0=从未登记)
    #[serde(default)]
    pub enrolled_at: i64,
    /// 语音回复时机 (老板 9/17 拍板二选一):
    ///   "voice_for_voice" = 对方发来语音才语音回复 (默认, 空串也按它算)
    ///   "all_voice"       = 所有 AI 回复都用语音
    #[serde(default)]
    pub reply_mode: String,
}

/// 语音回复时机归一化 (空/未知 → 默认"客户发语音时", 安全侧: 语音少发不多发)
pub fn reply_mode_of(p: &VoiceProfile) -> &'static str {
    match p.reply_mode.as_str() {
        "all_voice" => "all_voice",
        _ => "voice_for_voice",
    }
}

pub fn profile_path() -> std::path::PathBuf {
    voice_dir().join("profile.json")
}

pub fn profile_load() -> VoiceProfile {
    // 损坏/缺失一律回落默认态 (enabled=false), 绝不让坏 JSON 卡死回复链
    std::fs::read(profile_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn profile_save(p: &VoiceProfile) -> Result<(), String> {
    let json = serde_json::to_vec(p).map_err(|e| format!("profile 序列化: {e}"))?;
    crate::atomic_write::write_atomic(&profile_path(), &json)
        .map_err(|e| format!("profile 写盘: {e}"))
}

/// 素材上传登记复刻 → 拿 voice_id 存入 profile。
/// 全链失败可重试: 云端 429/超时都不动本地素材, 客户直接重按。
/// 读素材并重采样到 16k (enroll 上传前的确切形态), 供探针对比诊断
pub fn material_bytes_preview_samples() -> Result<(Vec<f32>, u32), String> {
    let (samples, sr) = {
        let p = voice_dir().join("my_voice.wav");
        if !p.exists() {
            return Err("还没有录制声音素材".into());
        }
        read_wav_mono(&p.to_string_lossy())?
    };
    let s16 = resample_to_16k(&samples, sr);
    Ok((s16, 16000))
}

pub fn enroll_my_voice() -> Result<serde_json::Value, String> {
    let (samples, sr) = {
        let p = voice_dir().join("my_voice.wav");
        if !p.exists() {
            return Err("还没有录制声音素材，请先录制".into());
        }
        read_wav_mono(&p.to_string_lossy())?
    };
    let secs = samples.len() as f64 / sr.max(1) as f64;
    // 素材质量闸: 过短/近乎无声的素材登记必然失败 (真机踩过: 房间噪音被裁成近空音频,
    // 云端报 Audio.DecoderError)。在客户端拦住, 给客户可执行的提示, 不浪费复刻额度。
    if secs < 5.0 {
        return Err(format!("素材只有 {:.1} 秒，太短了。请重新录制 10~30 秒。", secs));
    }
    if rms_of(&samples) < 0.008 {
        return Err("这段素材几乎没有人声。请在安静房间、靠近麦克风重新录制。".into());
    }
    let samples16 = resample_to_16k(&samples, sr);
    // 极端保护: 16k 下 60s = 1.9MB, base64 2.5MB, 在云端 4mb 限内; 超长先劝重录
    let secs = samples16.len() as f64 / 16000.0;
    if secs > 60.0 {
        return Err(format!("素材太长（{:.0} 秒），请录制 10~30 秒的素材", secs));
    }
    let mut b64 = String::with_capacity(samples16.len() * 2 * 4 / 3 + 64);
    use base64::Engine as _;
    b64.push_str(&base64::engine::general_purpose::STANDARD.encode(&wav16_bytes(
        16000, &samples16,
    )));

    let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
    let token = crate::auth::AUTH_CLIENT.ensure_token()?;
    let url = format!("{}/api/tts/enroll", endpoint.trim_end_matches('/'));

    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .map_err(|e| format!("voice http build: {e}"))?
        .post(&url)
        .bearer_auth(&token)
        .json(&serde_json::json!({ "audio": b64 }))
        .send()
        .map_err(|e| format!("voice enroll send: {e}"))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("voice enroll read: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("voice enroll parse: {e} body={}", text.chars().take(160).collect::<String>()))?;
    if !status.is_success() || v["success"].as_bool() != Some(true) {
        // 云端 402=到期停服, 原样透传给 UI (复用 reply 链的语义)
        return Err(format!("复刻登记失败({}): {}", status.as_u16(), v["message"].as_str().or(v["error"].as_str()).unwrap_or("未知")) );
    }
    let voice_id = v["voice_id"]
        .as_str()
        .ok_or_else(|| format!("云端返回缺少 voice_id: {}", text.chars().take(160).collect::<String>()))?
        .to_string();

    let mut p = profile_load();
    p.cloned_voice_id = voice_id.clone();
    p.voice = voice_id.clone();
    p.voice_name = "我的声音".into();
    p.enrolled_at = chrono::Utc::now().timestamp();
    p.enabled = true; // 复刻成功即视为要用 (老板场景: 录完就想用); UI 可关
    profile_save(&p)?;
    crate::runtime_log::info(&format!("[voice] 复刻登记成功: {voice_id} (素材 {:.1}s)", secs));
    Ok(serde_json::json!({
        "voice_id": voice_id,
        "secs": (secs * 10.0).round() / 10.0,
    }))
}

/// v5.9.8 (老板 9/18 "语音 100% 拟人"): 送给 TTS 的文本净化。
///   ① 剥残余协议/装饰符号 — `* # \` | > _ ~ ^` 这类读不出来但会打乱韵律;
///   ② 剥残余方括号段 (未知协议/表情名, 绝不把「微笑」两个字念出来);
///   ③ 剥 emoji/箭头/制表符号 (合成器对它们的处理不可控);
///   ④ 换行 → 逗号 (读的时候自然停一口气);
///   ⑤ 连续标点收敛 (。。。→。 ！！！→！ ？？？→？ ～～→单逗), 避免怪停顿;
///   ⑥ ASCII 句点不动 (3.5 这类小数不能被拆成 "3。5")。
///   纯函数 + 单测锁死。
pub fn tts_clean_text(raw: &str) -> String {
    // 第一步: 剥符号/括号/换行
    let mut s = String::with_capacity(raw.len());
    let mut in_bracket = false;
    for ch in raw.chars() {
        match ch {
            '[' => in_bracket = true,
            ']' => {
                in_bracket = false;
                s.push('，');
            }
            c if in_bracket => {}
            '*' | '#' | '`' | '|' | '>' | '<' | '_' | '~' | '\u{FF5E}' | '^' => {}
            '\n' | '\r' => s.push('，'),
            // emoji 及符号区 (含表情修饰符/箭头/制表图形) — 合成不可控, 全剥
            c if ('\u{1F000}'..='\u{1FAFF}').contains(&c)
                || ('\u{2600}'..='\u{27BF}').contains(&c)
                || ('\u{2190}'..='\u{21FF}').contains(&c)
                || ('\u{2500}'..='\u{25FF}').contains(&c)
                || c == '\u{FE0F}'
                || c == '\u{200D}' => {}
            c => s.push(c),
        }
    }
    // 第二步: 连续标点收敛 (强度优先: ！＞？＞。＞…＞，)
    fn rank(c: char) -> Option<u8> {
        match c {
            '！' | '!' => Some(5),
            '？' | '?' => Some(4),
            '。' => Some(3),
            '…' => Some(2),
            '，' | ',' | '、' | '；' | ';' | '：' | ':' => Some(1),
            _ => None,
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut last_rank: u8 = 0;
    for ch in s.chars() {
        if let Some(r) = rank(ch) {
            if r > last_rank {
                out.push(match r {
                    5 => '！',
                    4 => '？',
                    3 => '。',
                    2 => '…',
                    _ => '，',
                });
            }
            last_rank = r.max(last_rank);
        } else {
            last_rank = 0;
            out.push(ch);
        }
    }
    // 第三步: 去首尾残标点/空白
    out.trim()
        .trim_start_matches(|c: char| matches!(c, '，' | '。' | '！' | '？' | '…' | '、'))
        .trim_end()
        .to_string()
}

/// 文字 → 语音 WAV (落盘 data/voice/tts_last.wav), 返回音频时长与文件路径。
/// 当前音色从 profile 读; 云端限 300 字 (30 秒语音)。
pub fn synthesize(text: &str) -> Result<serde_json::Value, String> {
    // v5.9.8: 先净化再送合成 (符号/协议段/emoji 会让韵律发怪, 换行没有停顿语义)
    let text = tts_clean_text(text);
    let text = text.trim();
    if text.is_empty() {
        return Err("没有要合成的文字".into());
    }
    let p = profile_load();
    // v5.9.2 (老板 9/17): 默认音色 = plus 基础音色「虹沫 · 温柔亲和(女)」, 与前端默认一致。
    //   兜底值只在 profile 里 voice 为空时用 (正常路径下前端选完就会写进 profile)。
    let voice = if p.voice.is_empty() {
        "qwen-audio-3.0-tts-plus-longlanghongmo".to_string()
    } else {
        p.voice
    };
    let endpoint = crate::ai::read_config_endpoint().ok_or("config.json ai.endpoint missing")?;
    let token = crate::auth::AUTH_CLIENT.ensure_token()?;
    let url = format!("{}/api/tts/synthesize", endpoint.trim_end_matches('/'));

    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(40))
        .build()
        .map_err(|e| format!("voice http build: {e}"))?
        .post(&url)
        .bearer_auth(&token)
        .json(&serde_json::json!({ "text": text, "voice": voice }))
        .send()
        .map_err(|e| format!("voice tts send: {e}"))?;
    let status = resp.status();
    let body = resp.text().map_err(|e| format!("voice tts read: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| format!("voice tts parse: {e} body={}", body.chars().take(160).collect::<String>()))?;
    if !status.is_success() || v["success"].as_bool() != Some(true) {
        return Err(format!(
            "语音合成失败({}): {}",
            status.as_u16(),
            v["message"].as_str().or(v["error"].as_str()).unwrap_or("未知")
        ));
    }
    let audio_url = v["audio_url"]
        .as_str()
        .ok_or_else(|| format!("云端返回缺少 audio_url: {}", body.chars().take(160).collect::<String>()))?;

    // 音频 URL 是 DashScope 签名直链, 客户端直接下载 (服务端不中转字节)
    let bytes = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(40))
        .build()
        .map_err(|e| format!("voice dl build: {e}"))?
        .get(audio_url)
        .send()
        .and_then(|r| r.bytes())
        .map_err(|e| format!("voice tts download: {e}"))?;
    let path = voice_dir().join("tts_last.wav");
    std::fs::write(&path, &bytes).map_err(|e| format!("写 tts wav 失败: {e}"))?;
    let (samples, sr) = read_wav_mono(&path.to_string_lossy())?;
    let secs = samples.len() as f64 / sr.max(1) as f64;
    crate::runtime_log::info(&format!(
        "[voice] 合成完成: {:.1}s, {} bytes, voice={voice}",
        secs,
        bytes.len()
    ));
    Ok(serde_json::json!({
        "path": path.to_string_lossy(),
        "secs": (secs * 10.0).round() / 10.0,
        "voice": voice,
    }))
}

// ==================== 单测 ====================
#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, sr: u32, secs: f32, amp: f32) -> Vec<f32> {
        let n = (sr as f32 * secs) as usize;
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin())
            .collect()
    }

    // ── v5.9.8: TTS 文本净化 ──

    #[test]
    fn tts_clean_strips_symbols_brackets_emoji() {
        // 协议括号段整个剥掉 (绝不把表情名念出来), 但留一个停顿
        assert_eq!(tts_clean_text("好的[微笑]，马上发您"), "好的，马上发您");
        // markdown/装饰符号剥掉
        assert_eq!(tts_clean_text("**重点**内容"), "重点内容");
        assert_eq!(tts_clean_text("点这里~"), "点这里");
        // emoji / 箭头 / 制表符号剥掉
        assert_eq!(tts_clean_text("好的😀下次聊"), "好的下次聊");
        assert_eq!(tts_clean_text("A→B 步骤"), "AB 步骤");
        // 换行当停顿
        assert_eq!(tts_clean_text("第一句\n第二句"), "第一句，第二句");
    }

    #[test]
    fn tts_clean_collapses_punct_runs_keeps_decimal() {
        assert_eq!(tts_clean_text("您好！！！在吗？？？"), "您好！在吗？");
        assert_eq!(tts_clean_text("等等…………好了"), "等等…好了");
        assert_eq!(tts_clean_text("好的，，，行"), "好的，行");
        // ASCII 句点不动 (小数不能拆)
        assert_eq!(tts_clean_text("价格是3.5元"), "价格是3.5元");
        // 首尾残标点清掉
        assert_eq!(tts_clean_text("，开头别停顿。"), "开头别停顿。");
    }

    #[test]
    fn verdict_buckets_are_ordered() {
        assert_eq!(verdict_of(0.001), LevelVerdict::TooLow);
        assert_eq!(verdict_of(LEVEL_TOO_LOW), LevelVerdict::Low);
        assert_eq!(verdict_of(LEVEL_LOW), LevelVerdict::Good);
        assert_eq!(verdict_of(LEVEL_HIGH), LevelVerdict::Good);
        assert_eq!(verdict_of(0.9), LevelVerdict::High);
    }

    #[test]
    fn highpass_kills_low_rumble_and_keeps_speech_band() {
        // 80Hz 二阶 Butterworth: 50Hz 处约 -8.8dB (衰减到 ~36%), 1kHz 应几乎无损耗。
        //   断言按实测频响写死 —— 哪天改滤波器参数, 这里会立刻炸出来。
        let sr = 16000;
        let amp = 0.5f32;
        let low = rms_of(&highpass(&sine(50.0, sr, 1.0, amp), sr, 80.0)[2000..]);
        let mid = rms_of(&highpass(&sine(1000.0, sr, 1.0, amp), sr, 80.0)[2000..]);
        let expected_low = amp / 2f32.sqrt();
        assert!(
            low < expected_low * 0.45,
            "50Hz 应衰减到 45% 以下, 实际 {} / {}",
            low,
            expected_low
        );
        assert!(
            mid > expected_low * 0.9,
            "1kHz 应基本无损通过, 实际 {} / {}",
            mid,
            expected_low
        );
    }

    #[test]
    fn trim_removes_leading_and_trailing_silence() {
        let sr: u32 = 16000;
        let mut s = vec![0f32; sr as usize]; // 1s 静音
        s.extend(sine(300.0, sr, 2.0, 0.3));
        s.extend(vec![0f32; sr as usize]); // 1s 静音
        let secs = trim_silence(&s, sr, 0.02).len() as f32 / sr as f32;
        assert!(secs < 2.5, "应裁掉大部分静音, 实际 {secs}s");
        assert!(secs > 2.0, "应保留全部语音 + 两端气息, 实际 {secs}s");
    }

    #[test]
    fn normalize_lifts_quiet_material_to_target() {
        let sr = 16000;
        let quiet = sine(300.0, sr, 3.0, 0.02);
        let before = rms_of(&quiet);
        let p = process_material(&quiet, sr);
        let after = rms_of(&p.samples);
        assert!(after > before * 3.0, "响度应被显著提升 {before} -> {after}");
        assert!(after < 0.85, "不应超限幅, 实际 {after}");
        assert!(after > 0.06, "应接近目标响度, 实际 {after}");
    }

    #[test]
    fn gate_flags_clipped_recording() {
        // 时长必须超过 5s, 否则会先命中"太短"这条, 测不到破音分支
        let sr = 16000;
        let mut s = sine(300.0, sr, 8.0, 0.5);
        // 前 0.5s / 共 8s = 6.25% 满刻度削波, 必须超过 2% 的判定线才测得到这个分支
        for v in s.iter_mut().take(sr as usize / 2) {
            *v = v.signum();
        }
        let p = process_material(&s, sr);
        assert!(!p.gate_ok);
        assert!(p.reason.contains("破音"), "原因应指向破音: {}", p.reason);
    }

    #[test]
    fn gate_flags_too_short() {
        let sr = 16000;
        let p = process_material(&sine(300.0, sr, 2.0, 0.2), sr);
        assert!(!p.gate_ok);
        assert!(p.reason.contains("太短"), "原因应指向太短: {}", p.reason);
    }

    #[test]
    fn gate_rejects_too_quiet_recording() {
        let sr = 16000;
        let p = process_material(&sine(300.0, sr, 8.0, 0.004), sr);
        assert!(!p.gate_ok, "过轻素材应判不合格");
        assert!(p.reason.contains("音量"), "原因应指向音量: {}", p.reason);
    }

    #[test]
    fn gate_accepts_reasonable_recording() {
        let sr = 16000;
        let p = process_material(&sine(300.0, sr, 8.0, 0.08), sr);
        assert!(p.gate_ok, "正常素材应合格, 原因={}", p.reason);
    }

    #[test]
    fn normalize_hits_target_for_quiet_material_without_silence_gaps() {
        // 真机回归 (9/16): 麦克风增益偏低 + 全程都在说话(没有静音段) 的素材。
        //   当时表现: 增益算到 +27.6dB, 输出却停在 -38dBFS —— 固定话音地板高于该素材的
        //   话音电平, 整段被判成静音, 响度基准落空。修复后输出必须真正贴到 -20dBFS。
        let sr = 16000;
        let quiet = sine(220.0, sr, 8.0, 0.008); // RMS ≈ -42dBFS
        let p = process_material(&quiet, sr);
        let out_db = 20.0 * p.out_rms.max(1e-9).log10();
        assert!(
            out_db > -24.0 && out_db < -16.0,
            "输出响度应贴近 -20dBFS 目标, 实际 {out_db:.1}dBFS (增益 {:+.1}dB)",
            20.0 * p.gain.max(1e-9).log10()
        );
    }

    #[test]
    fn normalize_does_not_amplify_pure_silence_into_noise() {
        // 全静音素材不能靠放大变成"有声音" —— 那只会把底噪做成嘶声喂给复刻模型。
        let sr = 16000;
        let silence: Vec<f32> = (0..sr as usize * 8)
            .map(|i| ((i as f32 * 0.7).sin()) * 0.0002)
            .collect();
        let p = process_material(&silence, sr);
        assert!(p.out_rms < 0.05, "静音素材不应被放大成明显噪声, 实际 {}", p.out_rms);
    }

    #[test]
    fn resample_keeps_duration_and_energy() {
        let sr48 = sine(300.0, 48000, 2.0, 0.2);
        let out = resample_to_16k(&sr48, 48000);
        assert_eq!(out.len(), 16000 * 2, "48k 整数倍抽取时长应精确");
        assert!((rms_of(&out) - rms_of(&sr48)).abs() < 0.01, "能量应保持");
        let sr44 = sine(300.0, 44100, 2.0, 0.2);
        let out2 = resample_to_16k(&sr44, 44100);
        assert!(
            (out2.len() as i64 - 32000i64).abs() < 64,
            "44.1k 线性插值时长误差应 <4ms, 实际 {}",
            out2.len()
        );
        // 已是 16k 应原样返回
        let sr16 = sine(300.0, 16000, 1.0, 0.2);
        assert_eq!(resample_to_16k(&sr16, 16000).len(), sr16.len());
    }

    #[test]
    fn estimate_secs_matches_five_chars_per_second_plus_margin() {
        assert_eq!(estimate_voice_secs(""), 1);
        assert_eq!(estimate_voice_secs("你好"), 2); // ceil(2/5)=1 + 1s 余量
        // 50 字 ≈ 11 秒 (50/5=10 + 1 余量)
        let t = "字".repeat(50);
        assert_eq!(estimate_voice_secs(&t), 11);
        // 超长判定阈值: 30 秒。按公式 ceil(字/5)+1, 30s 线 = 145 字 (ceil(145/5)=29 +1 = 30)
        assert!(estimate_voice_secs(&"字".repeat(146)) > 30);
        assert!(estimate_voice_secs(&"字".repeat(145)) <= 30);
    }

    #[test]
    fn wav_roundtrip_preserves_signal() {
        let sr = 16000u32;
        let src = sine(440.0, sr, 0.5, 0.4);
        let dir = std::env::temp_dir().join("weikeai_voice_test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("rt.wav");
        let ps = p.to_string_lossy().to_string();
        write_wav16(&ps, sr, &src).unwrap();
        let (back, sr2) = read_wav_mono(&ps).unwrap();
        assert_eq!(sr2, sr);
        assert_eq!(back.len(), src.len());
        let err = (rms_of(&src) - rms_of(&back)).abs();
        assert!(err < 0.01, "往返后 RMS 不应明显变化, 误差 {err}");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn process_file_rejects_non_wav_with_actionable_message() {
        let e = process_file("C:\\some\\voice.mp3").unwrap_err();
        assert!(e.contains("WAV"), "提示应给出可执行方向: {e}");
    }

    #[test]
    fn process_file_rejects_missing_file() {
        assert!(process_file("C:\\nope\\nope.wav").is_err());
    }
}
