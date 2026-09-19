// OCR 耗时基准 (v5.9.13, 老板 9/19 问 "OCR 耗时多少, 有没有优化空间"):
//   用真实 V6 模型 + 真实截图 (生产位 debug_roi_crop.png) 跑 5 轮, 报告每轮 detect 耗时。
//   跑法: cargo run --release --example ocr_bench   (须 MSVC 环境, 与 run-tests.ps1 同款)
//   输入图不足时自动用合成图兜底, 只测速度不测精度。
use paddle_ocr_rs::ocr_lite::OcrLite;
use std::time::Instant;

fn main() {
    let models = std::env::var("WEIKEAI_MODELS_DIR")
        .unwrap_or_else(|_| r"..\..\data\models".to_string());
    let det = format!("{}\\v6_det.onnx", models);
    let rec = format!("{}\\v6_rec.onnx", models);
    let dict = format!("{}\\v6_chars.txt", models);
    for f in [&det, &rec, &dict] {
        if !std::path::Path::new(f).exists() {
            eprintln!("模型缺失: {} — 用 WEIKEAI_MODELS_DIR 指向 models 目录", f);
            std::process::exit(2);
        }
    }
    let shot = std::env::var("WEIKEAI_BENCH_IMG").ok().map(std::path::PathBuf::from).or_else(|| {
        let p = std::path::PathBuf::from(r"..\..\data\debug_roi_crop.png");
        p.exists().then_some(p)
    });

    let mut ocr = OcrLite::new();
    let t0 = Instant::now();
    ocr.init_models_with_dict(&det, &det, &rec, &dict, 2)
        .expect("init models");
    println!("[init] {:?} (det/rec/dict 加载 + 引擎预热)", t0.elapsed());

    let img: image::RgbImage = match &shot {
        Some(p) => image::open(p).expect("open shot").to_rgb8(),
        None => {
            println!("[warn] 没有真实截图, 用合成白底黑字图 (只代表速度不代表识别率)");
            image::RgbImage::from_fn(673, 619, |x, y| {
                if (x / 8 + y / 24) % 7 == 0 { image::Rgb([20, 20, 20]) } else { image::Rgb([245, 245, 245]) }
            })
        }
    };
    println!(
        "[input] {}x{} {:?}",
        img.width(),
        img.height(),
        shot.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "<synthetic>".into())
    );

    // 真实参数 (ocr.rs:143): padding=50 max_side_len=540 box=0.5 score=0.5 unclip=1.6 no-angle
    for i in 1..=5 {
        let t = Instant::now();
        let r = ocr
            .detect(&img, 50, 540, 0.5, 0.5, 1.6, false, false)
            .expect("detect");
        println!(
            "[run {}] detect {:?} → {} blocks",
            i,
            t.elapsed(),
            r.text_blocks.len()
        );
    }
}
