// foreground.rs - v5.2.4 (老板 8/25 17:04+ 拍板: 不走任务栏 click, 更聪明方法)
// 对标 .NET ClientWindowHelper.EnsureClientInForeground (L263-302)
//   .NET 方案: GetForegroundWindow == hwnd → skip + 截全屏 + matchTemplate 任务栏图标 + 真实鼠标单击
//   Rust 方案 (老板 8/25 17:04+ 拍板: 更聪明): 不用任务栏 click, 用 Win32 API 组合
//     - SwitchToThisWindow (Vista+ 强制激活 API, 绕过部分 foreground lockout)
//     - BringWindowToTop (内部 SetWindowPos HWND_TOP, 不抢焦点但 z-order 最上)
//     - Alt trick + SetForegroundWindow (经典 fallback)
//   为什么更聪明: 坐标相对窗口左上角固定 (老板 8/25 15:36+ 拍板), 没必要 match_template 任务栏图标
//     match_template 在全屏 ROI 1M+ 像素 × 模板尺寸慢 (之前 hang 死过)
//   直接 SetWindowPos + BringWindowToTop 把窗口置顶 z-order, 不抢焦点
//   SendInput 双击坐标 GetWindowRect + 固定偏移 (38, 113), 不需要窗口真正前台也能精确点中
//
// 流程:
//   1) GetForegroundWindow == hwnd → return true (砍 2.5s)
//   2) 最小化 → SW_RESTORE
//   3) SwitchToThisWindow (Vista+ 强制激活, 绕过部分 foreground lockout)
//   4) BringWindowToTop (z-order 最上, 不抢焦点)
//   5) 等 200ms, GetForegroundWindow == hwnd → return true
//   6) 还不行 → Alt trick + SetForegroundWindow + BringWindowToTop 兜底
//
// 跟 SwitchToUnreadChat 步骤 1 不同: 这里只激活不点任务栏图标 (老板拍板: 没必要)
// 跟 activate_wechat_window (calibrate.rs) 不同: 不走 minimize+restore trick (避免卡顿)

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, VK_MENU, KEYEVENTF_KEYUP};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, IsIconic, SetForegroundWindow, SetWindowPos,
    ShowWindow, SwitchToThisWindow, HWND_TOP, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_RESTORE,
};

/// 激活微信窗口到前台 (对标 .NET EnsureClientInForeground + L161-167 步骤 1)
/// 老板 8/25 17:04+ 拍板: 不走任务栏 click (match_template 慢)
///   用 SwitchToThisWindow + BringWindowToTop + Alt trick 组合, 更聪明
/// 返回: true = 已在前台 (或已成功激活), false = 失败 (模板/窗口死了/微信被强占)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
pub fn ensure_in_foreground(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        crate::runtime_log::warn("[fg] ensure_in_foreground: hwnd null, return false");
        return false;
    }

    unsafe {
        // 1) 已在前台 → skip (老板拍板: 砍 2.5s, .NET L274-278)
        if GetForegroundWindow() == hwnd {
            crate::runtime_log::info("[fg] 微信已在前台 (GetForegroundWindow == hwnd), skip");
            return true;
        }

        // 2) 最小化 → SW_RESTORE (跟 calibrate.rs L37-40 一致)
        if IsIconic(hwnd).as_bool() {
            crate::runtime_log::info("[fg] 步骤2: 最小化中, SW_RESTORE");
            let _ = ShowWindow(hwnd, SW_RESTORE);
            std::thread::sleep(std::time::Duration::from_millis(300));
        }

        // 3) SwitchToThisWindow (Vista+ 强制激活 API, 不需要 AttachThreadInput)
        //    老板机器 Win10 1909 实测能绕过大部分 foreground lockout
        crate::runtime_log::info("[fg] 步骤3: SwitchToThisWindow (Vista+ 强制激活)");
        SwitchToThisWindow(hwnd, true);
        std::thread::sleep(std::time::Duration::from_millis(100));

        // 4) BringWindowToTop + SetWindowPos(HWND_TOP) → z-order 最上 (不抢焦点)
        //    即使前台被另一程序占, z-order 最上能让 SendInput 鼠标事件落到微信
        //    (Windows SendInput 按 z-order 找命中的窗口)
        crate::runtime_log::info("[fg] 步骤4: BringWindowToTop + SetWindowPos(HWND_TOP)");
        let _ = BringWindowToTop(hwnd);
        let _ = SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        std::thread::sleep(std::time::Duration::from_millis(100));

        // 5) 等 200ms 后验证
        std::thread::sleep(std::time::Duration::from_millis(200));
        if GetForegroundWindow() == hwnd {
            crate::runtime_log::info("[fg] 步骤5: SwitchToThisWindow + BringWindowToTop OK, 已前台");
            return true;
        }

        // 6) 失败 → Alt trick + SetForegroundWindow 经典 fallback
        crate::runtime_log::warn("[fg] 步骤6: SwitchToThisWindow 没成功, 试 Alt trick + SetForegroundWindow");
        keybd_event(VK_MENU.0 as u8, 0, Default::default(), 0);
        let _ = SetForegroundWindow(hwnd);
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        // v5.8.14: Alt trick 是真实键盘事件, 会刷新 GetLastInputInfo ——
        //   不登记就会被键鼠闸当成"真人在动" (门卫/兜底激活路径, 最容易自己卡自己)。
        crate::input::mark_bot_input_activity();
        let _ = BringWindowToTop(hwnd);
        std::thread::sleep(std::time::Duration::from_millis(200));

        let ok = GetForegroundWindow() == hwnd;
        if ok {
            crate::runtime_log::info("[fg] 步骤6 OK: Alt trick 成功");
        } else {
            crate::runtime_log::warn("[fg] 步骤6 FAIL: Alt trick 也失败, 微信没前台");
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_hwnd_returns_false() {
        let hwnd = HWND(std::ptr::null_mut());
        assert!(!ensure_in_foreground(hwnd));
    }
}