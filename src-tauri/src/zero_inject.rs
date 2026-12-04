// zero_inject.rs — 零鼠标注入后端 (老板 2026-12-01 C24/C25 拍板 A: 全套零鼠标注入)
//
// 根因证据链 (12-01 风控事故, ego-recon 20261201):
//   企微「设备环境异常」= SendInput/注入鼠标事件 注入签名 (低级钩子 LLMHF_INJECTED 可见)
//   × 远控环境信号 (OrayIddDriver 虚拟显示驱动, 已卸净)。任务栏注入点击 (19:01:39) 是
//   确证触发源 → 本仓全部鼠标注入退役, 换 PostMessage 直投目标窗口消息队列:
//   - 不动真实光标: 无 旧鼠标坐标接口, 老板鼠标全程不被抢 (截图也不再被光标污染)
//   - 不进输入管线: 不产生任何注入标志, 低级钩子 (LLMHF_INJECTED) 完全看不到
//   - 不依赖前台: 窗口藏在其他软件后面照样投递 (老板 12-01 令: 不要最小化, 藏后面可以)
//   - 永不阻塞: PostMessage 投完即走, 目标窗口挂死也不拖死我们 (老 旧置顶接口 同步
//     消息直插 UI 线程的卡死路径不存在)
// 目标应用: 微信 4.x / 企微 5.x 都是 Qt —— Qt 在顶层原生窗口 WndProc 里自己做 widget
//   命中测试, 投顶层 hwnd + 客户区坐标即可 (uia_send.rs InvokePattern 同理可用)。
//
// 红线对齐:
//   - C14 同位置点击禁令 (guard_no_repeat_click) 保护的是真实注入点击; PostMessage
//     不产生注入事件流, 不受该闸管 (发送链每次点同一输入框 = 正常人行为, 已有豁免先例)
//   - 键盘通道不动 (C26): TSF IME / SendInput Enter/Ctrl+V 维持现状, 本模块只管鼠标

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, IsWindow, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

// 鼠标键状态位 (wParam 用) — windows 0.58 不导出 MK_* 常量, 按本仓 MOUSEEVENTF_* 手定义先例
const MK_LBUTTON: u16 = 0x0001;
const MK_RBUTTON: u16 = 0x0010;

/// 屏幕/客户坐标 → lParam (Qt 顶层窗口按客户区坐标解析)。
/// 纯函数可测: 负数/超界 clamp 到 0..=32767 (防御调用方 DPI 换算异常, 绝不投出脏坐标)。
pub fn mk_lparam(x: i32, y: i32) -> LPARAM {
    let cl = |v: i32| -> i64 { v.clamp(0, i16::MAX as i32) as i64 };
    LPARAM(((cl(y) << 16) | cl(x)) as isize)
}

/// 屏幕坐标 → 目标窗口客户区坐标。窗口失效时报错 (调用方走降级, 绝不盲投)。
fn to_client(hwnd: HWND, screen_x: i32, screen_y: i32) -> Result<(i32, i32), String> {
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return Err("zero_inject: 目标窗口已失效 (IsWindow=false), 拒绝投递".into());
        }
        let mut pt = POINT { x: screen_x, y: screen_y };
        ScreenToClient(hwnd, &mut pt);
        Ok((pt.x, pt.y))
    }
}

/// 投递基础件: 带拟人间隔的一对 DOWN/UP (复用 input::jitter_ms 节拍, 不逐字节固定)
fn post_button_pair(
    hwnd: HWND,
    cx: i32,
    cy: i32,
    down_msg: u32,
    up_msg: u32,
    down_wparam: WPARAM,
) -> Result<(), String> {
    let lp = mk_lparam(cx, cy);
    unsafe {
        if PostMessageW(hwnd, down_msg, down_wparam, lp).is_err() {
            return Err("zero_inject: PostMessage DOWN 失败".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(crate::input::jitter_ms(45, 95)));
        if PostMessageW(hwnd, up_msg, WPARAM(0), lp).is_err() {
            return Err("zero_inject: PostMessage UP 失败".into());
        }
    }
    Ok(())
}

/// 零注入纯移动 (只投 WM_MOUSEMOVE, 不带按键): 清除控件 hover 态用。
/// 12-03 企微 hover 假阳性修复 (B): post_double_click_at 会把虚拟悬停留在导航图标上
///   (Qt 记住最后一条 MOUSEMOVE), 企微侧栏图标 hover 底色变化把绿圆模板匹配分从 ~1.0
///   拖到 0.8972 (阈值 0.900, 差 0.0028) → 连续误判「有角标」→ 触发已废除的 row1 兜底
///   撞置顶云告警 (13:41:20/13:41:32/13:42:03/13:43:57 四次实锤)。把 hover 移到聊天区
///   空白即可恢复干净底色。只投移动不投按键 = 零副作用 (聊天区无 hover 敏感控件)。
pub fn post_mouse_move_at(hwnd: HWND, screen_x: i32, screen_y: i32) -> Result<(), String> {
    let (cx, cy) = to_client(hwnd, screen_x, screen_y)?;
    unsafe {
        if PostMessageW(hwnd, WM_MOUSEMOVE, WPARAM(0), mk_lparam(cx, cy)).is_err() {
            return Err("zero_inject: PostMessage MOUSEMOVE 失败".into());
        }
    }
    Ok(())
}

/// 零注入左键单击 (替代 input::click_at): 先 MOUSEMOVE (hover 状态) 再 DOWN/UP。
/// 接收屏幕坐标, 内部转客户区。窗口藏在别的软件后面照样生效。
pub fn post_click_at(hwnd: HWND, screen_x: i32, screen_y: i32) -> Result<(), String> {
    let (cx, cy) = to_client(hwnd, screen_x, screen_y)?;
    crate::runtime_log::info(&format!(
        "[zero] post_click_at 屏幕({},{}) → 客户({},{})",
        screen_x, screen_y, cx, cy
    ));
    unsafe {
        if PostMessageW(hwnd, WM_MOUSEMOVE, WPARAM(0), mk_lparam(cx, cy)).is_err() {
            return Err("zero_inject: PostMessage MOUSEMOVE 失败".into());
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(crate::input::jitter_ms(30, 80)));
    post_button_pair(hwnd, cx, cy, WM_LBUTTONDOWN, WM_LBUTTONUP, WPARAM(MK_LBUTTON as usize))
}

/// 零注入左键双击 (替代 input::double_click_at): DOWN/UP → 间隔 <双击阈值 → DBLCLK/UP。
/// Windows 只对真输入合成 WM_LBUTTONDBLCLK, 手投必须直接发 DBLCLK 消息
/// (Qt 类注册带 CS_DBLCLKS, 收到即按双击处理; 微信绿圆/列表项双击同此路)。
pub fn post_double_click_at(hwnd: HWND, screen_x: i32, screen_y: i32) -> Result<(), String> {
    let (cx, cy) = to_client(hwnd, screen_x, screen_y)?;
    crate::runtime_log::info(&format!(
        "[zero] post_double_click_at 屏幕({},{}) → 客户({},{})",
        screen_x, screen_y, cx, cy
    ));
    unsafe {
        if PostMessageW(hwnd, WM_MOUSEMOVE, WPARAM(0), mk_lparam(cx, cy)).is_err() {
            return Err("zero_inject: PostMessage MOUSEMOVE 失败".into());
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(crate::input::jitter_ms(30, 80)));
    post_button_pair(hwnd, cx, cy, WM_LBUTTONDOWN, WM_LBUTTONUP, WPARAM(MK_LBUTTON as usize))?;
    // 两次按下间隔落在系统双击阈值内 (默认 500ms, 取 60~110ms 稳妥区间)
    std::thread::sleep(std::time::Duration::from_millis(crate::input::jitter_ms(60, 110)));
    post_button_pair(hwnd, cx, cy, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WPARAM(MK_LBUTTON as usize))
}

/// 零注入右键单击 (替代 input::right_click_at): 语音转文字的上下文菜单入口。
pub fn post_right_click_at(hwnd: HWND, screen_x: i32, screen_y: i32) -> Result<(), String> {
    let (cx, cy) = to_client(hwnd, screen_x, screen_y)?;
    crate::runtime_log::info(&format!(
        "[zero] post_right_click_at 屏幕({},{}) → 客户({},{})",
        screen_x, screen_y, cx, cy
    ));
    unsafe {
        if PostMessageW(hwnd, WM_MOUSEMOVE, WPARAM(0), mk_lparam(cx, cy)).is_err() {
            return Err("zero_inject: PostMessage MOUSEMOVE 失败".into());
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(crate::input::jitter_ms(30, 80)));
    post_button_pair(hwnd, cx, cy, WM_RBUTTONDOWN, WM_RBUTTONUP, WPARAM(MK_RBUTTON as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mk_lparam_packs_xy() {
        // x=100, y=200 → (200<<16)|100
        assert_eq!(mk_lparam(100, 200).0, ((200i64 << 16) | 100) as isize);
        assert_eq!(mk_lparam(0, 0).0, 0);
        assert_eq!(mk_lparam(1, 1).0, ((1i64 << 16) | 1) as isize);
    }

    #[test]
    fn mk_lparam_clamps_negative_and_overflow() {
        // 负数 → 0
        assert_eq!(mk_lparam(-5, -5).0, 0);
        // 超界 → 32767
        let v = mk_lparam(99999, 99999).0;
        assert_eq!(v, ((32767i64 << 16) | 32767) as isize);
        // 混合: x 超界 y 正常
        let v2 = mk_lparam(40000, 300).0;
        assert_eq!(v2, ((300i64 << 16) | 32767) as isize);
    }

    #[test]
    fn mk_lparam_never_sets_high_bit_of_y() {
        // y=32767 (i16::MAX) 时最高位必须还是 0 (lParam 高 16 位是带符号, 顶位乱设会变负数坐标)
        let v = mk_lparam(0, 32767).0 as u64;
        assert_eq!(v >> 16, 32767);
        assert!(v & 0xFFFF == 0);
    }
}
