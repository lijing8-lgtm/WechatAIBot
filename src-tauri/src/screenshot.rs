// H6-12: 截图模块 - xcap 截全屏
// 24h: 用 xcap 截一张图, 老板 v3 机器 1018x755
// 批 A v2: 加 data_path() 给 config/persona 等读取
use std::path::PathBuf;
use xcap::Monitor;

/// EXE 所在目录 (所有运行期数据都以它为根)
pub fn exe_dir() -> PathBuf {
    let exe = std::env::current_exe().ok();
    exe.and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// data/{name} 路径 (跟 EXE 同目录的 data/)
pub fn data_path(name: &str) -> PathBuf {
    exe_dir().join("data").join(name)
}

/// 去掉 Windows `canonicalize()` 会加上的 `\\?\` 逐字前缀。
///   `std::fs::canonicalize` 在 Windows 上返回 verbatim 路径 (`\\?\D:\...`), 而普通的
///   `Path::join` 结果是 `D:\...`; 两者 `starts_with` 比较会**永远不相等** ——
///   在"父目录不存在所以没法 canonicalize"的场景下, 就会把合法路径误判成越界。
///   v5.8.8: 这是 `safe_media_abs` 单测当场抓到的真实缺陷, 故统一抽到这里。
pub fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p,
    }
}

/// 用于**路径包含关系比较**的规范化: 能 canonicalize 就用规范化结果, 否则用原路径,
/// 两种情况都去 verbatim 前缀, 保证两侧形式一致可比。
pub fn norm_for_compare(p: &std::path::Path) -> PathBuf {
    match p.canonicalize() {
        Ok(c) => strip_verbatim(c),
        Err(_) => strip_verbatim(p.to_path_buf()),
    }
}

/// 已经把 "data/" 前缀含在里面的相对路径 (素材库) → 绝对路径。
/// v5.38.8: 素材库必须走这个函数, 不能走 data_path — 后者会再拼一层 "data"
/// (SEND_ROOT 本身就是 "data/media_send"), 结果是素材被写进 data/data/... 而人和脚本
/// 放在 data/... 的素材 bot 永远看不见 (9/10 老板"发不出图"取证铁证)。
pub fn rel_path(rel: &str) -> PathBuf {
    exe_dir().join(rel)
}

pub struct ScreenCapture {
    pub width: u32,
    pub height: u32,
    pub bgr: Vec<u8>,
    /// 批 D4 v2 (8/24 16:30+ 老板 P0 拍"撤回智谱, 改用微信内置 + OCR"):
    ///   imageproc match_template 需要灰度图, 在 capture_primary 里一次性算好缓存到 gray
    ///   避免主循环重复 bgr→gray 转换 (1024x768 ≈ 800K 像素, 1s 延迟会破坏 alpha18 8.91MB 性能)
    ///   OCR 仍然走 bgr (PaddleOCR 输入是 3 通道)
    pub gray: Vec<u8>,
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
    let mut bgr = vec![0u8; w as usize * h as usize * 3];
    let mut gray = vec![0u8; w as usize * h as usize];
    for i in 0..(w as usize * h as usize) {
        let o = i * 4;
        let r = rgba[o] as f32;
        let g = rgba[o + 1] as f32;
        let b = rgba[o + 2] as f32;
        bgr[i * 3] = rgba[o + 2];     // B
        bgr[i * 3 + 1] = rgba[o + 1]; // G
        bgr[i * 3 + 2] = rgba[o];     // R
        // BT.601 luma: 0.299 R + 0.587 G + 0.114 B (imageproc match_template 用)
        gray[i] = (0.299 * r + 0.587 * g + 0.114 * b) as u8;
    }
    Ok(ScreenCapture { width: w, height: h, bgr, gray })
}

/// BGR 字节数组 → RGB 字节数组 (P2 复用 P1 color_ccoeff_normed 的 RgbImage 输入)
/// 输入: (w, h, bgr: &[u8]) where len = w*h*3, 字节序 B,G,R
/// 输出: Vec<u8> len = w*h*3, 字节序 R,G,B
pub fn bgr_to_rgb(w: u32, h: u32, bgr: &[u8]) -> Vec<u8> {
    let n = (w as usize) * (h as usize);
    let mut rgb = vec![0u8; n * 3];
    for i in 0..n {
        rgb[i * 3]     = bgr[i * 3 + 2]; // R
        rgb[i * 3 + 1] = bgr[i * 3 + 1]; // G
        rgb[i * 3 + 2] = bgr[i * 3];     // B
    }
    rgb
}
