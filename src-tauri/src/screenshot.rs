// H6-12: 截图模块 - xcap 截全屏
// 24h: 用 xcap 截一张图, 老板 v3 机器 1018x755
// 批 A v2: 加 data_path() 给 config/persona 等读取
use std::path::PathBuf;
use xcap::Monitor;

/// data/{name} 路径 (跟 EXE 同目录的 data/)
pub fn data_path(name: &str) -> PathBuf {
    let exe = std::env::current_exe().ok();
    let dir = exe.and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    dir.join("data").join(name)
}

pub struct ScreenCapture {
    pub width: u32,
    pub height: u32,
    pub bgr: Vec<u8>,
}

pub fn capture_primary() -> Result<ScreenCapture, String> {
    let monitors = Monitor::all().map_err(|e| format!("Monitor::all: {}", e))?;
    let monitor = monitors
        .into_iter()
        .next()
        .ok_or_else(|| "no monitor".to_string())?;
    let img = monitor
        .capture_image()
        .map_err(|e| format!("capture_image: {}", e))?;
    let (w, h) = (img.width(), img.height());
    // xcap 返 RGBA, 我们要 BGR
    let rgba = img.as_raw();
    let mut bgr = vec![0u8; rgba.len()];
    for i in 0..(w as usize * h as usize) {
        let o = i * 4;
        bgr[i * 3] = rgba[o + 2];     // B <- R
        bgr[i * 3 + 1] = rgba[o + 1]; // G
        bgr[i * 3 + 2] = rgba[o];     // R <- B
    }
    Ok(ScreenCapture { width: w, height: h, bgr })
}
