// fav_card.rs — 老板 9/8 拍板: 客户问"地址/怎么走" → 自动点开微信聊天窗口「收藏」面板 → 发第 N 条定位卡片
//
// 老板拍板的设计约束:
//   1) 坐标全部内置 (相对窗口固定偏移), 商家**不做录制、不做复杂配置**
//   2) 商家配置只有 2 项: 开关 fav_card_enabled + 发第几条 fav_card_index (默认 1)
//   3) 只发一个定位 (不搞"什么情况发哪个"的条件映射)
//   4) 不需要 OCR 列表项文字 (不识别卡片标题)
//   5) 必须防 OCR 污染: 卡片发出后地址文本留在聊天区, 下轮 OCR 抓到 → AI 自己回自己
//
// A9 铁令: 每条消息必须回复。本模块任何失败一律**静默降级** (只 warn + 跳过), 绝不 block 回复。
//   调用点在 watcher.rs 步骤 9.6 —— 文字气泡已全部发完, 卡片失败不影响任何已发内容。
//
// 看门狗约束 (main_loop.rs:204-241): 本轮 420s 无推进会自愈重启进程。
//   → 面板操作自带硬超时 PANEL_HARD_TIMEOUT_MS = 10s, 到点立刻放弃并 warn。

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetWindowRect, IsWindowVisible, SetCursorPos,
};

// ══════════════════════════════════════════════════════════════════════════
// 坐标常量区 —— 全部【待真机校准】(老板 9/8 提供收藏面板截图, 但未给像素坐标)
//
// 校准方法: 真机打开微信 → 聊天窗口点开「收藏」面板 → 用截图工具量出各元素相对
//   微信主窗口左上角 (弹层类元素相对收藏弹层左上角) 的像素偏移, 回填本区块即可。
//   除 FAV_OPEN_* 外, 其余常量都是「相对收藏弹层左上角」的偏移。
// ══════════════════════════════════════════════════════════════════════════

/// 主窗口: 聊天工具栏「收藏」按钮 —— X 相对窗口左边, Y 相对窗口**底边**往上
///   (工具栏贴着窗口底部, 用底边锚定比顶边锚定更抗窗口高度变化)
/// 【已实测 9/8 15:30】窗口标准化 1069×849 @ (303,76), 100% DPI, _probe_all2.ps1 实点验证:
///   工具栏 6 图标中心 y≈806 (距底 43); 收藏立方体 = 第 2 个图标, x≈345
///   (旧值 457/39 实为「截图剪刀」按钮, 已修正)
/// 【若微信版本改工具栏布局, 需重新实测】
pub const FAV_OPEN_DX: i32 = 345;
pub const FAV_OPEN_DY_FROM_BOTTOM: i32 = 43;

/// 收藏弹层 fallback 区域 —— 【已实测 9/8 15:30】面板是**窗口居中**弹层
///   实测 1069×849 窗口内: 面板 origin=(171,135), 尺寸 722×568
///   → 原点改为按窗口居中动态计算 (fallback_panel_rect), 不再用固定偏移
///   (旧固定偏移 120/80 只在 1069×849 窗口成立, 换窗口尺寸必点偏)
pub const FAV_PANEL_FB_W: i32 = 722;
pub const FAV_PANEL_FB_H: i32 = 568;
/// 居中原点的实测微偏移 (面板中心比窗口中心偏左 2 / 偏上 6)
pub const FAV_PANEL_CENTER_OFF_X: i32 = -2;
pub const FAV_PANEL_CENTER_OFF_Y: i32 = -6;

/// 弹层内: 左侧分类导航「位置」行中心 —— 相对弹层左上角
/// 【已实测 9/8 15:30】绿色高亮行 (窗口系 y≈525 - 面板 top 135)
pub const FAV_CAT_LOCATION_DX: i32 = 69;
pub const FAV_CAT_LOCATION_DY: i32 = 390;

/// 弹层内: 第 1 条卡片**单选圆圈中心** (最稳点击点, 点卡片任意处亦可) —— 相对弹层左上角
/// 【已实测 9/8 15:30】圆圈窗口系 (381,250) - 面板 origin (171,135)
pub const FAV_CARD_DX: i32 = 210;
pub const FAV_CARD_DY: i32 = 115;

/// 弹层内: 相邻两张卡片中心的 Y 间距 (第 N 条 = FAV_CARD_DY + (N-1) * PITCH)
/// 【已实测 9/8 15:30】卡1圆圈 y=250 → 卡2圆圈 y=377 (窗口系)
pub const FAV_CARD_ROW_PITCH: i32 = 130;

/// 弹层内: 底部固定按钮「发送」/「取消」中心 —— 相对弹层左上角
/// 【已实测 9/8 15:30】发送在未选中卡片前置灰, 点了无效但无害
pub const FAV_SEND_DX: i32 = 498;
pub const FAV_SEND_DY: i32 = 528;
pub const FAV_CANCEL_DX: i32 = 640;
pub const FAV_CANCEL_DY: i32 = 528;

// ══════════════════════════════════════════════════════════════════════════
// 非坐标常量
// ══════════════════════════════════════════════════════════════════════════

/// 面板操作硬超时 (ms)。看门狗 420s 重启进程的保险: 面板最多占用 10s。
pub const PANEL_HARD_TIMEOUT_MS: u64 = 10_000;

/// 点开「收藏」后等弹层动画/列表加载 (ms)
const PANEL_OPEN_WAIT_MS: u64 = 700;
/// 点「位置」分类后等列表刷新 (ms)
const CATEGORY_WAIT_MS: u64 = 400;
/// 选中卡片到点「发送」之间的间隔 (ms)
const CARD_PICK_WAIT_MS: u64 = 250;
/// 点「发送」后等微信把卡片投递出去 (ms)
const SEND_WAIT_MS: u64 = 500;

/// 收藏弹层最小尺寸 (EnumChildWindows 判定用, 过滤掉工具栏等小碎片)
const PANEL_MIN_W: i32 = 520;
const PANEL_MIN_H: i32 = 380;

/// 地址意图触发词 (老板 9/8 拍板内置, 子串包含即可, 项目无 regex 依赖)
pub const ADDR_TRIGGERS: [&str; 10] = [
    "地址", "在哪", "在哪里", "怎么走", "导航", "发个定位", "位置", "门店", "店面", "你们在哪",
];

/// 配置默认值
pub const DEFAULT_FAV_CARD_ENABLED: bool = false;
pub const DEFAULT_FAV_CARD_INDEX: i32 = 1;
/// 卡片序号上限 (列表最多几行可点, 超出按上限处理)
pub const FAV_CARD_MAX_INDEX: i32 = 5;

/// 定位卡片地址文本占位 (老板 9/8 拍板: 不做列表项 OCR, 拿不到卡片真实地址文本)
///   save_sent_card 存这个哨兵 → 作用是"本会话已发过定位卡片"的持久标记;
///   真正的 OCR 污染剔除靠 looks_like_address 特征判定 (watcher 防线 3)
pub const LOCATION_CARD_SENTINEL: &str = "[LOCATION_CARD_SENT]";

/// 地址特征字 (looks_like_address 判定用)
const ADDR_FEATURE_CHARS: [char; 7] = ['省', '市', '区', '路', '号', '街', '道'];

// ══════════════════════════════════════════════════════════════════════════
// 纯逻辑 (可单测)
// ══════════════════════════════════════════════════════════════════════════

/// 是否命中地址意图 (子串包含即可, 不区分大小写对中文无意义但保留 lower 处理英文)
pub fn is_address_intent(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    ADDR_TRIGGERS.iter().any(|k| t.contains(*k))
}

/// 卡片序号归一化: <=0 → 1, 超过上限 → 上限
pub fn normalize_index(raw: i32) -> i32 {
    if raw <= 0 {
        1
    } else if raw > FAV_CARD_MAX_INDEX {
        FAV_CARD_MAX_INDEX
    } else {
        raw
    }
}

/// 第 N 条卡片相对弹层左上角的 Y 偏移 (纯函数, 单测用)
pub fn card_y_offset(index: i32) -> i32 {
    FAV_CARD_DY + (normalize_index(index) - 1) * FAV_CARD_ROW_PITCH
}

/// 地址特征判定 (防 OCR 错别字漏网):
///   命中 省|市|区|路|号|街|道 中 **不同字** ≥2 个 且 文本长度 ≥8 → true
pub fn looks_like_address(text: &str) -> bool {
    let t = text.trim();
    if t.chars().count() < 8 {
        return false;
    }
    let kinds = ADDR_FEATURE_CHARS
        .iter()
        .filter(|c| t.contains(**c))
        .count();
    kinds >= 2
}

/// 从 config.json 的 Value 解析配置 (纯函数, 旧配置缺字段自动走默认值)
pub fn cfg_from_value(v: &serde_json::Value) -> (bool, i32) {
    let enabled = v
        .get("fav_card_enabled")
        .and_then(|x| x.as_bool())
        .unwrap_or(DEFAULT_FAV_CARD_ENABLED);
    let index = normalize_index(
        v.get("fav_card_index")
            .and_then(|x| x.as_i64())
            .unwrap_or(DEFAULT_FAV_CARD_INDEX as i64) as i32,
    );
    (enabled, index)
}

/// 通用轮询等待 (项目此前没有 wait_until 工具函数)
/// cond 返回 true 即成功; 超时返回 false。poll_ms 最小 10ms 防忙等。
pub fn wait_until<F: FnMut() -> bool>(timeout_ms: u64, poll_ms: u64, mut cond: F) -> bool {
    let start = Instant::now();
    let poll = poll_ms.max(10);
    loop {
        if cond() {
            return true;
        }
        if start.elapsed().as_millis() as u64 >= timeout_ms {
            return false;
        }
        std::thread::sleep(Duration::from_millis(poll));
    }
}

// ══════════════════════════════════════════════════════════════════════════
// 进程内状态: 每会话只发一次
// ══════════════════════════════════════════════════════════════════════════

/// 本次进程内已发过定位卡片的会话 (防刷屏: 同一 chat_title 不重复发)
static CARD_SENT_SESSIONS: once_cell::sync::Lazy<Mutex<HashSet<String>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(HashSet::new()));

fn already_sent(chat_title: &str) -> bool {
    CARD_SENT_SESSIONS
        .lock()
        .map(|s| s.contains(chat_title))
        .unwrap_or(false)
}

fn mark_sent(chat_title: &str) {
    if let Ok(mut s) = CARD_SENT_SESSIONS.lock() {
        s.insert(chat_title.to_string());
    }
}

// ══════════════════════════════════════════════════════════════════════════
// 配置读写 (ad-hoc 顶层字段, 照 lib.rs close_behavior 一读一写对)
// ══════════════════════════════════════════════════════════════════════════

/// 读配置: (enabled, index)
pub fn read_fav_card_cfg() -> (bool, i32) {
    let path = crate::screenshot::data_path("config.json");
    let s = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(_) => return (DEFAULT_FAV_CARD_ENABLED, DEFAULT_FAV_CARD_INDEX),
    };
    let v: serde_json::Value = match serde_json::from_str(&s) {
        Ok(v) => v,
        Err(_) => return (DEFAULT_FAV_CARD_ENABLED, DEFAULT_FAV_CARD_INDEX),
    };
    cfg_from_value(&v)
}

/// 写配置。必须拿 config_write_lock (auth.rs:154), 否则窗口 resize 的 debounce 写盘
/// 会把刚写好的字段覆盖掉 (老板 9/6 "账号密码未自动保存" 同款坑)。
pub fn set_fav_card_cfg(enabled: bool, index: i32) -> Result<(), String> {
    let _guard = crate::auth::config_write_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let path = crate::screenshot::data_path("config.json");
    // 安全审计修复 (9/8): 读失败/解析失败一律中止写入, 防清空配置
    let s = std::fs::read_to_string(&path).map_err(|e| format!("read config: {} (拒绝写入防止丢配置)", e))?;
    let mut v: serde_json::Value = serde_json::from_str(&s)
        .map_err(|e| format!("parse config: {} (拒绝写入防止丢配置)", e))?;
    v["fav_card_enabled"] = serde_json::Value::Bool(enabled);
    v["fav_card_index"] = serde_json::Value::from(normalize_index(index));
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default())
        .map_err(|e| format!("write config: {}", e))?;
    crate::runtime_log::info(&format!(
        "[favcard] 配置已保存: enabled={} index={}",
        enabled,
        normalize_index(index)
    ));
    Ok(())
}

// ══════════════════════════════════════════════════════════════════════════
// 窗口定位
// ══════════════════════════════════════════════════════════════════════════

/// EnumChildWindows 扫描状态
struct PanelScan {
    parent_w: i32,
    parent_h: i32,
    best_area: i32,
    best: isize,
}

/// 收藏弹层子窗枚举回调:
///   现有 watcher.rs:89 find_wechat_main_window() 只做顶层 EnumWindows, 拿不到弹层子窗。
///   启发式: 可见 + 尺寸在 [PANEL_MIN_W, 父窗口宽] × [PANEL_MIN_H, 父窗口高] 之间 → 合格,
///   取**面积最小**的合格子窗 (收藏弹层 < 主窗口客户区子窗)。
///   【待真机校准】启发式可能误判, 真机验证后若不可靠可关掉走 fallback 固定偏移。
unsafe extern "system" fn child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return true.into();
    }
    let mut r = RECT::default();
    if GetWindowRect(hwnd, &mut r).is_err() {
        return true.into();
    }
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let st = &mut *(lparam.0 as *mut PanelScan);
    if w >= PANEL_MIN_W && h >= PANEL_MIN_H && w <= st.parent_w && h <= st.parent_h {
        let area = w * h;
        if st.best == 0 || area < st.best_area {
            st.best_area = area;
            st.best = hwnd.0 as isize;
        }
    }
    true.into()
}

/// 找收藏弹层子窗。找不到返回 None (调用方回退到主窗口 rect + 固定偏移)
fn find_fav_panel(parent: HWND, parent_rect: &RECT) -> Option<RECT> {
    let mut st = PanelScan {
        parent_w: parent_rect.right - parent_rect.left,
        parent_h: parent_rect.bottom - parent_rect.top,
        best_area: i32::MAX,
        best: 0,
    };
    unsafe {
        let _ = EnumChildWindows(
            parent,
            Some(child_proc),
            LPARAM(&mut st as *mut PanelScan as isize),
        );
    }
    if st.best == 0 {
        return None;
    }
    let hwnd = HWND(st.best as *mut _);
    let mut r = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut r).is_err() {
            return None;
        }
    }
    Some(r)
}

/// fallback 弹层矩形 —— 面板是**窗口居中**弹层 (9/8 实测: 1069×849 窗口内 origin=(171,135),
/// 尺寸 722×568, 面板中心比窗口中心偏左2/上6), 故按窗口尺寸动态求原点, 抗任意窗口大小
fn fallback_panel_rect(m: &RECT) -> RECT {
    let w = m.right - m.left;
    let h = m.bottom - m.top;
    let left = m.left + (w - FAV_PANEL_FB_W) / 2 + FAV_PANEL_CENTER_OFF_X;
    let top = m.top + (h - FAV_PANEL_FB_H) / 2 + FAV_PANEL_CENTER_OFF_Y;
    RECT {
        left,
        top,
        right: left + FAV_PANEL_FB_W,
        bottom: top + FAV_PANEL_FB_H,
    }
}

/// 坐标边界断言 (input.rs:28 ensure_on_screen 是私有的, 且会**静默 clamp**到屏幕内,
/// 坐标算错会被 clamp 到边缘乱点 → 这里自己先断言, 越界直接 Err 不点)
fn assert_in_rect(x: i32, y: i32, r: &RECT) -> Result<(), String> {
    if x < r.left || x > r.right || y < r.top || y > r.bottom {
        return Err(format!(
            "收藏面板坐标越界 ({},{}) 不在弹层 ({},{})-({},{}) 内, 拒绝点击",
            x, y, r.left, r.top, r.right, r.bottom
        ));
    }
    Ok(())
}

/// 点击后把鼠标移开 (照 unread_jumper.rs:127, 避免光标污染后续截图)
fn move_cursor_away(main: &RECT) {
    let (x, y) = (main.left + 5, main.top + 5);
    if let Err(e) = unsafe { SetCursorPos(x, y) } {
        crate::runtime_log::warn(&format!(
            "[favcard] SetCursorPos 移开鼠标失败 (非致命): {}",
            e
        ));
    }
}

// ══════════════════════════════════════════════════════════════════════════
// PAUSE_FIRE guard (RAII 保证异常路径也能复位)
// ══════════════════════════════════════════════════════════════════════════

/// 面板操作期间置 PAUSE_FIRE=true, Drop 时复位 false
///   (老板要求双保险: 虽然 PROCESS_LOCK 已天然互斥, 仍显式暂停新 fire)
struct PauseGuard {
    armed: bool,
}

impl PauseGuard {
    fn new() -> Self {
        crate::main_loop::PAUSE_FIRE.store(true, Ordering::SeqCst);
        PauseGuard { armed: true }
    }
}

impl Drop for PauseGuard {
    fn drop(&mut self) {
        if self.armed {
            crate::main_loop::PAUSE_FIRE.store(false, Ordering::SeqCst);
            self.armed = false;
        }
    }
}

// ══════════════════════════════════════════════════════════════════════════
// 主入口
// ══════════════════════════════════════════════════════════════════════════

/// 尝试发送收藏里的定位卡片。
///   hwnd: 微信主窗口
///   chat_title: 当前会话标题 (每会话只发一次 + 落盘防污染用)
/// 返回 Ok = 已发送; Err = 静默降级 (调用方只 warn, 不 block 回复)
pub fn try_send_location_card(hwnd: HWND, chat_title: &str) -> Result<(), String> {
    let (enabled, index) = read_fav_card_cfg();
    if !enabled {
        return Err("收藏定位卡片功能未开启".to_string());
    }
    if already_sent(chat_title) {
        return Err(format!(
            "会话 '{}' 本次进程内已发过定位卡片, 跳过 (防刷屏)",
            chat_title
        ));
    }

    // A45 看门狗埋点: 面板操作仍属"回复发送"段
    crate::reply_pipeline::stage_mark(5);

    // 面板期间暂停新 fire (Drop 时必定复位, 含 panic 之外的所有异常路径)
    let _pause = PauseGuard::new();
    let deadline = Instant::now() + Duration::from_millis(PANEL_HARD_TIMEOUT_MS);
    let over = || Instant::now() >= deadline;

    // 0) 点前门卫: 保证微信 前台+可见+非最小化
    crate::taskbar_actuator::prepare_wechat_foreground(hwnd)?;
    std::thread::sleep(Duration::from_millis(200));

    // 1) 主窗口 rect
    let mut main = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut main) }.map_err(|e| format!("GetWindowRect: {}", e))?;
    if main.top <= -16000 || main.left <= -16000 {
        return Err("微信窗口 rect 异常 (最小化标志位), 拒绝窗口内点击".to_string());
    }

    // 2) 点开「收藏」面板 (底边锚定)
    let open_x = main.left + FAV_OPEN_DX;
    let open_y = main.bottom - FAV_OPEN_DY_FROM_BOTTOM;
    assert_in_rect(open_x, open_y, &main)?;
    crate::runtime_log::info(&format!(
        "[favcard] 点开收藏面板 屏幕 ({},{}) [主窗口 rect=({},{})-({},{})]",
        open_x, open_y, main.left, main.top, main.right, main.bottom
    ));
    crate::input::click_at(open_x, open_y)?;

    // 3) 等弹层出现 (优先 EnumChildWindows; 一直拿不到 → 主窗口 rect + 固定偏移)
    let mut found = find_fav_panel(hwnd, &main);
    if found.is_none() {
        wait_until(PANEL_OPEN_WAIT_MS, 150, || {
            found = find_fav_panel(hwnd, &main);
            found.is_some()
        });
    }
    if over() {
        return Err("收藏面板操作超时 (点开后), 已放弃".to_string());
    }
    let panel = match found {
        Some(r) => {
            crate::runtime_log::info(&format!(
                "[favcard] 找到收藏弹层子窗 rect=({},{})-({},{})",
                r.left, r.top, r.right, r.bottom
            ));
            r
        }
        None => {
            let r = fallback_panel_rect(&main);
            crate::runtime_log::warn(&format!(
                "[favcard] EnumChildWindows 未找到弹层子窗, 回退固定偏移 rect=({},{})-({},{}) 【待真机校准】",
                r.left, r.top, r.right, r.bottom
            ));
            r
        }
    };

    // 4) 点左侧「位置」分类
    let cat_x = panel.left + FAV_CAT_LOCATION_DX;
    let cat_y = panel.top + FAV_CAT_LOCATION_DY;
    if let Err(e) = assert_in_rect(cat_x, cat_y, &panel) {
        crate::runtime_log::warn(&format!("[favcard] 位置分类坐标越界: {}", e));
        return Err(e);
    }
    crate::input::click_at(cat_x, cat_y)?;
    std::thread::sleep(Duration::from_millis(CATEGORY_WAIT_MS));
    if over() {
        return Err("收藏面板操作超时 (分类后), 已放弃".to_string());
    }

    // 5) 选中第 N 条卡片
    let card_x = panel.left + FAV_CARD_DX;
    let card_y = panel.top + card_y_offset(index);
    if let Err(e) = assert_in_rect(card_x, card_y, &panel) {
        crate::runtime_log::warn(&format!("[favcard] 卡片坐标越界: {}", e));
        return Err(e);
    }
    crate::runtime_log::info(&format!("[favcard] 选中第 {} 条定位卡片 屏幕 ({},{})", normalize_index(index), card_x, card_y));
    crate::input::click_at(card_x, card_y)?;
    std::thread::sleep(Duration::from_millis(CARD_PICK_WAIT_MS));
    if over() {
        return Err("收藏面板操作超时 (选卡后), 已放弃".to_string());
    }

    // 6) 点「发送」
    let send_x = panel.left + FAV_SEND_DX;
    let send_y = panel.top + FAV_SEND_DY;
    if let Err(e) = assert_in_rect(send_x, send_y, &panel) {
        crate::runtime_log::warn(&format!("[favcard] 发送按钮坐标越界: {}", e));
        click_cancel(&panel);
        move_cursor_away(&main);
        return Err(e);
    }
    crate::input::click_at(send_x, send_y)?;
    std::thread::sleep(Duration::from_millis(SEND_WAIT_MS));

    // 7) 鼠标移开 (避免光标污染后续截图)
    move_cursor_away(&main);

    mark_sent(chat_title);
    crate::runtime_log::info(&format!(
        "[favcard] 定位卡片已发送 (会话 '{}', 第 {} 条)",
        chat_title,
        normalize_index(index)
    ));
    Ok(())
}

/// 失败收尾: 点「取消」关掉收藏弹层 (点失败只 warn, 不影响返回)
fn click_cancel(panel: &RECT) {
    let x = panel.left + FAV_CANCEL_DX;
    let y = panel.top + FAV_CANCEL_DY;
    if let Err(e) = assert_in_rect(x, y, panel) {
        crate::runtime_log::warn(&format!("[favcard] 取消按钮坐标越界, 无法关闭弹层: {}", e));
        return;
    }
    if let Err(e) = crate::input::click_at(x, y) {
        crate::runtime_log::warn(&format!("[favcard] 点「取消」关闭弹层失败: {}", e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ============ 触发词 ============

    #[test]
    fn address_intent_hits() {
        for t in [
            "地址在哪",
            "你们在哪里",
            "怎么走",
            "导航过去",
            "发个定位",
            "你们位置",
            "有门店吗",
            "店面在哪儿",
            "你们在哪",
        ] {
            assert!(is_address_intent(t), "应命中: {}", t);
        }
    }

    #[test]
    fn address_intent_misses() {
        for t in ["你好", "这个多少钱", "能便宜点吗", "发个图片", "什么时候发货", ""] {
            assert!(!is_address_intent(t), "不应命中: {}", t);
        }
    }

    // ============ 配置 ============

    #[test]
    fn cfg_defaults_when_missing() {
        // 旧 config.json 完全没有这两个字段 → 走默认值 (false, 1)
        let v = serde_json::json!({});
        assert_eq!(cfg_from_value(&v), (false, 1));
    }

    #[test]
    fn cfg_reads_existing() {
        let v = serde_json::json!({ "fav_card_enabled": true, "fav_card_index": 3 });
        assert_eq!(cfg_from_value(&v), (true, 3));
    }

    #[test]
    fn cfg_index_boundary() {
        // 0 和负数都当 1 处理
        assert_eq!(normalize_index(0), 1);
        assert_eq!(normalize_index(-1), 1);
        assert_eq!(normalize_index(-99), 1);
        // 正常值不变
        assert_eq!(normalize_index(1), 1);
        assert_eq!(normalize_index(2), 2);
        // 超过上限压到上限
        assert_eq!(normalize_index(FAV_CARD_MAX_INDEX), FAV_CARD_MAX_INDEX);
        assert_eq!(normalize_index(FAV_CARD_MAX_INDEX + 1), FAV_CARD_MAX_INDEX);
        assert_eq!(normalize_index(9999), FAV_CARD_MAX_INDEX);
    }

    #[test]
    fn card_y_offset_matches_pitch() {
        assert_eq!(card_y_offset(1), FAV_CARD_DY);
        assert_eq!(card_y_offset(2), FAV_CARD_DY + FAV_CARD_ROW_PITCH);
        assert_eq!(card_y_offset(3), FAV_CARD_DY + 2 * FAV_CARD_ROW_PITCH);
        // 越界序号按归一化处理
        assert_eq!(card_y_offset(0), FAV_CARD_DY);
        assert_eq!(card_y_offset(-5), FAV_CARD_DY);
    }

    // ============ 地址特征判定 (OCR 污染兜底) ============

    #[test]
    fn looks_like_address_hits() {
        assert!(looks_like_address("广东省深圳市南山区科技园路1号"));
        assert!(looks_like_address("杭州市西湖区文三路 100 号"));
    }

    #[test]
    fn looks_like_address_misses() {
        // 太短
        assert!(!looks_like_address("中山路1号"));
        // 特征字不足 2 种
        assert!(!looks_like_address("这是一条很长的普通聊天消息没有地址"));
        // 空
        assert!(!looks_like_address(""));
    }

    // ============ 超时保护 ============

    #[test]
    fn wait_until_returns_true_immediately() {
        assert!(wait_until(3000, 100, || true));
    }

    #[test]
    fn wait_until_times_out_within_budget() {
        let start = Instant::now();
        assert!(!wait_until(300, 50, || false));
        let cost = start.elapsed().as_millis();
        // 硬超时保护: 必须真的在 timeout 附近返回, 不能永久阻塞 (看门狗 420s 会重启进程)
        assert!(cost >= 300, "耗时 {}ms 应 >= 300ms", cost);
        assert!(cost < 3000, "耗时 {}ms 超预算, 超时保护失效", cost);
    }

    #[test]
    fn wait_until_poll_floor_prevents_busy_loop() {
        // poll_ms=0 会被抬到 10ms, 不忙等
        let start = Instant::now();
        assert!(!wait_until(100, 0, || false));
        assert!(start.elapsed().as_millis() >= 100);
    }

    #[test]
    fn panel_hard_timeout_under_watchdog_budget() {
        // 看门狗 420s 自愈重启; 面板操作必须远小于它
        assert!(PANEL_HARD_TIMEOUT_MS <= 10_000);
    }

    #[test]
    fn sentinel_is_stable_marker() {
        assert!(!LOCATION_CARD_SENTINEL.is_empty());
        assert!(!looks_like_address(LOCATION_CARD_SENTINEL));
    }

    // ============ 面板原点窗口居中 (9/8 实测校准) ============

    #[test]
    fn fallback_panel_rect_centers_in_window() {
        // 9/8 实测基准: 1069×849 窗口 @ (303,76), 面板 origin=(171,135) 尺寸 722×568
        let m = RECT { left: 303, top: 76, right: 303 + 1069, bottom: 76 + 849 };
        let r = fallback_panel_rect(&m);
        assert_eq!(r.left, 303 + (1069 - FAV_PANEL_FB_W) / 2 + FAV_PANEL_CENTER_OFF_X);
        assert_eq!(r.top, 76 + (849 - FAV_PANEL_FB_H) / 2 + FAV_PANEL_CENTER_OFF_Y);
        assert_eq!(r.right - r.left, FAV_PANEL_FB_W);
        assert_eq!(r.bottom - r.top, FAV_PANEL_FB_H);
        // 与实测值对齐 (±3px 容差): 9/9 修正 — 实测 origin=(171,135) 是窗口相对坐标
        //   (当时窗口在屏幕原点量得), 窗口 @ (303,76) 时屏上应为 303+171 / 76+135。
        //   公式复现: left=303+173-2=474 ✓  top=76+140-6=210 (135+76=211, 差 1px 在容差内) ✓
        assert!((r.left - (303 + 171)).abs() <= 3, "left={} 应≈474", r.left);
        assert!((r.top - (76 + 135)).abs() <= 3, "top={} 应≈211", r.top);
    }

    #[test]
    fn fallback_panel_rect_survives_other_window_sizes() {
        // 商家窗口 800×600 时也不 panic 且面板完整落在窗口内
        let m = RECT { left: 100, top: 50, right: 100 + 800, bottom: 50 + 600 };
        let r = fallback_panel_rect(&m);
        assert!(r.left >= m.left && r.top >= m.top);
        assert!(r.right <= m.right && r.bottom <= m.bottom);
        assert_eq!(r.right - r.left, FAV_PANEL_FB_W);
    }

    #[test]
    fn measured_points_inside_measured_panel() {
        // 9/8 实测的 4 个面板内点击点必须落在实测面板矩形内 (防回归)
        let panel = RECT { left: 171, top: 135, right: 171 + FAV_PANEL_FB_W, bottom: 135 + FAV_PANEL_FB_H };
        assert_in_rect(171 + FAV_CAT_LOCATION_DX, 135 + FAV_CAT_LOCATION_DY, &panel).unwrap();
        assert_in_rect(171 + FAV_CARD_DX, 135 + FAV_CARD_DY, &panel).unwrap();
        assert_in_rect(171 + FAV_SEND_DX, 135 + FAV_SEND_DY, &panel).unwrap();
        assert_in_rect(171 + FAV_CANCEL_DX, 135 + FAV_CANCEL_DY, &panel).unwrap();
        // 第 3 张卡也必须在面板内 (PITCH 变大后别点出界)
        let y3 = card_y_offset(3);
        assert!(135 + y3 <= panel.bottom, "卡3 y={} 越出面板底 {}", y3, panel.bottom);
    }
}
