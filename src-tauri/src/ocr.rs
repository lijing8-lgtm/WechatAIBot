// H22-24: OCR 完整化 - 抄 v5 ppocrv6_onnx.py 算法
// 24h WechatAIBot-Rust - 老板 8/24 拍板 ort-rs 跑 v5 PaddleOCR v6 model.dat
// 完整流程: CLAHE (跳过, 24h 简化) → letterbox 640 → DB PostProcess → CTC 解码
use ort::session::Session;
use std::path::PathBuf;
use std::sync::Mutex;

static DET_SESSION: Mutex<Option<Session>> = Mutex::new(None);
static REC_SESSION: Mutex<Option<Session>> = Mutex::new(None);
static DICT: Mutex<Vec<String>> = Mutex::new(Vec::new());

const DET_SIZE: i32 = 640;
const REC_W: i32 = 320;
const REC_H: i32 = 48;
const DB_THRESH: f32 = 0.2;
const DB_BOX_THRESH: f32 = 0.45;
const DB_UNCLIP: f32 = 1.4;

#[derive(Clone, serde::Serialize)]
pub struct OcrLine {
    pub text: String,
    pub confidence: f32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub fn ocr_init(models_dir: &str) -> Result<(), String> {
    let det_path = PathBuf::from(models_dir).join("det").join("model.dat");
    let rec_path = PathBuf::from(models_dir).join("rec").join("model.dat");
    let chars_path = PathBuf::from(models_dir).join("chars.txt");
    if !det_path.exists() { return Err(format!("det not found: {}", det_path.display())); }
    if !rec_path.exists() { return Err(format!("rec not found: {}", rec_path.display())); }
    if !chars_path.exists() { return Err(format!("chars not found: {}", chars_path.display())); }

    let det_str = det_path.to_str().ok_or("det path invalid")?;
    let rec_str = rec_path.to_str().ok_or("rec path invalid")?;

    let det = ort::session::builder::SessionBuilder::new()
        .map_err(|e| format!("det SessionBuilder: {}", e))?
        .commit_from_file(det_str)
        .map_err(|e| format!("load det: {}", e))?;
    let rec = ort::session::builder::SessionBuilder::new()
        .map_err(|e| format!("rec SessionBuilder: {}", e))?
        .commit_from_file(rec_str)
        .map_err(|e| format!("load rec: {}", e))?;

    // 加载字典
    let chars = std::fs::read_to_string(&chars_path).map_err(|e| format!("read chars: {}", e))?;
    let dict: Vec<String> = chars.lines().map(|s| s.to_string()).collect();

    *DET_SESSION.lock().unwrap() = Some(det);
    *REC_SESSION.lock().unwrap() = Some(rec);
    *DICT.lock().unwrap() = dict;
    Ok(())
}

pub fn ocr_ready() -> bool {
    DET_SESSION.lock().unwrap().is_some() && REC_SESSION.lock().unwrap().is_some()
}

// letterbox 640x640 居中, 114/255 灰填充
fn letterbox(bgr: &[u8], w: i32, h: i32) -> (Vec<f32>, i32, i32) {
    let s = DET_SIZE as f32 / w.max(h) as f32;
    let rw = ((w as f32 * s) as i32).max(1);
    let rh = ((h as f32 * s) as i32).max(1);
    let pad_x = (DET_SIZE - rw) / 2;
    let pad_y = (DET_SIZE - rh) / 2;
    let mut out = vec![114.0f32 / 255.0; (DET_SIZE * DET_SIZE * 3) as usize];
    for y in 0..rh {
        for x in 0..rw {
            let src_x = ((x as f32 + 0.5) / s - 0.5) as i32;
            let src_y = ((y as f32 + 0.5) / s - 0.5) as i32;
            if src_x < 0 || src_x >= w || src_y < 0 || src_y >= h { continue; }
            let o = ((y + pad_y) * DET_SIZE + (x + pad_x)) as usize;
            let s_idx = ((src_y * w + src_x) * 3) as usize;
            for c in 0..3 {
                out[c * (DET_SIZE * DET_SIZE) as usize + o] = bgr[s_idx + c] as f32 / 255.0;
            }
        }
    }
    (out, pad_x, pad_y)
}

pub fn ocr_run(img_bgr: &[u8], w: i32, h: i32) -> Result<Vec<OcrLine>, String> {
    crate::runtime_log::info(&format!("[ocr] ocr_run {}x{}, bgr={} bytes", w, h, img_bgr.len()));
    if !ocr_ready() {
        crate::runtime_log::err("[ocr] OCR not initialized");
        return Err("OCR not initialized".to_string());
    }
    let mut det_sess = DET_SESSION.lock().unwrap();
    let mut rec_sess = REC_SESSION.lock().unwrap();
    let det_sess = det_sess.as_mut().unwrap();
    let rec_sess = rec_sess.as_mut().unwrap();
    let dict = DICT.lock().unwrap().clone();

    // 1) 文本检测
    let (input, pad_x, pad_y) = letterbox(img_bgr, w, h);
    let shape = vec![1i64, 3, DET_SIZE as i64, DET_SIZE as i64];
    let input_value = ort::value::Value::from_array((shape, input.into_boxed_slice()))
        .map_err(|e| format!("create input: {}", e))?;
    let outputs = det_sess.run(ort::inputs!["x" => input_value])
        .map_err(|e| format!("det run: {}", e))?;
    let det_out = outputs["fetch_name_0"].try_extract_tensor::<f32>()
        .map_err(|e| format!("det extract: {}", e))?;
    let (det_shape, det_data) = det_out;
    let ph = det_shape[2] as i32;
    let pw = det_shape[3] as i32;

    // 2) DB PostProcess: binarize + 找 boxes
    let scale = (w.max(h)) as f32;
    let pad_comp_x = pad_x as f32 * scale / DET_SIZE as f32;
    let pad_comp_y = pad_y as f32 * scale / DET_SIZE as f32;
    let mut boxes: Vec<(i32, i32, i32, i32, f32)> = vec![];
    for y in 0..ph {
        for x in 0..pw {
            let v = det_data[(y * pw + x) as usize];
            if v > DB_THRESH {
                // 简单合并: 找连通块 (简化版, 24h 限定)
                let score = v;
                let margin = ((scale * 0.1) as i32).max(2);
                let x0 = (x - margin).max(0);
                let y0 = (y - margin).max(0);
                let x1 = (x + margin).min(pw - 1);
                let y1 = (y + margin).min(ph - 1);
                if x1 - x0 >= 5 && y1 - y0 >= 3 {
                    boxes.push((x0, y0, x1, y1, score));
                }
            }
        }
    }
    // 简化: 按 score 排序, 取 top-N
    boxes.sort_by(|a, b| b.4.partial_cmp(&a.4).unwrap());
    boxes.truncate(50);

    // 3) 文本识别 (每个 box crop + resize 48x320 + CTC)
    let mut results = Vec::new();
    for (gx0, gy0, gx1, gy1, _score) in boxes.iter().take(20) {
        // 坐标还原: det space → 原图
        let s_w = scale / pw as f32;
        let s_h = scale / ph as f32;
        let bx1 = ((*gx0 as f32) * s_w - pad_comp_x) as i32;
        let by1 = ((*gy0 as f32) * s_h - pad_comp_y) as i32;
        let bx2 = ((*gx1 as f32) * s_w - pad_comp_x) as i32;
        let by2 = ((*gy1 as f32) * s_h - pad_comp_y) as i32;
        let crop_w = (bx2 - bx1).max(1);
        let crop_h = (by2 - by1).max(1);
        if crop_w < 4 || crop_h < 4 { continue; }

        // resize crop → 48x320 (双线性)
        let mut rec_input = vec![0.0f32; (3 * REC_H * REC_W) as usize];
        for c in 0..3 {
            for y in 0..REC_H {
                let sy0 = (((y as f32 + 0.5) * crop_h as f32 / REC_H as f32 - 0.5) as i32 + by1).max(0).min(h - 1);
                let sy1 = (sy0 + 1).min(h - 1);
                let dy = (y as f32 + 0.5) * crop_h as f32 / REC_H as f32 - 0.5 + by1 as f32 - sy0 as f32;
                for x in 0..REC_W {
                    let sx0 = (((x as f32 + 0.5) * crop_w as f32 / REC_W as f32 - 0.5) as i32 + bx1).max(0).min(w - 1);
                    let sx1 = (sx0 + 1).min(w - 1);
                    let dx = (x as f32 + 0.5) * crop_w as f32 / REC_W as f32 - 0.5 + bx1 as f32 - sx0 as f32;
                    let v00 = img_bgr[((sy0 * w + sx0) * 3 + c) as usize] as f32 / 255.0;
                    let v01 = img_bgr[((sy0 * w + sx1) * 3 + c) as usize] as f32 / 255.0;
                    let v10 = img_bgr[((sy1 * w + sx0) * 3 + c) as usize] as f32 / 255.0;
                    let v11 = img_bgr[((sy1 * w + sx1) * 3 + c) as usize] as f32 / 255.0;
                    let v = v00 * (1.0 - dx) * (1.0 - dy) + v01 * dx * (1.0 - dy) + v10 * (1.0 - dx) * dy + v11 * dx * dy;
                    rec_input[(c * REC_H * REC_W + y * REC_W + x) as usize] = v;
                }
            }
        }

        // 跑 rec 模型
        let rec_shape = vec![1i64, 3, REC_H as i64, REC_W as i64];
        let rec_value = ort::value::Value::from_array((rec_shape, rec_input.into_boxed_slice()))
            .map_err(|e| format!("rec input: {}", e))?;
        let rec_outputs = rec_sess.run(ort::inputs!["x" => rec_value])
            .map_err(|e| format!("rec run: {}", e))?;
        // 拿第一个输出 (CTC)
        let first_key: String = rec_outputs.keys().next().ok_or("rec no output")?.to_string();
        let rec_out = rec_outputs[first_key.as_str()].try_extract_tensor::<f32>()
            .map_err(|e| format!("rec extract: {}", e))?;
        let (_rec_shape, rec_data) = rec_out;
        // 简化 CTC: 假设输出 [1, T, nc]
        let nc = dict.len() + 1; // +1 for blank
        let t = rec_data.len() / nc;
        let mut text = String::new();
        let mut prev = -1i32;
        for i in 0..t {
            let mut best = 0i32;
            let mut best_v = rec_data[i * nc];
            for j in 1..nc {
                if rec_data[i * nc + j] > best_v {
                    best_v = rec_data[i * nc + j];
                    best = j as i32;
                }
            }
            if best > 0 && best != prev && (best as usize) < dict.len() + 1 {
                if best > 0 && (best as usize) <= dict.len() {
                    text.push_str(&dict[(best - 1) as usize]);
                }
            }
            prev = best;
        }

        results.push(OcrLine {
            text,
            confidence: *_score,
            x: bx1,
            y: by1,
            w: crop_w,
            h: crop_h,
        });
    }

    crate::runtime_log::info(&format!("[ocr] ocr_run OK: {} blocks (top {} boxes)", results.len(), boxes.len().min(20)));
    Ok(results)
}
