// 屏幕校准 - 生产版 UI v5.2 (老板 8/24 23:16+ 拍执行)
// 对标老款 RecalibrateAsync: 探测微信主窗口位置/尺寸, 存 config.json
// Win32 FindWindow "WeChatMainWndForPC" (微信 4.x 主窗口类名)
// 打开时自动校准 + 手动按钮重校准 + 窗口尺寸变化检测
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WindowRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CalibState {
    #[serde(default)]
    pub window_rect: Option<WindowRect>,
    #[serde(default)]
    pub calibrated_at: i64,
}

/// 找微信主窗口 (复用 watcher.rs 的 find_wechat_main_window, 已验证能在 4.1 Qt 微信找到)
/// 老板 8/25 11:50+ 拍板: 别再硬编码 FindWindowW("WeChatMainWndForPC"), 那个类名是 4.0 旧版
/// Qt 4.1 微信主窗口类名是 Qt51514QWindowIcon, title=="微信", 进程名=="Weixin"
pub fn find_wechat_window() -> Option<WindowRect> {
    crate::runtime_log::debug("[calibrate] find_wechat_window");
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, ShowWindow, SW_RESTORE};

    let hwnd = crate::watcher::find_wechat_main_window()?;
    unsafe {
        // 8/25 13:23 实测发现 bug: 微信最小化时 rect=(-32000,-32000) 160x28 (Windows 最小化标准坐标)
        // 校准拿了最小化尺寸 → ROI 全错位。修: 先恢复再拿 rect
        if IsIconic(hwnd).as_bool() {
            crate::runtime_log::info("[calibrate] 微信最小化中, SW_RESTORE 后再拿 rect");
            let _ = ShowWindow(hwnd, SW_RESTORE);
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        let mut r = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            // 最小化坐标兜底检查 (SW_RESTORE 可能失败)
            if r.left <= -30000 && r.top <= -30000 {
                crate::runtime_log::err(&format!(
                    "[calibrate] 窗口仍是最小化坐标 ({},{}), 校准数据无效",
                    r.left, r.top
                ));
                return None;
            }
            crate::runtime_log::info(&format!(
                "[calibrate] find_wechat_window OK: hwnd=0x{:X} rect=({},{}) {}x{}",
                hwnd.0 as usize, r.left, r.top, r.right - r.left, r.bottom - r.top
            ));
            Some(WindowRect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
                width: r.right - r.left,
                height: r.bottom - r.top,
            })
        } else {
            crate::runtime_log::err("[calibrate] find_wechat_window: GetWindowRect failed");
            None
        }
    }
}

/// 保存校准结果到 config.json 的 window_rect 段
pub fn save_calib(rect: &WindowRect) -> Result<(), String> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".to_string());
    let mut v: serde_json::Value = serde_json::from_str(&s).unwrap_or(serde_json::json!({}));
    let state = CalibState {
        window_rect: Some(rect.clone()),
        calibrated_at: now_unix(),
    };
    v["window_rect"] = serde_json::to_value(state)
        .map_err(|e| format!("serialize: {}", e))?;
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write {}: {}", path.display(), e))?;
    Ok(())
}

/// 读取上次校准结果
pub fn load_calib() -> Option<CalibState> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    v.get("window_rect").and_then(|w| serde_json::from_value(w.clone()).ok())
}

/// 屏幕校准主流程: 激活微信 → 找窗口 → 拿 rect → 合理性检查 → 历史对比 → 存 config → emit 状态
/// 老板 8/25 16:04+ 拍 B 方案 (全面优化一版):
///   1. 先 activate_wechat_window (P0: 微信在托盘时拿错误 rect 的根因)
///   2. find_wechat_window 拿 rect
///   3. 合理性检查 (width/height/left/top 不超界)
///   4. 跟历史 rect 对比, 尺寸变化提示
///   5. 保存到 config.json
///   6. emit STATUS 状态给前端
/// 错误文案统一: "任务栏没有找到微信图标，点击失败"
/// 返回 (rect, is_first) 或错误
pub fn calibrate_now() -> Result<(WindowRect, bool), String> {
    crate::runtime_log::info("[calibrate] calibrate_now START");

    // 1) 先激活微信到前台 (老板 8/25 16:04+ 拍 B P0 #1)
    //    微信在托盘/最小化时, 没有 activate 拿到的 rect 是错误窗口
    //    activate_wechat_window 内部已经 emit "任务栏没有找到微信图标，点击失败"
    activate_wechat_window().map_err(|e| {
        crate::runtime_log::warn(&format!("[calibrate] calibrate_now FAIL: activate 失败: {}", e));
        e
    })?;

    // 2) 拿窗口 rect (有兜底: 最小化坐标会 return None)
    let rect = find_wechat_window().ok_or_else(|| {
        crate::runtime_log::warn("[calibrate] calibrate_now FAIL: 未找到微信窗口");
        crate::status::STATUS.publish(
            crate::status::BotStatusKind::Warn,
            "任务栏没有找到微信图标，点击失败",
        );
        "未找到微信窗口".to_string()
    })?;

    // 3) rect 合理性检查 (P2 #6: 不在屏幕外, 尺寸合理)
    if rect.width < 400 || rect.height < 300 {
        crate::runtime_log::warn(&format!(
            "[calibrate] calibrate_now FAIL: 窗口尺寸异常 {}x{} (要求 >= 400x300)",
            rect.width, rect.height
        ));
        crate::status::STATUS.publish(
            crate::status::BotStatusKind::Warn,
            &format!("微信窗口尺寸异常 ({}x{}), 请检查微信显示状态", rect.width, rect.height),
        );
        return Err(format!("窗口尺寸异常: {}x{}", rect.width, rect.height));
    }
    if rect.left < -10000 || rect.top < -10000 {
        crate::runtime_log::warn(&format!(
            "[calibrate] calibrate_now FAIL: 窗口在屏幕外 ({},{})",
            rect.left, rect.top
        ));
        crate::status::STATUS.publish(
            crate::status::BotStatusKind::Warn,
            "微信窗口最小化在屏幕外，请打开微信主窗口",
        );
        return Err("窗口最小化在屏幕外".to_string());
    }

    // 4) 跟历史 rect 对比 (P1 #5: 尺寸变化提示)
    let prev_rect = load_calib().and_then(|s| s.window_rect);
    let first = prev_rect.is_none();
    if let Some(p) = prev_rect.as_ref() {
        if p.width != rect.width || p.height != rect.height {
            crate::runtime_log::info(&format!(
                "[calibrate] 窗口尺寸变化: {}x{} → {}x{}",
                p.width, p.height, rect.width, rect.height
            ));
            crate::status::STATUS.publish(
                crate::status::BotStatusKind::Warn,
                &format!(
                    "微信窗口尺寸从 {}x{} 变为 {}x{}, 已更新校准",
                    p.width, p.height, rect.width, rect.height
                ),
            );
        }
    }

    // 5) 保存到 config.json
    save_calib(&rect)?;
    crate::runtime_log::info(&format!(
        "[calibrate] calibrate_now OK: {}x{} first={}",
        rect.width, rect.height, first
    ));

    // 6) emit SUCCESS 状态给前端 (前端 App.svelte 监听 bot-status 事件统一显示)
    crate::status::STATUS.publish(
        crate::status::BotStatusKind::Success,
        format!("屏幕校准成功 · 微信窗口 {}x{}", rect.width, rect.height),
    );
    Ok((rect, first))
}

/// 检测微信窗口尺寸是否变化 (跟上次校准比, 变化 → 提示重校准)
pub fn check_rect_changed() -> bool {
    let Some(cur) = find_wechat_window() else { return false; };
    let Some(prev) = load_calib() else { return false; };
    match prev.window_rect {
        Some(p) => cur.width != p.width || cur.height != p.height,
        None => false,
    }
}

// ── v5.2.1 (老板 8/25 02:02+ 拍"先激活微信窗口再走 pipeline") ──
// 立即回复 / 音频触发 都先调这个, 把微信带到前台 (等效点击任务栏图标):
//   1. 最小化 → SW_RESTORE
//   2. 不在前台 → Alt trick 解前台锁 + SetForegroundWindow
//   3. 还不行 → minimize + restore 强制切换 (经典 trick, 等效任务栏点击)
//   4. 等 400ms 窗口重绘稳定再截图
pub fn activate_wechat_window() -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, VK_MENU, KEYEVENTF_KEYUP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, SetForegroundWindow,
        ShowWindow, SW_MINIMIZE, SW_RESTORE,
    };

    // 老板 8/25 11:50+ 拍板: 别再硬编码 FindWindowW("WeChatMainWndForPC")
    // 改用 watcher::find_wechat_main_window() (EnumWindows + 进程名 + title.contains("微信"))
    let hwnd = crate::watcher::find_wechat_main_window()
        .ok_or_else(|| {
            crate::runtime_log::err("[calibrate] activate_wechat_window: 任务栏没有找到微信图标");
            // 老板 8/25 16:04+ 拍 B 方案: 统一错误文案
            crate::status::STATUS.publish(
                crate::status::BotStatusKind::Warn,
                "任务栏没有找到微信图标，点击失败",
            );
            "任务栏没有找到微信图标，点击失败".to_string()
        })?;
    crate::runtime_log::info(&format!("[calibrate] activate_wechat_window: hwnd=0x{:X}", hwnd.0 as usize));
    unsafe {

        // 1) 最小化了 → 恢复
        if IsIconic(hwnd).as_bool() {
            crate::runtime_log::info("[calibrate] 步骤1: 窗口最小化中, SW_RESTORE");
            let _ = ShowWindow(hwnd, SW_RESTORE);
            std::thread::sleep(std::time::Duration::from_millis(300));
        } else {
            crate::runtime_log::info("[calibrate] 步骤1: 窗口未最小化, 跳过");
        }

        // 2) 不在前台 → 激活
        if GetForegroundWindow() != hwnd {
            crate::runtime_log::info("[calibrate] 步骤2: 窗口不在前台, 激活 (Alt trick + SetForegroundWindow)");
            // Alt trick: 按住 Alt 让本进程获得 SetForegroundWindow 权限
            keybd_event(VK_MENU.0 as u8, 0, Default::default(), 0);
            let _ = SetForegroundWindow(hwnd);
            keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);

            // 3) 还不行 → minimize+restore 强制前台 (等效任务栏点击)
            if GetForegroundWindow() != hwnd {
                crate::runtime_log::warn("[calibrate] 步骤3: SetForegroundWindow 失败, 用 minimize+restore trick");
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                std::thread::sleep(std::time::Duration::from_millis(120));
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                crate::runtime_log::info("[calibrate] 步骤3: Alt trick OK");
            }

            // 等前台切换生效 (最多 1s)
            for _ in 0..10 {
                if GetForegroundWindow() == hwnd { break; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if GetForegroundWindow() != hwnd {
                crate::runtime_log::err("[calibrate] 无法把微信带到前台");
                return Err("无法把微信带到前台".into());
            }
        } else {
            crate::runtime_log::info("[calibrate] 步骤2: 窗口已在前台, 跳过");
        }

        // 4) 等窗口重绘稳定 (截图/OCR 需要)
        crate::runtime_log::info("[calibrate] 步骤4: 等 400ms 重绘稳定");
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    crate::runtime_log::info("[calibrate] activate_wechat_window OK");
    Ok(())
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calib_state_serialize() {
        let s = CalibState {
            window_rect: Some(WindowRect { left: 0, top: 0, right: 100, bottom: 200, width: 100, height: 200 }),
            calibrated_at: 123,
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("window_rect"));
        assert!(json.contains("\"width\":100"));
    }

    #[test]
    fn rect_default() {
        let r = WindowRect::default();
        assert_eq!(r.width, 0);
    }
}
