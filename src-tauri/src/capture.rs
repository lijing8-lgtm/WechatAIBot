// capture.rs - v5.2 Phase 1
// 对标旧版 alpha9 production-ready WechatCapture.cs
// 8/14 13:14 老板实测发现: PrintWindow 在微信 4.1 中 work
// 关键是: 微信可能被最小化 (rect = (-32000,-32000) 160x28), 此时直接跳过截图,
// **绝不还原窗口** (老板 12-01 令; 还原是 v5.4.4 挂死三件套之一)。
// DwmFlush 等 DWM 提交后, 再 PrintWindow(PW_RENDERFULLCONTENT) 抓遮挡未最小化窗口。
//
// 完全合规: PrintWindow + DWM 都是 Windows 公开 API, 跟 Snipping Tool 同款

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetWindowDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindow};

// Win32 constants (老板拍板照搬 alpha9)
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(0x00000002);

/// 最小化预检纯函数 (可单测): 最小化态一律拒绝截图, 绝不触发任何窗口还原。
/// 老板 2026-12-01 令: 窗口藏在其他软件后面可以, 最小化/收托盘则跳过本轮并提醒。
pub fn capture_precheck(minimized: bool) -> Result<(), &'static str> {
    if minimized {
        Err("目标窗口已最小化, 跳过截图")
    } else {
        Ok(())
    }
}

/// 窗口所在显示器的 DPI 缩放系数 (**96 DPI → 1.0**)。
///
/// v5.8.9 (根治 ROI 硬编码 100% DPI): roi_detector 的那组常量是老板在 **100% DPI** 上
///   逐像素实测的绝对值 (左侧 chat list 280 / nav 32 / 右边框 4 / 下边框 5 / 输入框 138)。
///   而 PrintWindow 抓到的是**物理像素**: 125% 缩放时窗口物理尺寸整体放大 1.25 倍,
///   常量却还是 100% 的值 → ROI 每条边界都错位 (A36 那次"坐标越界"正是这个根)。
///   有了这个系数即可按 DPI 等比缩放常量; 96 DPI 下系数恰为 1.0 → **零行为变化**。
///
/// 取不到 (老系统 / 无效 hwnd / 无显示器) 一律退化 1.0, 与修复前行为完全一致。
pub fn dpi_scale_for_window(hwnd: HWND) -> f64 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi == 0 {
            1.0
        } else {
            dpi as f64 / 96.0
        }
    }
}

/// 截图硬上限 (毫秒) — 与 uia_nav 同一口径: PrintWindow 打在挂死的目标窗口上时,
/// GDI 调用可能永不返回; 隔离线程 + 硬超时保证监控主线程绝不拖死。
pub const CAPTURE_HARD_TIMEOUT_MS: u64 = 3000;

/// HWND 非 Send — 以裸指针 isize 过线程边界 (窗口句柄本质是内核对象地址, 跨线程使用合法)。
struct SendHwnd(isize);
unsafe impl Send for SendHwnd {}

/// 截屏结果 (复用现有 screenshot::ScreenCapture 结构, 便于调用方无侵入切换)
#[derive(Clone)]
pub struct WindowCapture {
    pub width: u32,
    pub height: u32,
    pub bgr: Vec<u8>,
    /// OCR 灰度缓存 (v5.2 Phase 1 加, 跟现有 screenshot.rs 一致)
    pub gray: Vec<u8>,
}

/// 截微信窗口 — 对齐 WechatCapture.CaptureWindow (alpha9 production-ready)
///
/// 流程 (老板 8/14 13:14+ 拍板):
///   1) 校验 hwnd 有效
///   2) IsIconic → 直接拒绝 (最小化不还原, 老板 12-01 令)
///   3) DwmFlush (等 DWM 提交完成, PrintWindow 才能拿到完整帧)
///   4) PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)
///   5) GetDIBits 提取 BGR + gray
///
/// 失败返回 Err, 调用方 fallback 到 screenshot::capture_primary()
pub fn capture_window(hwnd: HWND) -> Result<WindowCapture, String> {
    crate::runtime_log::info(&format!("[capture] capture_window hwnd=0x{:X}", hwnd.0 as usize));
    let (tx, rx) = std::sync::mpsc::channel::<Result<WindowCapture, String>>();
    let hwnd_raw = SendHwnd(hwnd.0 as isize);
    let spawned = std::thread::Builder::new()
        .name("capture-window".into())
        .spawn(move || {
            let _ = tx.send(capture_window_isolated(HWND(hwnd_raw.0 as _)));
        });
    if spawned.is_err() {
        return Err("截图隔离线程创建失败".into());
    }
    await_capture(rx, CAPTURE_HARD_TIMEOUT_MS)
}

/// 等隔离线程回传结果 (纯逻辑, 可单测): 超时只返回错误, 绝不 join 挂死线程。
fn await_capture<T: Send + 'static>(
    rx: std::sync::mpsc::Receiver<Result<T, String>>,
    timeout_ms: u64,
) -> Result<T, String> {
    match rx.recv_timeout(std::time::Duration::from_millis(timeout_ms)) {
        Ok(r) => r,
        Err(_) => {
            crate::runtime_log::warn(&format!(
                "[capture] 截图硬超时 ({}ms), 本轮跳过 (隔离线程不阻塞监控)",
                timeout_ms
            ));
            Err(format!("截图超时 ({}ms)", timeout_ms))
        }
    }
}

/// 隔离线程内真正的截图实现 (不可直接对外调用: 无超时保护)。
fn capture_window_isolated(hwnd: HWND) -> Result<WindowCapture, String> {
    unsafe {
        if IsWindow(hwnd) == false {
            crate::runtime_log::err("[capture] IsWindow false");
            return Err("微信窗口无效".into());
        }

        // 1) 最小化 → 直接跳过, 绝不还原 (老板 12-01 令; 旧 旧强制还原常量 已彻底删除)
        capture_precheck(IsIconic(hwnd).as_bool()).map_err(|e| {
            crate::runtime_log::warn("[capture] 步骤1: 窗口最小化, 跳过截图 (不还原)");
            e.to_string()
        })?;

        // 2) DWM 刷新 (老板拍板: PrintWindow 在最小化恢复后必须等 DWM 提交)
        let _ = DwmFlush();
        crate::runtime_log::debug("[capture] 步骤2: DwmFlush done");

        // 3) 拿窗口尺寸
        let mut rect = Default::default();
        GetWindowRect(hwnd, &mut rect).map_err(|e| format!("GetWindowRect: {}", e))?;
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w <= 0 || h <= 0 {
            crate::runtime_log::err(&format!("[capture] 窗口尺寸异常 {}x{}", w, h));
            return Err(format!("窗口尺寸异常: {}x{}", w, h));
        }

        // 4) PrintWindow
        let hdc_screen = GetWindowDC(hwnd);
        let mem_dc = CreateCompatibleDC(hdc_screen);
        let bitmap = CreateCompatibleBitmap(hdc_screen, w, h);
        let old_obj = SelectObject(mem_dc, bitmap);

        let printed = PrintWindow(hwnd, mem_dc, PW_RENDERFULLCONTENT);
        if !printed.as_bool() {
            crate::runtime_log::err("[capture] PrintWindow 失败");
            let _ = SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(bitmap);
            let _ = DeleteDC(mem_dc);
            ReleaseDC(hwnd, hdc_screen);
            return Err("PrintWindow 失败".into());
        }
        crate::runtime_log::debug(&format!("[capture] PrintWindow OK {}x{}", w, h));

        // 5) GetDIBits 提取像素 (跟现有 screenshot.rs 同款 BGR+gray)
        // BITMAPINFO 必须是 packed 结构 (windows 0.58 类型)
        let mut bmi = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0, // BI_RGB
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let scan_lines = GetDIBits(
            mem_dc,
            bitmap,
            0,
            h as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut bmi as *mut _ as *mut BITMAPINFO,
            DIB_RGB_COLORS,
        );

        // cleanup
        let _ = SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(hwnd, hdc_screen);

        if scan_lines == 0 {
            return Err("GetDIBits 失败".into());
        }

        // 6) BGRA → BGR + Rec.709 gray (跟 image::open().to_luma8() 一致)
        // 老板 8/27 17:04+ P0 修复: GetDIBits 32bpp BI_RGB 内存字节序是 [B, G, R, X] (little-endian DWORD)
        // 之前把 buf[o](B) 当 R 用 → cap.bgr 实际是 RGB (红蓝互换) → 灰度 R/B 权重颠倒
        // 老板 8/27 18:32+ P0: 模板图 image::open().to_luma8() 用 Rec.709 权重 (0.2126R+0.7152G+0.0722B)
        //   capture 用 BT.601 (0.299/0.587/0.114) → 两边权重差 ~3-7 灰度均值 → 模板匹配永远失配 ~3%
        //   实测 Rec.709 模板 mean=195, BT.601 模板 mean=189 (差 7)
        //   修: 改 Rec.709, 跟模板解码权重完全对齐
        let mut bgr = vec![0u8; (w * h * 3) as usize];
        let mut gray = vec![0u8; (w * h) as usize];
        for i in 0..(w * h) as usize {
            let o = i * 4;
            let r = buf[o + 2] as f32;
            let g = buf[o + 1] as f32;
            let b = buf[o] as f32;
            bgr[i * 3] = buf[o];         // B
            bgr[i * 3 + 1] = buf[o + 1]; // G
            bgr[i * 3 + 2] = buf[o + 2]; // R
            // Rec.709 (BT.709) 灰度: 0.2126R + 0.7152G + 0.0722B
            gray[i] = (0.2126 * r + 0.7152 * g + 0.0722 * b) as u8;
        }

        Ok(WindowCapture {
            width: w as u32,
            height: h as u32,
            bgr,
            gray,
        })
    }
}
#[cfg(test)]
mod precheck_tests {
    use super::*;

    /// 最小化态必须直接拒绝, 且错误信息是人话 (不暴露内部代号)。
    #[test]
    fn minimized_returns_error_without_any_restore() {
        assert_eq!(
            capture_precheck(true),
            Err("目标窗口已最小化, 跳过截图")
        );
        // 该分支是纯函数: 不触碰任何窗口 API, 不存在 ShowWindow/旧强制还原常量 路径。
    }

    #[test]
    fn non_minimized_passes() {
        assert_eq!(capture_precheck(false), Ok(()));
    }

    /// 阶段二-1: 硬超时必须 3000ms, 超时后返回 Err 而不是挂死调用方。
    #[test]
    fn capture_hard_timeout_is_three_seconds() {
        assert_eq!(CAPTURE_HARD_TIMEOUT_MS, 3000);
    }

    #[test]
    fn await_capture_returns_error_on_timeout_without_joining_thread() {
        let (tx, rx) = std::sync::mpsc::channel::<Result<u8, String>>();
        let _ = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            let _ = tx.send(Ok(7u8));
        });
        let err = await_capture(rx, 10).expect_err("10ms 内必须超时");
        assert!(err.contains("截图超时"), "错误文案必须人话: {err}");
    }

    #[test]
    fn await_capture_returns_payload_when_thread_responds() {
        let (tx, rx) = std::sync::mpsc::channel::<Result<u8, String>>();
        let _ = std::thread::spawn(move || {
            let _ = tx.send(Ok(7u8));
        });
        assert_eq!(await_capture(rx, 1000), Ok(7));
    }
}
