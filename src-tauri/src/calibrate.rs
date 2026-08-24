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

/// 找微信主窗口 (Win32 FindWindowW "WeChatMainWndForPC")
/// 返回窗口 rect, 找不到返回 None
pub fn find_wechat_window() -> Option<WindowRect> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowRect, IsWindowVisible,
    };
    use windows::core::PCWSTR;

    // 微信 4.x 主窗口类名
    let class = PCWSTR(windows::core::w!("WeChatMainWndForPC").as_ptr());
    unsafe {
        // FindWindowW 返回 Result<HWND, Error> (windows crate 0.58)
        let hwnd = match FindWindowW(class, PCWSTR::null()) {
            Ok(h) if !h.is_invalid() => h,
            _ => return None,
        };
        if IsWindowVisible(hwnd).as_bool() == false {
            return None;
        }
        let mut r = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            Some(WindowRect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
                width: r.right - r.left,
                height: r.bottom - r.top,
            })
        } else {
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

/// 屏幕校准主流程: 找微信 → 存 rect → emit 状态
/// 返回 (rect, is_first) 或错误
pub fn calibrate_now() -> Result<(WindowRect, bool), String> {
    match find_wechat_window() {
        Some(rect) => {
            // 检查是否第一次校准 (无上次记录 → 首次)
            let first = load_calib().is_none();
            save_calib(&rect)?;
            crate::status::STATUS.publish(
                crate::status::BotStatusKind::Success,
                format!("屏幕校准成功 · 微信窗口 {}x{}", rect.width, rect.height),
            );
            Ok((rect, first))
        }
        None => {
            crate::status::STATUS.publish(
                crate::status::BotStatusKind::Warn,
                "未检测到微信，请先打开微信",
            );
            Err("微信未运行".into())
        }
    }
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
