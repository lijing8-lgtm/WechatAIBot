// watcher.rs - Phase 3-4 (老板 8/25 09:13+ 拍"Phase 3-4 一气呵成")
// 对标旧版 alpha9 WechatAIBot.Core/Wechat/WechatWatcher.cs (L1-627)
// 微信监控器 — 整合 trigger -> capture -> OCR -> diff -> pipeline -> send
// 事件驱动架构 (老板拍板保留 Rust 当前架构)
//
//   微信主窗口 (EnumWindows: Qt51514QWindowIcon + title=="微信" + process Weixin)
//   ↓ capture_window (PrintWindow + IsIconic/SW_RESTORE + DwmFlush)
//   ↓ ocr_run (窗口截图 → TextBlocks)
//   ↓ ExtractPeerLatestLine (颜色判断 v3.1: 绿色=自己排除, 灰色=对方保留)
//   ↓ v5.3.8 老板 8/27 00:46+ 拍板: 删防抖 (用户连发同内容会漏回复), 2 轮内部 row1_hash 退出机制接管
//   ↓ ReplyPipeline.process (名单→dedup→KB→RAG→LLM→300→dead-loop→history)
//   ↓ 发送 (input box 右下角偏移 (rect.right-100, rect.bottom-100) + SetClipboard + Ctrl+V + Enter)

use std::sync::Mutex;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    IsWindow, IsWindowVisible,
};

use crate::ocr::OcrLine;
use crate::reply_pipeline::ReplyPipeline;

/// 微信主窗口类名 (微信 4.1, Qt 渲染)
const WECHAT_CLASS_QT: &str = "Qt51514QWindowIcon";
/// 微信 4.0 主窗口类名
const WECHAT_CLASS_OLD: &str = "WeChatMainWndForPC";

/// 微信进程名 (wechat.exe → "Weixin")
const WECHAT_PROCESS: &str = "Weixin";

/// 全局 watcher 状态 (防抖 + 计数, 对标 alpha9 L50-59)
/// 注意: HWND 不是 Send, 静态存 i64 (raw pointer), 用前转 HWND
pub struct WatcherState {
    /// 上次对方最新一条 (防抖, 对标 alpha9 _lastPeerLatest L52)
    last_peer_latest: Mutex<String>,
    /// 微信主窗口 hwnd (raw i64, 对标 alpha9 _wechatHwnd L50)
    wechat_hwnd: Mutex<Option<i64>>,
    /// 触发次数计数
    pub trigger_count: Mutex<u32>,
    /// 发送成功计数
    pub reply_sent_count: Mutex<u32>,
    /// 上次错误
    pub last_error: Mutex<String>,
}

impl WatcherState {
    pub fn new() -> Self {
        Self {
            last_peer_latest: Mutex::new(String::new()),
            wechat_hwnd: Mutex::new(None),
            trigger_count: Mutex::new(0),
            reply_sent_count: Mutex::new(0),
            last_error: Mutex::new(String::new()),
        }
    }

    pub fn set_error(&self, e: String) {
        *self.last_error.lock().unwrap() = e;
    }
}

impl Default for WatcherState {
    fn default() -> Self {
        Self::new()
    }
}

/// 静态 watcher 状态
pub static WATCHER: once_cell::sync::Lazy<WatcherState> =
    once_cell::sync::Lazy::new(WatcherState::new);

/// 找微信主窗口 — 对标 alpha9 FindWechatMainWindow (L571-615)
/// 8/15 12:05+ 修: 不再 IsWindowVisible 过滤 — 老板机器微信全在托盘但 visible=False
/// 唯一性靠 title=="微信" + process=="Weixin", vis=False 也要拿
pub fn find_wechat_main_window() -> Option<HWND> {
    crate::runtime_log::debug("[watcher] find_wechat_main_window 扫描开始");
    // EnumWindows 需要 extern fn (windows 0.58 用 WNDENUMPROC = unsafe extern "system" fn(HWND, LPARAM) -> BOOL)
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::BOOL {
        // 1) class name
        let mut cls_buf = [0u16; 256];
        let cls_len = unsafe { GetClassNameW(hwnd, &mut cls_buf) };
        if cls_len == 0 {
            return true.into(); // 继续
        }
        let cls_name = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);

        // 2) 进程名必须 Weixin (排除其他 Qt 窗口)
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        let proc_name = get_process_name(pid);
        if proc_name != WECHAT_PROCESS {
            return true.into();
        }

        // 3) title
        let mut title_buf = [0u16; 256];
        let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
        let title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };

        // 老板 8/25 15:56+ 拍板: 微信窗口只需要匹配标题"微信"这两个字
        //   之前的 cls_name OR 条件 (WECHAT_CLASS_OLD || WeChatMainWindow) 全删, 4.0 旧版类名已过时
        //   不加 IsWindowVisible / 尺寸 / WS_EX_TOOLWINDOW 复杂检查 (老板: 程序运行逻辑对就不需要狗屁fallback)
        //   找不到时由 calibrate_now / run_now UI 提示"任务栏没有找到微信图标，点击失败"
        let is_main = title.contains("微信");
        if !is_main {
            return true.into();
        }

        // 4) 取面积最大 (多个候选时)
        let mut rect = windows::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
            let area = (rect.right - rect.left) * (rect.bottom - rect.top);
            if area > 0 {
                // 通过 lparam 传递结果 (静态变量无法用闭包捕获)
                unsafe {
                    let ptr = lparam.0 as *mut (i32, isize); // (best_area, hwnd as isize)
                    if !ptr.is_null() {
                        let state = &mut *ptr;
                        if area > state.0 {
                            state.0 = area;
                            state.1 = hwnd.0 as isize;
                        }
                    }
                }
            }
        }
        true.into() // 继续枚举
    }

    let mut state: (i32, isize) = (0, 0);
    unsafe {
        let _ = EnumWindows(Some(enum_proc), windows::Win32::Foundation::LPARAM(&mut state as *mut _ as isize));
    }
    if state.1 == 0 {
        None
    } else {
        Some(HWND(state.1 as *mut _))
    }
}

/// 拿进程名 (Win32 OpenProcess + GetModuleFileNameExW, 老板 v2.5.18 真跑通路径)
/// 8/25 老板拍: QueryFullProcessImageNameW 在 windows crate 0.58 不可用, 换 GetModuleFileNameExW
/// Python 已验证: GetModuleFileNameExW 返回 23, path="D:\微信\weixin\Weixin.exe"
fn get_process_name(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
        if let Ok(h) = handle {
            if !h.is_invalid() {
                // 优先 GetModuleFileNameExW (windows 0.58 标准路径, 已验证可用)
                let mut buf = [0u16; 512];
                let n = psapi_get_module_file_name(h, &mut buf);
                if n > 0 {
                    let path = String::from_utf16_lossy(&buf[..n as usize]);
                    let name = path.rsplit('\\').next().unwrap_or("");
                    let exe = name.strip_suffix(".exe").unwrap_or(name);
                    return exe.to_string();
                }
            }
        }
    }
    String::new()
}

/// GetModuleFileNameExW wrapper — 老板 v2.5.18 真跑通路径 (windows crate 0.58 + Win32_System_ProcessStatus feature)
fn psapi_get_module_file_name(handle: windows::Win32::Foundation::HANDLE, buf: &mut [u16]) -> u32 {
    unsafe {
        use windows::Win32::System::ProcessStatus::GetModuleFileNameExW;
        GetModuleFileNameExW(handle, None, buf)
    }
}

/// 采样气泡背景颜色 (4 角外 3x3, 对标 alpha9 SampleBubbleColor L467-507)
/// 老板 8/15 13:14+ 截图确认: AI 消息气泡是绿底 (BGR ~155, 230, 165)
/// 对方消息气泡是灰底 (BGR ~220, 220, 220)
/// 返回 (is_own, avgR, avgG, avgB, count)
fn sample_bubble_color(
    bgr: &[u8], w: i32, h: i32,
    center_x: i32, center_y: i32, text_w: i32, text_h: i32,
) -> (bool, f64, f64, f64, i32) {
    if center_x < 0 || center_y < 0 || center_x >= w || center_y >= h {
        return (false, 0.0, 0.0, 0.0, 0);
    }

    let offset = 3; // 文字 bbox 外 3 像素 (在气泡 padding 区域)
    let x1 = center_x - text_w / 2 - offset;
    let x2 = center_x + text_w / 2 + offset;
    let y1 = center_y - text_h / 2 - offset;
    let y2 = center_y + text_h / 2 + offset;
    let corners = [(x1, y1), (x2, y1), (x1, y2), (x2, y2)];

    let mut sum_r = 0i64;
    let mut sum_g = 0i64;
    let mut sum_b = 0i64;
    let mut count = 0i32;

    for (cx, cy) in corners {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let x = cx + dx;
                let y = cy + dy;
                if x < 0 || x >= w || y < 0 || y >= h {
                    continue;
                }
                let idx = (y * w + x) as usize * 3;
                sum_b += bgr[idx] as i64; // BGR order
                sum_g += bgr[idx + 1] as i64;
                sum_r += bgr[idx + 2] as i64;
                count += 1;
            }
        }
    }
    if count == 0 {
        return (false, 0.0, 0.0, 0.0, 0);
    }
    let avg_r = sum_r as f64 / count as f64;
    let avg_g = sum_g as f64 / count as f64;
    let avg_b = sum_b as f64 / count as f64;
    // 老板 13:14+ 截图确认: 绿底 BGR ~ (155, 230, 165), G > R+30, G > B+20, G > 200
    // 灰色背景 BGR ~ (250, 250, 250) 或 (220, 220, 220), G ≈ R ≈ B
    let is_own = avg_g > avg_r + 30.0 && avg_g > avg_b + 20.0 && avg_g > 200.0;
    (is_own, avg_r, avg_g, avg_b, count)
}

/// 提取"对方最新一条" (对标 alpha9 ExtractPeerLatestLine L381-447)
/// 颜色判断 v3.1: 绿色=自己排除, 灰色=对方保留, 时间戳 Y 孤立排除, 合并同一消息多行
pub fn extract_peer_latest_line(blocks: &[OcrLine], bgr: &[u8], w: i32, h: i32) -> String {
    if blocks.is_empty() {
        return String::new();
    }

    // 1) 过滤: 排除自己 (绿色气泡), 保留对方 (灰色)
    //    老板 8/27 16:18+ P0: 排除左侧聊天列表区 (x < CHAT_LIST_WIDTH=311)
    //    之前左侧栏 "折叠置顶聊天" / 按钮图标 (灰底) 被误判为对方气泡 → 乱码混入
    let chat_left = crate::roi_detector::CHAT_LIST_WIDTH;
    let mut peer: Vec<(usize, bool)> = Vec::new(); // (block idx, is_own)
    for (i, b) in blocks.iter().enumerate() {
        let cx = b.x + b.w / 2;
        let cy = b.y + b.h / 2;
        if cx < chat_left {
            continue; // 左侧栏 / 顶部 chrome, 不是聊天内容
        }
        let (is_own, _, _, _, _) = sample_bubble_color(bgr, w, h, cx, cy, b.w, b.h);
        peer.push((i, is_own));
    }

    // 2) 按 Y 倒序 (Y 越大越靠下 = 最新消息)
    let mut peer_sorted: Vec<usize> = peer
        .iter()
        .filter(|(_, is_own)| !*is_own)
        .map(|(i, _)| *i)
        .collect();
    peer_sorted.sort_by(|a, b| blocks[*b].y.cmp(&blocks[*a].y));

    if peer_sorted.is_empty() {
        return String::new();
    }

    // 3) 排除时间戳: 时间戳 Y 跟前一个块差 > 25 = 孤立
    let mut top1 = peer_sorted[0];
    if peer_sorted.len() >= 2 {
        let top1_y = blocks[top1].y;
        let top2_y = blocks[peer_sorted[1]].y;
        if (top1_y - top2_y).abs() > 25 {
            // top1 是孤立 (时间戳), 用 peer[1]
            top1 = peer_sorted[1];
        }
    }

    // 4) 合并同一消息 (Y 差 < 25) 的多行
    let mut sb = blocks[top1].text.clone();
    for &i in &peer_sorted {
        if blocks[i].text == blocks[top1].text {
            continue;
        }
        if (blocks[i].y - blocks[top1].y).abs() < 25 {
            sb.push_str(&blocks[i].text);
        } else {
            break;
        }
    }
    sb.trim().to_string()
}

/// 主流程: 处理一次触发 (对标 .NET ClientWatcher.OnNewMessage L226-300)
/// v5.2.3 (老板 8/25 14:07+ 拍 A): 多轮循环 + SwitchToUnreadChat (双击绿圆+row1) + row1 hash 退出
/// 老板 8/25 13:55+ 反馈: "没有走完整链路-没有双击绿圆，没有点击row1" → 补齐
///
/// 流程 (对标 .NET):
///   for round in 1..=MAX_ROUNDS (2 轮, 老板 8/18 23:42+ 拍板):
///     激活微信 → switch_to_unread (双击绿圆 → 角标检查 → 点 row1)
///     → 截图 → OCR → (空 → vision 兜底) → 提取对方消息 → 防抖 → pipeline → 发送
///     → row1 hash 跟历史比对 (一样 = 双击循环回起点 = 全部未读处理完 → 退出)
pub fn handle_new_message(pipeline: &mut ReplyPipeline) -> Result<(String, String), String> {
    crate::runtime_log::info("[watcher] handle_new_message START");
    // v5.3 统计埋点: fire 触发
    crate::stats::record_fire();
    let mut trigger_count = WATCHER.trigger_count.lock().unwrap();
    *trigger_count += 1;
    crate::runtime_log::info(&format!("[watcher] trigger_count={}", *trigger_count));
    drop(trigger_count);

    // 1) 找微信主窗口 (缓存失效才重找, 对标 alpha9 L229-238)
    let hwnd = {
        let cached = WATCHER.wechat_hwnd.lock().unwrap();
        if let Some(h) = *cached {
            let hwnd = HWND(h as *mut _);
            if unsafe { IsWindow(hwnd) }.as_bool() {
                crate::runtime_log::debug(&format!("[watcher] 用缓存 hwnd=0x{:X}", h as usize));
                Some(hwnd)
            } else {
                crate::runtime_log::warn("[watcher] 缓存 hwnd 已失效, 重新找");
                None
            }
        } else {
            crate::runtime_log::debug("[watcher] 没缓存, 开始 EnumWindows");
            None
        }
    };
    let hwnd = match hwnd {
        Some(h) => h,
        None => {
            let found = find_wechat_main_window().ok_or_else(|| {
                crate::runtime_log::err("[watcher] 找不到微信主窗口 (微信没开?)");
                "找不到微信主窗口".to_string()
            })?;
            crate::runtime_log::info(&format!("[watcher] 找到主窗口 hwnd=0x{:X}", found.0 as usize));
            *WATCHER.wechat_hwnd.lock().unwrap() = Some(found.0 as i64);
            found
        }
    };

    // ===== 多轮循环 (对标 .NET OnNewMessage L256-270, MaxRounds=2) =====
    const MAX_ROUNDS: usize = 2; // 老板 8/18 23:42+ 拍板: 1 次提示 = 1 轮 + 1 轮遗漏兜底
    let mut row1_hashes: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut final_result: Result<(String, String), String> = Err("未处理任何轮次".to_string());

    for round in 1..=MAX_ROUNDS {
        crate::runtime_log::info(&format!("[watcher] === 循环第 {}/{} 轮 ===", round, MAX_ROUNDS));

        // 每轮: 激活 → 切未读 → 处理当前 chat
        let round_result = process_one_round(hwnd, pipeline);

        // 记录结果 (最后一轮的结果作为最终返回)
        match &round_result {
            Ok((chat, reply)) => {
                crate::runtime_log::info(&format!("[watcher] 第 {} 轮 OK: {} → {}", round, chat, reply));
            }
            Err(e) => {
                crate::runtime_log::warn(&format!("[watcher] 第 {} 轮结束: {}", round, e));
            }
        }
        final_result = round_result;

        // row1 hash 退出检查 (对标 .NET IsRow1Repeated, 老板 8/17 17:42+ 拍板: 跟全部历史比对)
        if round < MAX_ROUNDS {
            if let Ok(cap) = crate::capture::capture_window(hwnd) {
                if let Some(h) = crate::unread_jumper::row1_hash(&cap) {
                    if row1_hashes.contains(&h) {
                        crate::runtime_log::info(&format!(
                            "[watcher] 循环退出: row1 hash 重复 (双击回起点, 全部未读处理完, 老板 8/17 17:42+ 拍板)"
                        ));
                        break;
                    }
                    crate::runtime_log::debug(&format!("[watcher] row1 hash={:.12}... 记入历史", h));
                    row1_hashes.insert(h);
                }
            }
        }
    }

    crate::runtime_log::info("[watcher] handle_new_message END");
    final_result
}

/// 单轮处理: 激活 → 切未读 (双击绿圆+row1) → 截图 → OCR → (vision 兜底) → pipeline → 发送
/// 对标 .NET OnNewMessageInternalAsync (L380-610)
fn process_one_round(
    hwnd: HWND,
    pipeline: &mut ReplyPipeline,
) -> Result<(String, String), String> {
    // 2) 激活微信窗口 (老板 8/25 17:04+ 拍板 v5.2.4: 用 foreground.rs 的 ensure_in_foreground
    //    不用 calibrate.rs 的 activate_wechat_window, 避免 minimize+restore 卡顿
    //    SwitchToThisWindow + BringWindowToTop: 不抢焦点但 z-order 最上, SendInput 仍能精确命中
    crate::runtime_log::info("[watcher] 步骤2: ensure_in_foreground (SwitchToThisWindow + BringWindowToTop)");
    if !crate::foreground::ensure_in_foreground(hwnd) {
        crate::runtime_log::warn("[watcher] 步骤2: ensure_in_foreground 失败 (前台可能被强占), 继续");
    }

    // 2.5) 切未读会话 (v5.2.3 老板 8/25 14:07+ 拍 A: 双击绿圆 + 角标检查 + 点 row1)
    //      v5.2.4 老板 8/25 17:04+ 拍板: switch_to_unread 内部已调 ensure_in_foreground, 这里不再重复
    //      对标 .NET SwitchToUnreadChat v10 4 步 (ClientWindowHelper L126-249)
    //      NoBadge = 已在最新消息 (继续 OCR 当前 chat); Switched = 切到未读会话
    match crate::unread_jumper::switch_to_unread(hwnd) {
        Ok(crate::unread_jumper::SwitchResult::Switched) => {
            crate::runtime_log::info("[watcher] 步骤2.5: 已切到未读会话");
        }
        Ok(crate::unread_jumper::SwitchResult::NoBadge) => {
            crate::runtime_log::info("[watcher] 步骤2.5: 角标消失, 已在最新消息, 直接处理当前 chat");
        }
        Err(e) => {
            // 对标 .NET: SwitchToUnreadChat 失败不 fallback (老板 17:10+ 拍板), 但流程继续 (当前 chat 照样处理)
            crate::runtime_log::warn(&format!("[watcher] 步骤2.5 切未读失败: {} (继续处理当前 chat)", e));
        }
    }

    // 3) 截图微信窗口 (PrintWindow, 对标 alpha9 CaptureWindow)
    crate::runtime_log::info("[watcher] 步骤3: capture_window");
    let cap = crate::capture::capture_window(hwnd)?;
    let w = cap.width as i32;
    let h = cap.height as i32;
    crate::runtime_log::info(&format!("[watcher] 步骤3 OK: 截图 {}x{}, bgr={} bytes", w, h, cap.bgr.len()));

    // 3.5) 拿 chat area ROI (用 RoiInfo.top 动态 Y, 对标 .NET ClientWatcher.ExtractChatTitle L1093)
    //   老板 8/27 01:24+ 拍板: 不要 fallback — ROI detect 失败直接报错
    //   v5.3.9 老板 8/27 01:57+ + 02:05+ 拍板: 纯算术 (大窗口) + 整个窗口 fallback (小窗口, 联系人消失)
    //   老板 8/16 18:14+ 拍板: titleYMax = info.TopY (chat area 顶部 = nav bar 底部)
    crate::runtime_log::info("[watcher] 步骤3.5: ROI_CACHE.get_or_detect (拿 RoiInfo.top 动态值)");
    let roi = {
        let gray = image::GrayImage::from_raw(cap.width, cap.height, cap.gray.clone())
            .ok_or_else(|| {
                crate::runtime_log::err("[watcher] GrayImage::from_raw 失败");
                "GrayImage::from_raw 失败".to_string()
            })?;
        let roi = crate::roi_cache::ROI_CACHE.get_or_detect(&gray, hwnd.0 as i64)
            .map_err(|e| {
                crate::runtime_log::err(&format!("[roi] ROI detect 失败 (老板 8/27 02:01+ 拍板: 不要再用错 ROI fallback): {}", e));
                format!("ROI detect 失败: {}", e)
            })?;
        roi
    };
    crate::runtime_log::info(&format!("[watcher] 步骤3.5 OK: ROI top={} bottom={} left={} right={} method={}", roi.top, roi.bottom, roi.left, roi.right, roi.method));

    // 4) OCR 识别 (窗口截图 → TextBlocks)
    crate::runtime_log::info("[watcher] 步骤4: ocr_run");
    let blocks = crate::ocr::ocr_run(&cap.bgr, w, h)?;
    if blocks.is_empty() {
        crate::runtime_log::warn("[watcher] 步骤4 FAIL: OCR 无结果");
        return Err("OCR 无结果".to_string());
    }
    crate::runtime_log::info(&format!("[watcher] 步骤4 OK: OCR 识别出 {} 个 block", blocks.len()));
    for (i, b) in blocks.iter().take(10).enumerate() {
        crate::runtime_log::debug(&format!("[watcher]   block[{}] '{}' @({},{}) conf={:.2}", i, b.text, b.x, b.y, b.confidence));
    }

    // 4.5) v5.4 (老板 8/25 17:45+ 拍板): 语音消息自动转文字
    //   扫 chat content 区 voice icon → 右键 + Down + Enter → 等 2s → 重 OCR (用转文字后文字)
    //   老 .NET ClientWindowHelper.ConvertVoiceToText (L734-797) 模式
    //   已有 convert_voice_to_text 函数 (input.rs L349-361) 接受屏幕坐标
    crate::runtime_log::info("[watcher] 步骤4.5: scan voice icon + convert_voice_to_text (老板 8/25 17:45+ 拍板 v5.4 + 8/26 22:42+ JKL 拍板)");
    let tmpl_path = crate::screenshot::data_path("templates/wechat_voice_icon.png");
    if tmpl_path.exists() {
        if let Ok(tmpl) = image::open(&tmpl_path).map(|i| i.to_luma8()) {
            // JKL 拍板: 范围仅限 chat content 区 [roi.top, roi.bottom] (避开 chat list + nav)
            let chat_top = roi.top.max(0) as u32;
            let chat_bottom = (roi.bottom as u32).min(h as u32);
            if let Some((vx, vy)) = crate::pipeline::find_voice_icon_inverted_y(
                &tmpl, &cap.gray, w as u32, h as u32, chat_top, chat_bottom
            ) {
                // 转屏幕坐标: 窗口坐标 + GetWindowRect.left/top
                let mut rect = windows::Win32::Foundation::RECT::default();
                let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
                let screen_x = rect.left + vx;
                let screen_y = rect.top + vy;
                crate::runtime_log::info(&format!(
                    "[watcher] 找到 voice icon 窗口 ({},{}) → 屏幕 ({},{})",
                    vx, vy, screen_x, screen_y
                ));
                if let Err(e) = crate::input::convert_voice_to_text(screen_x, screen_y) {
                    crate::runtime_log::warn(&format!("[watcher] convert_voice_to_text 失败: {}, 继续 OCR (无文字)", e));
                } else {
                    // 等 2s 让微信转文字
                    std::thread::sleep(std::time::Duration::from_millis(2000));
                    crate::runtime_log::info("[watcher] 步骤4.5 OK: 语音转文字已触发, 等 2s");
                }
            } else {
                crate::runtime_log::info(&format!("[watcher] 步骤4.5: 无 voice icon (chat content [{},{}] 内没找到), 跳过", chat_top, chat_bottom));
            }
        } else {
            crate::runtime_log::warn("[watcher] 步骤4.5: 模板打开失败");
        }
    } else {
        crate::runtime_log::info("[watcher] 步骤4.5: 无 voice icon 模板, 跳过");
    }

    // 5) 提取"对方最新一条" (颜色判断 v3.1)
    crate::runtime_log::info("[watcher] 步骤5: extract_peer_latest_line");
    let mut peer_latest = extract_peer_latest_line(&blocks, &cap.bgr, w, h);
    let mut vision_used = false;

    // 5.5) 视觉 AI 兜底 (v5.2.3 老板 8/25 14:07+ 拍 A, 对标 .NET L565-610)
    //      OCR 空 / 提取不到对方文字 → 纯图/表情包消息 → vision LLM 描述图片拼 userText
    if peer_latest.is_empty() {
        crate::runtime_log::info("[watcher] 步骤5.5: OCR 没文字, 走视觉 AI 兜底 (图片/表情包)");
        // 提前拿 chat title (nav bar, 对标 .NET L576-583: Y<30 && X<350)
        // 老板 8/25 17:30+ 拍板 A: 用 roi.top 动态值代替硬编码 25
        let vision_title = extract_chat_title(&blocks, roi.top);
        if vision_title.is_empty() {
            crate::runtime_log::warn("[watcher] 步骤5.5: vision 拿不到 chat title, 跳过");
            return Err("找不到对方消息 (可能都是自己的)".to_string());
        }
        // 截图 → JPEG bytes → vision describe
        match cap_to_jpeg_bytes(&cap) {
            Ok(jpeg) => {
                match crate::vision::describe_image(
                    &jpeg,
                    "这是微信聊天窗口截图。请用 30 字以内描述最新一条对方发来的图片或表情包内容。",
                    100,
                ) {
                    Ok(desc) if !desc.trim().is_empty() => {
                        peer_latest = format!("[图片消息] {}", desc.trim());
                        vision_used = true;
                        crate::runtime_log::info(&format!("[watcher] 步骤5.5 OK: vision 描述='{}'", desc.trim()));
                    }
                    Ok(_) => {
                        crate::runtime_log::warn("[watcher] 步骤5.5: vision 返回空, 跳过");
                        return Err("图片消息 vision 描述为空".to_string());
                    }
                    Err(e) => {
                        crate::runtime_log::warn(&format!("[watcher] 步骤5.5: vision 失败: {}, 跳过", e));
                        return Err(format!("vision 失败: {}", e));
                    }
                }
            }
            Err(e) => {
                crate::runtime_log::warn(&format!("[watcher] 步骤5.5: 截图转 JPEG 失败: {}", e));
                return Err(format!("截图转 JPEG 失败: {}", e));
            }
        }
    } else {
        crate::runtime_log::info(&format!("[watcher] 步骤5 OK: peer_latest='{}'", peer_latest));
    }

    // 6) 提取 chat title (老板 8/25 17:30+ 拍板 A: 用 roi.top 动态阈值, 对标 .NET ExtractChatTitle L1093 titleYMax=info.TopY)
    //    v5.3.8 老板 8/27 00:46+ 拍板: 删防抖 (用户连发同内容会漏回复), 2 轮内部由 row1_hash 退出机制接管
    let chat_title = if vision_used {
        // vision 路径已提前拿过 title (nav bar)
        extract_chat_title(&blocks, roi.top)
    } else {
        extract_chat_title(&blocks, roi.top)
    };
    crate::runtime_log::info(&format!("[watcher] 步骤6: chat_title='{}' (roi.top={})", chat_title, roi.top));

    // 7) pipeline 处理 (名单→dedup→KB→RAG→LLM→300→dead-loop→history)
    // v5.3 老板 8/25 17:45+ 拍板: 黑名单先查 + 群聊 @我检测, 命中直接 skip
    crate::runtime_log::info("[watcher] 步骤7: pipeline.process");
    if crate::whitelist::is_in_blacklist(&chat_title) {
        crate::runtime_log::warn(&format!("[watcher] chat='{}' 在黑名单, skip (老板 8/25 17:45+ 拍板 v5.3)", chat_title));
        crate::stats::record_blacklist_skip();
        return Err(format!("chat '{}' 在黑名单, skip", chat_title));
    }
    // 群聊 @我检测: chat_title 含"群"字 → 群聊模式, 必须 OCR 消息区有 "@我的昵称" 才回
    if is_group_chat(&chat_title) {
        let my_nick = crate::whitelist::get_my_nickname();
        if my_nick.is_empty() {
            crate::runtime_log::warn(&format!("[watcher] 群聊 '{}' 但未配置 my_nickname, skip (老板 8/25 17:45+ 拍板 v5.3)", chat_title));
            crate::stats::record_group_skip();
            return Err(format!("群聊 '{}' 未配置 my_nickname, skip", chat_title));
        }
        if !is_mentioned(&blocks, &my_nick) {
            crate::runtime_log::info(&format!("[watcher] 群聊 '{}' 未 @我 ('{}'), skip (老板 8/25 17:45+ 拍板 v5.3)", chat_title, my_nick));
            crate::stats::record_group_skip();
            return Err(format!("群聊 '{}' 未 @我, skip", chat_title));
        }
        crate::runtime_log::info(&format!("[watcher] 群聊 '{}' 检测到 @我 ('{}'), 继续", chat_title, my_nick));
    }
    let result = pipeline.process(&chat_title, &peer_latest, None);
    crate::runtime_log::info(&format!(
        "[watcher] 步骤8: pipeline action={} reason='{}' confidence={:.2} latency={}ms",
        result.action, result.reason, result.confidence, result.latency_ms
    ));
    if result.action == "skip" || result.action == "block" {
        return Err(format!("pipeline: {}", result.reason));
    }
    if result.action == "dead_loop" {
        crate::stats::record_dead_loop();
        return Err("dead_loop_detected".to_string());
    }
    if result.action == "kb_direct" {
        crate::stats::record_kb_hit();
    }

    // 9) 发送 (input box 定位 + 剪贴板 + Ctrl+V + Enter)
    //    老板 8/27 17:14+ P0: 先剥离 [SEND_FILE:...]/[SEND_IMAGE:...] 标记,
    //    文字发送后逐个发素材文件 (之前标记无人执行 → 素材功能瘫痪)
    let (clean_text, media_refs) = crate::ai::extract_media_refs(&reply_text);
    let send_text = if clean_text.is_empty() && !media_refs.is_empty() {
        "(给您发了一份资料, 请查收~)" // 纯素材无文字时给一句垫场话
    } else {
        &clean_text
    };
    if send_text.is_empty() {
        crate::runtime_log::warn("[watcher] 步骤9 FAIL: 回复内容为空");
        return Err("回复内容为空".to_string());
    }
    crate::runtime_log::info(&format!("[watcher] 步骤9: send_reply_to_wechat '{}' media_refs={:?}", send_text, media_refs));
    send_reply_to_wechat(hwnd, send_text)?;
    crate::runtime_log::info("[watcher] 步骤9 OK: 已发送");

    // 9.5) 发送素材文件/图片 (老板 8/27 17:14+ 拍板: 素材 = AI 按需发给用户的文件)
    for mref in &media_refs {
        let abs_path = crate::screenshot::data_path(mref);
        if !abs_path.exists() {
            crate::runtime_log::warn(&format!("[watcher] 步骤9.5: 素材不存在 {}, skip", abs_path.display()));
            continue;
        }
        let abs_str = abs_path.to_string_lossy().to_string();
        let send_result = if mref.contains(":image") || abs_str.ends_with(".png") || abs_str.ends_with(".jpg") || abs_str.ends_with(".jpeg") {
            crate::input::send_image(&abs_str)
        } else {
            crate::input::send_file(&[&abs_str])
        };
        match send_result {
            Ok(_) => {
                crate::runtime_log::info(&format!("[watcher] 步骤9.5 OK: 已发素材 {}", abs_path.display()));
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
            Err(e) => crate::runtime_log::warn(&format!("[watcher] 步骤9.5 FAIL: 素材 {} 发送失败: {}", abs_path.display(), e)),
        }
    }

    // 10) 计数
    *WATCHER.reply_sent_count.lock().unwrap() += 1;
    crate::runtime_log::info(&format!("[watcher] reply_sent_count={}", *WATCHER.reply_sent_count.lock().unwrap()));

    // v5.3 统计埋点: reply 成功 + 延迟 (用 fire → now 的毫秒数)
    let latency_ms = crate::stats::millis_since_last_fire().unwrap_or(0);
    crate::stats::record_reply(latency_ms);

    Ok((chat_title, send_text.to_string()))
}

/// WindowCapture (BGR) → JPEG bytes (vision 输入用)
/// 老板 8/27 17:14+ 指出: 之前 capture.rs R/B 互换 bug 使 cap.bgr 实际是 RGB,
/// 这里直接塞 RgbImage 恰好正确 (老板说的"反色手法")。通道修复后这里必须 swap 补偿
fn cap_to_jpeg_bytes(cap: &crate::capture::WindowCapture) -> Result<Vec<u8>, String> {
    let mut rgb = cap.bgr.clone();
    for chunk in rgb.chunks_exact_mut(3) {
        chunk.swap(0, 2); // BGR → RGB
    }
    let img = image::RgbImage::from_raw(cap.width, cap.height, rgb)
        .ok_or("RGB image 构造失败")?;
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Jpeg)
        .map_err(|e| format!("JPEG encode: {}", e))?;
    Ok(buf.into_inner())
}

/// 提取 chat title (老板 8/27 16:18+ P0 修正: nav bar 区域)
/// 之前 b.y < roi_top 抓的是窗口标题栏 chrome (关闭 X + 最大化 □ 图标) → 'X4□' 乱码
/// 微信 4.x 聊天对象名字显示在聊天区顶部 nav bar: y ∈ [roi.top, roi.top+45], x > CHAT_LIST_WIDTH
/// (老板 8/21 15:10+ 实测 nav bar ROI = (282, 30) 279x40)
fn extract_chat_title(blocks: &[OcrLine], roi_top: i32) -> String {
    const CHAT_LEFT: i32 = crate::roi_detector::CHAT_LIST_WIDTH; // 311
    const NAV_HEIGHT: i32 = 45;
    let mut title_blocks: Vec<&OcrLine> = blocks
        .iter()
        .filter(|b| {
            let cx = b.x + b.w / 2;
            b.y >= roi_top && b.y < roi_top + NAV_HEIGHT && cx > CHAT_LEFT
        })
        .collect();
    title_blocks.sort_by(|a, b| a.x.cmp(&b.x));

    if title_blocks.is_empty() {
        return String::new();
    }

    // 合并 title 文字 (从左到右)
    let mut sb = String::new();
    for b in &title_blocks {
        sb.push_str(&b.text);
    }
    sb.trim().to_string()
}

/// v5.3 (老板 8/25 17:45+ 拍板): 群聊检测 — chat_title 含"群"字
/// 微信个人聊天 title = "老婆"/"老板"; 群聊 title = "群名(123)"或带"群"字
fn is_group_chat(chat_title: &str) -> bool {
    chat_title.contains('群') || chat_title.contains("群聊") || chat_title.contains("Group")
}

/// v5.3 (老板 8/25 17:45+ 拍板): 检测 OCR blocks 里有没有 "@我的昵称"
/// 扫描所有 block text, 找 "@昵称" 或 "昵称" 在 @ 上下文中
/// 简化: 只看完整字符串包含 "@昵称" 或 "[@昵称]"
fn is_mentioned(blocks: &[OcrLine], my_nick: &str) -> bool {
    if my_nick.is_empty() {
        return false;
    }
    let nick_lower = my_nick.to_lowercase();
    for b in blocks {
        let text = b.text.to_lowercase();
        // 模式 1: "@昵称" 完整
        if text.contains(&format!("@{}", nick_lower)) {
            return true;
        }
        // 模式 2: "[@昵称]" (微信群系统提示)
        if text.contains(&format!("[@{}]", nick_lower)) {
            return true;
        }
        // 模式 3: "@所有人" 群通知
        if text.contains("@所有人") || text.contains("@all") {
            return true;
        }
    }
    false
}

/// 发送回复到微信输入框 (对标 alpha9 WechatDemoSender.SendTextAsync L142-217)
/// 流程: 定位 input box → 点击 → 剪贴板 → Ctrl+V → Enter
fn send_reply_to_wechat(hwnd: HWND, content: &str) -> Result<(), String> {
    crate::runtime_log::info(&format!("[send] send_reply_to_wechat 内容长度={}", content.len()));

    // 1) 窗口 rect (拿绝对位置)
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.map_err(|e| {
        crate::runtime_log::err(&format!("[send] GetWindowRect: {}", e));
        format!("GetWindowRect: {}", e)
    })?;
    let win_w = rect.right - rect.left;
    let win_h = rect.bottom - rect.top;
    if win_w <= 0 || win_h <= 0 {
        crate::runtime_log::err(&format!("[send] 窗口尺寸异常 {}x{}", win_w, win_h));
        return Err("窗口尺寸异常".to_string());
    }
    crate::runtime_log::info(&format!("[send] 步骤1: window rect ({},{}) {}x{}", rect.left, rect.top, win_w, win_h));

    // 2) input box 中心 (老板 8/26 23:53+ 拍板: 右下角固定偏移 (100, 100))
    //   不再 match_template cube, 不再 ROI detect input_box_bottom_y (经常 fallback top=50 不准)
    //   老板两张截图验证: 微信窗口右下角向上 100 像素 + 向左 100 像素 = input box 中心
    let input_x = rect.right - 100;  // 窗口右边 - 100
    let input_y = rect.bottom - 100; // 窗口底边 - 100
    crate::runtime_log::info(&format!(
        "[send] 步骤2: input box 中心 ({},{}) = 右下角偏移 (rect.right-100, rect.bottom-100), 窗口 {}x{}",
        input_x, input_y, win_w, win_h
    ));

    // 3) 真实鼠标点击 input box (SendInput)
    crate::input::click_at(input_x, input_y)?;
    crate::runtime_log::info("[send] 步骤3: click_at OK");
    std::thread::sleep(std::time::Duration::from_millis(300));

    // 4) 剪贴板写入 (SetClipboardData CF_UNICODETEXT)
    crate::input::set_clipboard_text(content)?;
    crate::runtime_log::info("[send] 步骤4: set_clipboard_text OK");
    std::thread::sleep(std::time::Duration::from_millis(100));

    // 5) Ctrl+V 粘贴 (SendInput 真实键盘)
    let paste_count = crate::input::send_paste()?;
    crate::runtime_log::info(&format!("[send] 步骤5: send_paste OK, sent={}", paste_count));
    std::thread::sleep(std::time::Duration::from_millis(300));

    // 6) Enter 发送
    let enter_count = crate::input::send_enter()?;
    crate::runtime_log::info(&format!("[send] 步骤6: send_enter OK, sent={}", enter_count));
    std::thread::sleep(std::time::Duration::from_millis(200));

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: i32, y: i32, w: i32, h: i32) -> OcrLine {
        OcrLine { text: text.to_string(), confidence: 0.9, x, y, w, h }
    }

    #[test]
    fn test_extract_peer_filters_own_green() {
        // 构造: 白底图 + 对方灰色消息 (y=200) + 自己绿色消息 (y=300)
        // 自己: 绿底 BGR (155, 230, 165) → G > R+30 & G > B+20 & G > 200 → 排除
        // 对方: 灰底 BGR (250, 250, 250) → 保留
        let w = 400;
        let h = 400;
        let mut bgr = vec![255u8; (w * h * 3) as usize]; // 白色背景

        // 画对方灰色气泡 (y=200 区域)
        for yy in 180..230 {
            for xx in 100..300 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 220;
                bgr[idx + 1] = 220;
                bgr[idx + 2] = 220;
            }
        }
        // 画自己绿色气泡 (y=300 区域)
        for yy in 280..330 {
            for xx in 100..300 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 155;
                bgr[idx + 1] = 230;
                bgr[idx + 2] = 165;
            }
        }

        let blocks = vec![
            line("对方消息", 150, 205, 80, 20),
            line("自己回复", 150, 305, 80, 20),
        ];
        let peer = extract_peer_latest_line(&blocks, &bgr, w, h);
        // 只应提取对方 (灰色, y=205)
        assert_eq!(peer, "对方消息");
    }

    #[test]
    fn test_extract_peer_sorts_by_y_desc() {
        // 两条对方消息, Y 倒序 → 最新 (Y 大) 优先
        let w = 400;
        let h = 400;
        let mut bgr = vec![255u8; (w * h * 3) as usize];
        for yy in 100..150 {
            for xx in 100..300 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 220; bgr[idx+1] = 220; bgr[idx+2] = 220;
            }
        }
        for yy in 200..250 {
            for xx in 100..300 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 220; bgr[idx+1] = 220; bgr[idx+2] = 220;
            }
        }
        let blocks = vec![
            line("旧消息", 150, 125, 60, 20),
            line("新消息", 150, 225, 60, 20),
        ];
        let peer = extract_peer_latest_line(&blocks, &bgr, w, h);
        assert_eq!(peer, "新消息");
    }

    #[test]
    fn test_sample_bubble_green_is_own() {
        let w = 50;
        let h = 50;
        let mut bgr = vec![0u8; (w * h * 3) as usize];
        // 绿色气泡填满
        for i in 0..(w * h) as usize {
            bgr[i * 3] = 155;
            bgr[i * 3 + 1] = 230;
            bgr[i * 3 + 2] = 165;
        }
        let (is_own, r, g, b, n) = sample_bubble_color(&bgr, w, h, 25, 25, 20, 10);
        assert!(is_own);
        assert!(n > 0);
        assert!(g > r && g > b);
    }

    #[test]
    fn test_sample_bubble_gray_is_peer() {
        let w = 50;
        let h = 50;
        let mut bgr = vec![0u8; (w * h * 3) as usize];
        for i in 0..(w * h) as usize {
            bgr[i * 3] = 220;
            bgr[i * 3 + 1] = 220;
            bgr[i * 3 + 2] = 220;
        }
        let (is_own, _, _, _, _) = sample_bubble_color(&bgr, w, h, 25, 25, 20, 10);
        assert!(!is_own);
    }

    #[test]
    fn test_extract_chat_title() {
        // 老板 8/27 16:18+ P0: 标题在 nav bar (y ∈ [roi.top, roi.top+45], x>311)
        // chrome 按钮 (y<30) 和左侧栏 (x<311) 必须被排除
        let blocks = vec![
            line("X4□", 900, 10, 40, 16),          // 窗口 chrome 按钮 (y<roi.top) → 排除
            line("折叠置顶聊天", 100, 200, 90, 15), // 左侧栏 (cx<311) → 排除
            line("老婆", 500, 38, 30, 15),          // nav bar 聊天名 ✓
            line("对方消息内容", 500, 205, 80, 20), // chat 内容区 (y>roi.top+45) → 排除
        ];
        let title = extract_chat_title(&blocks, 30); // roi.top=30
        assert_eq!(title, "老婆");
    }
}
