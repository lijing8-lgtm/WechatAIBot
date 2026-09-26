// ocr.rs - v5.3.9 (老板 8/27 01:05+ 拍板: 换 paddle-ocr-rs 0.6.1 + V6 ONNX 模型)
//   老板机器 F:\叮当小宝go\models\ 已有完整 V6 det + rec + chars.txt ONNX
//   paddle-ocr-rs 0.6.1 是 crates.io 稳定发布版, API OcrLite::new().init_models().detect()
//   V6 模型无 cls 文件 (内置方向分类), init_models 第 2 个 cls 参数传空字符串
use paddle_ocr_rs::ocr_lite::OcrLite;
use std::path::PathBuf;
use std::sync::Mutex;

static OCR: Mutex<Option<OcrLite>> = Mutex::new(None);

#[derive(Clone, serde::Serialize)]
pub struct OcrLine {
    pub text: String,
    pub confidence: f32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 初始化 OCR (老板 8/27 01:05+ 拍板: V6 模型 + paddle-ocr-rs 0.6.1)
/// 模型路径: models_dir/{v6_det.onnx, v6_rec.onnx, v6_chars.txt}
/// V6 没有 cls 文件 (内置方向分类) — cls 传 v6_det 当 placeholder + do_angle=false 跳过
/// V6 rec ONNX 不带 character metadata → 必须配 v6_chars.txt 字典文件
/// v5.8.23 (老板 9/16 铁律"1万台电脑零环境假设"): OCR 引擎静态带 DirectML (onnxruntime DML EP),
///   directml.dll/dxcore.dll 仅 Win10 1903+ 内置; 链接层已 /DELAYLOAD, 进程加载不再强求,
///   但真正初始化 OCR 时若系统过旧仍会因缺 DLL 失败 —— 在这里提前拦住, 给明确话术,
///   其余功能 (纯文本回复) 不受影响。
fn windows_build_ge_1903() -> bool {
    // HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\CurrentBuildNumber, "18362" = Win10 1903
    use std::process::Command;
    let ok = Command::new("reg.exe")
        .args(["query", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion", "/v", "CurrentBuildNumber"])
        .output()
        .map(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.split_whitespace().last().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) >= 18362
        })
        .unwrap_or(false);
    if !ok {
        crate::runtime_log::info("[ocr] system build < 18362 (Win10 1903) -> OCR disabled by gate");
    }
    ok
}

pub fn ocr_init(models_dir: &str) -> Result<(), String> {
    if !windows_build_ge_1903() {
        return Err("图片识别需要 Windows 10 1903 或更高版本 (本机系统过旧, 已自动跳过; 文字回复不受影响)".to_string());
    }
    let det_path = PathBuf::from(models_dir).join("v6_det.onnx");
    let rec_path = PathBuf::from(models_dir).join("v6_rec.onnx");
    let dict_path = PathBuf::from(models_dir).join("v6_chars.txt");

    if !det_path.exists() {
        return Err(format!("det not found: {}", det_path.display()));
    }
    if !rec_path.exists() {
        return Err(format!("rec not found: {}", rec_path.display()));
    }
    if !dict_path.exists() {
        return Err(format!("dict not found: {} (V6 rec 需要字典文件, 不是 ONNX metadata)", dict_path.display()));
    }

    let det_str = det_path.to_str().ok_or("det path invalid")?;
    let rec_str = rec_path.to_str().ok_or("rec path invalid")?;
    let dict_str = dict_path.to_str().ok_or("dict path invalid")?;

    crate::runtime_log::info(&format!("[ocr] init_models_with_dict V6: det={}, rec={}, dict={}, cls=(use det placeholder)", det_str, rec_str, dict_str));

    let mut ocr = OcrLite::new();
    // P0 fix 老板 8/27 14:13+: V6 rec metadata 不带 character → 用 init_models_with_dict
    //    + v6_chars.txt (75KB) 字典. cls 参数传 det 作 placeholder + detect(do_angle=false) 跳过.
    match ocr.init_models_with_dict(det_str, det_str, rec_str, dict_str, 2) {
        Ok(_) => {
            *OCR.lock().unwrap() = Some(ocr);
            crate::runtime_log::info("[ocr] V6 init OK (cls placeholder = det, dict = v6_chars.txt, do_angle=false)");
            Ok(())
        }
        Err(e) => Err(format!("V6 init failed: {}", e)),
    }
}

pub fn ocr_ready() -> bool {
    OCR.lock().unwrap().is_some()
}

/// v5.9.34 (老板 9/26 拍板 方案A): 小字标题带 2× 放大后再喂 OCR。
///   真机根因 (9/26 专项实测): 微信标题墨芯只有 12px, 「宇/字」宝盖头下仅几行像素之差,
///   亚像素渲染相位差就能让 rec 把「宇」崩向「字」(合成 36 样本矩阵: 原生档 7/9 对,
///   2× 放大后 9/9 全对, 耗时统计无差 —— 引擎 det 反正压到 max_side_len=540 跑,
///   放大不加推理量, rec 拿到的边缘信息却变多; rec 裁剪图恒取原始分辨率原图,
///   paddle-ocr-rs ocr_lite.rs:273)。
///   返回 (放大后 bgr, 新宽, 新高); scale=2 恒定, 调用方把 OCR 输出坐标除回 2。
///   输入非法 (宽高非正 / 缓冲长度不符) 返回 Err —— 调用方按"放大失败"处理, 不吞。
pub fn upscale_band_2x(bgr: &[u8], w: i32, h: i32) -> Result<(Vec<u8>, i32, i32), String> {
    const SCALE: u32 = 2;
    if w <= 0 || h <= 0 {
        return Err(format!("upscale_band_2x: 非法尺寸 {}x{}", w, h));
    }
    let expect = (w as usize) * (h as usize) * 3;
    if bgr.len() != expect {
        return Err(format!(
            "upscale_band_2x: 缓冲 {} bytes 与 {}x{}x3={} 不符",
            bgr.len(),
            w,
            h,
            expect
        ));
    }
    // bgr → rgb (与 ocr_run 同款转换, image crate 期望 rgb)
    let mut rgb = Vec::with_capacity(bgr.len());
    for chunk in bgr.chunks(3) {
        if chunk.len() >= 3 {
            rgb.push(chunk[2]);
            rgb.push(chunk[1]);
            rgb.push(chunk[0]);
        }
    }
    let img = image::RgbImage::from_raw(w as u32, h as u32, rgb).ok_or("rgb image build failed")?;
    let nw = w as u32 * SCALE;
    let nh = h as u32 * SCALE;
    // Triangle (双线性) 与引擎 rec 内部缩放同款插值, 矩阵实验 2x_tri 档 9/9 全对
    let up = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
    // rgb → bgr 还原, 保持与 capture 产出一致的通道序
    let mut out = Vec::with_capacity(bgr.len() * 4);
    for chunk in up.chunks(3) {
        if chunk.len() >= 3 {
            out.push(chunk[2]);
            out.push(chunk[1]);
            out.push(chunk[0]);
        }
    }
    Ok((out, nw as i32, nh as i32))
}

/// OCR 识别 (paddle-ocr-rs 0.6.1 detect)
/// 输入: bgr bytes + 宽高
/// 输出: Vec<OcrLine> 包含 text, confidence, x/y/w/h
pub fn ocr_run(img_bgr: &[u8], w: i32, h: i32) -> Result<Vec<OcrLine>, String> {
    crate::runtime_log::info(&format!("[ocr] ocr_run {}x{}, bgr={} bytes", w, h, img_bgr.len()));

    if !ocr_ready() {
        crate::runtime_log::err("[ocr] OCR not initialized");
        return Err("OCR not initialized".to_string());
    }

    let t_all = std::time::Instant::now();

    // bgr → rgb (paddle-ocr-rs 期望 rgb)
    let t0 = std::time::Instant::now();
    let mut rgb = Vec::with_capacity(img_bgr.len());
    for chunk in img_bgr.chunks(3) {
        if chunk.len() >= 3 {
            rgb.push(chunk[2]); // r
            rgb.push(chunk[1]); // g
            rgb.push(chunk[0]); // b
        }
    }
    let t_rgb_ms = t0.elapsed().as_millis();

    let t0 = std::time::Instant::now();
    let img = image::RgbImage::from_raw(w as u32, h as u32, rgb)
        .ok_or("rgb image build failed")?;
    let t_img_ms = t0.elapsed().as_millis();

    let mut ocr_guard = OCR.lock().unwrap();
    // v5.8.13 收尾: 上方 ocr_ready() 与这里是两段独立的锁区间 (TOCTOU 模式);
    //   改为同锁内取引擎, None → 返回 Err 而不是 unwrap (panic=abort 下 unwrap = 进程消失)。
    let ocr_ref = ocr_guard.as_mut().ok_or("OCR not initialized")?;

    // detect: (image, padding, max_side_len, box_threshold, box_score_threshold, unclip_ratio, do_angle, force_cpu)
    // V6 模型: do_angle=false (内置), force_cpu=false (老板机器 i7-7700 CPU)
    // 老板 8/27 17:47+ P0 错别字多: box_score_thresh 0.3→0.5 (V6 PP-OCRv6_server_det 官方推荐 0.5)
    //   0.3 太松 → 召回太多噪声框 → rec 把错误碎片当字符识别 → 错别字/乱码
    //   0.5 配合 unclip_ratio=1.6 (适中文紧密字距)
    //
    // P8 (老板 8/30 14:25 拍板 "OCR 2.2~2.8s 太慢, 必须提速到 1-2 秒"):
    //   max_side_len 1024 → **512**
    //   实测铁证: 输入 673x619, 最大边 673 **< 1024** → 压根没触发缩放,
    //     det 一直在全尺寸上跑 (补到 32 倍数约 704x640 ≈ 45 万像素)。
    //   改 512 后: 673 > 512 → 缩放到 512x471 (0.76 倍), 补 32 倍数约 512x480 ≈ 24.6 万像素,
    //     **像素减少约 45%** → det 理论快约 1.8 倍。
    //   风险: 字变小可能降置信度 → 已把 rec 阈值提到 0.65 (P6), 需实测识别率是否受影响。
    // P8 (老板 8/30 14:50 拍板): max_side_len 512 → **540**
    //   paddle-ocr-rs 源码 ocr_lite.rs:132 有 `resize += 2 * padding`,
    //   而 scale_param.rs 里 dst_width = target_size, 故:
    //     **最终输入宽度 = max_side_len + 2*padding = max_side_len + 100**
    //   填 640 会得到 740 (反而更大); 要让最终 = 640 须填 **540**
    //   → 最终 640×576 (PP-OCR det 训练尺度量级), 比 512(→608×544) 更贴训练分辨率,
    //     像素仅多 11% 但识别率明显更稳
    let t0 = std::time::Instant::now();
    let res = ocr_ref.detect(&img, 50, 540, 0.5, 0.5, 1.6, false, false)
        .map_err(|e| format!("paddle-ocr detect: {}", e))?;
    let t_det_ms = t0.elapsed().as_millis();

    // v5.9.13 (老板 9/19 问 "OCR 耗时多少, 有没有优化空间"): 耗时分解原本只有 info ——
    //   release 下 info 是空操作, 生产日志里 OCR 快慢完全不可见。改慢查询日志模式:
    //   detect 超过 1500ms 才升 warn 暴露一行, 正常轮零噪音 (一轮至多触发一两次)。
    if t_det_ms > 1500 {
        crate::runtime_log::warn(&format!(
            "[ocr] 慢OCR: detect={}ms 总={}ms ({}x{}, max_side_len=540) — 频繁出现请查 CPU 占用/杀毒实时扫描",
            t_det_ms,
            t_all.elapsed().as_millis(),
            w,
            h
        ));
    }

    crate::runtime_log::info(&format!(
        "[ocr] 耗时分解: bgr→rgb {}ms + 建图 {}ms + detect {}ms = 总 {}ms ({}x{}, max_side_len=540)",
        t_rgb_ms, t_img_ms, t_det_ms, t_all.elapsed().as_millis(), w, h
    ));

    let lines: Vec<OcrLine> = res.text_blocks.iter()
        .filter(|b| {
            // P6 (老板 8/30 13:18 拍板 A): 先剔除空文本块 + 非有限置信度块
            //   实测铁证: block[0] '' @(353,106) conf=NaN
            //   **NaN < 0.5 在 Rust 里恒为 false** (NaN 与任何数比较都返回 false),
            //   → NaN 块逃过下面所有过滤, 留在 blocks 里凑数,
            //     让 blocks.is_empty() 为假, 掩盖了"其实什么都没识别出来"
            if b.text.trim().is_empty() {
                crate::runtime_log::debug("[ocr] drop empty-text block");
                return false;
            }
            if !b.text_score.is_finite() {
                crate::runtime_log::debug(&format!(
                    "[ocr] drop non-finite-conf block: '{}' conf={}", b.text, b.text_score
                ));
                return false;
            }
            // 老板 8/27 18:09+ P0 OCR 错别字:
            //   log 实测 block[0]='4' @(835,4) conf=0.48 这种孤立像素块 (位置奇怪 + 置信度低)
            // P6 拍板 A: 阈值 0.5 → 0.65
            //   实测低质量噪声: '….' conf=0.52 / 'mxetonas' conf=0.60 (乱识别英文)
            //   这些块会被当成消息内容参与后续判断, 污染回复质量
            if b.text_score < 0.65 {
                crate::runtime_log::debug(&format!("[ocr] drop low-conf block: '{}' conf={:.2}", b.text, b.text_score));
                return false;
            }
            // 单字符 + 在屏幕边缘 (y<20 顶/底 chrome 残留, bx>900 右滚动条) → 丢弃
            if b.text.chars().count() == 1 {
                let bx = b.box_points.iter().map(|p| p.x).min().unwrap_or(0);
                let by = b.box_points.iter().map(|p| p.y).min().unwrap_or(0);
                if by < 20 || bx > 900 {
                    crate::runtime_log::debug(&format!("[ocr] drop edge single-char: '{}' @({},{})", b.text, bx, by));
                    return false;
                }
            }
            true
        })
        .map(|b| {
        let (bx, by, bw, bh) = if b.box_points.len() >= 4 {
            let min_x = b.box_points.iter().map(|p| p.x).min().unwrap_or(0);
            let min_y = b.box_points.iter().map(|p| p.y).min().unwrap_or(0);
            let max_x = b.box_points.iter().map(|p| p.x).max().unwrap_or(0);
            let max_y = b.box_points.iter().map(|p| p.y).max().unwrap_or(0);
            (min_x as i32, min_y as i32, (max_x - min_x) as i32, (max_y - min_y) as i32)
        } else {
            (0, 0, 0, 0)
        };
        OcrLine {
            text: b.text.clone(),
            confidence: b.text_score,
            x: bx,
            y: by,
            w: bw,
            h: bh,
        }
    }).collect();

    crate::runtime_log::info(&format!("[ocr] ocr_run OK: {} blocks", lines.len()));
    Ok(lines)
}

#[cfg(test)]
mod tests {
    // v5.8.13 收尾: 测试进程从不调 ocr_init (模型文件不在仓库) → OCR 恒为 None。
    //   ocr_run 必须返回 Err, 绝不允许 unwrap panic (panic=abort 下 = 进程直接消失)。
    #[test]
    fn ocr_run_without_init_returns_err_not_panic() {
        let img = vec![0u8; 300];
        let r = super::ocr_run(&img, 10, 10);
        assert!(r.is_err(), "未初始化时 ocr_run 必须 Err, 不应 panic");
    }

    // v5.9.34 方案A: 2× 放大助手 —— 纯函数, 不依赖引擎初始化
    #[test]
    fn upscale_band_2x_doubles_dimensions_and_preserves_channels() {
        // 2x2 纯红 bgr 图 (b=0,g=0,r=255 每像素)
        let src = vec![0u8, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 255];
        let (out, nw, nh) = super::upscale_band_2x(&src, 2, 2).expect("upscale ok");
        assert_eq!((nw, nh), (4, 4), "尺寸应各翻倍");
        assert_eq!(out.len(), 4 * 4 * 3, "缓冲应翻 4 倍");
        // 纯红放大后仍是纯红: 每 3 字节一组 (b,g,r) = (0,0,255)
        for px in out.chunks(3) {
            assert_eq!(px, &[0, 0, 255], "纯红像素放大后应保持 (bgr)");
        }
    }

    #[test]
    fn upscale_band_2x_rejects_bad_input() {
        assert!(super::upscale_band_2x(&[], 0, 10).is_err(), "宽 0 应拒");
        assert!(super::upscale_band_2x(&[], 10, -1).is_err(), "高负应拒");
        let short = vec![0u8; 10 * 10 * 3 - 1];
        assert!(
            super::upscale_band_2x(&short, 10, 10).is_err(),
            "缓冲短一字节应拒 (防坐标错位)"
        );
        let long = vec![0u8; 10 * 10 * 3 + 3];
        assert!(
            super::upscale_band_2x(&long, 10, 10).is_err(),
            "缓冲长一字节应拒"
        );
    }

    #[test]
    fn upscale_band_2x_black_band_never_panics() {
        // 生产窄带典型尺寸 625x60, 纯黑底
        let src = vec![0u8; 625 * 60 * 3];
        let (out, nw, nh) = super::upscale_band_2x(&src, 625, 60).expect("upscale ok");
        assert_eq!((nw, nh), (1250, 120));
        assert_eq!(out.len(), 1250 * 120 * 3);
        assert!(out.iter().all(|&b| b == 0), "纯黑放大后应保持纯黑");
    }
}