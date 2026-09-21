// capture.rs - v5.2 Phase 1
// 对标旧版 alpha9 production-ready WechatCapture.cs
// 8/14 13:14 老板实测发现: PrintWindow 在微信 4.1 中 work
// 关键是: 微信可能被最小化 (rect = (-32000,-32000) 160x28), 必须 IsIconic + SW_RESTORE
// 然后 DwmFlush 等 DWM 提交, 再 PrintWindow(PW_RENDERFULLCONTENT)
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
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, IsWindow, ShowWindow, SHOW_WINDOW_CMD,
};

// Win32 constants (老板拍板照搬 alpha9)
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(0x00000002);
const SW_RESTORE: SHOW_WINDOW_CMD = SHOW_WINDOW_CMD(9);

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
///   2) IsIconic → SW_RESTORE (强制恢复最小化)
///   3) DwmFlush (等 DWM 提交完成, PrintWindow 才能拿到完整帧)
///   4) PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT)
///   5) GetDIBits 提取 BGR + gray
///
/// 失败返回 Err, 调用方 fallback 到 screenshot::capture_primary()
pub fn capture_window(hwnd: HWND) -> Result<WindowCapture, String> {
    crate::runtime_log::info(&format!("[capture] capture_window hwnd=0x{:X}", hwnd.0 as usize));
    unsafe {
        if IsWindow(hwnd) == false {
            crate::runtime_log::err("[capture] IsWindow false");
            return Err("微信窗口无效".into());
        }

        // 1) 最小化了 → 强制恢复 (老板 8/14 13:14+ 拍板)
        if IsIconic(hwnd).as_bool() {
            crate::runtime_log::info("[capture] 步骤1: 最小化中, SW_RESTORE");
            let _ = ShowWindow(hwnd, SW_RESTORE);
            std::thread::sleep(std::time::Duration::from_millis(300));
        }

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