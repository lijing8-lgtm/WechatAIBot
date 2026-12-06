// watcher.rs - Phase 3-4 (老板 8/25 09:13+ 拍"Phase 3-4 一气呵成")
// 对标旧版 alpha9 WechatAIBot.Core/Wechat/WechatWatcher.cs (L1-627)
// 微信监控器 — 整合 trigger -> capture -> OCR -> diff -> pipeline -> send
// 事件驱动架构 (老板拍板保留 Rust 当前架构)
//
//   微信主窗口 (EnumWindows: Qt51514QWindowIcon + title=="微信" + process Weixin)
//   ↓ capture_window (PrintWindow + IsIconic/旧强制还原常量 + DwmFlush)
//   ↓ ocr_run (窗口截图 → TextBlocks)
//   ↓ ExtractPeerLatestLine (颜色判断 v3.1: 绿色=自己排除, 灰色=对方保留)
//   ↓ v5.3.8 老板 8/27 00:46+ 拍板: 删防抖 (用户连发同内容会漏回复), 2 轮内部 row1_hash 退出机制接管
//   ↓ ReplyPipeline.process (名单→dedup→KB→RAG→LLM→300→dead-loop→history)
//   ↓ 发送 (input box 右下角偏移 (rect.right-100, rect.bottom-100) + SetClipboard + Ctrl+V + Enter)

use std::sync::Mutex;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindow,
};

use crate::ocr::OcrLine;
use crate::status::{BotStage, STATUS};

/// 阶段一-5: 按本轮归属端打标发布状态。
/// 所有文案里的硬编码"微信"自动换成 target.display_name() (个微/企微), 防双端错主语;
/// 已含"企业微信"的文案原样保留, 避免"企业企业微信"。
fn publish_status(stage: BotStage, chat: impl Into<String>, text: impl Into<String>) {
    let target = crate::target::round_target();
    let s: String = text.into();
    let zh = if s.contains("企业微信") {
        s
    } else {
        s.replace("微信", target.display_name())
    };
    STATUS.publish_for(target, stage, chat, zh);
}

/// 微信主窗口类名 (微信 4.1, Qt 渲染)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
const WECHAT_CLASS_QT: &str = "Qt51514QWindowIcon";
/// 微信 4.0 主窗口类名
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
const WECHAT_CLASS_OLD: &str = "WeChatMainWndForPC";

/// 微信进程名 (wechat.exe → "Weixin")
const WECHAT_PROCESS: &str = "Weixin";

/// v5.9.58 (老板 2026-10-15 拍板「改，排除企业两个字」): 企微承载进程黑名单。
///   用户实锤 (10-15): 用户机同时装微信+企业微信, 企微会话「朱琦@平安产险服务管家」
///   被读进微信回复链 (runtime.log 17:27 pipeline 步骤0 白名单拦截为证)。
///   本机 WXWork 主窗被 L158 进程闸拦住, 但用户机上存在进程闸拦不住的形态
///   (独立聊天窗/新版进程名/其它承载进程), 必须在进程层再排一道。
///   覆盖: WXWork=企微主进程; WXWorkWeb/WXWorkWebView=企微内嵌 CEF 渲染进程
///   (独立聊天窗/会话窗可能由它们承载); WXWorkUpdate=企微更新器托盘窗。
const WXWORK_PROCESS_BLACKLIST: [&str; 4] = ["WXWork", "WXWorkWeb", "WXWorkWebView", "WXWorkUpdate"];

/// v5.9.58 标题判定 (单一真相源, 供锚定与缓存校验共用):
///   等价于「标题以"微信"开头 且 不含"企业"」(老板 2026-10-15 拍板口径)。
///   - starts_with 保住「微信(1)」角标形态 (旧 contains 同样放行, 行为不变);
///   - 排除「企业微信」(用户机真凶)、「企业微信(1)」等一切企微标题;
///   - 不含"企业"是整串排除: 标题里任何位置出现"企业"都不认 (防止未来出现
///     「xxx-企业微信」之类的合成标题)。
fn title_is_wechat_main(title: &str) -> bool {
    title.starts_with("微信") && !title.contains("企业")
}

/// P6 (老板 8/30 13:18 拍板 A): 上一次成功拿到的 chat title, 供图片消息兜底
///
/// 问题: 图片/表情包消息时聊天区无文字 → nav_blocks 为空 → extract_chat_title 返回空
///   → 步骤5.5 会因"拿不到 chat title"直接 return Err, 图片消息仍然处理不了。
/// 依据: 同一个会话的标题不会变, 所以用上一次成功拿到的标题兜底是安全的。
/// P2-13 (12-04 盘查修复): 按线分槽 [0]=个微 [1]=企微 —— 旧版单槽时企微轮刚处理完
///   '李晶-客服工具', 个微轮来一条图片消息读不到标题, 兜底会拿**企微的会话名**去个微
///   窗口找会话 (跨线串兜底 = 发错人风险)。
static LAST_CHAT_TITLE: Mutex<[Option<String>; 2]> = Mutex::new([None, None]);

/// 按线读上次标题 (锁内轮内调用, target 传 round_target())
pub fn last_chat_title_for(target: crate::target::Target) -> String {
    LAST_CHAT_TITLE
        .lock()
        .ok()
        .and_then(|g| g[target.idx()].clone())
        .unwrap_or_default()
}

/// 按线写上次标题
fn set_last_chat_title_for(target: crate::target::Target, title: &str) {
    if let Ok(mut guard) = LAST_CHAT_TITLE.lock() {
        if guard[target.idx()].as_deref() != Some(title) {
            crate::runtime_log::debug(&format!(
                "[watcher] 步骤6: 缓存 {}线 chat title 供图片消息兜底 '{}'", target.key(), title
            ));
            guard[target.idx()] = Some(title.to_string());
        }
    }
}

/// v5.9.33 (真机 09:17 msg_trace 三行空 chat 实锤): 本轮已识别出的会话名。
///   背景: 轮次失败时 main_loop 调 trace_add("", "", ...) —— chat 拿不到是因为它只在
///   handle_new_message 内部可见。09:17 三次"会话已切走"拦截在排障表里全成了空 chat/空 preview,
///   看表的人根本不知道是谁被拦了 (排障地基在这条路径上有洞)。
///   这里把"本轮锚定到的会话 + 对方最新消息"记进进程级快照, 失败路径取它落库。
///   与 LAST_CHAT_TITLE (图片兜底用, 跨轮常驻) 刻意分开: 这是一个**轮次**的现场, 每轮开头清空。
static ROUND_CONTEXT: Mutex<Option<(String, String)>> = Mutex::new(None);

/// 本轮锚定到的 (chat_title, peer_latest) 快照 — 供失败路径落 msg_trace 用
pub fn round_context_snapshot() -> Option<(String, String)> {
    ROUND_CONTEXT.lock().ok().and_then(|g| g.clone())
}

fn remember_round_context(chat_title: &str, peer_latest: &str) {
    if chat_title.trim().is_empty() {
        return;
    }
    if let Ok(mut g) = ROUND_CONTEXT.lock() {
        *g = Some((chat_title.to_string(), peer_latest.to_string()));
    }
}

/// 全局 watcher 状态 (防抖 + 计数, 对标 alpha9 L50-59)
/// 注意: HWND 不是 Send, 静态存 i64 (raw pointer), 用前转 HWND
pub struct WatcherState {
    /// 上次对方最新一条 (防抖, 对标 alpha9 _lastPeerLatest L52)
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    last_peer_latest: Mutex<String>,
    /// 微信主窗口 hwnd (raw i64, 对标 alpha9 _wechatHwnd L50)
    wechat_hwnd: Mutex<Option<i64>>,
    /// MERGE-20261130 阶段2d: 企业微信主窗口 hwnd 缓存 (双端并发监控各锚各窗,
    /// 单槽会让两窗交替互相冲掉 → 每帧重找窗 + 复验串窗风险)
    wecom_hwnd: Mutex<Option<i64>>,
    /// 触发次数计数
    pub trigger_count: Mutex<u32>,
    /// 发送成功计数
    pub reply_sent_count: Mutex<u32>,
    /// 上次错误
    pub last_error: Mutex<String>,
    /// v5.5.5: 本窗口已转换过的语音转写文本 (最近 5 条) —
    ///   防止对"已转文字"的语音再次右键 (菜单第一项变"收起文字"→折叠→整轮中止→后面文字消息连坐)
    voice_done: Mutex<std::collections::HashMap<i64, Vec<String>>>,
    /// v5.8.1 (老板 9/12 "回答有些碎 + 有重复回答前面的问题" 根治): 已回复过的客户消息 + 最近发送时刻
    ///   现有防线 (v5.17 / A27 / 定位卡片) 只比对"机器人自己说过的话"; 客户同一条消息被两次 fire
    ///   反复读到时会各回一次 (9/12 10:51:46 与 10:51:58 铁证: 同一句 '我问你一些其他的新业务。'
    ///   被回答两遍, 第二遍还命中 KB 缓存 → 回声闸换说法未果 → 放行复读)。
    ///   这里按"客户消息身份"去重 (归一化文本, 180s 窗)。
    answered_inbound: Mutex<std::collections::HashMap<i64, ChatAnswered>>,
    /// v5.8.3 (老板 9/12 "发信息了没回复" 复盘): 上次**真的回复那一刻**的消息区画面哈希 (按窗口)。
    ///   画面逐字节没变 = 没有新消息 → 直接跳过 (不烧 OCR 也不重复回答);
    ///   与"按客户文字去重"相比, 这条不会吞掉内容相同但确实是新发来的消息。
    // v5.8.10 单飞闸: 每个窗口记"最近处理过的那几帧画面" (发前 + 发后), 任一命中即视为
    //   "这条消息已经回过了" → 跳过本轮。旧实现只存一帧且是发前帧 → 我们自己发的气泡一出现
    //   哈希就对不上, 同一条消息被反复处理 (客户收到重复回复的根因之一)。
    last_replied_frame: Mutex<std::collections::HashMap<i64, Vec<(String, std::time::Instant)>>>,
}

/// v5.8.1: 单个微信窗口的"已回复客户消息"账本
#[derive(Default)]
struct ChatAnswered {
    /// (归一化文本, 回复时刻) — 最多 12 条
    texts: Vec<(String, std::time::Instant)>,
    /// 最近一次成功发送时刻 (语音占位文案走 12s 紧窗, 防同一气泡被两次 fire 各发一条"没听清")
    last_send: Option<std::time::Instant>,
    /// v5.9.11: 最近一次回复所在的会话名 — 逐条回复选靶的"同会话"闸 (见 ledger_nonempty)
    last_chat: Option<String>,
}

impl WatcherState {
    pub fn new() -> Self {
        Self {
            last_peer_latest: Mutex::new(String::new()),
            wechat_hwnd: Mutex::new(None),
            wecom_hwnd: Mutex::new(None),
            trigger_count: Mutex::new(0),
            reply_sent_count: Mutex::new(0),
            last_error: Mutex::new(String::new()),
            voice_done: Mutex::new(std::collections::HashMap::new()),
            answered_inbound: Mutex::new(std::collections::HashMap::new()),
            last_replied_frame: Mutex::new(std::collections::HashMap::new()),
        }
    }

    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    pub fn set_error(&self, e: String) {
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = e;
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
        let _cls_name = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);

        // 2) 进程名必须 Weixin (排除其他 Qt 窗口)
        //    v5.9.58: Weixin 等值闸之外再加企微承载进程黑名单 (用户机实锤:
        //    存在进程闸拦不住的企微形态, 见 WXWORK_PROCESS_BLACKLIST 注释)
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        let proc_name = get_process_name(pid);
        if proc_name != WECHAT_PROCESS {
            if WXWORK_PROCESS_BLACKLIST.iter().any(|p| proc_name.eq_ignore_ascii_case(p)) {
                crate::runtime_log::info(&format!(
                    "[watcher] 跳过企微窗口 (进程={proc_name}, 标题闸之前拦截)"
                ));
            }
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
        // v5.9.58 (老板 2026-10-15 拍板): 收紧为「以"微信"开头 且 不含"企业"」——
        //   用户机实锤 "企业微信".contains("微信")==true 被当微信主窗锚定 (真凶)。
        //   判定收口在 title_is_wechat_main (单一真相源), 缓存校验共用。
        let is_main = title_is_wechat_main(&title);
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

// ===== MERGE-20261130 阶段1a: 企微找窗 + target 统一调度 (纯增量, 微信路径零改动) =====

/// 找企业微信主窗口 — 从企微仓 watcher.rs:202 `find_wecom_main_window` 搬入。
///
/// 与 `find_wechat_main_window` 同款 EnumWindows 骨架, 差异只在两道闸:
///   - 进程名必须 WXWork (个人微信/本程序自身反向排除);
///   - 标题判定走 `Target::WeCom.title_is_main` (以「企业微信」/「WeCom」开头)。
/// 注意: 本函数**不**依赖 `WXWORK_PROCESS_BLACKLIST` (那是个微侧的反向排除闸);
/// 企微侧只需正向确认进程 == WXWork。合并版双 watcher 并发监控时, 两找窗函数各锚各的窗。
pub fn find_wecom_main_window() -> Option<HWND> {
    crate::runtime_log::debug("[watcher] find_wecom_main_window 扫描开始");
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::BOOL {
        let mut cls_buf = [0u16; 256];
        let cls_len = unsafe { GetClassNameW(hwnd, &mut cls_buf) };
        if cls_len == 0 {
            return true.into();
        }
        let _cls_name = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);

        // 进程名必须 WXWork (企微主进程; 个人微信 Weixin/WeChat 天然不匹配)
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let proc_name = get_process_name(pid);
        if !crate::target::Target::WeCom.owns_process(&proc_name) {
            return true.into();
        }

        // 标题判定收口到 target::Target::title_is_main (单一真相源)
        let mut title_buf = [0u16; 256];
        let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
        let title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };
        if !crate::target::Target::WeCom.title_is_main(&title) {
            return true.into();
        }

        // 取面积最大 (多个候选时)
        let mut rect = windows::Win32::Foundation::RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
            let area = (rect.right - rect.left) * (rect.bottom - rect.top);
            if area > 0 {
                unsafe {
                    let ptr = lparam.0 as *mut (i32, isize);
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
        true.into()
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

/// target 统一找窗调度器 — 双端监控的唯一入口。
/// 微信路径仍走原 `find_wechat_main_window` (含 WXWORK_PROCESS_BLACKLIST, 个微零回归);
/// 企微路径走新 `find_wecom_main_window`。阶段2 合并双循环后, 调用方一律经此函数按 target 取窗。
pub fn find_target_main_window(t: crate::target::Target) -> Option<HWND> {
    match t {
        crate::target::Target::Weixin => find_wechat_main_window(),
        crate::target::Target::WeCom => find_wecom_main_window(),
    }
}

/// v5.37 微信登录态三态 (9/9 目标模式 R2):
///   find_wechat_main_window 只认 title 含"微信" (老板 8/25 拍板, 不动),
///   但未登录时屏幕上是 296x388 扫码窗, 同标题 → 被当成主窗 → 截图/OCR 全程空转,
///   状态页却显示"等待消息中" (假活, 老板 9/9 UX 走查 P2 盲区)。
///   修法: 用 GetWindowPlacement 的还原尺寸区分 — 扫码窗宽 <400, 主窗 >=400
///   (与 calibrate_now 合理性检查同阈值); 还原尺寸最小化时也有效, 不打扰微信。
pub enum WechatLoginState {
    /// 主窗在 (已登录, 含最小化)
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    LoggedIn(HWND),
    /// 只有扫码窗 (未登录)
    ScanQr,
    /// 微信没开
    NotFound,
}

/// 判定还原尺寸是否够主窗门槛 (pub(crate) 供单测)
pub(crate) fn login_size_ok(w: i32, h: i32) -> bool {
    w >= 400 && h >= 300
}

/// v5.9.58: 缓存 hwnd 复验 —— 进程名 + 标题双闸, 挡 Windows 句柄复用串窗
///   (微信退出后同值 HWND 可能落在企微或其他窗口上; 只验 IsWindow 挡不住, 用户机实锤)。
///   IsWindow 失败/查询失败 → 返回 false (让上层重走 EnumWindows, 宁可慢不可错)。
/// MERGE-20261130 阶段2d: per-target 化 —— 进程归属 + 标题判据都按线取:
///   个微 owns_process(Weixin/WeChat) + title_is_main(微信, 不含企业);
///   企微 owns_process(WXWork) + title_is_main(企业微信/WeCom)。
///   (旧 cached_hwnd_still_wechat 单线包装已删: 找窗缓存点统一走本函数 + target 分槽。)
fn cached_hwnd_still_target(hwnd: HWND, target: crate::target::Target) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if !target.owns_process(&get_process_name(pid)) {
        return false;
    }
    let mut title_buf = [0u16; 256];
    let title_len = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    let title = if title_len > 0 {
        String::from_utf16_lossy(&title_buf[..title_len as usize])
    } else {
        String::new()
    };
    target.title_is_main(&title)
}

pub fn wechat_login_state() -> WechatLoginState {
    login_state_for(crate::target::Target::Weixin)
}

/// MERGE-20261130 阶段2c: per-target 登录态判定。个微走 find_wechat_main_window,
/// 企微走 find_wecom_main_window (阶段1a 已搬入, 进程闸=WXWork + 标题闸=企业微信/WeCom)。
/// 除找窗函数外逻辑逐行相同 (B 仓 wechat_login_state 即同款)。
pub fn login_state_for(target: crate::target::Target) -> WechatLoginState {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};
    let Some(hwnd) = crate::watcher::find_target_main_window(target) else {
        return WechatLoginState::NotFound;
    };
    let mut p = WINDOWPLACEMENT::default();
    p.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    // GetWindowPlacement 失败时保守当已登录 (不因 API 异常把已登录误报成未登录)
    let ok = unsafe { GetWindowPlacement(hwnd, &mut p) }.is_ok();
    if !ok {
        crate::runtime_log::warn("[watcher] GetWindowPlacement 失败, 保守按已登录处理");
        return WechatLoginState::LoggedIn(hwnd);
    }
    let w = p.rcNormalPosition.right - p.rcNormalPosition.left;
    let h = p.rcNormalPosition.bottom - p.rcNormalPosition.top;
    if login_size_ok(w, h) {
        WechatLoginState::LoggedIn(hwnd)
    } else {
        crate::runtime_log::info(&format!(
            "[watcher] {} 还原尺寸 {}x{} < 400x300 → 判定为扫码窗 (未登录)",
            target, w, h
        ));
        WechatLoginState::ScanQr
    }
}

/// 拿进程名 (Win32 OpenProcess + GetModuleFileNameExW, 老板 v2.5.18 真跑通路径)
/// 8/25 老板拍: QueryFullProcessImageNameW 在 windows crate 0.58 不可用, 换 GetModuleFileNameExW
/// Python 已验证: GetModuleFileNameExW 返回 23, path="D:\微信\weixin\Weixin.exe"
pub(crate) fn get_process_name(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        use windows::Win32::Foundation::CloseHandle;
        let h = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) if !h.is_invalid() => h,
            _ => return String::new(),
        };
        let mut buf = [0u16; 512];
        let n = psapi_get_module_file_name(h, &mut buf);
        // v5.38.9 P0 内核句柄泄漏修复:
        //   旧版这里是 `if n > 0 { ...return exe.to_string(); }` —— 成功路径直接 return、
        //   失败路径也没有 CloseHandle → **每调用一次泄漏一个内核句柄**。
        //   调用点 (窗口扫描 watcher.rs:106) 每轮都跑: 实测空闲状态每秒漏 20 个
        //   (30 秒 +597, 折算 7.2 万/小时) —— 句柄表持续膨胀吃内核池,
        //   长时间运行会拖慢整机 (老板今晚"ZCode/千牛卡死"的环境背景里就有这一笔)。
        let _ = CloseHandle(h);
        if n > 0 {
            let path = String::from_utf16_lossy(&buf[..n as usize]);
            let name = path.rsplit('\\').next().unwrap_or("");
            let exe = name.strip_suffix(".exe").unwrap_or(name);
            return exe.to_string();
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

/// ROI 拼接 (标题带 + 聊天区下半部分) —— **带尺寸校验的重截图安全版**。
///
/// v5.8.8 (9/13 全量漏洞审计 P0-1): 原实现 4 处重截图路径直接用**首帧**的 `w`/`roi`
///   去索引**新帧** `bgr` (形如 `new_cap.bgr[row_start..row_end]`)。而合并等待 1.5~3s、
///   语音转写等待 3~6s 期间用户缩放/拖动微信窗口, 或 `capture_window` 对最小化窗
///   `旧强制还原常量` 把**最大化**窗还原成更小尺寸, 都会让新帧与首帧尺寸不同 →
///   新帧缓冲比按旧 `w`/`roi.bottom` 算出的切片短 → 越界 → panic。
///   release 是 `panic = "abort"`, 结果是**进程瞬间消失且无崩溃弹窗**。
///   修: ① 尺寸与首帧不一致一律拒绝 (本轮 w/h/roi/块坐标全部失效, 不能半信半疑地用)
///       ② 逐行校验 `row_end <= bgr.len()`, 并把行数校验到与本轮 `ocr_h` 严格相等
///          (下游 `ocr_run(buf, roi_w, ocr_h)` 会按这个尺寸解缓冲, 行数不符会错位)
///       ③ 失败返 Err → 调用方沿用首帧走原有降级路径 (与"重新截图失败"同一处置)
fn build_roi_bgr(
    bgr: &[u8],
    cap_w: u32,
    cap_h: u32,
    exp_w: u32,
    exp_h: u32,
    roi_left: i32,
    roi_w: i32,
    ocr_top: i32,
    title_band_h: i32,
    split_y: i32,
    roi_bottom: i32,
) -> Result<Vec<u8>, String> {
    if cap_w != exp_w || cap_h != exp_h {
        return Err(format!(
            "截图尺寸变了 {}x{} → {}x{}",
            exp_w, exp_h, cap_w, cap_h
        ));
    }
    if roi_w <= 0 || roi_left < 0 || ocr_top < 0 || title_band_h <= 0 {
        return Err(format!(
            "ROI 参数非法: left={} w={} top={} band={}",
            roi_left, roi_w, ocr_top, title_band_h
        ));
    }
    if roi_bottom <= split_y || split_y <= ocr_top {
        return Err(format!(
            "ROI 纵向区间非法: top={} split={} bottom={}",
            ocr_top, split_y, roi_bottom
        ));
    }
    if roi_bottom as u32 > cap_h {
        return Err(format!("ROI 超出帧高: bottom={} 帧高={}", roi_bottom, cap_h));
    }
    // 段1: 标题带 (截到 roi.bottom, 与步骤4 同款) / 段2: 聊天区下半部分
    let seg1_end = (ocr_top + title_band_h).min(roi_bottom);
    let ocr_h = title_band_h + (roi_bottom - split_y);
    let want_bytes = roi_w as i64 * ocr_h as i64 * 3;
    let mut out: Vec<u8> = Vec::with_capacity(want_bytes as usize);
    for y in (ocr_top..seg1_end).chain(split_y..roi_bottom) {
        let row_start = (y as i64 * cap_w as i64 + roi_left as i64) * 3;
        let row_end = row_start + roi_w as i64 * 3;
        if row_start < 0 || row_end > bgr.len() as i64 {
            return Err(format!(
                "ROI 行越界: y={} 需 [{}..{}], 帧缓冲仅 {} 字节",
                y,
                row_start,
                row_end,
                bgr.len()
            ));
        }
        out.extend_from_slice(&bgr[row_start as usize..row_end as usize]);
    }
    if out.len() as i64 != want_bytes {
        return Err(format!(
            "ROI 行数不符: 得到 {} 字节, 期望 {} ({}x{})",
            out.len(),
            want_bytes,
            roi_w,
            ocr_h
        ));
    }
    Ok(out)
}

/// 改写后再净化 (v5.8.8, 9/13 审计 P2)。
///
///   回声闸 (换说法) 与复读闸 (换中性接话) 都会**改写即将发出的文本**, 而改写结果
///   此前不再过任何闸 —— `rewrite_variant` 是又一次 LLM 调用, 完全可能把**已办结话题**
///   重新说出来, 或带出台账内部标记 `⟦记⟧`, 甚至吐出素材文件名。主链路上的三道闸
///   (台账标记剥离 / 出口闸 / 素材名净化) 都是在改写**之前**跑的, 罩不住它。
///   这里在真正发送前补一道同款净化 (仅在发生过改写时调用, 正常路径行为不变)。
/// v5.8.10 (老板 9/13 客户实测截图: 客户收到"咱这自动回复挺智能哈"): 自曝自动化用语闸。
///   产品承诺是"客户感知不到机器人", 只要出站文案里出现"自动回复/机器人客服/AI客服"这类字样,
///   就等于当着客户的面承认这是机器 —— 概率再低也不该发出去。
///   这里用**改写**而不是丢弃 (丢弃=客户收不到回复, 与"沉默比复读更糟"冲突):
///   把自曝词换成语义中性、句子仍通顺的说法, 并打 WARN 留痕。
///   注: 只拦"自曝型复合词", 不拦"机器人"裸词 (卖家可能真的在卖扫地机器人)。
const SELF_REVEAL_REWRITES: &[(&str, &str)] = &[
    ("自动回复", "回复"),
    ("自动应答", "应答"),
    ("自动答", "回"),
    // 12-03 老板拍板修正 (微客≠电商客服): 「人工客服/转人工」同样是自曝 —— 电商场景人工
    //   客服是正常机制, 微客的人设是真人本人/店内接待, 说"转人工"等于承认之前不是真人在聊。
    //   统一洗成"安排人"的词根 (老板/负责人/主管/专员), 与 ai.rs STYLE_RULES 转人工行同口径
    //   (只回「我让老板/负责人/主管/专员来看看」)。旧映射 ("机器人客服","人工客服") 是把
    //   自曝词洗成另一个自曝词, 已废。
    //   顺序: 「智能客服→客服」会把「人工智能客服」先洗成「人工客服」, 本组在其后兜住 → 负责人;
    //   裸「转人工」(无"客服"后缀) 走「找负责人」。
    ("机器人客服", "客服"),
    ("智能客服", "客服"),
    ("客服机器人", "客服"),
    ("AI客服", "客服"),
    ("人工智能客服", "客服"),
    ("人工客服", "负责人"),
    ("转人工", "找负责人"),
    ("真人客服", "负责人"),
    ("转真人", "找负责人"),
    ("我是机器人", "我是本人"),
    ("自动消息", "消息"),
    ("自动发出的消息", "消息"),
    ("由系统自动", "我"),
    ("机器自动", "我"),
];

fn sanitize_self_reveal(text: &str) -> String {
    let mut out = text.to_string();
    for (bad, good) in SELF_REVEAL_REWRITES {
        if out.contains(bad) {
            out = out.replace(bad, good);
            crate::runtime_log::warn(&format!(
                "[watcher] 出口闸: 文案含自曝自动化用语 '{}' → 已改写为 '{}'",
                bad, good
            ));
        }
    }
    out
}

/// v5.9.26 (提示词三遍审查): 成对 markdown 星号 (** / __) 剥离。
///   模板里出现过 `**必须**` 这类强调写法, 模型会模仿着发给客户 —— 微信里看到 **文字** 就是穿帮。
///   只剥成对标记, 不动单个 * ; 与云端 brain.js stripMdStars 同判据。
fn strip_md_stars(text: &str) -> String {
    text.replace("**", "").replace("__", "")
}

/// v5.9.26 (老板 9/22 令"哈少用"; 切 glm 主模型后实测出现逗号位单哈):
///   确定性剥离"半句尾/句尾的孤字哈"。只动**单个**哈, 且该哈后面紧跟句读或到结尾:
///   - 保留 "哈哈"/"哈哈哈" 连串 (对方讲笑话时允许回一次) 与词内哈 (哈士奇/哈利)
///   - 剥 "我真不跟别家比哈，" → "我真不跟别家比，"
///   为什么必须确定性: 提示词压的是概率, 口头禅类高频词靠提示词永远有漏网 (实测 3 条漏 1)。
fn strip_clause_tail_ha(text: &str) -> String {
    const TAIL: [char; 13] = ['，', ',', '。', '！', '!', '？', '?', '~', '～', ' ', '、', '；', ';'];
    let cs: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for i in 0..cs.len() {
        let c = cs[i];
        if c == '哈' {
            let prev_ha = i > 0 && cs[i - 1] == '哈';
            let next_ha = i + 1 < cs.len() && cs[i + 1] == '哈';
            let at_tail = i + 1 == cs.len() || TAIL.contains(&cs[i + 1]) || cs[i + 1] == '\n';
            if !prev_ha && !next_ha && at_tail {
                continue; // 剥掉
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// v5.9.32 (老板 9/25 令"修"): 剥除**整行**的括号自述/内心分析/决策旁白。
///   回归实锤: 收紧 NEED_BOSS 后 glm 偶发把决策依据写成独立成段的括号旁白
///   (c02: "（店里没授权随意降价，不能替老板应承50的折扣）") → 会原样发给客户。
///   只剥"整行以（或(开头且以）或)结尾"的行 (行内正常括号一个字不动, 如"好的（稍等）");
///   与 STYLE_RULES 防自述行双保险 (云端同判据: brain.js stripMetaParen)。
fn strip_meta_paren(text: &str) -> String {
    text.lines()
        .filter(|ln| {
            let s = ln.trim();
            !(s.len() > 1 && (s.starts_with('（') || s.starts_with('(')) && (s.ends_with('）') || s.ends_with(')')))
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn final_outlet_sanitize(text: &str, chat_title: &str, user_text: &str) -> String {
    // 1) 台账内部标记 — 绝不穿帮
    let (t, _) = crate::profile::extract_ledger_line(text);
    // 2) 已办结话题 — 与主链路出口闸同一条判据
    let prof = crate::profile::profile_get(&crate::target::chat_id_for_round(chat_title));
    let closed: Vec<String> = prof
        .ledger
        .iter()
        .filter(|e| e.is_closed())
        .map(|e| e.topic.clone())
        .collect();
    let (gated, _) = crate::reply_pipeline::gate_closed_topics_on_exit(&t, user_text, &closed);
    // 3) 素材文件名泄漏
    let send_lib = crate::media::media_list_send();
    let (clean0, _leaked) = sanitize_reply_media_leak(&gated, &send_lib);
    // 4) v5.8.10: 自曝自动化用语 (自动回复/机器人客服/AI客服…) — 客户可见文案的最后一道闸
    let clean = sanitize_self_reveal(&clean0);
    // 4.5) v5.9.26: 成对星号 + 半句尾孤字哈 确定性剥离 (提示词是概率约束, 这类穿帮/口头禅必须有末闸)
    // 4.6) v5.9.32 (老板 9/25 令"修"): 括号自述整行剥除 (与云端 brain.js stripMetaParen 同判据)
    let clean = strip_meta_paren(&clean);
    // 4.7) 2026-12-03: 出口去 AI 腔 (中文分号/行首客服套词) — 发送路径最后一道, 与云端同判据
    let clean = crate::reply_pipeline::strip_ai_flavor(&clean);
    let clean = strip_clause_tail_ha(&strip_md_stars(&clean));
    if clean.trim().is_empty() {
        // 全被剥空 → 绝不给客户发空白 (与"沉默比复读更糟"同一条铁律)
        return crate::ai::rot_pick(&["哈哈 是吧", "嗯嗯 是呢", "好嘞", "对的对的"]).to_string();
    }
    clean
}

/// 采样气泡背景颜色 (创始人 8/15 13:14+ 浅色主题截图确认: 自己绿底 BGR ~155,230,165 / 对方灰底 ~220,220,220;
/// 9/13 21:20 朋友机**深色主题**截图确认: 自己绿底 BGR ~141,210,53 / 对方灰底 ~48,47,47 / 背景 ~31,30,30)
/// 返回 (is_own, avgR, avgG, avgB, count)
fn sample_bubble_color(
    bgr: &[u8], w: i32, h: i32,
    center_x: i32, center_y: i32, text_w: i32, text_h: i32,
) -> (bool, f64, f64, f64, i32) {
    if center_x < 0 || center_y < 0 || center_x >= w || center_y >= h {
        return (false, 0.0, 0.0, 0.0, 0);
    }

    let (ratio, samples, avg_r, avg_g, avg_b) =
        green_pixel_stats(bgr, w, h, center_x, center_y, text_w, text_h);
    if samples < 9 {
        return (false, avg_r, avg_g, avg_b, samples);
    }
    (is_own_by_green_ratio(ratio), avg_r, avg_g, avg_b, samples)
}

/// v5.8.12 (老板 9/13 21:20 朋友机深色主题截图): **与主题无关**的"自己的绿气泡"判据。
///   单像素"是微信自己的绿" := g - max(r,b) >= 25 && g >= 110  —— 相对判据, 不看绝对亮度。
///   真像素实测 (两套主题):
///     浅色  自己 (BGR 155,230,165) 绿占比 1.00 | 对方灰 (220,220,220) 0.00
///     深色  自己 (BGR 141,210, 53) 绿占比 0.74~0.93 | 对方灰 (48,47,47) 0.00
///   ⚠ 旧版是**绝对量**判据 (G>180 && R∈[100,220] && G>R+20): 深色主题下自己的绿 R 只有 53 →
///     必然判 False ⇒ **自己发的消息全被当成对方的** → AI 拿自己的话回自己 / 拿旧问题复读。
///   ⚠ 旧版还会 "跳过 RGB 全<60" 的像素: 深色主题下气泡与背景本身就暗, 实测 11691 个采样点
///     被丢掉 11129 个 (只剩 562) → 样本被白字主导, 判据整体失效。现在不再丢弃任何像素。
fn is_own_by_green_ratio(ratio: f64) -> bool {
    // 真机两类彻底分离 (自己 ≥0.74 / 对方 =0.00), 取中点 0.50 — 给"字密的长气泡"留足余量
    ratio >= 0.50
}

/// 气泡区域内 (文字 bbox 外扩 6px, 步长 2) 的绿色像素占比 + 平均 RGB。
/// 返回 (ratio, samples, avg_r, avg_g, avg_b); samples < 9 = 区域太小或越界, 结论不可信。
fn green_pixel_stats(
    bgr: &[u8], w: i32, h: i32,
    center_x: i32, center_y: i32, text_w: i32, text_h: i32,
) -> (f64, i32, f64, f64, f64) {
    // 尺寸/坐标不合法一律当"不可信"返回, 绝不索引 —— release 是 panic=abort, 越界索引=软件直接消失
    if w <= 0 || h <= 0 || center_x < 0 || center_y < 0 || center_x >= w || center_y >= h {
        return (0.0, 0, 0.0, 0.0, 0.0);
    }
    if (bgr.len() as i64) < (w as i64) * (h as i64) * 3 {
        return (0.0, 0, 0.0, 0.0, 0.0);
    }
    let pad = 6;
    let x1 = (center_x - text_w / 2 - pad).max(0);
    let x2 = (center_x + text_w / 2 + pad).min(w - 1);
    let y1 = (center_y - text_h / 2 - pad).max(0);
    let y2 = (center_y + text_h / 2 + pad).min(h - 1);

    if x2 <= x1 || y2 <= y1 {
        return (0.0, 0, 0.0, 0.0, 0.0);
    }

    let mut sum_r = 0i64;
    let mut sum_g = 0i64;
    let mut sum_b = 0i64;
    let mut samples = 0i32;
    let mut green = 0i32;
    // 步长 2 像素: 减少计算量, 样本量仍足够 (50x50 区域 625 像素)
    let step = 2i32;
    let mut y = y1;
    while y <= y2 {
        let mut x = x1;
        while x <= x2 {
            let idx = (y * w + x) as usize * 3;
            let b = bgr[idx] as i64; // BGR order
            let g = bgr[idx + 1] as i64;
            let r = bgr[idx + 2] as i64;
            samples += 1;
            sum_r += r;
            sum_g += g;
            sum_b += b;
            // 与主题无关的"绿色"判据: 绿通道显著压过红蓝, 且自身够亮
            if g - r.max(b) >= 25 && g >= 110 {
                green += 1;
            }
            x += step;
        }
        y += step;
    }
    if samples == 0 {
        return (0.0, 0, 0.0, 0.0, 0.0);
    }
    let n = samples as f64;
    (green as f64 / n, samples, sum_r as f64 / n, sum_g as f64 / n, sum_b as f64 / n)
}

/// v5.8.12 (老板 9/13 P0 "AI 分不清对方的消息还是自己的消息"): **位置判据**。
///   微信里自己发的气泡一律**右对齐**、对方一律**左对齐** —— 这跟主题/配色/微信版本毫无关系,
///   而颜色判据 (绿底) 依赖气泡底色, 换主题/换微信版本/OCR bbox 偏一点就会失效
///   (老板 9/13 朋友机就是深色主题: 自己绿底 R 只有 53, 旧颜色判据全判 False)。
///   实现看"两侧留白"而不是"跨中线": 对方气泡贴聊天区左边 (头像带 ~70px), 自己气泡贴窗口右边;
///   **超长气泡两侧都贴边**时判不出 → 返回 None, 交给主题无关的颜色判据兜底。
///   真图实测 (老板朋友机 1344 宽截图): 3 条自己的气泡右边缘 1323~1329 (留白 15~21px),
///                                    2 条对方的气泡左边缘都是 85px —— 两类彻底分离。
///   返回: Some(true)=明显贴右(自己) / Some(false)=明显贴左(对方) / None=判不出
pub fn bubble_side_is_own(b: &OcrLine, w: i32, chat_left: i32) -> Option<bool> {
    let cw = (w - chat_left).max(1);
    // 块本身就在聊天区左边之外 (左侧会话列表/导航栏里的块) → 位置判据不适用, 交给颜色判据。
    //   不这么拦的话 x<chat_left 会让 left_inset 变负数, 被当成"贴左边" → 一律判对方。
    if b.x < chat_left {
        return None;
    }
    let dpi = crate::roi_detector::current_dpi_scale();
    // 头像带 = 头像 40px + 面板边距/气泡间距 ~30px (100% DPI), 随 DPI 缩放;
    // 再夹到聊天区宽的 1/4 以内 — 防止窄窗口下"两侧都算贴边"把对方判成自己
    let band = ((110.0 * dpi).round() as i32).min(cw / 4).max(24);
    // "另一侧必须够远"的门槛: 相对 (聊天区 25%) 与绝对 (头像带) 取大 — 小窗口下也成立
    let far = ((cw as f64 * 0.25) as i32).max(band);
    let left_inset = b.x - chat_left; // 距聊天区左边
    let right_inset = w - (b.x + b.w); // 距窗口右边
    if left_inset < band && right_inset > far {
        return Some(false); // 贴左 = 对方
    }
    if right_inset < band && left_inset > far {
        return Some(true); // 贴右 = 自己
    }
    None
}

/// v5.8.12: 一条气泡的归属判定结果 (带证据 — 关键分支要能一行日志钉死)
pub struct BubbleOwn {
    pub is_own: bool,
    /// true = 由**位置**判出 (主题无关, 可信度最高)
    pub by_position: bool,
    /// 绿像素占比 (位置判不出时才参与决策)
    pub green_ratio: f64,
    pub samples: i32,
}

/// v5.8.12: 综合判定某一条气泡是不是"我们自己发的"(唯一入口, 全仓库共用)。
///   顺序: ①位置明确 → 位置说了算 (浅色/深色主题一致, 主判据)
///         ②位置判不出 (超长气泡) → 用主题无关的绿色占比
pub fn judge_bubble_own(b: &OcrLine, bgr: &[u8], w: i32, h: i32, chat_left: i32) -> BubbleOwn {
    let (ratio, samples, _, _, _) =
        green_pixel_stats(bgr, w, h, b.x + b.w / 2, b.y + b.h / 2, b.w, b.h);
    let color_own = samples >= 9 && is_own_by_green_ratio(ratio);
    match bubble_side_is_own(b, w, chat_left) {
        Some(side) => BubbleOwn { is_own: side, by_position: true, green_ratio: ratio, samples },
        None => BubbleOwn { is_own: color_own, by_position: false, green_ratio: ratio, samples },
    }
}

/// v5.8.12: 综合判定某一条气泡是不是"我们自己发的"。
pub fn bubble_is_own(b: &OcrLine, bgr: &[u8], w: i32, h: i32, chat_left: i32) -> bool {
    judge_bubble_own(b, bgr, w, h, chat_left).is_own
}

/// v5.8.12: 只看单条块的调用点 (语音转写链) 用这个 —— 内部取 chat_left, 统一走同一套判据。
///   旧版这些点各自直接调 sample_bubble_color 用绝对量颜色判据 → 深色主题下整条语音链失明。
pub fn block_is_own(b: &OcrLine, bgr: &[u8], w: i32, h: i32) -> bool {
    let chat_left = crate::roi_detector::chat_list_left_cur(); // v5.9.41: 动态左边界
    bubble_is_own(b, bgr, w, h, chat_left)
}

/// v5.8.12 (P0 根治): 画面**最下面那一条**聊天消息是不是我们自己发的?
///   true = 我们已经回过话了 → 没有新的客户消息要回 → 本轮应当跳过。
///   为什么这条是根治: 我方气泡一发出来画面就变了, 帧哈希闸(单飞闸)必然失效 → 本轮重跑,
///   于是 peer_latest 还是那条旧问题 → LLM 又把同一句答一遍 (客户看到"复读机")。
///   它也覆盖"最下面是旧问题、我们的答复在它下面"的布局 (那时最下面那条正是我方气泡)。
pub fn newest_bubble_is_own(
    blocks: &[OcrLine], bgr: &[u8], w: i32, h: i32, chat_left: i32, roi_bottom: i32,
    peer_image_top: Option<i32>,
) -> bool {
    // MERGE-20261130 阶段2d: nav 文字区下界按本轮归属线取 (个微 70 / 企微 60)。
    let nav_top = crate::roi_detector::nav_bar_text_bottom_cur();
    let mut bottom: Option<&OcrLine> = None;
    for b in blocks.iter() {
        if is_timestamp_text(&b.text) || b.text.trim().is_empty() {
            continue;
        }
        let cx = b.x + b.w / 2;
        let cy = b.y + b.h / 2;
        if cx < chat_left || cy < nav_top || cy >= roi_bottom {
            continue;
        }
        if bottom.map_or(true, |p| b.y > p.y) {
            bottom = Some(b);
        }
    }
    match bottom {
        Some(b) => {
            // v5.9.26 (老板 9/22 实测 "图片第一时间没识别, 反而是跳过了"): 图片气泡不在 OCR 文字块里
            //   (气泡内文字已被剔除) → 只看文字会把"最下面是我们自己的旧回复"判成自己发的,
            //   而画面上真正的最后一条是**对方刚发的图片** → 整轮跳过, 图片永远没人回。
            //   判据: 对方图片气泡顶端落在最后一条文字中线之下 = 图片比所有文字都新 → 最新一条是对方图片。
            if let Some(iy) = peer_image_top {
                if iy >= b.y + b.h / 2 {
                    crate::runtime_log::warn(&format!(
                        "[watcher] 最新一条归属判定: 对方图片气泡(y={}) 在最后一条文字(y={}, '{}') 之下 → 最新是客户图片, 不跳过",
                        iy, b.y, b.text.trim()
                    ));
                    return false;
                }
            }
            let v = judge_bubble_own(b, bgr, w, h, chat_left);
            // 关键分支一律 WARN (release 下 info 是 no-op): 判错就是"该回不回"或"复读"两类 P0
            if v.is_own {
                crate::runtime_log::warn(&format!(
                    "[watcher] 最新一条归属判定: 自己 by_position={} green_ratio={:.3} n={} text='{}'",
                    v.by_position, v.green_ratio, v.samples, b.text.trim()
                ));
            }
            // 闸门从严: 位置明确, 或颜色非常确定 (真机两类 0.74+ / 0.00, 取 0.50 中点) ——
            //   ⚠ 误判成"自己"= 客户消息没人回, 所以颜色证据不足时不跳过本轮 (宁可多答一次)
            v.is_own && (v.by_position || v.green_ratio >= 0.50)
        }
        None => false,
    }
}

/// A5(老板 9/2 01:25 反馈"图片未识别/答非所问"): 识别微信系统时间戳文本
///   格式: "01:24" / "昨天 12:34" / "星期二 09:15" / "2026年9月2日 01:24"
///   判定: trim 后含 ':' 且所有非空格字符都是 数字/冒号/时间汉字
///   防误杀: 客户消息 "1:30 开会" 含"开会" → 不是全 allowlist → 不误判
///   根因: OCR 只读出时间戳 → chat_area_has_text=true → 跳过 5.5 vision
///         → peer_latest="01:24" 喂 LLM → 答非所问 (runtime.log 01:24:16/22)
pub fn is_timestamp_text(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || !t.contains(':') {
        return false;
    }
    t.chars()
        .filter(|c| !c.is_whitespace())
        .all(|c| c.is_ascii_digit() || c == ':' || matches!(c,
            '昨' | '天' | '今' | '星' | '期' | '一' | '二' | '三' | '四' | '五' | '六' | '日' | '年' | '月'))
}

/// 提取"对方最新一条" (对标 alpha9 ExtractPeerLatestLine L381-447)
/// 颜色判断 v3.1: 绿色=自己排除, 灰色=对方保留, 时间戳 Y 孤立排除, 合并同一消息多行
pub fn extract_peer_latest_line(blocks: &[OcrLine], bgr: &[u8], w: i32, h: i32, roi_bottom: i32) -> String {
    if blocks.is_empty() {
        return String::new();
    }

    // 1) 过滤: 排除自己 (绿色气泡), 保留对方 (灰色)
    //    老板 8/27 16:18+ P0: 排除左侧聊天列表区 (x < CHAT_LIST_WIDTH=311)
    //    之前左侧栏 "折叠置顶聊天" / 按钮图标 (灰底) 被误判为对方气泡 → 乱码混入
    //    v5.4.1 老板 8/27 21:00+ P0: 排除 input box 区 (cy >= roi_bottom=702)
    //    之前 extract_peer_latest_line 没过滤 y → OCR 把 input box 的"发送"按钮识别成消息
    //    runtime.log 实测 peer_latest='①曰发送曰~φ' 完全乱码 (input box 内容渗入)
    //    v5.4.2 老板 8/27 22:33+ R9: 排除 nav bar 文字区 (cy < roi.top+NAV_BAR_TEXT_HEIGHT)
    //    三图实测 nav bar 文字延伸到 y=70, ROI.top=32 但 OCR 拿到 nav_blocks 里 '先生' y=41
    //    extract_peer_latest_line 不再误把 nav bar '张先生' 当聊天消息
    // v5.9.11 (老板 9/18 拍板 "连续多条逐条回复"): 过滤抽到 collect_peer_blocks —
    //   "最下面一条" 与 "屏上全部对方消息" 必须用同一套判据, 否则两边会各自漂移。
    let peer_sorted: Vec<usize> = collect_peer_blocks(blocks, bgr, w, h, roi_bottom)
        .into_iter()
        .rev() // 升序 → 降序: Y 越大越靠下 = 越新
        .map(|(i, _)| i)
        .collect();

    if peer_sorted.is_empty() {
        return String::new();
    }
    // 3) 排除时间戳: 时间戳 Y 跟前一个块差 > 25 = 孤立
    let mut top1 = peer_sorted[0];
    if peer_sorted.len() >= 2 {
        let top1_y = blocks[top1].y;
        let top2_y = blocks[peer_sorted[1]].y;
        // v5.9.9 (老板 9/18 实测 "AI 没看到语音内容" 第二层根因):
        //   旧条件只看"孤立"就降级 → 语音转写文字 (在时长角标下方 ~43px, 差值必然 >25)
        //   被误判成时间戳、降级成上面的时长角标 ')4"' → 占位文案 → AI 回"没听清"
        //   (08:26/08:27/08:29 三轮 runtime.log 铁证)。
        //   修: 只有 top1 **本身就长得像时间戳** (纯数字/日期/星期) 才降级 —
        //   真内容 (转写文字/客户消息) 永远不因"离上一块远"被丢弃。
        if (top1_y - top2_y).abs() > 25 && is_timestamp_like(&blocks[top1].text) {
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
    let out = sb.trim().to_string();
    // v5.6.1 (老板 9/6 晚 张女士会话实测): 未转写语音的气泡 OCR 只剩时长标记 (5" / 9" / 误读 "刃2\"")。
    //   直接喂 LLM 会被硬解成 "价格5块"/"9号链接" — 表现就是"回复上一句而不是最新一句"。
    //   识别特征: ≤5 字符 + 结尾引号状字符 + 含数字 (客户真实消息几乎不可能长这样)。
    //   替换为语义占位, LLM 自然回应 "语音没听清, 您打字说一下" 而不是瞎猜。
    if is_voice_duration_marker(&out) {
        crate::runtime_log::warn(&format!(
            "[watcher] 步骤5: peer_latest='{}' 是语音时长标记 (转文字未生效), 用占位文案替代", out
        ));
        return VOICE_UNCONVERTED_PLACEHOLDER.to_string();
    }
    out
}

/// v5.9.11 (老板 9/18 拍板 "连续多条 → 逐条回复"): 屏上**一条**对方消息
#[derive(Debug, Clone, PartialEq)]
pub struct PeerMsg {
    /// 文本内容; 未转写的语音 = VOICE_UNCONVERTED_PLACEHOLDER; 图片消息 = "[图片消息]"
    pub text: String,
    /// 气泡锚 y (时长角标 / 首行文字所在) — 定向转写与账本身份匹配都用它定位
    pub y: i32,
    /// true = 语音气泡且画面上还没转写文字 (text 是占位文案)
    pub is_voice: bool,
    /// v5.9.15: true = 图片/表情包气泡 (text 是 "[图片消息]", 防重指纹 = 尺寸)
    pub is_image: bool,
}

/// 对方消息块过滤 (extract_peer_latest_line 与 extract_peer_messages 共用, 防两处判据漂移):
///   排除自己气泡 (绿) / 系统时间戳 (A5 老板 9/2) / 左侧会话栏 (x < CHAT_LIST_WIDTH) /
///   顶部 chrome + nav bar (y < NAV_BAR_TEXT_BOTTOM) / 输入框区 (y >= roi_bottom)。
///   返回 (块下标, 块 y), 按 y **升序** (老 → 新)。
fn collect_peer_blocks(blocks: &[OcrLine], bgr: &[u8], w: i32, h: i32, roi_bottom: i32) -> Vec<(usize, i32)> {
    let chat_left = crate::roi_detector::chat_list_left_cur(); // v5.9.41: 动态左边界
    // MERGE-20261130 阶段2d: nav 高度/文字下界按线取 (个微 32/70, 企微 64/60) ——
    //   企微轮若沿用个微 32, y∈[32,64) 的企微标题栏会被当成聊天区 → peer 误判。
    let nav_text_top = crate::roi_detector::nav_bar_height_cur();
    let nav_text_bot = crate::roi_detector::nav_bar_text_bottom_cur();
    let mut out: Vec<(usize, i32)> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if is_timestamp_text(&b.text) {
            continue;
        }
        let cx = b.x + b.w / 2;
        let cy = b.y + b.h / 2;
        if cx < chat_left || cy < nav_text_top || cy < nav_text_bot || cy >= roi_bottom {
            continue;
        }
        // v5.8.12: 位置 + 颜色综合判定 (位置明确时位置说了算; 跨中线才看颜色)
        if bubble_is_own(b, bgr, w, h, chat_left) {
            continue;
        }
        out.push((i, b.y));
    }
    out.sort_by_key(|(_, y)| *y);
    out
}

/// v5.9.11 (逐条回复的地基): 屏上**全部**对方消息, 从老到新 — 与"最下面一条"同一套
///   过滤 / 多行合并 / 时长标记→占位 规则, 只是不再只返回最后一条。
///   为什么需要: 旧链路永远只看得到最下面一条, 客户连发好几条 (老板实报: 语音连发
///   "只处理了第一条, 后面的没有处理") 时上面那些永远进不了任何判断。
/// v5.9.15 (老板 9/20 凌晨"发了图片给 AI, AI 没识别图片内容, 回复牛头不对马嘴"):
///   根因 = 对方发**截图类图片**, OCR 把**图片气泡内部的文字**读了出来 ("这图22:58是
///   电脑版微信界面…"的碎片), 这些块被当"对方文字消息"喂 LLM → 回复对着图片里的字
///   牛头不对马嘴, 看图链 (5.5) 因 peer_latest 非空永不触发。修:
///   ① image_bubble (detect_peer_image_bubble 的结果) 矩形内的块**整组剔除** —
///     图片里的字是画面内容不是消息;
///   ② 被剔组的位置产出一条 is_image 消息 (text="[图片消息]"), 选靶选中后走 PNG
///     直传主 LLM (A11-A 看图直答已有链路) — AI 真正"看图"回复。
///   防重指纹 = 气泡尺寸 (同图重截同尺寸; 不同图撞同尺寸概率低, 误判已回 >> 反复重发)。
pub fn extract_peer_messages(
    blocks: &[OcrLine],
    bgr: &[u8],
    w: i32,
    h: i32,
    roi_bottom: i32,
    voice_icon_ys: &[i32],
    image_bubble: Option<&crate::image_detect::ImageBubbleRoi>,
) -> Vec<PeerMsg> {
    let mut peers = collect_peer_blocks(blocks, bgr, w, h, roi_bottom); // y 升序
    // ① 图片气泡内文字块剔除 (块中心落在气泡矩形内 = 图片画面内容)
    let inside_bubble = |i: usize| -> bool {
        match image_bubble {
            None => false,
            Some(b) => {
                let (bx, by, bw, bh) = b.rect;
                let cxb = blocks[i].x + blocks[i].w / 2;
                let cyb = blocks[i].y + blocks[i].h / 2;
                cxb >= bx && cxb < bx + bw && cyb >= by && cyb < by + bh
            }
        }
    };
    let bubble_touched = peers.iter().any(|(i, _)| inside_bubble(*i));
    if bubble_touched {
        peers.retain(|(i, _)| !inside_bubble(*i));
    }
    let mut groups: Vec<PeerMsg> = Vec::new();
    let mut end = peers.len();
    while end > 0 {
        let idx = end - 1; // 未处理区里最下面一块 = 本条消息的锚
        let anchor_text = blocks[peers[idx].0].text.clone();
        // 孤立时间戳 (纯数字/日期形态 且 与上一条隔开 >25px) 不是消息 → 丢掉继续看上面
        if idx >= 1
            && is_timestamp_like(&anchor_text)
            && (blocks[peers[idx].0].y - blocks[peers[idx - 1].0].y).abs() > 25
        {
            end -= 1;
            continue;
        }
        let anchor_y = blocks[peers[idx].0].y;
        let mut parts: Vec<String> = vec![anchor_text.clone()];
        let mut start = idx; // 本组在 peers 里的起始下标
        while start > 0 {
            let k = start - 1;
            let (bi, by) = peers[k];
            if blocks[bi].text == anchor_text {
                start = k; // 同文本重复块并入本组 (与老逻辑一致: 消费掉, 不重复拼接)
                continue;
            }
            if (by - anchor_y).abs() < 25 {
                parts.push(blocks[bi].text.clone());
                start = k;
            } else {
                break;
            }
        }
        parts.reverse(); // 自下而上收集 → 反转为读序 (先出现的行在前), 折行消息喂 LLM 才是人读的顺序
        let raw = parts.concat().trim().to_string();
        if !raw.is_empty() {
            // v5.9.13 (老板 9/19 晚"对面发语音还是回文字"): is_voice 双判据 —
            //   旧判据只认 OCR 读出的时长角标 (`3"` 形态), 小字角标 OCR 丢个引号
            //   这条语音就被当成文字消息 → in_voice=false → 回文字 (对面真机复现)。
            //   新增图形判据: 步骤4.5 声波图标 (模板匹配, 不依赖 OCR 文本) 命中 y 与
            //   本组锚 y 同高 (±45px = 一个气泡高度) → 也是语音。文本角标仍是主判据
            //   (图标扫描只返回最新一条的 y, 历史语音仍靠角标), 两者互补。
            let is_voice = is_voice_duration_marker(&raw)
                || voice_icon_ys.iter().any(|&vy| (anchor_y - vy).abs() < 45);
            groups.push(PeerMsg {
                text: if is_voice { VOICE_UNCONVERTED_PLACEHOLDER.to_string() } else { raw },
                y: anchor_y,
                is_voice,
                is_image: false,
            });
        }
        end = start;
    }
    // ② 图片消息按 y 插入; 统一按 y 排序保证 老 → 新 (原 reverse 语义等价, 且兼容图片插入)
    if let Some(b) = image_bubble {
        if bubble_touched {
            groups.push(PeerMsg {
                text: "[图片消息]".to_string(),
                y: b.rect.1,
                is_voice: false,
                is_image: true,
            });
        }
    }
    groups.sort_by_key(|m| m.y);
    groups
}

/// v5.9.11: 一条对方消息在"防复读账本"里的身份。
///   文本消息 = 原文; 语音 = 气泡旁读到的转写文本 (读不到 = None, 无从判断)。
///   为什么语音不能用时长角标当身份: 两条不同的语音角标可能都是 "4\"" (撞车), 而
///   remember_answered_inbound 记的本来就是喂 LLM 的那段文字 (转写)。
pub fn peer_msg_identity(blocks: &[OcrLine], bgr: &[u8], w: i32, h: i32, m: &PeerMsg) -> Option<String> {
    if !m.is_voice {
        return Some(m.text.clone());
    }
    find_transcription_near_voice(blocks, bgr, w, h, m.y)
}

/// 逐条回复的扫描上限: 自下而上最多看 6 条 / 纵向跨度最多 520px。
///   连发场景 2~5 条就够; 上限只是兜底, 防某些异常画面把扫描拖到历史消息区。
pub const PEER_SCAN_MAX: usize = 6;
pub const PEER_SCAN_MAX_GAP: i32 = 520;

/// v5.9.11: 一轮触发内最多额外补几轮 (连发队列排干预算)。
///   触发是"按消息响铃"事件驱动的, 客户连发时不一定每条都响铃 (微信窗口在前台时不响) ——
///   光靠下一轮触发会把剩下的消息晾着, 所以回复完还有未回消息就在本轮内继续补。
///   4 轮 + 原有 max_rounds 已能覆盖"一次连发 5~6 条"的极端。
pub const PEER_DRAIN_MAX: usize = 4;

/// v5.9.11: 上一轮"成功回复之后"画面里是否仍有未回消息 (轮次循环据此决定要不要继续补)。
///   每轮开头清零、回复记账处写入 —— 只有"确实回了一条且还有剩"才会被置 true。
pub static PENDING_AFTER_REPLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// ── v5.9.29 (王某 9/24 事故): 输入通道活性降级状态机 ──
// 根因: ctf_profile_registered (注册表) 只证明"曾经授权过", 不证明输入法此刻
//   装载在微信进程里 — TIP 只在登录时装载, 且 Windows 首次装载提示可能被用户
//   "不小心关闭"。这种状态下注册表在、管道死, 每条回复都撞 9/12 红线漏发,
//   客户观感 = "软件不回消息" (王某机实拍: 关掉弹窗后一句都发不出)。
// 策略 (老板 9/24 拍板"全部修复", 覆盖 9/12 老口径): 首轮仍守红线漏一条 (防瞬时
//   误判), 连续 2 轮硬失败 → 降级粘贴保"100%必回", 后续轮直接旁路 (不再让
//   客户白等 ~10s 死通道重试), 每 5 轮回探管道, 活了自动回 TSF 并清零计数。
static CHANNEL_HARD_FAILS: AtomicU32 = AtomicU32::new(0);
pub(crate) const CHANNEL_DEGRADE_AFTER: u32 = 2;
pub(crate) const CHANNEL_REPROBE_EVERY: u32 = 5;

/// 纯决策 (可单测): 给定连续硬失败数 + 本轮回探结果 → 本轮走哪条通道。
///   "tsf"=正常试 TSF; "paste"=已降级, 直接粘贴; "recover"=回探活了, 清零回 TSF
pub(crate) fn channel_bypass_decision(fails: u32, probe_alive: bool) -> &'static str {
    if fails < CHANNEL_DEGRADE_AFTER {
        return "tsf";
    }
    if fails % CHANNEL_REPROBE_EVERY == 0 && probe_alive {
        return "recover";
    }
    "paste"
}

/// 带副作用包装: 返回 true = 本轮直接走粘贴旁路。含"每 5 轮回探"的清零写回。
fn channel_bypass_paste(wechat_pid: u32) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let f = CHANNEL_HARD_FAILS.load(Relaxed);
    let probe = f >= CHANNEL_DEGRADE_AFTER
        && f % CHANNEL_REPROBE_EVERY == 0
        && crate::tsf_client::wechat_pipe_alive(wechat_pid);
    match channel_bypass_decision(f, probe) {
        "recover" => {
            CHANNEL_HARD_FAILS.store(0, Relaxed);
            crate::runtime_log::warn("[send] 输入通道回探: 管道已活 → 恢复 TSF 拟人通道");
            false
        }
        "paste" => true,
        _ => false,
    }
}

/// TSF/流式注入成功 = 拟人通道实锤可用 → 降级计数归零 (只在从 >0 掉下来时留一行日志)
fn note_channel_ok() {
    use std::sync::atomic::Ordering::Relaxed;
    if CHANNEL_HARD_FAILS.swap(0, Relaxed) > 0 {
        crate::runtime_log::warn("[send] 输入通道恢复正常 (TSF/流式走通) → 降级计数清零");
    }
}

pub fn pending_after_reply() -> bool {
    PENDING_AFTER_REPLY.load(std::sync::atomic::Ordering::SeqCst)
}

/// v5.9.11 (老板 9/18 拍板: 连续多条 → 逐条回复) 选靶纯函数。
///   msgs: 老 → 新; states[i] = 账本对第 i 条的判定; ledger_nonempty = 本次运行是否已回过至少一条。
///   返回: 本轮该回的下标 (最老的"确实还没回过"的那条); None = 没有证据表明有更早的未回消息。
///
///   安全边界 (为什么不是"扫全部扫到底" —— 老板铁律 防复读):
///     · `!ledger_nonempty` → 直接 None (重启首轮账本空, 无从判断 → 从严, 走上层"最下面一条"老路)
///     · 遇 Some(true) (账本说回过) → 停: 上面全是我们处理过的历史, 再往上就是翻旧账
///     · 短文本/占位 (None 且非语音) → 跳过不判, 但**不**当边界 (它上面的可能仍是新消息)
///     · 语音未转写 (None 且 is_voice) → 当候选 (调用方负责定向转写补内容)
pub fn pick_unanswered_target(msgs: &[PeerMsg], states: &[Option<bool>], ledger_nonempty: bool) -> Option<usize> {
    if msgs.is_empty() || states.len() != msgs.len() || !ledger_nonempty {
        return None;
    }
    let bottom_y = msgs[msgs.len() - 1].y;
    let mut best: Option<usize> = None;
    for (n, i) in (0..msgs.len()).rev().enumerate() {
        if n >= PEER_SCAN_MAX || (bottom_y - msgs[i].y).abs() > PEER_SCAN_MAX_GAP {
            break;
        }
        match states[i] {
            Some(true) => break,           // 回过 → 边界
            Some(false) => best = Some(i), // 明确没回过 → 候选 (继续往上找更老的)
            None if msgs[i].is_voice => best = Some(i), // 语音没转写: 补转写后再回
            None => {}                     // 短句/占位: 无从判断, 跳过不判 (也不当边界)
        }
    }
    best
}

/// v5.6.1: 纯语音时长标记判定 — 微信语音气泡的时长角标 (如 5"), 含 OCR 误读形态
/// v5.7.9 (老板 9/12 02:15 实测铁证): OCR 把 "7"" 误读成 '刃で"' (で 不是数字) →
///   旧判定要求含数字 → 漏判 → 乱码直接喂 LLM → AI 回 "这字看着像乱码哈"。
///   修: ≤5 字 + 结尾引号状字符 即判标记 (真实消息几乎不可能 ≤5 字还以引号收尾)。
fn is_voice_duration_marker(t: &str) -> bool {
    let t = t.trim();
    let n = t.chars().count();
    if n == 0 || n > 5 {
        return false;
    }
    matches!(t.chars().last(), Some('"' | '”' | '″' | '˝' | '\'' | '’'))
}

/// v5.9.5 (老板 9/17 晚 "语音稍长就读不到转写"根因配套): 从时长角标里抠出秒数。
///   `5"` → 5, `12"` → 12, OCR 误读壳 (`刃3"` / `”12"`) 也照抠数字 (角标里的引号可能是撇号/双引号)。
///   解析不到数字 → 0 (调用方只拿它做"帧间角标是否变长"的比较, 0 只会保守地不触发延长)。
///   9/21 事故补: 非 is_voice_duration_marker 的块一律 0 — 旧实现对着**任意文本**抽数字,
///   张女士会话把聊天时间戳 "12:42" 抠成 1242 秒 → 转写等待预算被顶到 24s 上限,
///   每条语音白等半分钟 (runtime.log 12:42:29/12:43:15 铁证 "角标=1242s")。
fn parse_duration_secs(t: &str) -> u32 {
    if !is_voice_duration_marker(t) {
        return 0;
    }
    let mut digits = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        }
    }
    digits.parse::<u32>().unwrap_or(0)
}

/// v5.7.9: 占位文案常量 — extract_peer_latest_line 对时长标记返回此串;
/// 步骤5 的转写兜底必须能认出它 (9/12 02:08 实测: 兜底拿占位串当"正常提取结果"放行 = 修一失效根因)
pub const VOICE_UNCONVERTED_PLACEHOLDER: &str = "[客户发了一条语音消息, 语音转文字没成功, 你没听清内容]";

/// v5.7.8 (老板 9/11 夜 "语音都转出文字了, 但 AI 说没看到" 拍板修一):
///   展开态语音的已记录转写匹配 — vy±110px 窗口内找 voice_done 记录过的转写文本块,
///   以最长命中块为锚, 只拼与锚同段的折行 (y 差 <25), 自上而下拼接。
///   判定窗口与 transcription_expanded (v5.6.1) 完全一致; 找不到返回 None。
/// v5.7.9: 阈值 ≥6→≥4 (5 字转写 "看到了吗?" 曾被漏); 加 own 颜色过滤
///   (自己的绿色气泡块永不参与匹配 — 防记录污染后被自己气泡误命中)。
/// 9/21: 窗口 56→110 (下方) — 56 漏掉渲染在 ~57-61px 的转写 → 防折叠闸失效 →
///   再右键一次 = 菜单第一项已是"收起文字" → 折叠 (张女士 12:42 轮铁证);
///   配套"盲取最下面一组"改"锚同段" — 窗口放宽后独立更晚消息不再被误当转写 (merges 测试锁)。
fn find_expanded_transcription(
    blocks: &[OcrLine], bgr: &[u8], w: i32, h: i32, vy: i32, already_done: &[String],
) -> Option<String> {
    let mut hits: Vec<(i32, String)> = Vec::new();
    for b in blocks {
        let bt = b.text.trim();
        // 9/21 事故: 56px 下界太窄 — 张女士 12:42 轮转写渲染在图标下方 ~57-61px,
        //   防折叠闸漏判 → 主链再右键一次 = 菜单第一项已是"收起文字" → 折叠 (老板实拍)。
        //   下方窗口放宽到 110 (与 find_transcription_near_voice 同窗): 气泡高度本就 ~60-70px,
        //   老转写都在 vy 上方 (上界不动); 误命中风险由 own 颜色 + 文本内容匹配兜住。
        if bt.chars().count() < 4 || b.y < vy - 12 || b.y > vy + 110 {
            continue;
        }
        // v5.8.12: 旧版这里直接用绝对量颜色判据 → 深色主题下自己气泡被判成对方 (判据失效)
        if block_is_own(b, bgr, w, h) {
            continue;
        }
        if already_done.iter().any(|p| {
            let pt = p.trim();
            pt.chars().count() >= 4 && (pt.contains(bt) || bt.contains(pt))
        }) {
            hits.push((b.y, bt.to_string()));
        }
    }
    if hits.is_empty() {
        return None;
    }
    hits.sort_by_key(|(y, _)| *y);
    // 9/21 语义修正: 窗口放宽到 vy+110 后, 下面可能进来**独立**的更晚文字消息
    //   (旧"盲取最下面一组"会选中它, 转写反被丢掉 — merges 测试实抓)。
    //   改成取**最上面一组**为转写: 转写折行紧贴图标 (窗口里最靠上的命中段),
    //   独立更晚的消息必然在它下方且与折行 y 差 >25 断开; 长度不可靠
    //   ("更下面的独立文字消息"10 字 = 折行首段 10 字, max_by_key 平手时取后者)。
    let first_y = hits[0].0;
    let group: Vec<String> = hits
        .iter()
        .filter(|(y, _)| (*y - first_y).abs() < 25)
        .map(|(_, t)| t.clone())
        .collect();
    if group.is_empty() {
        return None;
    }
    Some(group.concat())
}

/// v5.8.0 (老板 9/12 "每条语音都转出文字了, 但 AI 说没看到" 根治):
///   直接从**当前帧**读出语音气泡的转写文字 —— 不看 voice_done 记忆、不依赖右键转文字流程。
///   背景: 老板实测每条语音都已转成文字挂在屏上, 但机器人 ①可能压根没找到语音图标
///   (扫描区/渲染时序) ②右键转文字后的重 OCR 只拿到时长角标抖动 (')3"'→'”3"')
///   被当成"新文字"假成功 → peer_latest 变占位文案 → AI 回"语音没转出来"。
///   只要画面上真有转写文字, 本函数就能把它取出来喂 AI。
///   取法: vy(声波图标 y) 邻域、peer 侧(左半)、非我方绿气泡、非时长角标、非纯时间戳;
///   以最长的块为锚 (转写必然比时长/时间戳长), 合并其折行 (y 差 <25, 与 extract 同语义)。
fn find_transcription_near_voice(
    blocks: &[OcrLine], bgr: &[u8], w: i32, h: i32, vy: i32,
) -> Option<String> {
    let cand: Vec<&OcrLine> = blocks
        .iter()
        .filter(|b| {
            let t = b.text.trim();
            if t.chars().count() < 2 || b.y < vy - 8 || b.y > vy + 110 {
                return false;
            }
            if b.x + b.w / 2 >= w / 2 {
                return false; // 只看对方(左)侧
            }
            if is_voice_duration_marker(t) || is_timestamp_like(t) {
                return false;
            }
            // v5.8.12: 统一走"位置 + 主题无关颜色"综合判据 (旧版绝对量颜色判据在深色主题下失效)
            !block_is_own(b, bgr, w, h)
        })
        .collect();
    if cand.is_empty() {
        return None;
    }
    let anchor = cand.iter().max_by_key(|b| b.text.trim().chars().count())?;
    let mut group: Vec<&OcrLine> = cand
        .iter()
        .copied()
        .filter(|b| (b.y - anchor.y).abs() < 25)
        .collect();
    group.sort_by_key(|b| b.y);
    let out: String = group
        .iter()
        .map(|b| b.text.trim())
        .collect::<Vec<_>>()
        .concat();
    let out = out.trim().to_string();
    if out.chars().count() < 2 {
        None
    } else {
        Some(out)
    }
}

/// v5.8.0: 语音气泡的锚 y — 优先用扫描到的声波图标 y; 图标没找到时退回"时长标记块"的 y
///   (步骤5 判为时长标记 = 该块就是本气泡的时长角标, 位置等价于气泡位置)
///   这样即使声波图标没扫到, 也仍能从画面上直读转写 (9/12 事故里那轮就没留下任何图标日志)
fn voice_anchor_y(blocks: &[OcrLine], w: i32, icon_y: Option<i32>) -> Option<i32> {
    icon_y.or_else(|| {
        blocks
            .iter()
            .filter(|b| is_voice_duration_marker(b.text.trim()) && b.x + b.w / 2 < w / 2)
            .map(|b| b.y)
            .max()
    })
}

/// v5.8.0: 纯时间戳/日期块 — 不是客户内容 (如 "09:04" / "昨天" / "星期四")
fn is_timestamp_like(t: &str) -> bool {
    let t = t.trim();
    if t.is_empty() {
        return true;
    }
    if t.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '-' || c == '/' || c == ' ') {
        return true;
    }
    matches!(t, "昨天" | "今天" | "前天" | "上午" | "下午" | "晚上")
        || t.starts_with("星期")
        || (t.starts_with('周') && t.chars().count() <= 3)
}

/// v5.8.1: 归一化客户消息文本 (去空白 + 去标点) — 去重比对用 (v5.8.3 起仅供单测/复用)
/// v5.9.23 (9/22 老板实测"一句话回复两遍"): 必须剥掉 "[配图]" 占位 —
///   记账侧 remember 的是 peer_latest (文字+图片混合时步骤5.6 拼了 "\n[配图]", 真机 LLM
///   入参铁证 "在吗？吃饭了吗？\n[配图]"), 查询侧身份是纯转写/纯 OCR 文本, 永远不带占位 →
///   旧键 "在吗吃饭了吗[配图]" ≠ "在吗吃饭了吗", 且短句 <10 字连模糊兜底都不启用 →
///   账本恒判"没回过" → 逐条回复循环把同一条反复回 (真机连回 5 轮, 补轮预算 4 才刹住;
///   第4/5轮回声闸换说法两次失败按铁律放行原回复 = 老板看到的"同一句回两遍")。
///   两侧都走本函数归一化 → 统一剥占位即键一致; "[图片消息]" 不剥 (它是图片身份本体)。
#[allow(dead_code)]
fn normalize_inbound(t: &str) -> String {
    t.replace("[配图]", "")
        .chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '，' | '。' | '？' | '！' | ',' | '.' | '?' | '!' | '、' | '~' | '：' | ':' | '；' | ';'
                )
        })
        .collect()
}

/// v5.8.1: 这条客户消息在 window 内是否已经回复过 (纯函数, 可单测; v5.8.3 起生产链路改用画面哈希判定,
///   本函数保留给单测/后续复用)
#[allow(dead_code)]
///   太短 (<2 字) 不判 — "在" / "好" 这类容易被不同轮次正常重复使用
fn inbound_already_answered(
    prev: &[(String, std::time::Instant)],
    text: &str,
    now: std::time::Instant,
    window: std::time::Duration,
) -> bool {
    let n = normalize_inbound(text);
    if n.chars().count() < 2 {
        return false;
    }
    prev.iter()
        .any(|(t, w)| now.saturating_duration_since(*w) < window && *t == n)
}

/// v5.9.7 (老板 9/17 反馈 "AI 经常回复上一个问题, 而不是最新的一条信息"): 查询
///   "这条对方消息在我们这本账里回过没有"。
///
/// 三态返回 (调用方必须按语义分支, 别把 None 当 false):
///   None        = **无从判断** → 调用方从严 (保持旧行为)。触发条件: 账本为空 (本次运行还没成功回过本会话,
///                 例如刚重启) / 文本 <2 字 ("在"/"好" 这类跨轮复用的短句不该判重) /
///                 空串 / 语音占位或时长标记 (它们的"身份"不等于气泡文本)
///   Some(true)  = 账本命中了同样文本 → 这条已经回过了
///   Some(false) = 账本非空但没有这条 → 这条是**新到的、还没回过**
///
/// 不加时间窗: 账本每窗口只留最近 12 条且仅存在于本次运行; 语义是"同一窗口内最近回过这句",
///   加窗反而会把"刚回过"判成"没回过" → 复读。
fn answered_inbound_state(hwnd: HWND, text: &str) -> Option<bool> {
    let t = text.trim();
    if t.is_empty() || t == VOICE_UNCONVERTED_PLACEHOLDER || is_voice_duration_marker(t) {
        return None;
    }
    let n = normalize_inbound(t);
    if n.chars().count() < 2 {
        return None;
    }
    let m = WATCHER.answered_inbound.lock().unwrap_or_else(|e| e.into_inner());
    let e = m.get(&(hwnd.0 as i64))?;
    if e.texts.is_empty() {
        return None;
    }
    // v5.9.14: 精确命中之外补**保守模糊** — OCR 静态画面两轮间也可能局部抖字
    //   (9/19 22:58 实锤同一句'说明语音识别…'两次读出不同字符, 精确匹配失守 →
    //   已回消息被当新消息反复接话, 且把语音靶挤掉)。只对 ≥10 字的长文本启用,
    //   阈值 0.55 从严 (宁可放过去重判, 不可误杀漏回 — 100% 必回优先)。
    Some(e.texts.iter().any(|(s, _)| {
        *s == n || inbound_text_drift(s, &n)
    }))
}

/// v5.9.14: 两条归一化文本是否"大概率同一条" (OCR 抖动判据, 纯函数可单测)。
///   字符多重集重合率 (按较短方计) ≥ 0.55, 且双方 ≥10 字。
fn inbound_text_drift(a: &str, b: &str) -> bool {
    let (ca, cb): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if ca.len() < 10 || cb.len() < 10 {
        return false;
    }
    if (ca.len() as f64 / cb.len() as f64).max(cb.len() as f64 / ca.len() as f64) > 1.5 {
        return false; // 长度差过大 = 更可能是两条不同消息
    }
    let (mut ma, mut mb) = (std::collections::HashMap::new(), std::collections::HashMap::new());
    for c in &ca { *ma.entry(c).or_insert(0usize) += 1; }
    for c in &cb { *mb.entry(c).or_insert(0usize) += 1; }
    let common: usize = ma.iter().map(|(c, n)| (*n).min(*mb.get(c).unwrap_or(&0))).sum();
    let shorter = ca.len().min(cb.len());
    shorter > 0 && (common as f64 / shorter as f64) >= 0.55
}

/// v5.9.11: 本次运行在**这个会话**里回过没有 —— 逐条回复的选靶前置闸。
///   两道从严:
///     ① 账本为空 (刚启动/本会话还没成功回过任何一条) → 所有消息判定都是 None,
///        这时"往上找更老的未回消息"等于翻旧账 (重启后把历史消息全回一遍);
///     ② 账本非空但**最后回的是别的会话** (机器人在扫多个未读、刚切到这个会话) →
///        这一屏消息对我们全是"没回过", 会一口气把旧消息连回好几条。
///        (老链路只回最下面一条, 影响面小; 逐条回复把面放大了, 必须按会话卡死。)
fn ledger_nonempty(hwnd: HWND, chat_title: &str) -> bool {
    WATCHER
        .answered_inbound
        .lock()
        .unwrap()
        .get(&(hwnd.0 as i64))
        .map(|e| {
            !e.texts.is_empty()
                && e.last_chat
                    .as_deref()
                    .map(|c| c == chat_title)
                    .unwrap_or(false)
        })
        .unwrap_or(false)
}

/// v5.9.11 (逐条回复): 定向转写"指定那一条"语音。
///   老链路只会转最下面那条 (声波图标从下往上扫、命中即停), 要回更早那条就必须把
///   扫描带上界卡到它的 y —— 做法: 把 find_voice_icon_color 的 chat 区域压成
///   目标气泡附近的小块 (函数内部取该区域的"下半区"从下往上扫, 于是命中即目标)。
///   之后与老链路同款: 右键转文字 → 阶梯自适应等新文字 → 读 vy 邻域转写。
///   返回 (转写文本, 新截图, 新 blocks); 任何一步不成立 → None (调用方退回老路, 绝不赌)。
///   注意: 只读尺寸/坐标, 点击走 convert_voice_to_text (带 ForegroundScope 前台闸)。
#[allow(clippy::too_many_arguments)]
fn transcribe_voice_at(
    hwnd: HWND,
    cap: &crate::capture::WindowCapture,
    blocks: &[OcrLine],
    w: i32,
    h: i32,
    roi: &crate::roi_detector::RoiInfo,
    roi_w: i32,
    ocr_top: i32,
    title_band_h: i32,
    split_y: i32,
    target_y: i32,
) -> Option<(String, crate::capture::WindowCapture, Vec<OcrLine>)> {
    // 12-02 复核审计 (双保险): 企微语音默认显示文字, 定向右键转换只服务个人微信。
    if crate::target::round_target() != crate::target::Target::Weixin {
        return None;
    }
    // 模板取法与步骤4.5 完全一致 (含按窗口 DPI 缩放 —— 不缩放时 125%/150% 机器上直接匹配不上)
    let tmpl_raw = image::open(crate::screenshot::data_path("templates/wechat_voice_icon.png")).ok()?.to_rgb8();
    let vs = crate::roi_detector::current_dpi_scale() as f32;
    let tmpl = if (vs - 1.0).abs() < 0.01 {
        tmpl_raw
    } else {
        let nw = ((tmpl_raw.width() as f32) * vs).round().max(4.0) as u32;
        let nh = ((tmpl_raw.height() as f32) * vs).round().max(4.0) as u32;
        image::imageops::resize(&tmpl_raw, nw, nh, image::imageops::FilterType::CatmullRom)
    };
    // 扫描带: 目标 y 上方 120px ~ 下方 40px (下方留一点余量容忍气泡抖动;
    //   再往下就可能是更新的语音气泡 → 命中 y 与目标差太大时会被下面的校验否掉)
    let band_top = (target_y - 120).max(roi.top);
    let band_bottom = (target_y + 40).min(roi.bottom);
    if band_bottom - band_top < 60 {
        crate::runtime_log::warn(&format!(
            "[watcher] 定向转写: 扫描带太窄 (y {}..{}) → 放弃", band_top, band_bottom
        ));
        return None;
    }
    let scan_area = crate::image_detect::ChatArea {
        left: roi.left,
        right: roi.right,
        // find_voice_icon_color 内部取 [top,bottom] 的下半区扫描 → 反推 top 使其下半区≈[band_top+?..band_bottom]
        top: (band_top * 2 - band_bottom).max(0),
        bottom: band_bottom,
    };
    let (vx, vy) = crate::pipeline::find_voice_icon_color(&tmpl, &cap.bgr, w as u32, h as u32, scan_area)?;
    if (vy - target_y).abs() > 45 {
        crate::runtime_log::warn(&format!(
            "[watcher] 定向转写: 命中的图标 y={} 偏离目标 y={} 超 45px → 放弃 (宁可漏转也不转错条)",
            vy, target_y
        ));
        return None;
    }
    let mut rect = windows::Win32::Foundation::RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
    let screen_x = rect.left + vx;
    let screen_y = rect.top + vy;
    crate::runtime_log::warn(&format!(
        "[watcher] 逐条回复: 定向转写第 y={} 条语音 (图标窗口 ({},{}) → 屏幕 ({},{}))",
        target_y, vx, vy, screen_x, screen_y
    ));
    // 9/21 折叠事故第二道闸 (张女士 12:43 两轮铁证): peer_msg_identity 读不到转写时,
    //   在右键**之前**再查一次 voice_done 已记录转写 — 上轮刚转过/刚折叠的语音, 转写文本
    //   可能仍以 OCR 抖动形态挂在 vy±110 内 (identity 的窗口/颜色判据比这里严)。
    //   命中 → 直接采用, 绝不右键: 已转文字的气泡再右键, 菜单第一项是"收起文字" = 折叠。
    {
        let done: Vec<String> = WATCHER.voice_done.lock().unwrap_or_else(|e| e.into_inner())
            .get(&(hwnd.0 as i64)).cloned().unwrap_or_default();
        if !done.is_empty() {
            if let Some(tr) = find_transcription_near_voice(blocks, &cap.bgr, w, h, target_y)
                .filter(|tr| done.iter().any(|p| {
                    let pn = p.trim();
                    let tn = tr.trim();
                    pn.chars().count() >= 4 && tn.chars().count() >= 4
                        && (pn.contains(tn) || tn.contains(pn))
                }))
            {
                crate::runtime_log::warn(&format!(
                    "[watcher] 定向转写: y={} 的转写已在 voice_done 且展开态命中 '{}' → 直接采用, 不右键 (防折叠)",
                    target_y, tr
                ));
                // 交回新截图/新块没意义 (没点击, 画面没变), 直接构造结果
                return Some((tr, cap.clone(), blocks.to_vec()));
            }
        }
    }
    if let Err(e) = crate::input::convert_voice_to_text(hwnd, screen_x, screen_y) {
        crate::runtime_log::warn(&format!("[watcher] 定向转写: convert_voice_to_text 失败: {}", e));
        return None;
    }
    // 阶梯自适应等待 (与主链路同款预算: 语音越长转写越久)
    let base_dur = blocks.iter().map(|b| parse_duration_secs(&b.text)).max().unwrap_or(0) as u64;
    let budget_ms: u64 = if base_dur > 0 { (6000 + base_dur * 600).min(24_000) } else { 6_000 };
    const STEP_MS: u64 = 3000;
    let steps = (budget_ms / STEP_MS).max(2);
    let old_texts: std::collections::HashSet<String> = blocks.iter().map(|b| b.text.clone()).collect();
    let mut last: Option<(crate::capture::WindowCapture, Vec<OcrLine>)> = None;
    let mut got = false;
    for _ in 0..steps {
        std::thread::sleep(std::time::Duration::from_millis(STEP_MS));
        let Ok(c) = crate::capture::capture_window(hwnd) else { continue };
        let Ok(roi_bgr) = build_roi_bgr(
            &c.bgr, c.width, c.height, w as u32, h as u32,
            roi.left, roi_w, ocr_top, title_band_h, split_y, roi.bottom,
        ) else { continue };
        let Ok(mut nb) = crate::ocr::ocr_run(&roi_bgr, roi_w, ocr_h_of(title_band_h, split_y, roi.bottom)) else { continue };
        // v5.7.9 教训: 转换路径必须把坐标还原回窗口系, 否则颜色/位置判据全错位
        for b in nb.iter_mut() {
            b.x += roi.left;
            b.y = if b.y < title_band_h { b.y + ocr_top } else { b.y - title_band_h + split_y };
        }
        let hit = nb.iter().any(|b| {
            let t = b.text.trim();
            t.chars().count() >= 2
                && !old_texts.contains(t)
                && !is_voice_duration_marker(t)
                && !is_timestamp_like(t)
                && b.y >= target_y - 16
                && b.y <= target_y + 110
                && !block_is_own(b, &c.bgr, w, h)
        });
        last = Some((c, nb));
        if hit {
            got = true;
            break;
        }
    }
    if !got {
        crate::runtime_log::warn(&format!(
            "[watcher] 定向转写: {}ms 预算内没等到新文字 (y={}) → 放弃", budget_ms, target_y
        ));
        return None;
    }
    let (nc, nb) = last?;
    let tr = find_transcription_near_voice(&nb, &nc.bgr, w, h, target_y)?;
    crate::runtime_log::warn(&format!("[watcher] 逐条回复: 第 y={} 条语音定向转写 = '{}'", target_y, tr));
    Some((tr, nc, nb))
}

/// ROI 拼接图高度 (build_roi_bgr 内部同一算式; 抽出来给定向转写复用)
fn ocr_h_of(title_band_h: i32, split_y: i32, roi_bottom: i32) -> i32 {
    title_band_h + (roi_bottom - split_y)
}

/// v5.8.1: 记一条已回复的客户消息 + 更新最近发送时刻 + 记下这是哪个会话回的 (每窗口最多 12 条)
///   v5.9.11: 加 chat_title — 逐条回复的选靶闸要按会话卡 (见 ledger_nonempty 注释②)
fn remember_answered_inbound(hwnd: HWND, chat_title: &str, text: &str) {
    let n = normalize_inbound(text);
    let now = std::time::Instant::now();
    let mut m = WATCHER.answered_inbound.lock().unwrap_or_else(|e| e.into_inner());
    let e = m.entry(hwnd.0 as i64).or_default();
    e.last_send = Some(now);
    e.last_chat = Some(chat_title.to_string());
    if n.chars().count() >= 2 {
        e.texts.push((n, now));
        if e.texts.len() > 12 {
            let rm = e.texts.len() - 12;
            e.texts.drain(0..rm);
        }
    }
}

/// v5.8.0: 记一条转写进 voice_done (按窗口, 最多 5 条) — 后续轮据此判"已展开态", 跳过右键防折叠
fn remember_transcription(hwnd: HWND, text: &str) {
    let t = text.trim().to_string();
    if t.chars().count() < 2 {
        return;
    }
    let mut done = WATCHER.voice_done.lock().unwrap_or_else(|e| e.into_inner());
    let e = done.entry(hwnd.0 as i64).or_default();
    if !e.contains(&t) {
        e.push(t);
        if e.len() > 5 {
            let rm = e.len() - 5;
            e.drain(0..rm);
        }
    }
}

/// 主流程: 处理一次触发 (对标 .NET ClientWatcher.OnNewMessage L226-300)
/// v5.2.3 (老板 8/25 14:07+ 拍 A): 多轮循环 + SwitchToUnreadChat (双击绿圆+row1) + row1 hash 退出
/// 老板 8/25 13:55+ 反馈: "没有走完整链路-没有双击绿圆，没有点击row1" → 补齐
///
/// 流程 (对标 .NET):
///   for round in 1..=max_rounds (1 轮=立即回复, 2 轮=事件触发, 老板 8/18 23:42+ 拍板):
///     激活微信 → switch_to_unread (双击绿圆 → 角标检查 → 点 row1)
///     → 截图 → OCR → (空 → vision 兜底) → 提取对方消息 → 防抖 → pipeline → 发送
///     → row1 hash 跟历史比对 (一样 = 双击循环回起点 = 全部未读处理完 → 退出)
///
/// v5.30 (老板 8/31 23:06+ 拍 A): handle_new_message 加 max_rounds 参数
///   老板反馈"我点击了一次立即回复, 为什么回了两句话" → runtime.log 实锤:
///   旧 const MAX_ROUNDS=2 写死, 不论 run_now 还是 fire 都跑 2 轮
///   run_now 场景下第二轮 OCR 把 LLM 自己刚回的"您好"误判为 peer_latest → 又 send 一次
///   修复: run_now → max_rounds=1 (只处理当前窗口 1 次), fire → max_rounds=2 (保持多未读扫)
///
/// v5.8.4 (老板 9/12 "锁的问题一并解决"): 去掉 pipeline 入参。
///   整条回复链里只有步骤7 用到 pipeline, 旧写法却让调用方从轮次开始就把 PIPELINE 锁攥到结束
///   (含截图/OCR/AI/发送 + 键鼠空闲闸最长 3 分钟) → 任何要读流水线状态的人都被整轮挡住。
///   现在锁下沉到步骤7 现场, 持锁范围 = 这一次决策。
pub fn handle_new_message(max_rounds: usize) -> Result<(String, String), String> {
    crate::runtime_log::info("[watcher] handle_new_message START");
    // v5.3 统计埋点: fire 触发
    crate::stats::record_fire();
    let mut trigger_count = WATCHER.trigger_count.lock().unwrap_or_else(|e| e.into_inner());
    *trigger_count += 1;
    crate::runtime_log::info(&format!("[watcher] trigger_count={}", *trigger_count));
    drop(trigger_count);

    // 1) 找主窗口 (缓存失效才重找, 对标 alpha9 L229-238)
    //    MERGE-20261130 阶段2d: 本轮归属 target (process_once_for 已在 PROCESS_LOCK 内钉好),
    //    hwnd 缓存按线分双槽, 复验/找窗/报错文案全 per-target。单目标轮 (target=Weixin)
    //    行为与旧代码逐像素一致 (个微槽 = 旧全局槽, find/复验等价)。
    let target = crate::target::round_target();
    let app_word = match target {
        crate::target::Target::Weixin => "微信",
        crate::target::Target::WeCom => "企业微信",
    };
    let hwnd = {
        let cached = match target {
            crate::target::Target::Weixin =>
                WATCHER.wechat_hwnd.lock().unwrap_or_else(|e| e.into_inner()),
            crate::target::Target::WeCom =>
                WATCHER.wecom_hwnd.lock().unwrap_or_else(|e| e.into_inner()),
        };
        if let Some(h) = *cached {
            let hwnd = HWND(h as *mut _);
            // v5.9.58: 缓存命中也必须复验进程+标题。用户机实锤教训: 只验 IsWindow 挡不住
            //   Windows 句柄复用 —— 微信退出后同值 HWND 被企微窗口拿到, 缓存就把企微当微信
            //   用了一整天 (此 bug 与"进程闸拦不住的企微形态"叠加, 任何一堵墙都别省)。
            if unsafe { IsWindow(hwnd) }.as_bool() && cached_hwnd_still_target(hwnd, target) {
                crate::runtime_log::debug(&format!("[watcher] 用缓存 hwnd=0x{:X}", h as usize));
                Some(hwnd)
            } else {
                crate::runtime_log::warn(&format!(
                    "[watcher] 缓存 hwnd 已失效或不再是{}窗口, 重新找", app_word
                ));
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
            let found = find_target_main_window(target).ok_or_else(|| {
                crate::runtime_log::err(&format!("[watcher] 找不到{}主窗口 (没开?)", app_word));
                format!("找不到{}主窗口", app_word)
            })?;
            crate::runtime_log::info(&format!("[watcher] 找到主窗口 hwnd=0x{:X}", found.0 as usize));
            let mut slot = match target {
                crate::target::Target::Weixin =>
                    WATCHER.wechat_hwnd.lock().unwrap_or_else(|e| e.into_inner()),
                crate::target::Target::WeCom =>
                    WATCHER.wecom_hwnd.lock().unwrap_or_else(|e| e.into_inner()),
            };
            *slot = Some(found.0 as i64);
            found
        }
    };

    // ===== 多轮循环 (对标 .NET OnNewMessage L256-270, MaxRounds=2) =====
    // v5.30 (老板 8/31 23:06+ 拍 A): max_rounds 由调用方传入, 不再硬编码 2
    //   run_now 传 1 (立即回复只处理当前窗口 1 次)
    //   fire 传 2 (事件触发扫多个未读)
    let mut row1_hashes: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut final_result: Result<(String, String), String> = Err("未处理任何轮次".to_string());

    // v5.9.11 (老板 9/18 拍板 "连续多条 → 逐条回复"): 轮数上限放宽到 max_rounds + PEER_DRAIN_MAX,
    //   但**额外轮次只在"上一轮确实回了一条、且回完画面里还有未回消息"时才走** ——
    //   连发队列在一轮触发内排干 (触发是按消息响铃的, 客户连发时不一定每条都响)。
    //   其余情形完全维持原判据 (max_rounds 上限 + A11-B 已回复即停, 防同一条消息双回复)。
    let mut round: usize = 0;
    let mut drain_budget: usize = PEER_DRAIN_MAX;
    loop {
        let can_continue = if round < max_rounds {
            true
        } else {
            drain_budget > 0 && pending_after_reply()
        };
        if !can_continue {
            break;
        }
        round += 1;
        crate::runtime_log::info(&format!("[watcher] === 循环第 {}/{} 轮 ===", round, max_rounds));

        // v5.9.7 (老板 9/17 停止按钮无作用): 监控已停 (且本轮不是手动「立即回复」) → 不再开新一轮。
        //   队列里可能还压着停止前的触发, 这条把它们全部作废 —— 省掉无用的读屏/点击/LLM, 也保证
        //   "点了停止, 鼠标就真的不再动微信"。
        if !crate::core_trigger::is_running()
            && !crate::main_loop::manual_round_active()
            && !crate::main_loop::proactive_round_active()
        {
            crate::runtime_log::warn("[watcher] 停止闸: 用户已停止运行 → 中止后续轮次 (不再读屏/点击微信)");
            break;
        }

        // P2-13 (12-04 盘查修复): capture 轮中复验 —— hwnd 是轮首解析的, 第 2+ 轮开跑前
        //   老板可能已把该线微信**关掉/退出** (Windows 句柄复用: 同值 HWND 落给别的窗口,
        //   只验 IsWindow 挡不住, v5.9.58 实锤)。补进程+标题双闸复验: 不符 → 中止后续轮次
        //   (已回的第 1 轮不受影响; 绝不拿僵尸句柄继续点击/截图)。
        if round > 1 {
            let alive = unsafe { IsWindow(hwnd) }.as_bool() && cached_hwnd_still_target(hwnd, target);
            if !alive {
                crate::runtime_log::warn(&format!(
                    "[watcher] 循环中止: 第 {} 轮开跑前复验发现{}窗口已失效/易主 (句柄复用防线)",
                    round, app_word
                ));
                break;
            }
        }

        // 每轮: 激活 → 切未读 → 处理当前 chat
        //   (标记先清零: 只有本轮"真回了且画面还有剩"才会被重新置 true → 决定要不要补下一轮)
        PENDING_AFTER_REPLY.store(false, std::sync::atomic::Ordering::SeqCst);
        let round_result = process_one_round(hwnd);

        // 记录结果 (最后一轮的结果作为最终返回)
        let replied = round_result.is_ok();
        match &round_result {
            Ok((chat, reply)) => {
                crate::runtime_log::info(&format!("[watcher] 第 {} 轮 OK: {} → {}", round, chat, reply));
            }
            Err(e) => {
                crate::runtime_log::warn(&format!("[watcher] 第 {} 轮结束: {}", round, e));
            }
        }
        // P2-13 (12-04): 仅剩常驻黑名单角标 → 直接终止整个处理 (不再跑第 2 轮重复抢前台;
        //   错误串保留给 final_result, main_loop 按普通"本轮未回复"落 trace)
        let all_blacklisted = matches!(&round_result, Err(e) if e.contains("仅剩常驻角标"));
        final_result = round_result;
        if all_blacklisted {
            crate::runtime_log::info("[watcher] 循环中止: 企微仅剩常驻黑名单角标 (AllBlacklisted)");
            break;
        }

        // A11-B(老板 9/2 17:15 拍板): 修双回复 — 第 1 轮已成功回复就不再跑第 2 轮
        //   17:01 日志实锤: fire 触发 max_rounds=2, 第 1 轮回复后客户图被回复气泡顶上去
        //   (rect y=376→320), 第 2 轮 OCR 把同一张图当新消息又回一次 (同一张图两条回复)
        //   "每条必回"铁令不变: 第 2 轮只在第 1 轮未回复 (Err) 时才跑 (保留多未读捞漏设计)
        if replied {
            // v5.9.11 逐条回复: 回完还有未回消息 → 用预算继续补下一轮 (而不是等下一次触发)
            if drain_budget > 0 && pending_after_reply() {
                drain_budget -= 1;
                crate::runtime_log::warn(&format!(
                    "[watcher] 逐条回复: 第 {} 轮已回复, 画面里还有未回消息 → 继续补第 {} 轮 (补轮预算剩 {})",
                    round,
                    round + 1,
                    drain_budget
                ));
                continue;
            }
            crate::runtime_log::info(&format!(
                "[watcher] A11-B: 第 {} 轮已回复, 终止循环 (防同一条消息双回复)", round
            ));
            break;
        }

        // row1 hash 退出检查 (对标 .NET IsRow1Repeated, 老板 8/17 17:42+ 拍板: 跟全部历史比对)
        if round < max_rounds {
            // v5.4.4 (老板 8/29 16:42 反馈): 用户在两轮之间把微信最小化 = 表达"别打扰"
            // 旧版 capture_window 会 旧强制还原常量 强行弹回 → 违反用户意愿 (16:37:39 日志实锤)
            if unsafe { IsIconic(hwnd) }.as_bool() {
                crate::runtime_log::info("[watcher] 循环中止: 微信已被用户最小化, 不再弹回 (尊重用户意愿)");
                break;
            }
            if let Ok(cap) = crate::capture::capture_window(hwnd) {
                if let Some(h) = crate::unread_jumper::row1_hash_for(&cap, target) {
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
    crate::reply_pipeline::stage_mark(0); // A45 看门狗埋点: 本轮结束 → 空闲
    final_result
}

/// v5.9.3 (老板 9/17 拍板): 剥离"已知的不念"机器协议标记, 返回可上语音的净文本。
///   旧闸 (9/16) 一刀切: 气泡含任何半角方括号 → 整条降级文字。生产机 9/17 实测
///   6 轮回复全被拦 ("好的[微笑]" 这类带官方表情的短句根本发不出语音)。
/// 剥离对象 (全部是协议常量, 白名单外零猜测):
///   - [SEND_FILE:...] / [SEND_IMAGE:...]   素材行标记 (丢到闭合 ']' 或行尾)
///   - [表情...]                             历史标记格式
///   - [图片消息...] / [客户发...] / [语音...] / [已被...]  占位类
///   - [微笑][呲牙] 等**白名单内**官方表情名 (data/emoji_whitelist.json)
///   未知方括号一律**保留** → 调用方见 '[' 仍降级文字 (绝不把机器协议念给客户)。
fn strip_voice_markers(bubble: &str) -> String {
    strip_voice_markers_with(bubble, &crate::emoji_codes::load_whitelist())
}

/// v5.9.14: 语音专用净化 — 剥 emoji unicode + 方/圆括号补充段 (纯函数, 可单测)。
///   与 strip_voice_markers 的分工: 那个管"协议/白名单表情"的语义剥离, 这个管
///   "任何念出口会怪的图形符号与括号段"的兜底清洗。文字链不受影响 (表情照常发)。
pub(crate) fn strip_for_speech(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut paren_depth = 0i32; // 圆括号段整段剥 (中英文括号都认)
    for c in s.chars() {
        if is_emoji_char(c) {
            continue;
        }
        match c {
            '(' | '（' => { paren_depth += 1; continue; }
            ')' | '）' => { paren_depth = (paren_depth - 1).max(0); continue; }
            _ => {}
        }
        if paren_depth > 0 {
            continue; // 括号段内 = 不念
        }
        out.push(c);
    }
    // 折叠净化留下的多余空白
    let mut lines: Vec<&str> = out.lines().map(|l| l.trim_end()).collect();
    lines.retain(|l| !l.trim().is_empty());
    lines.join("\n").trim().to_string()
}

/// CJK/常见区段的 emoji 与符号判定 (覆盖聊天里 LLM 会吐的全部形态, 误伤面:
///   箭头/星号/勾叉这类图形符号 — 念出来也是"箭头""对勾", 剥掉正确)
fn is_emoji_char(c: char) -> bool {
    matches!(c,
        '\u{1F000}'..='\u{1FAFF}'   // 麻将牌..补充符号与象形 (含 1F1E6-1F1FF 旗帜/1F6xx 表情)
        | '\u{2600}'..='\u{27BF}'   // 杂项符号 + 钉板 (☀❤✓✗)
        | '\u{2B00}'..='\u{2BFF}'   // 箭头/星 (⭐)
        | '\u{2190}'..='\u{21FF}'   // 箭头 (→)
        | '\u{FE00}'..='\u{FE0F}'   // 变体选择符 (emoji 展示形态)
        | '\u{200D}'                // ZWJ 连接符 (家庭/职业组合 emoji)
        | '\u{20E3}'                // 键帽结合符
        | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}' // 〰〽㊗㊙ 装饰符号
    )
}

/// 纯函数版 (单测注入白名单, 不依赖生产 data/emoji_whitelist.json)
fn strip_voice_markers_with(bubble: &str, emoji_names: &[String]) -> String {
    // 白名单表情名 → set 化 ("[微笑]" 整对删除); 探测表为空时功能自然关闭
    let mut emoji_set = std::collections::HashSet::new();
    for n in emoji_names {
        emoji_set.insert(n.as_str());
    }
    // 协议前缀: '[prefix' 起, 丢到闭合 ']' (无 ']' 则丢到行尾)
    const PROTO_PREFIXES: [&str; 6] = [
        "SEND_FILE:", "SEND_IMAGE:", "表情", "图片消息", "客户发", "语音消息",
    ];
    let mut out = String::with_capacity(bubble.len());
    let mut rest = bubble;
    while let Some(pos) = rest.find('[') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..]; // 跳过 '['
        let inner_end = after.find(']');
        let known = if let Some(e) = inner_end {
            let inner = &after[..e];
            PROTO_PREFIXES.iter().any(|p| inner.starts_with(p)) || emoji_set.contains(inner)
        } else {
            // 无闭合 ']' 的协议行: 只认行级前缀 (整行丢到下一个换行)
            PROTO_PREFIXES.iter().any(|p| after.starts_with(p))
        };
        if known {
            if let Some(e) = inner_end {
                rest = &after[e + 1..]; // 连同 ']' 一起丢
            } else {
                // 丢整行 (协议标记独占一行是既有约定)
                rest = match after.find('\n') {
                    Some(nl) => &after[nl + 1..],
                    None => "",
                };
            }
        } else {
            out.push('['); // 未知括号原样保留, 让调用方的闸拦下它
            rest = after;
        }
    }
    out.push_str(rest);
    // 折叠剥离留下的多余空白 (协议标记多独占一行)
    let mut lines: Vec<&str> = out.lines().map(|l| l.trim_end()).collect();
    lines.retain(|l| !l.trim().is_empty());
    lines.join("\n")
}

/// v5.9.0 语音回复闸 (老板 9/16 拍板"用我的声音接待客户"): 全部条件满足才走语音。
///   任何一条不满足 → Err (走文字)。语音是加分项, **绝不因为它丢一条回复**。
///   v5.9.3: Ok(String) = 剥离已知标记后的净文本 (合成语音用它, 别把 [微笑] 念出来)。
fn voice_reply_gate(bubble: &str, in_voice: bool) -> Result<String, &'static str> {
    if !crate::limits::voice_feature_enabled() {
        return Err("非专业/畅享版");
    }
    let p = crate::voice::profile_load();
    if !p.enabled {
        return Err("语音开关未开");
    }
    if p.voice.is_empty() {
        return Err("未选择音色");
    }
    // v5.9.1 (老板 9/17 拍板): 语音回复时机 — "客户发语音时"模式下, 对方来的是文字就回文字
    if crate::voice::reply_mode_of(&p) == "voice_for_voice" && !in_voice {
        return Err("对方非语音消息 (时机=客户发语音时)");
    }
    if crate::voice_out::find_cable_output_device().is_none() {
        return Err("未检测到虚拟声卡");
    }
    // v5.9.3: 先剥已知标记再判 — 未知方括号仍是机器协议, 念出来是灾难, 降级文字
    let clean = strip_voice_markers(bubble);
    // v5.9.14 (老板 9/19 深夜实测令「语音回复绝对不能带表情文字」): 实锤语音把表情
    //   "微笑"两个字念了出来 — strip_voice_markers 只处理方括号形态, 两条漏网路:
    //     ① emoji unicode (😊): strip 不认, TTS 云端把它直接念成表情名"微笑";
    //     ② 圆括号 "(微笑)": 同理 (LLM 两种形态都会吐)。
    //   语音是念给人听的: emoji 与方/圆括号补充段一律剥净; 剥完没可念内容 → 走下面
    //   既有的"剥离后无可念内容"降级文字, 永不丢单。
    let clean = strip_for_speech(&clean);
    if clean.contains('[') || clean.contains(']') {
        return Err("含标记不适合语音");
    }
    if clean.chars().filter(|c| !c.is_whitespace()).count() < 2 {
        return Err("剥离后无可念内容");
    }
    // 30 秒上限 (voice plan §04): 超长自动降级文字 — 按净文本估 (剥离后更准)
    if crate::voice::estimate_voice_secs(&clean) > 30 {
        return Err("超30秒降级文字");
    }
    Ok(clean)
}

/// A27→α″ (老板 9/10 拍板): 单条气泡发送 **不再自动重试**。
///   旧版失败 → 重新激活 + 重试, 重试成功前若第一次其实已送达 (TSF Committed 但回执丢失类
///   场景), 客户会收到两条重复消息; 且"重试前的重新激活"会再点任务栏 = 二次抢焦点。
///   现在: 失败一次立即中止本轮, 错误串经 main_loop Err 分支 → STATUS 红条人话化展示失败原因,
///   由老板/用户决定下一步 (宁可少发, 不可重发/乱发)。
/// v5.9.0: 语音优先 —— 过闸的气泡先试语音, 失败**静默**降级文字 (降级原因进日志, 客户无感)。
/// v5.9.25: 输入框里是否还压着我们打进去、店主没按回车发出的人工审核草稿。
///   进程内标志 (重启即清)。重启后旧草稿若还在框里再来新回复 → 新草稿会拼在旧草稿后 ——
///   接受此边界 (老板 9/20 拍板不做过度防呆: 软件重启后输入框状态本就不归我们管)。
static PENDING_MANUAL_DRAFT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// v5.9.26: 图片轮"刚回过这张图"的本地账 (hwnd → (PNG 内容指纹, 时刻))。
///   为什么需要它: 图片轮放行判据 (图片气泡在所有文字之下 = 最新一条是客户图片) 落在**画面布局**上,
///   而我方回复不一定留文字气泡 —— `all_voice` 模式回的是语音, 画面里图片依旧在所有文字之下
///   → 判据反复命中 = 同一张图被反复回 (复读事故的一种)。用 PNG 指纹(内容) + 5 分钟窗口区分
///   "同一张图的重渲染/滚动" vs "客户又发了一张/隔了很久又发一遍" (后者指纹不同或超窗 → 照常回)。
static LAST_IMAGE_ANSWERED: once_cell::sync::Lazy<std::sync::Mutex<std::collections::HashMap<i64, (u64, std::time::Instant)>>> =
    once_cell::sync::Lazy::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// PNG 内容指纹 (FNV-1a 64, 与 style_variant 同族算法; 只用于"是不是同一张图")。
fn image_png_fingerprint(png: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in png {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// 这张图是不是刚回过 (指纹相同且 5 分钟窗口内)。
fn image_recently_answered(hwnd: HWND, png: &[u8]) -> bool {
    let fp = image_png_fingerprint(png);
    let m = LAST_IMAGE_ANSWERED.lock().unwrap_or_else(|e| e.into_inner());
    matches!(m.get(&(hwnd.0 as i64)), Some((f, t)) if *f == fp && t.elapsed().as_secs() < 300)
}

/// 图片轮真的发出去之后记账 (在发送链里调用, 与 remember_answered_inbound 同位置语义)。
fn remember_image_answered(hwnd: HWND, png: &[u8]) {
    let mut m = LAST_IMAGE_ANSWERED.lock().unwrap_or_else(|e| e.into_inner());
    m.insert(hwnd.0 as i64, (image_png_fingerprint(png), std::time::Instant::now()));
}

/// v5.9.25: 把草稿打进微信输入框但不回车。
/// 12-02 企微不回复根因修复: 坐标口径同步 send_reply_to_wechat 步骤2 的动态中心
///   (Weixin 右下-100 / WeCom 动态中心), 不再写死右下-100。
fn stage_manual_draft(hwnd: HWND, text: &str, clear_first: bool) -> Result<(), String> {
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.map_err(|e| format!("取微信窗口位置失败: {}", e))?;
    let win_w = rect.right - rect.left;
    let win_h = rect.bottom - rect.top;
    if win_w <= 0 || win_h <= 0 {
        return Err("微信窗口尺寸异常".to_string());
    }
    let target = crate::target::round_target();
    let list_right_opt = crate::roi_detector::current_list_boundary_opt_for(target);
    let (fdx, fdy) = target.input_focus_point(win_w, win_h, list_right_opt);
    crate::input::stage_text_in_box(hwnd, rect.left + fdx, rect.top + fdy, text, clear_first)
}

/// v5.9.1: in_voice = 本轮对方来的是否语音消息 (语音回复时机闸用)。
fn send_bubble_strict(hwnd: HWND, text: &str, chat_title: &str, in_voice: bool) -> Result<(), String> {
    match voice_reply_gate(text, in_voice) {
        Ok(clean) => match crate::voice_out::try_send_voice_reply(hwnd, &clean) {
            Ok(secs) => {
                // 1语音=3文字: 主链路已记 1, 语音发送成功补 2 (老板 9/16 拍板口径)
                crate::limits::note_llm_reply_weighted(3);
                // v5.9.14: info→warn — release 下 info 是空操作, 9/19 晚排障时
                //   "语音到底发没发"在日志里零痕迹 (盲区实锤)。
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤9 语音发送成功 ({secs:.1}s), chat='{}'",
                    chat_title
                ));
                // 12-04 跨天记忆: 发送成功后异步检查是否该沉淀情景记忆 (内部自闸, 零阻塞)
                crate::memory::maybe_run_memory_job(chat_title.to_string(), crate::target::round_target());
                return Ok(());
            }
            Err(e) => {
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤9 语音失败→降级文字 (永不丢单): {e}"
                ));
            }
        },
        Err(reason) => {
            // v5.9.13 (老板 9/19 报"对面最新版还是不能语音回复"): 高频原因原本打 debug
            //   ("防日志噪音"), 但 release 下 debug 是空操作 —— 店主侧只见"开着开关却回
            //   文字", 运维侧一行日志都没有, 排障两眼黑。全部升 warn: 一轮回复至多一行,
            //   不是刷屏源; 语音回不了的原因必须看得见 (套餐/声卡/时长标记/标记剥离)。
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤9 语音跳过 → 本轮回文字: {reason}"
            ));
        }
    }
    let sent = send_reply_to_wechat(hwnd, text);
    if sent.is_ok() {
        // 12-04 跨天记忆: 同上 (文字路)
        crate::memory::maybe_run_memory_job(chat_title.to_string(), crate::target::round_target());
    }
    sent.map_err(|e| {
        // v5.9.8 (老板 9/18 令): 事件流禁英文/禁内部话术 — 错误串带英文字母 (函数名/错误码)
        // 就用通用人话替代, 原始错误只进运行日志; 纯中文原因 (如"微信窗口已不在前台") 原样展示。
        let msg = if e.chars().any(|c| c.is_ascii_alphabetic()) {
            "发送未成功 (微信窗口暂时无法操作), 下一条消息会自动重试".to_string()
        } else {
            format!("发送未成功: {e}")
        };
        crate::runtime_log::warn(&format!("[watcher] 步骤9 send 失败, 不重试 (α″): {e}"));
        // 老板 9/10 拍板: 拦截/失败必须在前台提示原因 → 立即 publish (不等 main_loop 兜底,
        // 兜底那条没有 chat 上下文)
        publish_status(BotStage::Skipped, chat_title.to_string(), msg.clone());
        msg
    })
}

/// A27: 当前触发器 fire 总数 (事件源 + 备用触发器之和)
///   发送等待前后做差 = 等待期间到达的新触发次数 (排队观测, 全部动作有 log)
fn trigger_fires_total() -> i64 {
    let (_, f1) = crate::event_source::stats();
    let (_, f2) = crate::event_trigger::stats();
    f1 + f2
}

// ==================== v5.9.17 微信渲染挂死检测 (9/20 下午事故补救) ====================
// 事故: 微信聊天区渲染挂死 (进程活/窗体活/Responding=True 但消息流全白), AI 零读连转
//   十几轮 (13:2x~13:50 runtime.log 实证), 老板不知道微信坏了。
// 判据 (保守): 消息铃已响 (必有新消息) + 聊天区 OCR 无文字 + 图片气泡也没有 → "零读"一轮;
//   连击 ≥3 轮 → toast+前端横幅+弹窗说到脸上, 同一次异常只提醒一次; 恢复 (读到任何东西)
//   自动清零 + 发 wechat-render-ok 撤条。
use std::sync::atomic::{AtomicBool, AtomicU32};
static RENDER_ZERO_STREAK: AtomicU32 = AtomicU32::new(0);
static RENDER_NOTICE_SENT: AtomicBool = AtomicBool::new(false);

/// 阈值判定 (纯函数供单测): 连击 ≥3 轮才算疑似渲染挂死
pub(crate) fn render_stuck_suspect(streak: u32) -> bool {
    streak >= 3
}

/// 异常提醒: 系统通知 + 前端事件 (拿 APP_HANDLE 与 reply_pipeline::notify_boss_needed 同款)
fn notify_wechat_render_stuck() {
    use tauri_plugin_notification::NotificationExt;
    crate::runtime_log::err("[watcher] 聊天区连续零读 — 疑似微信渲染挂死, 已提醒用户 (同一次异常只报一次)");
    if let Some(app) = crate::APP_HANDLE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = app.notification().builder()
            .title("微客AI · 聊天区疑似显示异常")
            .body("微信聊天区连续几轮读不到任何内容 (画面疑似空白)。建议退出微信重新打开 (右下角托盘图标右键→退出); 若对方刚连发的确实是本程序认不出的类型, 可忽略本提醒。")
            .show();
        use tauri::Emitter;
        let _ = app.emit("wechat-render-stuck", ());
    }
}

/// 恢复通知: 前端据此自动撤横幅/弹窗
fn emit_render_recovered() {
    if let Some(app) = crate::APP_HANDLE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        use tauri::Emitter;
        let _ = app.emit("wechat-render-ok", ());
    }
}

/// 单轮处理: 激活 → 切未读 (双击绿圆+row1) → 截图 → OCR → (vision 兜底) → pipeline → 发送
/// 对标 .NET OnNewMessageInternalAsync (L380-610)
/// v5.8.4: 不再接 pipeline 参数 — 只有步骤7 需要它, 锁在那里现场取 (见该处注释)
fn process_one_round(hwnd: HWND) -> Result<(String, String), String> {
    // A27: 记录本轮开始时刻 (秒回禁令用: 首条气泡发出时刻 - 本轮开始 ≥ 2s)
    let round_start = std::time::Instant::now();
    // MERGE-20261130 阶段2d: 本轮归属 (process_once_for 已在 PROCESS_LOCK 内钉, 轮内不变)。
    //   切未读 / ROI 缓存 / 几何全按线取, 双端并发不串窗。
    let target = crate::target::round_target();
    // v5.9.1 (老板 9/17 拍板): 本轮对方来的是不是语音消息 — "语音回复时机"闸的判定输入
    //   置位点: 步骤4.5 声波图标命中 / 步骤5 时长角标或占位文案
    let mut in_voice = false;
    // v5.6.0 (老板 9/6 拍板): 连发消息合并窗口的触发计数基线 (步骤6.5 用)
    let fires_at_round_start = trigger_fires_total();
    // 1.5) v5.8.20 (老板 9/15 拍板"这个东西直接取消, 信息来了以后 100% 必须马上反应,
    //   可以抢鼠标, 用户都会接受的"): **轮首让路闸整体删除**。
    //   删除的是原 v5.38.5 的轮首让路闸 "hold-for-human-activity" (真人工 5s 内动过键鼠 → 整轮挂起轮询,
    //   最长 180s 后放弃本轮)。删除依据 = 老板 9/15 真机三报的同一病根:
    //   闸在**阶段1** 就把整轮按住 → "点任务栏/双击绿圆"这些可见动作一次都没发生
    //   → 老板看到的就是"来信息没反应"; 他一停手轮子才走 = 闸放行, 观感上完全是随机失灵
    //   (12:30:15 日志 "键鼠闸: 真人工活动 → 本轮让路" → 12:32 看门狗"136 秒无推进" 即此)。
    //   现在: AI 回复优先, 后台静默处理是默认路径; 前台激活已推迟到真正发送前一刻。
    //   唯一保留的人工护栏在回车那一下 (send_reply_to_wechat 步骤6) —— 绝不把老板正在打的
    //   半截话发给客户; 动作已改为"清框 → 有界等停手 → 重注入 → 回车", 不再丢整轮。
    //   (原闸函数已删: 新增用例 test_round_start_has_no_human_gate 钉死不许回来)
    // 2) 阶段一-6「延迟激活」(施工手册): 轮首**绝不抢前台**!
    //    只读预检窗口状态: 挂起/最小化/收托盘 → 中止本轮 + 强提醒, 绝不还原;
    //    窗口被别的软件挡住是允许的, 继续后台静默完成切未读/截图/OCR/规则/云端回复。
    //    统一的前台门卫激活推迟到真正打字/发送前一刻 (唯一文字发送出口 /
    //    媒体前台闸) 才调用; 跳过的轮次实现 0 次窗口激活。
    crate::runtime_log::info("[watcher] 步骤2: 只读预检 (延迟激活, 轮首不抢前台)");
    if let Err(kind) = crate::foreground::readonly_precheck(hwnd) {
        let msg = kind.message(target.display_name());
        crate::runtime_log::warn(&format!("[watcher] 步骤2: {} (本轮中止, 0 次窗口激活)", msg));
        if matches!(kind, crate::foreground::FgFail::Minimized | crate::foreground::FgFail::Hidden) {
            crate::taskbar_actuator::notify_wechat_tray_needed(false, target, &msg);
        }
        publish_status(BotStage::Skipped, "", msg);
        return Err(format!("{}窗口不可用", target.display_name()));
    }

    // 2.5) 切未读会话 (v5.2.3 老板 8/25 14:07+ 拍 A: 双击绿圆 + 角标检查 + 点 row1)
    //      v3.1.2 老板 8/28 12:25+ 拍板: switch_to_unread 内部已调 taskbar_actuator (纯鼠标点击), 这里不再重复
    //      对标 .NET SwitchToUnreadChat v10 4 步 (ClientWindowHelper L126-249)
    //      NoBadge = 已在最新消息 (继续 OCR 当前 chat); Switched = 切到未读会话
    match crate::unread_jumper::switch_to_unread_for(hwnd, target) {
        Ok(crate::unread_jumper::SwitchResult::Switched) => {
            crate::runtime_log::info("[watcher] 步骤2.5: 已切到未读会话");
        }
        Ok(crate::unread_jumper::SwitchResult::NoBadge) => {
            crate::runtime_log::info("[watcher] 步骤2.5: 角标消失, 已在最新消息, 直接处理当前 chat");
        }
        // P2-13 (12-04 盘查修复): 企微只剩常驻黑名单角标 (云告警这类) → 双击大概率把我们
        //   跳进了那个告警会话, 继续 OCR = 给机器人回话。中止本轮 (下轮视觉轮询有新差分再 fire)。
        Ok(crate::unread_jumper::SwitchResult::AllBlacklisted) => {
            crate::runtime_log::warn("[watcher] 步骤2.5: 企微仅剩常驻黑名单角标 → 本轮中止, 不 OCR 当前会话");
            return Err("仅剩常驻角标(云告警类), 本轮跳过".to_string());
        }
        Err(e) => {
            // 对标 .NET: SwitchToUnreadChat 失败不 fallback (老板 17:10+ 拍板), 但流程继续 (当前 chat 照样处理)
            crate::runtime_log::warn(&format!("[watcher] 步骤2.5 切未读失败: {} (继续处理当前 chat)", e));
        }
    }

    // 3) 截图微信窗口 (PrintWindow, 对标 alpha9 CaptureWindow)
    //    v5.22 (老板 8/31 20:19+ 拍板): cap 改成 mut, 让步骤 4.5 语音转文字后能重新 capture
    crate::runtime_log::info("[watcher] 步骤3: capture_window");
    let mut cap = crate::capture::capture_window(hwnd)?;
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
        let roi = crate::roi_cache::roi_cache_for(target).get_or_detect(&gray, hwnd.0 as i64)
            .map_err(|e| {
                crate::runtime_log::err(&format!("[roi] ROI detect 失败 (老板 8/27 02:01+ 拍板: 不要再用错 ROI fallback): {}", e));
                format!("ROI detect 失败: {}", e)
            })?;
        roi
    };
    crate::runtime_log::info(&format!("[watcher] 步骤3.5 OK: ROI top={} bottom={} left={} right={} method={}", roi.top, roi.bottom, roi.left, roi.right, roi.method));

    // 4) OCR 识别 (裁 ROI 内图, 老板 8/27 21:00+ P0 拍板: 省 45% 推理时间)
    //    整图 1006x845=850k 像素 → ROI (311..1004) x (30..702) = 693x672=465k 像素
    //    runtime.log 实测整图 OCR 2.4-2.9 秒/次, 老板反复点 run_now 时占微信 CPU → 卡死
    //    v5.4.4 (老板 8/29 11:44+ 拍板 D): OCR 裁图上移, y 从 CHAT_TITLE_Y_TOP=15 起
    //    旧 roi.top=32 裁掉标题上半截 (标题 y∈[15,60]) → rec 只见半截字 → '张女士'→'李女十'
    //    ROI 面积 +3% (602→619 行), 推理时间几乎不变; 标题 det/rec 获得完整字形全上下文
    // P8 (老板 8/30 14:50 拍板): 只识别【标题带 + 聊天区下半部分】, 跳过中间历史消息段
    //
    //   为什么必须留标题带: 标题在**顶部** (y∈[15,60]), 白名单判断完全依赖它。
    //     若整段裁掉上半部分 → chat_title 为空 → 不在白名单 → 不回复。
    //     所以只跳"中间历史消息", 顶(标题) 和 底(最新消息) 都保留。
    //   为什么能跳中间: dedup 用的是 peer_latest **字符串**比对 (TextDiffer),
    //     不依赖历史 blocks; extract_peer_latest_line 也只看最新一条。
    //
    //   面积: 619 行 → 60(标题带) + 310(下半) = 370 行, **减少约 40%**
    //   叠加 max_side_len=540 (最终 640×384 ≈ 24.6 万像素),
    //   相比旧配置 (673×619 → 768×704 ≈ 54 万像素) **像素减少约 55%**。
    crate::runtime_log::info("[watcher] 步骤4: ocr_run (标题带 + 聊天区下半部分, P8 拍板)");
    let ocr_top = crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_TOP); // 15 (v5.4.4 D)
    let roi_w = roi.right - roi.left;
    let full_h = roi.bottom - ocr_top;                    // 619
    // v5.8.9: 标题带高度同样是 100% DPI 实测值 → 按当前会话 DPI 缩放 (96 DPI 下恒为 60)
    let title_band_h: i32 = crate::roi_detector::scaled_cur(60);
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    const TITLE_BAND_H: i32 = 60; // 保留原常量供日志文案用
    let split_y = ocr_top + full_h / 2;                   // 下半部分起点 ≈ 324
    let bottom_h = roi.bottom - split_y;                  // ≈ 310
    let ocr_h = title_band_h + bottom_h;                  // ≈ 370

    let mut roi_bgr = Vec::with_capacity((roi_w * ocr_h * 3) as usize);
    // 段1: 标题带 y ∈ [ocr_top, ocr_top + TITLE_BAND_H)
    for y in ocr_top..(ocr_top + title_band_h).min(roi.bottom) {
        let row_start = ((y * w + roi.left) * 3) as usize;
        let row_end = row_start + (roi_w * 3) as usize;
        roi_bgr.extend_from_slice(&cap.bgr[row_start..row_end]);
    }
    // 段2: 聊天区下半部分 y ∈ [split_y, roi.bottom)
    for y in split_y..roi.bottom {
        let row_start = ((y * w + roi.left) * 3) as usize;
        let row_end = row_start + (roi_w * 3) as usize;
        roi_bgr.extend_from_slice(&cap.bgr[row_start..row_end]);
    }
    crate::runtime_log::info(&format!(
        "[watcher] 步骤4: ROI 裁图完成 {}x{} = {} bytes (标题带 {} 行 + 下半 {} 行, 跳过中间 {} 行, 相比全区域省 {:.0}%)",
        roi_w, ocr_h, roi_bgr.len(), title_band_h, bottom_h,
        (split_y - ocr_top - title_band_h).max(0),
        (1.0 - ocr_h as f64 / full_h as f64) * 100.0
    ));
    // 老板 8/28 07:12+ E3: 正在识别对方消息 (chat 此刻还未取到, 先空)
    publish_status(BotStage::ScreenReading, "", "正在识别对方消息...");
    // v5.8.3 (老板 9/12 "发信息了没回复" 复盘): **画面没变 = 没有新消息 → 直接跳过, 连 OCR 都不做**。
    //   9/12 14:11~14:13 铁证: 提示音触发器每 ~13s 空跑一轮, 每轮照做 3 次截图 + 3 次 OCR
    //   (画面逐字节没变), 白烧 CPU 还让人以为"卡死/没反应"。
    //   判据: 消息 ROI 像素 md5 与"上次真的回复那一刻"一致 (ROI 已排除输入框/时间戳等自变区域),
    //   600s 内有效; 一旦来了新消息 → 画面变 → 哈希变 → 照常走完整链路 (不会吞新消息)。
    let frame_hash = format!("{:x}", md5::compute(&roi_bgr));
    // v5.8.10 单飞闸: 与**任一**最近处理过的帧一致 → 这条消息已经回过了, 跳过本轮。
    //   集合里既有"发送前那一帧"也有"发送后那一帧" —— 后者才是下一轮真正看到的画面,
    //   旧实现只存前者, 所以永远匹配不上 (我们自己发的气泡把画面改了)。
    if let Some(list) = WATCHER
        .last_replied_frame
        .lock()
        .unwrap()
        .get(&(hwnd.0 as i64))
        .cloned()
    {
        if let Some((_, when)) = list
            .iter()
            .find(|(h, w)| *h == frame_hash && w.elapsed() < std::time::Duration::from_secs(600))
        {
            crate::runtime_log::warn(&format!(
                "[watcher] v5.8.10 单飞闸: 本帧与已处理过的帧逐像素一致 (同一条消息, 已回过) → 跳过本轮, 省掉本次 OCR ({}s 前)",
                when.elapsed().as_secs()
            ));
            return Err("画面未变化 (同一条消息已回过), 跳过".to_string());
        }
    }
    let mut blocks = crate::ocr::ocr_run(&roi_bgr, roi_w, ocr_h)?;
    // 把 ROI 内坐标转回窗口内坐标 (x: roi.left 起)
    // P8: y 需**分段还原** — 裁图时跳过了中间历史消息段:
    //   拼接图 y ∈ [0, TITLE_BAND_H)   → 原图 y = y + ocr_top               (标题带)
    //   拼接图 y ∈ [TITLE_BAND_H, ...) → 原图 y = y - TITLE_BAND_H + split_y (下半部分)
    for b in blocks.iter_mut() {
        b.x += roi.left;
        b.y = if b.y < title_band_h {
            b.y + ocr_top
        } else {
            b.y - title_band_h + split_y
        };
    }
    // P6 (老板 8/30 13:18 拍板 A): 无文字**不再直接 Err**, 交由步骤5.5 视觉兜底
    //
    //   旧逻辑: if blocks.is_empty() { return Err("OCR 无结果") }
    //   → 致命死锁: 图片/表情包消息本来就"聊天区无文字", blocks 必然为空,
    //     于是**在步骤4 就被中断, 永远执行不到步骤5.5 的 vision**。
    //     老板实测"发图片没识别"的真因就在这 (不是没触发, 是处理链被截断),
    //     上一轮对齐 .NET 的图片逻辑也因此一次都没跑起来。
    //   新逻辑: 只记录, 继续往下走, 让 5.5 的视觉兜底接管。
    if blocks.is_empty() {
        crate::runtime_log::info(
            "[watcher] 步骤4: OCR 无文字块 (可能图片/表情包), 交由步骤5.5 视觉兜底"
        );
    } else {
        crate::runtime_log::info(&format!("[watcher] 步骤4 OK: OCR 识别出 {} 个 block", blocks.len()));
    }
    for (i, b) in blocks.iter().take(10).enumerate() {
        crate::runtime_log::debug(&format!("[watcher]   block[{}] '{}' @({},{}) conf={:.2}", i, b.text, b.x, b.y, b.confidence));
    }

    // 4.7) v5.4.4 (老板 8/29 11:44+ 拍板 D): 删子图二次 OCR, 直接从步骤4 blocks 区域过滤
    //   旧 v5.4.3: 裁标题子图 (x∈[w*0.30,w*0.70], y∈[15,60]) 再单独 OCR 一次
    //     → det 在 382x45 小图上框选质量差 + rec 对 20px 小字 resize 模糊 → '张女士'→'李女十'
    //     (8/29 11:27 实测: 同一帧整图 OCR '张女士' conf=1.00, 子图 OCR '李女十')
    //   新 v5.4.4: 步骤4 ROI 已上移含完整标题字形 (v5.4.4 D), det/rec 全上下文质量最高
    //     → 直接 filter y∈[15,60) && x∈[w*0.30,w*0.70), 零成本且用最高质量的识别结果
    //   X/Y 裁剪思想完全保留 (v3.1.4 老板拍板 B), 只是从"裁图再OCR"改为"OCR后按区域过滤"
    let nav_top = crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_TOP);
    let nav_bot = crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_BOTTOM);
    // v5.29 (老板 8/31 22:11+ 拍板): X 范围改绝对值 (CHAT_TITLE_X_LEFT=285, x_right=w-2)
    //   之前 w*0.30/w*0.70 比例裁剪, 窗口变大后 x_left 也变大 (971→291, 1064→319),
    //   老板实测 1064 窗口 OCR 识别到 '超盒算NB-...' 在 x=291 但被 x_left=319 过滤
    //   → 标题块被错误排除, chat_title='' → pipeline 步骤 0 白名单查不到 → 显示跳过
    // v5.9.41: 标题 X 左锚 = 动态边界 + 5 (旧 CHAT_TITLE_X_LEFT=285 = 280+5 的动态化;
    //   新版微信会话列可拖动, 固定 285 在拖宽后会落进列表区读出杂讯)
    let x_left = crate::roi_detector::chat_list_left_cur() + crate::roi_detector::scaled_cur(5);
    // 12-06 老板令: 标题右边界每帧实测 (自适应窗口宽/DPI), 探不到落兜底 240
    let x_right = crate::roi_detector::chat_title_right_cur(w);
    let nav_blocks: Vec<OcrLine> =
        filter_title_blocks(&blocks, nav_top, nav_bot, x_left, x_right)
            .into_iter()
            .cloned()
            .collect();
    crate::runtime_log::info(&format!(
        "[watcher] 步骤4.7 OK: 标题区域过滤 (y∈[{},{}], x∈[{},{}]) = {} blocks (v5.4.4 纯过滤, 无二次OCR)",
        nav_top, nav_bot, x_left, x_right, nav_blocks.len()
    ));

    // 4.5) v5.4 (老板 8/25 17:45+ 拍板): 语音消息自动转文字
    //   扫 chat content 区 voice icon → 右键 + Down + Enter → 等 2s → 重 OCR (用转文字后文字)
    //   老 .NET ClientWindowHelper.ConvertVoiceToText (L734-797) 模式
    //   已有 convert_voice_to_text 函数 (input.rs L349-361) 接受屏幕坐标
    crate::runtime_log::info("[watcher] 步骤4.5: scan voice icon + convert_voice_to_text (老板 8/25 17:45+ 拍板 v5.4 + 8/26 22:42+ JKL 拍板, 8/29 23:47+ P2 拍板 A 彩色 CCOEFF_NORMED)");
    // v5.7.8 (老板 9/11 夜 拍板修一): 展开态语音命中的已记录转写 —
    //   步骤5 提取结果仍是时长标记/空时, 直接用它当 peer_latest (见 transcription_expanded 分支)
    let mut voice_transcription_override: Option<String> = None;
    // v5.8.0: 本帧语音图标 y (供步骤5 直读画面上的转写用; 图标没找到 = None)
    let mut voice_icon_y: Option<i32> = None;
    let tmpl_path = crate::screenshot::data_path("templates/wechat_voice_icon.png");
    // 12-02 复核审计: 企业微信的语音消息默认就是文字显示, 不需要(也不该)走
    //   「右键→转换文字」那一套; 语音图标点击链只保留给个人微信。
    if target == crate::target::Target::Weixin && tmpl_path.exists() {
        if let Ok(tmpl_raw) = image::open(&tmpl_path).map(|i| i.to_rgb8()) {
            // v5.8.26 (老板 9/16 "1 万台标准"): 语音图标模板按窗口 DPI 缩放。
            //   15×21 是 100% DPI 实测值; 125%/150% 机器上微信气泡图标物理尺寸等比放大,
            //   原尺寸模板匹配分数直接掉下阈值 → "找不到声波图标" → 语音转文字整条链失效。
            //   缩放系数复用 roi_detector::current_dpi_scale (步骤 3.5 已由 ROI detect 注入),
            //   同一个会话内 ROI 常量与模板缩放共用同一系数, 不会错位。
            let vs = crate::roi_detector::current_dpi_scale() as f32;
            let tmpl = if (vs - 1.0).abs() < 0.01 {
                tmpl_raw
            } else {
                let nw = ((tmpl_raw.width() as f32) * vs).round().max(4.0) as u32;
                let nh = ((tmpl_raw.height() as f32) * vs).round().max(4.0) as u32;
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤4.5: 语音图标模板按 DPI 缩放 {:.2} → {}x{}",
                    vs, nw, nh
                ));
                image::imageops::resize(&tmpl_raw, nw, nh, image::imageops::FilterType::CatmullRom)
            };
            // v5.21 (老板 8/31 19:37+ 拍板): 复用 chat ROI, 声波扫描范围缩小到左下 25%
            //   老板画斜杠区域: chat ROI 左下 1/4 (左半 × 下半)
            //   实际语音气泡都在左下 (最新消息在底部 + 对方气泡在左侧), 25% 足够覆盖
            //   pipeline.rs 内部会取 peer_x = chat.left, peer_w = (right-left)/2, peer_top = (top+bottom)/2
            let voice_scan_area = crate::image_detect::ChatArea {
                left: roi.left,
                right: roi.right,
                top: roi.top,
                bottom: roi.bottom,
            };

            // 8/30 01:20 老板实测: 发了语音没识别。日志铁证 —
            //   01:18:15 未命中 / 01:18:58 未命中 / 01:19:06 score=1.0000 命中
            //   语音在 y=580, 落在扫描区内, 前两次却没匹配上 → 不是区域问题, 是**渲染时序**:
            //   新消息刚到时气泡仍在动 (同期 OCR 连时长都只认成 '刃2"' conf=0.70),
            //   截图帧里图标不完整 → 匹配失败; 等气泡稳定后同样算法 score=1.0000。
            //   修: 首次未命中 → 等 300ms 让渲染稳定 → 重扫一次 (只重试 1 次, 避免拖慢链路)
            let mut vhit = crate::pipeline::find_voice_icon_color(
                &tmpl, &cap.bgr, w as u32, h as u32, voice_scan_area
            );
            // 9/20 老板拍板(精简不必要的 OCR / 回复快更重要): 首扫未命中时的"等 300ms 重截重扫"
            //   改为**只在画面有语音迹象时**才做 —— 证据取自本轮已算好的 OCR blocks (零额外成本):
            //     ① 对方侧最新一条是语音时长标记 (如 5" / 刃2") → 确实有语音气泡
            //     ② 对方侧一条文字都没读到 → 看不出来, 保守起见也重扫
            //   对方侧最新一条是正常文字 (绝大多数轮次) → 直接跳过:
            //   省掉 300ms 等待 + 一次全窗口截图 + 一次模板匹配 (纯文字消息每轮白付的那笔)。
            //   代价: 极端情况下 (语音气泡的时长标记没读出来、图标也还没渲染出来) 本轮可能漏转写,
            //   但转写每轮都跑, 下一次消息触发会补上; 老板拍板: 快 > 这种小概率多扫一次。
            let peer_mid_x = (roi.left + roi.right) / 2;
            let mut newest_peer: Option<&crate::ocr::OcrLine> = None;
            for b in blocks.iter() {
                if b.y <= roi.top || b.x >= peer_mid_x { continue; }
                if newest_peer.map_or(true, |cur| b.y > cur.y) { newest_peer = Some(b); }
            }
            let voice_hint = match newest_peer {
                None => true,
                Some(b) => {
                    let t = b.text.trim();
                    is_voice_duration_marker(t) || t.chars().count() <= 1
                }
            };
            if vhit.is_none() && !voice_hint {
                crate::runtime_log::info("[watcher] 步骤4.5: 首扫未命中且画面无语音迹象 (对方最新一条是文字) → 跳过重扫 (省一次截图+匹配)");
            }
            if vhit.is_none() && voice_hint {
                crate::runtime_log::info("[watcher] 步骤4.5: 首扫未命中 (画面有语音迹象), 等 300ms 让气泡渲染稳定后重试一次");
                std::thread::sleep(std::time::Duration::from_millis(300));
                match crate::capture::capture_window(hwnd) {
                    Ok(cap2) => {
                        vhit = crate::pipeline::find_voice_icon_color(
                            &tmpl, &cap2.bgr, w as u32, h as u32, voice_scan_area
                        );
                    }
                    Err(e) => crate::runtime_log::warn(&format!(
                        "[watcher] 步骤4.5: 重试截图失败: {}, 放弃", e
                    )),
                }
            }

            if let Some((vx, vy)) = vhit {
                in_voice = true; // v5.9.1: 对方发了语音消息 (声波图标命中)
                voice_icon_y = Some(vy);
                // 转屏幕坐标: 窗口坐标 + GetWindowRect.left/top
                let mut rect = windows::Win32::Foundation::RECT::default();
                let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
                let screen_x = rect.left + vx;
                let screen_y = rect.top + vy;
                // v5.8.0: info→warn — release 里 info 是 no-op, "找到/没找到语音图标"
                //   是判断"为什么 AI 没看到转写"的第一分叉, 必须留痕 (5.7.8 教训)
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤4.5: 找到 voice icon 窗口 ({},{}) → 屏幕 ({},{})",
                    vx, vy, screen_x, screen_y
                ));
                // v5.5.5 (老板 9/5 反馈 "语音转文字点两次, 第二次把文字折叠, 后面文字也不回复"):
                //   已转文字的语音气泡, 右键菜单第一项变成"收起文字" → 再点=折叠
                //   → 2 次 OCR 无新文字 → 旧逻辑整轮中止 → 语音后面的文字消息全连坐不回复。
                //   修: 按窗口记住已转换过的转写文本; 转写仍在展开态 (当前 blocks 能匹配到) → 跳过右键,
                //   直接带着当前 blocks 走步骤 5 (后面的文字消息正常被提取回复)。
                let already_done: Vec<String> = WATCHER.voice_done.lock().unwrap_or_else(|e| e.into_inner())
                    .get(&(hwnd.0 as i64)).cloned().unwrap_or_default();
                // v5.6.1 (老板 9/6 晚反馈 "有语音没有转换文字"): 旧判定全屏任意块命中已转写文本就算"已展开" —
                //   但老语音的转写一直挂在聊天记录里 (张女士会话 23:29-23:31 四轮全部误判跳过右键, runtime.log 铁证),
                //   新语音永远没被转换 → OCR 只剩时长 "5\"" 喂 LLM → 硬解成 "价格5块"/"9号链接" 回复串台。
                //   修: 只认声波图标**同一气泡**附近的块 — vy 是倒序扫描选出的最新语音图标 (pipeline.rs 从下到上命中即停),
                //   图标下方 ~110px 内只可能是本气泡的转写文字; 老转写都在 vy 上方, 一刀切断误判。
                //   9/21 事故: 原 56px 下界漏掉渲染在 ~57-61px 的转写 → 闸失效 → 再右键 = 折叠 (见 find_expanded_transcription)。
                let transcription_expanded = !already_done.is_empty() && blocks.iter().any(|b| {
                    let bt = b.text.trim();
                    // v5.7.9: ≥6→≥4 (5 字转写 "看到了吗?" 曾被漏) + own 绿色块不参与
                    if bt.chars().count() < 4
                        || b.y < vy - 12
                        || b.y > vy + 110
                    {
                        return false;
                    }
                    // v5.8.12: 统一走"位置 + 主题无关颜色"综合判据
                    //   (旧版这里直接用绝对量颜色判据 → 深色主题下自己气泡被判成对方)
                    if block_is_own(b, &cap.bgr, w, h) {
                        return false;
                    }
                    already_done.iter().any(|p| {
                        let pt = p.trim();
                        pt.chars().count() >= 4 && (pt.contains(bt) || bt.contains(pt))
                    })
                });
                if transcription_expanded {
                    crate::runtime_log::warn("[watcher] 步骤4.5: 该语音的转写已在展开态, 跳过右键 (防折叠)");
                    // v5.7.8 (老板 9/11 夜 "语音都转出文字了, 但 AI 说没看到" 拍板修一):
                    //   展开态跳过分支不再信步骤4 旧帧 — 转写可能在步骤4 截图后才渲染完成
                    //   (或首扫重试已换帧), 步骤5 从旧帧选"对方最新一条"会选中气泡时长角标
                    //   (')4"'/'刃2"') → v5.6.1 占位文案 → AI 回"语音没转出来" (9/11 夜 runtime.log 三轮铁证)。
                    //   修: 立即重新截图+OCR (与转文字成功后的重 OCR 同一套 ROI 拼接);
                    //   新帧里"最新一条"若仍是时长标记而 vy±56px 有已记录转写, 步骤5 直接改用转写。
                    match crate::capture::capture_window(hwnd).and_then(|c| {
                        // P0-1 修复: 截图 + 裁图合并成一条可失败链 — 尺寸变了走同一个 Err 降级
                        build_roi_bgr(
                            &c.bgr, c.width, c.height, w as u32, h as u32,
                            roi.left, roi_w, ocr_top, title_band_h, split_y, roi.bottom,
                        )
                        .map(|roi_bgr| (c, roi_bgr))
                    }) {
                        Ok((new_cap, new_roi_bgr)) => {
                            match crate::ocr::ocr_run(&new_roi_bgr, roi_w, ocr_h) {
                                Ok(mut new_blocks) => {
                                    for b in new_blocks.iter_mut() {
                                        b.x += roi.left;
                                        b.y = if b.y < title_band_h {
                                            b.y + ocr_top
                                        } else {
                                            b.y - title_band_h + split_y
                                        };
                                    }
                                    // 诊断日志 (warn 级, release 可见): vy 附近所有块 + 颜色判定 —
                                    //   再出"转写在屏上却没喂 AI", 一行日志即可钉死是颜色误判还是排序丢失
                                    for b in new_blocks.iter() {
                                        if b.y < vy - 80 || b.y > vy + 120 {
                                            continue;
                                        }
                                        let (is_own, ar, ag, ab, cnt) = sample_bubble_color(
                                            &new_cap.bgr, w, h,
                                            b.x + b.w / 2, b.y + b.h / 2, b.w, b.h,
                                        );
                                        crate::runtime_log::warn(&format!(
                                            "[watcher] 步骤4.5诊断: y={} x={} w={} own={} rgb=({:.0},{:.0},{:.0}) n={} text='{}'",
                                            b.y, b.x, b.w, is_own, ar, ag, ab, cnt, b.text
                                        ));
                                    }
                                    // 已记录转写匹配: 新帧优先, 旧帧兜底 (transcription_expanded 已证明旧帧有匹配)
                                    let matched_tr = find_expanded_transcription(&new_blocks, &new_cap.bgr, w, h, vy, &already_done)
                                        .or_else(|| find_expanded_transcription(&blocks, &cap.bgr, w, h, vy, &already_done));
                                    if let Some(tr) = matched_tr {
                                        crate::runtime_log::warn(&format!(
                                            "[watcher] 步骤4.5: 展开态重 OCR 命中已记录转写 '{}' (vy={})", tr, vy
                                        ));
                                        voice_transcription_override = Some(tr);
                                    }
                                    cap = new_cap;
                                    blocks = new_blocks;
                                }
                                Err(e) => crate::runtime_log::warn(&format!(
                                    "[watcher] 步骤4.5: 展开态重 OCR 失败: {}, 沿用步骤4 旧帧", e
                                )),
                            }
                        }
                        Err(e) => crate::runtime_log::warn(&format!(
                            "[watcher] 步骤4.5: 展开态重新截图失败: {}, 沿用步骤4 旧帧", e
                        )),
                    }
                } else {
                // 老板 8/28 07:12+ E2: 语音转换中 (chat 此刻还没拿到, 先空)
                publish_status(BotStage::VoiceConverting, "", "正在转换语音消息...");
                if let Err(e) = crate::input::convert_voice_to_text(hwnd, screen_x, screen_y) {
                    crate::runtime_log::warn(&format!("[watcher] convert_voice_to_text 失败: {}, 继续 OCR (无文字)", e));
                } else {
                    // v5.22 + v5.23 (老板 8/31 20:19+/20:34+ 拍板): 转文字等待 + 兜底重试
                    //   v5.22: 等待 2s → 3s (老板实测 2s 不够)
                    //   v5.23 (老板原话 "3秒等待可以, 但是如果3秒等待后还是没有获取到新消息, 可能还得再截图ocr一次兜底"):
                    //     首次 OCR 后判断是否有"新文字" (旧 blocks 没有的 text)
                    //     - 是新文字 → 用新数据继续
                    //     - 不是 → 再 sleep 3s 再 OCR 一次 (兜底), 最多 2 次共 6s
                    //   bug 修复: 之前转完文字直接用旧 blocks → LLM 收到"转文字刃3\""乱文本
                    //
                    // ⚠ v5.9.5 (老板 9/17 晚 · 朋友反馈"语音稍长一点就读不到转写") 根因根治:
                    //   上面那套"固定 3s × 最多 2 次 = 共 6 秒"是**与语音长度无关**的常量 —
                    //   而微信端转写耗时基本随语音时长线性增长 (10s 语音 ≈ 5~8s, 30~60s 语音
                    //   ≈ 12~25s)。旧实现 6 秒到点就宣布"没拿到新文字" → 整轮中止,
                    //   连后面排队的文字消息一起连坐不回复 —— 这正是朋友看到的现象。
                    //   修法 (与老板"如何确保读到文字"对齐): 改成**分层自适应等待**:
                    //     · 阶梯累计  3s → 6s → 10s → 14s → 18s → 21s (每拍截图+OCR 各一次)
                    //     · 一旦读到有效新文字 → 立即 break (短语音仍是 ~3s 返回, 不拖慢正常路径)
                    //     · 任一拍读到**比旧帧更长的时长角标** (= 转写正在逐字渲染中) → 继续等,
                    //       不误判成"没转出来"; 读到非角标文本才算命中
                    //     · 全程只读不点 (不重复右键, 不触发 5.26 那次"二次右键反而取消转写"事故)
                    //   上限 21s 的取舍: 覆盖到"长语音 + 转写慢"的尾部分布, 又不至于让一小段
                    //   语音把整条串行队列按住一分钟 (每条必回铁律 vs 及时性, 取 21s 平衡点)。
                    //   上限自适应 (v5.9.5): 按画面上的语音时长角标放大预算 —— 微信转写耗时随
                    //   语音时长增长, 6 秒常量扛不住长语音。预算 = clamp(6s + 时长×0.6, 6s, 24s),
                    //   即 5" → 9s / 20" → 18s / 60" → 24s (封顶防整条队列被一段长语音按住太久)。
                    //   角标读不到 (纯文字帧) → 退回 6s 基线, 与旧行为一致。
                    let base_dur = blocks.iter()
                        .map(|b| parse_duration_secs(&b.text))
                        .max().unwrap_or(0) as u64;
                    let wait_budget_ms: u64 = if base_dur > 0 {
                        (6000 + base_dur * 600).min(24_000)
                    } else {
                        6_000
                    };
                    crate::runtime_log::warn(&format!(
                        "[watcher] 步骤4.5: 转写等待预算 {}ms (画面语音时长角标={}s, 随长度自适应)",
                        wait_budget_ms, base_dur
                    ));
                    const VOICE_WAIT_STEP_MS: u64 = 3000;
                    let wait_steps = (wait_budget_ms / VOICE_WAIT_STEP_MS).max(2);
                    let old_block_texts: std::collections::HashSet<String> =
                        blocks.iter().map(|b| b.text.clone()).collect();
                    let mut last_new_cap = None;
                    let mut last_new_blocks = None;
                    let mut has_new_text = false;
                    let mut cum_ms: u64 = 0;
                    for retry in 0..wait_steps {
                        std::thread::sleep(std::time::Duration::from_millis(VOICE_WAIT_STEP_MS));
                        cum_ms += VOICE_WAIT_STEP_MS;
                        crate::runtime_log::info(&format!(
                            "[watcher] 步骤4.5: 转文字后第 {} 次截图 + OCR (累计等待 {}ms / 预算 {}ms)",
                            retry + 1,
                            cum_ms,
                            wait_budget_ms
                        ));
                        match crate::capture::capture_window(hwnd).and_then(|c| {
                            // P0-1 修复: 同 site1 — 尺寸变了落进"截图失败"降级 (本轮 retry 继续)
                            build_roi_bgr(
                                &c.bgr, c.width, c.height, w as u32, h as u32,
                                roi.left, roi_w, ocr_top, title_band_h, split_y, roi.bottom,
                            )
                            .map(|roi_bgr| (c, roi_bgr))
                        }) {
                            Ok((new_cap, new_roi_bgr)) => {
                                match crate::ocr::ocr_run(&new_roi_bgr, roi_w, ocr_h) {
                                    Ok(mut new_blocks) => {
                                        // v5.7.9: 坐标还原到窗口系 — 此前转换路径漏了这一步,
                                        //   转换轮的 blocks 一直是裁剪系 (x 差 roi.left / y 差 ~264),
                                        //   extract 颜色采样与 y 过滤全错位, 靠偏移量小才没显性炸
                                        for b in new_blocks.iter_mut() {
                                            b.x += roi.left;
                                            b.y = if b.y < title_band_h {
                                                b.y + ocr_top
                                            } else {
                                                b.y - title_band_h + split_y
                                            };
                                        }
                                        // 判断是否出现旧 blocks 没有的文字
                                        // v5.8.0 (老板 9/12 09:04 铁证): 时长角标 OCR 抖动不算"新文字" —
                                        //   那轮转文字并未生效, 但 '刃3"' 被读成 '”3"' (旧帧没这串) → 假"新文字"
                                        //   → 提前 break 采用该帧 → 帧里只有时长角标 → 步骤5 判标记 → 占位文案
                                        //   → AI 回"语音没转出来"。修: 单字符 + 时长标记形态一律不计。
                                        let new_texts: Vec<String> = new_blocks
                                            .iter()
                                            .map(|b| b.text.trim().to_string())
                                            .filter(|t| {
                                                !t.is_empty()
                                                    && !old_block_texts.contains(t)
                                                    && t.chars().count() >= 2
                                                    && !is_voice_duration_marker(t)
                                            })
                                            .collect();
                                        let new_text_count = new_texts.len();
                                        // v5.9.5: 区分"真转写"与"转写仍在渲染中" —
                                        //   只出现新的时长角标 (且比旧帧的更长) = 微信正在逐字出字,
                                        //   记 transcribing=true: 本拍不算命中, 阶梯继续等下一拍。
                                        //   防的正是老板问的"长语音读不到": 旧实现会在这种帧上
                                        //   判 has_new_text=false → 6 秒到点直接中止本轮。
                                        let mut transcribing = false;
                                        if new_text_count == 0 {
                                            let max_old_dur = blocks.iter()
                                                .map(|b| parse_duration_secs(&b.text))
                                                .max().unwrap_or(0);
                                            for b in new_blocks.iter() {
                                                let t = b.text.trim();
                                                if is_voice_duration_marker(t)
                                                    && parse_duration_secs(t) > max_old_dur
                                                {
                                                    transcribing = true;
                                                    break;
                                                }
                                            }
                                        }
                                        crate::runtime_log::warn(&format!(
                                            "[watcher] 步骤4.5: 第 {} 次 OCR {} blocks, 有效新文字 {} 个{:?}{}",
                                            retry + 1,
                                            new_blocks.len(),
                                            new_text_count,
                                            new_texts.iter().take(3).collect::<Vec<_>>(),
                                            if transcribing { " [时长角标在变长=转写渲染中, 继续等]" } else { "" }
                                        ));
                                        last_new_cap = Some(new_cap);
                                        last_new_blocks = Some(new_blocks);
                                        if new_text_count > 0 {
                                            has_new_text = true;
                                            break; // 已有新文字, 跳出
                                        }
                                    }
                                    Err(e) => {
                                        crate::runtime_log::warn(&format!(
                                            "[watcher] 步骤4.5: 第 {} 次 OCR 失败: {}",
                                            retry + 1, e
                                        ));
                                    }
                                }
                            }
                            Err(e) => {
                                crate::runtime_log::warn(&format!(
                                    "[watcher] 步骤4.5: 第 {} 次截图失败: {}",
                                    retry + 1, e
                                ));
                            }
                        }
                    }
                    // v5.26 (老板 8/31 21:50+ 拍板): 转文字后没拿到新文字必须直接中止本轮
                    //   老板反馈 "没有正确OCR提取文字-没有回复, 而是一次又一次点击语音转换文字-反而取消了语音转换"
                    //   旧逻辑: 即使 has_new_text=false 也用 last_new_blocks (没新文字) 继续走步骤 5
                    //     → LLM 收到旧 blocks 里的 "转文字刃3"" 乱文本
                    //     → 还有可能 fire 二次触发 → 步骤 4.5 又扫到声波 → 又一次右键转文字
                    //     → 第二次右键菜单项变了 ("取消转文字"), 反而把已转好的文字状态搞坏了
                    //   新逻辑: 没拿到新文字 → 跳过整个流程 (return Err), 不发回复, 不污染窗口
                    if !has_new_text {
                        // v5.8.0: "转文字没拿到新文字" ≠ "画面上没有文字" —
                        //   老板手动转过 / 此前已展开的转写就挂在屏上, 直接读出来喂 AI,
                        //   不再整轮中止 (中止 = AI 收占位文案回"语音没转出来")
                        let direct = last_new_blocks
                            .as_ref()
                            .zip(last_new_cap.as_ref())
                            .and_then(|(nb, nc)| {
                                find_transcription_near_voice(nb, &nc.bgr, w, h, vy)
                            })
                            .or_else(|| find_transcription_near_voice(&blocks, &cap.bgr, w, h, vy));
                        if let Some(tr) = direct {
                            crate::runtime_log::warn(&format!(
                                "[watcher] 步骤4.5: 转文字未拿到新文字, 但画面上已有转写 → 直读 '{}' (vy={})",
                                tr, vy
                            ));
                            remember_transcription(hwnd, &tr);
                            voice_transcription_override = Some(tr);
                        } else {
                            crate::runtime_log::warn(&format!(
                                "[watcher] 步骤4.5: 转文字后 {} 次 OCR (累计 {}ms, 预算 {}ms) 都没拿到新文字, 中止本轮 (避免二次右键转文字取消已转内容)",
                                wait_steps, cum_ms, wait_budget_ms
                            ));
                            return Err("语音转文字后 OCR 未拿到新文字, 中止本轮".to_string());
                        }
                    }
                    // v5.5.5: 记住本次转写 (按窗口), 供后续轮跳过右键防折叠 (须在 move 前借用)
                    if has_new_text {
                        if let Some(nb) = &last_new_blocks {
                            // v5.7.9: 阈值 ≥6→≥4 (5 字转写 "看到了吗?" 曾漏记); 记录优先取
                            //   vy 邻域 [vy-12, vy+80] (= 本气泡转写位置), 邻域没有再退回全局最长,
                            //   防把别处 OCR 抖动变体误记成"转写"; own 绿色块永不入选
                            let cand: Vec<&OcrLine> = nb.iter()
                                .filter(|bb| {
                                    let t = bb.text.trim();
                                    t.chars().count() >= 4
                                        && !old_block_texts.contains(&t.to_string())
                                        && !old_block_texts.contains(&bb.text)
                                })
                                .collect();
                            let near: Vec<&OcrLine> = cand.iter().copied()
                                .filter(|bb| bb.y >= vy - 12 && bb.y <= vy + 80)
                                .collect();
                            let pool: Vec<&OcrLine> = if near.is_empty() { cand } else { near };
                            let best = pool.iter()
                                .filter(|bb| {
                                    if let Some(c) = &last_new_cap {
                                        // v5.8.12: 统一走"位置 + 主题无关颜色"综合判据
                                        !block_is_own(bb, &c.bgr, w, h)
                                    } else {
                                        true
                                    }
                                })
                                .max_by_key(|bb| bb.text.trim().chars().count());
                            if let Some(best) = best {
                                let t = best.text.trim().to_string();
                                // v5.9.9 (老板 9/18 实测 "AI 没看到语音内容, 没正面回答"):
                                //   转文字成功后此前只记 voice_done 账本 (防折叠用), 没把转写交给步骤5 —
                                //   步骤5 的直读窗口以声波图标 y 为锚 (常是我们自己的语音气泡/旧气泡),
                                //   落空 → 占位文案 → AI 回"没听清" (08:26/08:27/08:29 三轮 runtime.log 铁证)。
                                //   修: 转文字成功 = 本帧最高置信来源, 直接设为步骤5 的转写 override。
                                voice_transcription_override = Some(t.clone());
                                let mut done = WATCHER.voice_done.lock().unwrap_or_else(|e| e.into_inner());
                                let e = done.entry(hwnd.0 as i64).or_default();
                                if !e.contains(&t) {
                                    e.push(t);
                                    if e.len() > 5 {
                                        let rm = e.len() - 5;
                                        e.drain(0..rm);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(new_cap) = last_new_cap {
                        cap = new_cap;
                        crate::runtime_log::info(&format!(
                            "[watcher] 步骤4.5: 采用新截图 (has_new_text={})", has_new_text
                        ));
                    }
                    if let Some(new_blocks) = last_new_blocks {
                        blocks = new_blocks;
                    }
                }
                }
            } else {
                // v5.21 (老板 19:37+ 拍板): 改用 voice_scan_area 描述 (左下 25%)
                // v5.8.0: info→warn — 没找到声波图标 = "AI 为什么没看到转写"的头号嫌疑,
                //   必须留痕; 此时步骤5 会用"时长标记块"当锚点直读画面上的转写兜底
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤4.5: 无 voice icon (chat peer 左下 25% y=[{},{}] x=[{},{}] 内没找到), 跳过右键 (步骤5 将按时长标记锚点直读转写)",
                    voice_scan_area.top,
                    voice_scan_area.bottom,
                    voice_scan_area.left,
                    voice_scan_area.left + (voice_scan_area.right - voice_scan_area.left) / 2
                ));
            }
        } else {
            crate::runtime_log::warn("[watcher] 步骤4.5: 模板打开失败");
        }
    } else {
        crate::runtime_log::info("[watcher] 步骤4.5: 无 voice icon 模板, 跳过");
    }

    // v5.8.12 (老板 9/13 P0 "AI 分不清对方的消息还是自己的消息"): 先判"最新一条是谁发的"。
    //   最下面一条如果是**我们自己发的**, 说明已经回过话了 —— 本轮没有任何新客户消息要回, 必须跳过。
    //   不判这一条的话: 我方气泡一画出来画面就变了 → 帧哈希闸(单飞闸)下一轮必然失效 → 本轮重跑,
    //   peer_latest 取到的还是那条**旧问题** → LLM 又答一遍 → 客户看到"复读机"
    //   (真机日志铁证 21:06:37 与 21:06:44 连着两轮生成同一句 '高二 [咖啡]')。
    // ===== v5.9.11 (老板 9/18 拍板 "连续多条 → 逐条回复"): 选靶 = 最老的一条"确实还没回过" =====
    //   旧链路永远只看画面最下面一条: 客户连发好几条 (老板实报: 语音连发, 只回了第一条) 时,
    //   上面那些永远进不了任何判断。这里先扫全屏对方消息选靶 —— 安全边界 (账本为空直接放弃 /
    //   遇到"回过"的当边界 / 扫描条数与跨度上限) 全在 pick_unanswered_target 里, 见其注释。
    // ===== v5.9.15 图片气泡前置检测 (老板 9/20 凌晨"AI 没识别图片内容"根治) =====
    //   截图类图片的气泡内文字会被 OCR 读出 → 当"对方文字消息"喂 LLM → 牛头不对马嘴,
    //   看图链永不触发。在选靶**之前**跑一次气泡检测, extract 与老链路两处都靠它拦截。
    let ib_sw = std::time::Instant::now();
    let image_bubble = crate::image_detect::detect_peer_image_bubble(
        &cap.bgr, w, h,
        crate::image_detect::ChatArea {
            left: roi.left,
            right: roi.right,
            top: roi.top,
            bottom: roi.bottom,
        },
    );
    if let Some(b) = image_bubble.as_ref() {
        crate::runtime_log::warn(&format!(
            "[watcher] 步骤4.8 图片气泡: rect=({},{}) {}x{} PNG={}B (耗时{}ms) — 图片内文字将从消息提取中剔除",
            b.rect.0, b.rect.1, b.rect.2, b.rect.3, b.png_bytes.len(),
            ib_sw.elapsed().as_millis()
        ));
    }
    let peer_msgs = extract_peer_messages(&blocks, &cap.bgr, w, h, roi.bottom, voice_icon_y.as_slice(), image_bubble.as_ref());
    let peer_states: Vec<Option<bool>> = peer_msgs
        .iter()
        .enumerate()
        .map(|(i, m)| {
            // v5.9.15: 非最下面的图片消息一律当"已处理" (当边界) —
            //   detect 只给最新一张气泡的 PNG, 旧图没有图可传, 回它只能靠占位瞎猜;
            //   防重指纹又是"[图片消息]"文本 (分不出哪张), 旧图回过一次后必须永不再选。
            if m.is_image && i + 1 < peer_msgs.len() {
                return Some(true);
            }
            peer_msg_identity(&blocks, &cap.bgr, w, h, m)
                .and_then(|id| answered_inbound_state(hwnd, &id))
        })
        .collect();
    // 逐条回复的账本闸要按**会话**卡 (机器人扫多未读时会切会话): 标题从 nav_blocks 现取
    //   (与步骤6 同一函数同一来源, 纯过滤无二次 OCR), 归一化口径也一致 (canonical_chat_title)。
    let chat_title_now = crate::whitelist::canonical_chat_title_for(
        crate::target::round_target(),
        &extract_chat_title(&nav_blocks, roi.top, w),
    );
    let mut target_use: Option<usize> =
        pick_unanswered_target(&peer_msgs, &peer_states, ledger_nonempty(hwnd, &chat_title_now));
    let mut stalled_voice_y: Option<i32> = None; // 本轮定向转写失败过的语音 (防原地打转, 见下)
    let mut voice_target_text: Option<String> = None;
    if let Some(i) = target_use {
        if i + 1 >= peer_msgs.len() {
            // 就是最下面一条 → 交回老链路 (它自带转写/占位/override 一整套)
            target_use = None;
        } else if peer_msgs[i].is_voice {
            // v5.9.11: 转写**已经在屏上**(展开态) 就直接用, 绝不再右键 ——
            //   已转文字的语音气泡, 右键菜单第一项是"收起文字", 再点一下会把转写折叠掉
            //   (v5.5.5 老板 9/5 踩过的坑, 这里沿用同一教训)。
            if let Some(tr) = peer_msg_identity(&blocks, &cap.bgr, w, h, &peer_msgs[i]) {
                voice_target_text = Some(tr.clone());
                crate::runtime_log::warn(&format!(
                    "[watcher] 逐条回复: 目标语音 (y={}) 的转写已在展开态 → 直接采用 '{}', 不右键 (防折叠)",
                    peer_msgs[i].y, tr
                ));
            } else if target != crate::target::Target::Weixin {
                // 12-02 复核审计: 企微语音默认显示文字; 读不到转写只说明 OCR 漏了,
                //   不能退化成右键转换 (企微不需要, 菜单项也不同) → 本轮跳过这条语音。
                crate::runtime_log::warn(
                    "[watcher] 逐条回复: 企微语音默认显示文字, 未读到转写 → 跳过该条 (不做右键转换)",
                );
                target_use = None;
            } else {
            // 更早的语音: 老链路的转写只认最下面那条声波图标 → 必须定向转写
            let ty = peer_msgs[i].y;
            match transcribe_voice_at(hwnd, &cap, &blocks, w, h, &roi, roi_w, ocr_top, title_band_h, split_y, ty) {
                Some((tr, nc, nb)) => {
                    remember_transcription(hwnd, &tr);
                    cap = nc;
                    blocks = nb;
                    voice_target_text = Some(tr);
                }
                None => {
                    crate::runtime_log::warn(&format!(
                        "[watcher] 逐条回复: y={} 语音定向转写失败 → 本轮先跳过它 (不让整轮空转), 先把其余未回的回掉",
                        ty
                    ));
                    stalled_voice_y = Some(ty);
                    target_use = None;
                }
            }
            }
        }
        if target_use.is_some() {
            // v5.9.11: 语音回复时机要跟着**选中那条**走 —— 老链路的 in_voice 是"最下面那条是语音"
            //   的语义 (步骤4.5 命中的声波图标), 选靶换成更早一条后不换这个标志, 就会出现
            //   "给文字消息回语音 / 给语音回文字" 的错配。
            in_voice = peer_msgs[i].is_voice;
            crate::runtime_log::warn(&format!(
                "[watcher] 逐条回复: 本轮选靶 = 画面上更早的一条未回消息 (y={}, 是语音={}) '{}'",
                peer_msgs[i].y,
                peer_msgs[i].is_voice,
                voice_target_text.clone().unwrap_or_else(|| peer_msgs[i].text.clone())
            ));
        }
    }

    let chat_left_for_side = crate::roi_detector::chat_list_left_cur(); // v5.9.41: 动态左边界
    if newest_bubble_is_own(
        &blocks, &cap.bgr, w, h, chat_left_for_side, roi.bottom,
        // v5.9.26: 图片气泡参与"最新一条是谁发的"判定; 刚回过的那张图不再参与 (防 all_voice 下同图复读)
        image_bubble.as_ref().and_then(|b| {
            if image_recently_answered(hwnd, &b.png_bytes) {
                crate::runtime_log::warn(
                    "[watcher] 图片轮: 这张图刚回过 (指纹 + 5min 窗) → 不参与放行判定 (防同图复读)",
                );
                None
            } else {
                Some(b.rect.1)
            }
        }),
    ) {
        // v5.9.7 (老板 9/17 反馈 "AI 经常回复上一个问题, 而不是最新的一条信息"): 旧逻辑一刀切跳过。
        //   "最下面一条是我们自己发的" ≠ "没有新客户消息": 客户完全可能在我们**生成/打字**期间又发一条
        //   (画面顺序 Q1, Q2, 我们的回复A1 — A1 在最下面)。此时 Q2 从没被回复过, 旧逻辑直接 return,
        //   Q2 永远没人回 → 客户看到的正是"它答的是我上一条, 最新这条没人管"。
        //   新判据: 取画面里最下面的**对方**气泡 (extract_peer_latest_line 天然只挑对方块),
        //     命中已回过账本 → 跳过 (防复读, 保持 v5.8.12 行为);
        //     账本为空/无从判断 → 也跳过 (从严: 重启后首轮宁可漏一轮, 也不复读);
        //     **明确没回过 → 不跳过**, 落下去正常回它 (每条必回铁律)。
        //   v5.9.11: 若已选中"更早的一条未回消息" → 同样不跳过 (那条正是要补回的)。
        if target_use.is_some() {
            crate::runtime_log::warn(
                "[watcher] 步骤5 v5.9.11 逐条回复: 最下面是我方气泡, 但画面上仍有未回消息 → 继续处理那一条",
            );
        } else {
            let peer_now = extract_peer_latest_line(&blocks, &cap.bgr, w, h, roi.bottom);
            // v5.9.11 (老板实报 "语音连发只回了第一条" 的最后一个死点):
            //   对方那条是**没转写的语音**时, peer_now 是时长标记 ('4"') —— 账本对它一律返回 None,
            //   旧判据 `!= Some(false)` 于是把这一轮永久跳过 (真机日志: 16 秒里 8 轮全是"跳过")。
            //   修: 先把标记解析成画面上的转写文本再判 —— 读得到转写就照常按身份判 (回过跳过/没回过就回),
            //   读不到转写维持原判 (从严跳过, 不复读)。
            let peer_ident: Option<String> = if is_voice_duration_marker(&peer_now)
                || peer_now.trim() == VOICE_UNCONVERTED_PLACEHOLDER
            {
                voice_transcription_override.clone().or_else(|| {
                    voice_anchor_y(&blocks, w, voice_icon_y)
                        .and_then(|vy| find_transcription_near_voice(&blocks, &cap.bgr, w, h, vy))
                })
            } else {
                Some(peer_now.clone())
            };
            if answered_inbound_state(hwnd, peer_ident.as_deref().unwrap_or("")) != Some(false) {
                crate::runtime_log::warn(
                    "[watcher] 步骤5 P0 修复: 画面最下面一条是**我们自己发的** → 没有新客户消息要回, 跳过本轮 (防复读)",
                );
                return Err("最新一条是自己发的 (无新客户消息), 跳过".to_string());
            }
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤5 v5.9.7 补救: 最下面是我方气泡, 但对方最新一条 '{}' 尚未回过 (生成期间新到) → 继续处理, 不跳过",
                peer_ident.clone().unwrap_or_else(|| peer_now.clone()).trim()
            ));
        }
    }

    // 5) 提取"对方最新一条" (颜色判断 v3.1 + v5.8.12 位置判据)
    crate::runtime_log::info("[watcher] 步骤5: extract_peer_latest_line");
    // A11-A(老板 9/2 17:15 拍板 "看图直答"): 图片气泡 PNG 直传主 LLM (不再先喂 vision 拿描述)
    // v5.9.15: 声明上移 — 图片拦截块 (peer_latest 提取后) 要写这两个变量
    let mut vision_used = false;
    let mut bubble_png_for_llm: Option<Vec<u8>> = None;
    let mut peer_latest = match target_use {
        Some(i) => {
            // v5.9.11 逐条回复: 直接采用选中的那条 (语音 = 已定向转写的文字)
            let m = &peer_msgs[i];
            if m.is_voice {
                in_voice = true;
                voice_target_text.clone().unwrap_or_else(|| m.text.clone())
            } else {
                m.text.clone()
            }
        }
        None => {
            // v5.9.15: 最下面一条对方消息是图片 → peer_latest 不许用图片内 OCR 碎片
            //   (旧代码在这里提取到的是截图里的文字, AI 对着图里的字回复 = 牛头不对马嘴)
            match peer_msgs.last() {
                Some(m) if m.is_image => "[图片消息]".to_string(),
                _ => extract_peer_latest_line(&blocks, &cap.bgr, w, h, roi.bottom),
            }
        }
    };
    // v5.9.15: 图片消息 → PNG 直传主 LLM (A11-A 看图直答), vision_used=true 让标题提取走 vision 分支
    if peer_latest == "[图片消息]" {
        if let Some(b) = image_bubble.as_ref() {
            bubble_png_for_llm = Some(b.png_bytes.clone());
            vision_used = true;
            in_voice = false;
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤5: 最下面一条是图片消息 → 气泡 PNG {}B 直传主 LLM (看图直答, 不再用图片内 OCR 碎片)",
                b.png_bytes.len()
            ));
        }
    }
    // v5.7.9 (老板 9/12 02:08 实测): 修一失效根因 — extract 对时长标记返回的是**占位串**,
    //   旧兜底条件 is_voice_duration_marker(占位串)=false → 命中的转写被放行丢掉。
    //   兜底条件扩为: 空 / 时长标记 / 占位串 三者任一 → 改用已展开转写;
    //   若语音下方还有更新的文字消息则保留提取结果 ("最新一条"语义不变)
    if peer_latest.is_empty()
        || is_voice_duration_marker(&peer_latest)
        || peer_latest.trim() == VOICE_UNCONVERTED_PLACEHOLDER
    {
        // v5.9.1: 时长角标/占位文案 = 对方发的语音 (空串不算, 那可能是别的提取失败)
        if is_voice_duration_marker(&peer_latest)
            || peer_latest.trim() == VOICE_UNCONVERTED_PLACEHOLDER
        {
            in_voice = true;
        }
        // v5.8.0 (老板 9/12 根治): 转写来源三级兜底 —
        //   ①步骤4.5 已命中 (展开态重OCR / 转换路径 / 直读) → 直接用
        //   ②否则**直接读画面上这个语音气泡附近的转写文字** (不依赖 voice_done 记忆, 不依赖右键)
        //   ③都拿不到才维持占位文案 (绝不把时长角标当内容喂 LLM)
        let tr = voice_transcription_override.clone().or_else(|| {
            voice_anchor_y(&blocks, w, voice_icon_y)
                .and_then(|vy| find_transcription_near_voice(&blocks, &cap.bgr, w, h, vy))
        });
        if let Some(tr) = tr {
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤5: peer_latest='{}' 为时长标记/占位/空 → 改用转写 '{}'",
                peer_latest, tr
            ));
            remember_transcription(hwnd, &tr);
            peer_latest = tr;
        } else {
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤5: peer_latest='{}' 为时长标记/占位, 画面也读不到转写 (voice_icon_y={:?}) → 维持占位文案",
                peer_latest, voice_icon_y
            ));
        }
    }

    // 5.5) 视觉 AI 兜底 — 对齐 .NET ClientWatcher.cs:565-620 (老板 8/30 01:35 拍板 "按 .NET 方法对齐")
    //
    //   .NET 原版:
    //     if (string.IsNullOrWhiteSpace(ocr.Text))        // 整张 chat area 一个字都没有
    //       → 取 title (TextBlocks 过滤 Y<30 && X<350)
    //       → if (!IsChatInWhitelist(title)) return;      // 白名单准入, 防群里误发
    //       → IncomingMessage{ MessageType="image", Content="[表情包/图片]", ImagePath=chatArea裁剪图 }
    //       → vision 描述;  vision 失败 → fallback OCR
    //
    //   跟旧 Rust 版的 4 点差异 (本次全部对齐):
    //     1) 判定: 旧 peer_latest.is_empty() (提取不到"对方最新一条") → 改"聊天区无任何文字块"
    //        注: .NET 判定极严 — 聊天区有历史文字就不走 vision。这是 .NET 原版行为, 照搬。
    //     2) 传图: 旧整窗 953x777 → 改 chat area 裁剪图 (像素少 ~5 倍, vision 更快更准)
    //     3) 准入: 旧无检查 (安全缺口) → 加黑名单 + 群聊@我 (Rust 主链路的等价准入机制)
    //     4) 兜底: 旧 vision 失败直接 Err → 改用占位继续, 不丢消息
    let chat_area_has_text = blocks.iter().any(|b| {
        // 排除标题块 (步骤4.7 同款区域), 只看聊天区
        !(b.y >= nav_top && b.y < nav_bot && b.x >= x_left && b.x < x_right)
        // A5(老板 9/2 01:25 拍板修复): 系统时间戳不算"聊天区有文字"
        //   实测: 对方发图片 → 聊天区 OCR 只剩 "01:24" 时间戳 → 误判有文字跳过 vision
        //   → 时间戳喂 LLM → 答非所问 + 双发 (log 01:24:16/22 两次同样 '01:24')
        && !is_timestamp_text(&b.text)
    });

    // v5.9.17 (9/20 下午微信渲染挂死事故补救): 聊天区有文字 = 渲染正常 → 零读连击清零;
    //   此前提醒过的话发 wechat-render-ok 让前端自动撤横幅, 不用用户手动关。
    if chat_area_has_text {
        RENDER_ZERO_STREAK.store(0, std::sync::atomic::Ordering::Relaxed);
        if RENDER_NOTICE_SENT.swap(false, std::sync::atomic::Ordering::Relaxed) {
            emit_render_recovered();
        }
    }

    // P11 (老板 8/30 16:14 拍板 "图片识别是否生效"): 明确标记消息类型
    //   当前用反推 "聊天区无文字=图片", 加日志显式说出识别结论
    //   限制: PaddleOCR 没法直接区分纯文字 / 表情包 / 静态图片气泡,
    //   只看 "OCR 是否能识别出文字" 来反推
    let message_type = if !chat_area_has_text {
        "picture"
    } else if blocks.iter().filter(|b| b.y >= nav_top && b.y < nav_bot && b.x >= x_left && b.x < x_right).count() >= 2 {
        "mixed (title + body)"  // nav 区有 ≥2 块说明标题完整 + 聊天有字
    } else {
        "text"
    };
    crate::runtime_log::info(&format!(
        "[watcher] 步骤5: 消息类型识别 = {} (chat_area_has_text={}, total_blocks={}, nav_blocks={})",
        message_type, chat_area_has_text, blocks.len(), nav_blocks.len()
    ));

    // A8(老板 9/2 12:16 拍板 "发图片没有识别到是图片, 按无有效文本跳过了"):
    //   旧条件只有 "聊天区无任何文字" 才走 vision → 但聊天区常残留**我们自己的历史回复文字**
    //   → has_text=true 跳过 5.5 → 对方最新一条是图片(无文字) → peer_latest="" → 被 A4 空文本守卫 SKIP
    //   runtime.log 12:11:43 / 12:15:08 实测三连: empty_user_text (OCR 无对方有效文本)
    //   修: 提取不到"对方文字"(peer_latest 空) 同样进 vision 兜底 — 图里有描述就组 "[图片消息]" 回复
    if !chat_area_has_text || peer_latest.is_empty() {
        crate::runtime_log::info(&format!(
            "[watcher] 步骤5.5: 无对方有效文字 (has_text={}, peer空={}), 走视觉 AI 兜底 (A8)",
            chat_area_has_text, peer_latest.is_empty()
        ));
        // 老板 8/28 07:12+ E4: vision 阶段独立发布 (用 ScreenReading, 因为 chat 拿到前就发了)
        publish_status(BotStage::ScreenReading, "", "正在识别图片...");
        // P6 (老板 8/30 13:18 拍板 A): 标题兜底
        //   图片消息聊天区无文字 → nav_blocks 为空 → extract_chat_title 返回空
        //   → 若无兜底, 5.5 会在"拿不到 chat title"处直接放弃, 图片消息仍处理不了。
        //   同一个会话标题不变, 用上次成功拿到的标题兜底。
        let raw_title = extract_chat_title(&nav_blocks, roi.top, w);
        let vision_title = if raw_title.is_empty() {
            let fallback = last_chat_title_for(crate::target::round_target());
            if !fallback.is_empty() {
                crate::runtime_log::info(&format!(
                    "[watcher] 步骤5.5: nav 区无标题 (图片消息), 用上次会话标题兜底 '{}'",
                    fallback
                ));
            }
            fallback
        } else {
            raw_title
        };
        if vision_title.is_empty() {
            crate::runtime_log::warn("[watcher] 步骤5.5: vision 拿不到 chat title (含兜底), 跳过");
            return Err("找不到对方消息 (可能都是自己的)".to_string());
        }

        // 对齐 .NET IsChatInWhitelist 的防误发目的。
        //   注: Rust 的 whitelist::is_in_whitelist 查的是"有无配置自动回复", 跟 .NET 的
        //   "准入白名单"语义不同 — 照搬会导致"没配自动回复的人发图片不回、发文字却回"。
        //   故用 Rust 主链路自身的等价准入: 黑名单 + 群聊必须@我 (同步骤6/7 文本链路逻辑)。
        if crate::whitelist::is_in_blacklist_for(crate::target::round_target(), &vision_title) {
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤5.5: chat='{}' 在黑名单, 跳过 (对齐 .NET 白名单防误发)", vision_title
            ));
            return Err(format!("在黑名单, 跳过"));
        }
        // 群聊 @我检测: 跟步骤7 同一套本地函数 (watcher.rs L715/L723), 不是 whitelist 模块
        if is_group_chat(&vision_title) {
            let my_nick = crate::whitelist::get_my_nickname();
            if my_nick.is_empty() {
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤5.5: 群聊 '{}' 但未配置 my_nickname, 跳过", vision_title
                ));
                crate::stats::record_group_skip();
                return Err(format!("群聊未配置我的昵称, 跳过"));
            }
            if !is_mentioned(&blocks, &my_nick) {
                // 群聊必须 @我; 聊天区无文字时 OCR 拿不到 @内容 → 跳过 (防误发, 宁可不回不乱发)
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤5.5: 群聊 '{}' 未 @我 ('{}'), 跳过 (防误发)", vision_title, my_nick
                ));
                crate::stats::record_group_skip();
                return Err(format!("群聊未@我, 跳过"));
            }
            crate::runtime_log::info(&format!(
                "[watcher] 步骤5.5: 群聊 '{}' 检测到 @我 ('{}'), 继续", vision_title, my_nick
            ));
        }

        // A8-A(老板 9/2 12:24 拍板 A): 气泡正向检测优先 — detect_peer_image_bubble
        //   (三通道 Canny 找对方侧图片气泡, v5.12 移植自 .NET) 精确裁气泡喂 vision;
        //   找不到气泡 → 退回整 chat area vision 兜底 (旧路径)。
        //   日志 WARN 级 — release 版 info 不落盘, 复测需可实证检测耗时/命中与否。
        let bd_sw = std::time::Instant::now();
        let peer_bubble = crate::image_detect::detect_peer_image_bubble(
            &cap.bgr, w, h,
            crate::image_detect::ChatArea {
                left: roi.left,
                right: roi.right,
                top: roi.top,
                bottom: roi.bottom,
            }
        );
        let bubble_found = peer_bubble.is_some();
        crate::runtime_log::warn(&format!(
            "[watcher] 步骤5.5 气泡检测: found={} 耗时={}ms{}",
            bubble_found, bd_sw.elapsed().as_millis(),
            peer_bubble.as_ref().map(|b| format!(" rect=({},{}) {}x{}", b.rect.0, b.rect.1, b.rect.2, b.rect.3)).unwrap_or_default()
        ));
        if let Some(bubble) = peer_bubble {
            // A11-A(老板 9/2 17:15 拍板 "看图直答"): 不再先喂 vision 拿 30 字描述再转述,
            //   气泡 PNG 直接传给主 LLM (content 数组 image_url, 服务端 qwen3.8-flash 原生多模态).
            //   主 LLM 带图失败时 reply_pipeline::call_llm 自动退回 vision 描述两跳兜底.
            peer_latest = "[图片消息]".to_string();
            vision_used = true;
            bubble_png_for_llm = Some(bubble.png_bytes.clone());
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤5.5 OK: 气泡 PNG {} bytes 直传主 LLM (A11-A 看图直答, 省 vision 描述一跳)",
                bubble.png_bytes.len()
            ));
        }
        // v5.9.17 (9/20 下午微信渲染挂死事故补救): 走到这里 = 聊天区无文字 (chat_area_has_text=false),
        //   还没找到图片气泡 → 这一轮"零读"。铃响说明必有新消息, 零读连击 3 轮 = 极可能微信
        //   聊天区渲染挂死 (9/20 13:2x~13:50 实锤: 白屏连转十几轮无人知晓)。说到脸上提醒一次;
        //   若对方连发的是本程序认不出的类型 (视频/特殊表情) 属低概率误报, 文案已留"可忽略"余地。
        if bubble_found {
            RENDER_ZERO_STREAK.store(0, std::sync::atomic::Ordering::Relaxed);
            RENDER_NOTICE_SENT.store(false, std::sync::atomic::Ordering::Relaxed);
        } else {
            let n = RENDER_ZERO_STREAK.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            crate::runtime_log::warn(&format!(
                "[watcher] 渲染零读连击: 第 {n} 轮 (聊天区无文字无气泡, 消息铃已响)"
            ));
            if render_stuck_suspect(n) && !RENDER_NOTICE_SENT.swap(true, std::sync::atomic::Ordering::Relaxed) {
                notify_wechat_render_stuck();
            }
            // v5.9.17 护栏: 连击已达阈值 = 画面大概率整体空白, 再裁白图喂 vision 只会
            //   产出"图片是一片空白"式的空洞描述 → LLM 对着它连发"您发了什么?"骚扰客户。
            //   直接顶置 vision_used: vision 兜底不跑 (省钱), 占位"[图片消息]"照走管线, 提醒已发。
            //   真·认不出的图片类型连发属低概率 (3 轮才触发), 宁可少回一轮不骚扰。
            if render_stuck_suspect(n) {
                vision_used = true;
                peer_latest = "[图片消息]".to_string();
                crate::runtime_log::warn("[watcher] 渲染挂死护栏: 连击达阈, 本轮跳过 vision 白图强解析 (占位继续, 不骚扰)");
            }
        }
        // 气泡未找到 → 整 chat area vision 兜底 (旧 A8 路径); 气泡找到已处理则跳过
        if !vision_used {
        // 截 chat area ROI → JPEG bytes → vision describe
        // 对齐 .NET L541: chatAreaRoiBgr = new Mat(bgr, new Rect(roiInfo.LeftX, 0, w, h2))
        let rx = (roi.left.max(0) as u32).min(cap.width.saturating_sub(1));
        let ry = 0u32;
        let rw = ((roi.right.max(0) as u32).min(cap.width)).saturating_sub(rx);
        let rh = ((roi.bottom.max(0) as u32).min(cap.height)).saturating_sub(ry);
        match cap_roi_to_jpeg_bytes(&cap, rx, ry, rw, rh) {
            Ok(jpeg) => {
                crate::runtime_log::info(&format!(
                    "[watcher] 步骤5.5: chat area ROI ({},{}) {}x{} → JPEG {} bytes (对齐 .NET 裁图, 非整窗)",
                    rx, ry, rw, rh, jpeg.len()
                ));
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
                    // 对齐 .NET L194-216: vision 不可用 → fallback, 不直接丢弃消息
                    //   .NET 是再 OCR 一次 ImagePath; Rust 步骤4 已 OCR 过整图且确认无文字,
                    //   重 OCR 无意义 → 用占位继续走 pipeline (让 LLM 至少能回一句, 不丢消息)
                    Ok(_) => {
                        crate::runtime_log::warn("[watcher] 步骤5.5: vision 返回空, 用占位继续 (对齐 .NET fallback)");
                        peer_latest = "[图片消息]".to_string();
                        vision_used = true;
                    }
                    Err(e) => {
                        crate::runtime_log::warn(&format!("[watcher] 步骤5.5: vision 失败: {}, 用占位继续", e));
                        peer_latest = "[图片消息]".to_string();
                        vision_used = true;
                    }
                }
            }
            Err(e) => {
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤5.5: chat area 转 JPEG 失败 ({}), 回退整窗截图", e
                ));
                match cap_to_jpeg_bytes(&cap) {
                    Ok(jpeg) => match crate::vision::describe_image(
                        &jpeg,
                        "这是微信聊天窗口截图。请用 30 字以内描述最新一条对方发来的图片或表情包内容。",
                        100,
                    ) {
                        Ok(desc) if !desc.trim().is_empty() => {
                            peer_latest = format!("[图片消息] {}", desc.trim());
                            vision_used = true;
                        }
                        _ => {
                            peer_latest = "[图片消息]".to_string();
                            vision_used = true;
                        }
                    },
                    Err(e2) => {
                        crate::runtime_log::warn(&format!("[watcher] 步骤5.5: 整窗兜底也失败: {}", e2));
                        return Err(format!("截图转 JPEG 失败: {}", e2));
                    }
                }
            }
        }
        } // A8-A: if !vision_used (整区 vision 兜底) 结束
    } else {
        crate::runtime_log::info(&format!("[watcher] 步骤5 OK: peer_latest='{}'", peer_latest));

        // v5.12 (老板 8/31 15:48+ 拍板): 文字 + 图片混合时, 主动找图片气泡轮廓 (抄 .NET DetectPeerImageBubble L934)
        //   .NET 版在 chat area 有文字时也调 DetectPeerImageBubble, 找到 imageRoi 喂 vision
        //   Rust 之前只走纯 text (peer_latest), 文字消息里夹图片气泡就漏识别
        //   这里补: 即使 chat_area_has_text 也跑一次 detect_peer_image_bubble,
        //          找到 → vision 也喂图 → ReplyPipeline 把图片描述拼 user_text
        if !peer_latest.is_empty() {
            let peer_bubble = crate::image_detect::detect_peer_image_bubble(
                &cap.bgr, w, h,
                crate::image_detect::ChatArea {
                    left: roi.left,
                    right: roi.right,
                    top: roi.top,
                    bottom: roi.bottom,
                }
            );
            if let Some(bubble) = peer_bubble {
                // A11-A(老板 9/2 17:15 拍板 "看图直答"): 文字+图片混合 — 跳过 vision 描述,
                //   气泡 PNG 直传主 LLM (peer_latest 保留文字 + [配图] 占位)
                crate::runtime_log::info(&format!(
                    "[watcher] 步骤5.6: 文字+图片混合, 找到图片气泡 rect=({},{}) {}x{}, PNG 直传主 LLM (A11-A)",
                    bubble.rect.0, bubble.rect.1, bubble.rect.2, bubble.rect.3
                ));
                peer_latest = format!("{}\n[配图]", peer_latest);
                bubble_png_for_llm = Some(bubble.png_bytes.clone());
            }
        }
    }

    // 6) 提取 chat title (老板 8/25 17:30+ 拍板 A: 用 roi.top 动态阈值, 对标 .NET ExtractChatTitle L1093 titleYMax=info.TopY)
    //    v5.3.8 老板 8/27 00:46+ 拍板: 删防抖 (用户连发同内容会漏回复), 2 轮内部由 row1_hash 退出机制接管
    //    v5.4.4 (老板 8/29 11:44+ 拍板 D): nav_blocks 来自 4.7 纯过滤 (无二次 OCR), extract_chat_title 的 Y/X filter 保留为防御性二次校验
    let chat_title = if vision_used {
        // vision 路径已提前拿过 title (nav bar)
        extract_chat_title(&nav_blocks, roi.top, w)
    } else {
        extract_chat_title(&nav_blocks, roi.top, w)
    };

    // A12-2A(老板 9/2 18:13 拍板): OCR 标题杂质归一化 — 单点收口
    //   runtime.log 17:01:10 实锤 '张女士目、'; contains 白名单侥幸过, 但 history/profile/
    //   context/save_last_reply 5 个持久化 key 按原始标题分裂 (画像断层+死循环防线减弱)
    //   归一后再进 LAST_CHAT_TITLE 缓存 / 黑名单 / 群聊检测 / pipeline / 前端显示, 全链路统一
    //   P1-7 (12-04): 归一基准 = 本轮归属线的白名单 (名单已按线拆档)
    let chat_title = crate::whitelist::canonical_chat_title_for(crate::target::round_target(), &chat_title);

    // v5.9.33: 记本轮现场 (chat + 对方最新) 供失败路径落 msg_trace —— 见 ROUND_CONTEXT 注释
    remember_round_context(&chat_title, &peer_latest);

    // P6: 记住本次成功拿到的标题, 供后续图片消息 (nav 区无文字) 兜底
    // 仅缓存真实标题, 不缓存 '?' 之类的占位符
    // P2-13 (12-04): 按线写自己的槽, 另一线兜底不再拿到串线标题
    if !chat_title.is_empty() && chat_title != "?" {
        set_last_chat_title_for(crate::target::round_target(), &chat_title);
    }

    crate::runtime_log::info(&format!("[watcher] 步骤6: chat_title='{}' (v5.4.4 整图过滤, nav_blocks={} 个)", chat_title, nav_blocks.len()));

    // 6.5) v5.6.0 (老板 9/6 拍板): 连发消息合并窗口 (铁律: 一个消息音锁定一个回复)
    //   问题: 同一会话客户连发几条, AI 每条各开火一次 (回得比人快、比人碎)。
    //     mpsc 串行队列保证"每条必回"但不会把同一会话的"一波"合成"一条"。
    //   做法: 本轮处理期间只要出现过新触发 (计数比轮初大), 就等 quiet 后重截图 + 重 OCR,
    //     把 peer_latest/blocks/cap 换成最新 (多条堆叠时 pipeline TextDiffer 拼行逻辑自然接住)。
    //   ⚠ 会话锁定 (老板 9/6 追加): 合并只允许发生在"同一个会话"。重截图后先重新识别
    //     会话标题, 只有与本轮锚点 chat_title 完全一致才继续吸收新消息; 标题变了 =
    //     另一个人的消息把前端会话切走了 → 立刻停止合并、保持本轮结果照常回复,
    //     那个人的消息由其自身触发开火的独立轮次回复。绝不跨会话串消息、绝不吞任何一条。
    //   单条零延迟: 处理期间没有新触发, 本段一毫秒都不睡。
    //   配置: config.json 顶层 "merge_window_ms" 覆盖 quiet 等待毫秒, 0 = 关闭; 缺省 1500。
    {
        const MERGE_QUIET_DEFAULT_MS: u64 = 1500;
        const MERGE_MAX_ROUNDS: usize = 3;
        let merge_ms = read_config_number("merge_window_ms").unwrap_or(MERGE_QUIET_DEFAULT_MS);
        // 会话锚点 = 本轮已识别的 chat_title (canonical)。锚点缺失 (''/ '?') 时无法证明
        // "同会话", 为守住"一音一回复"铁律, 直接不合并 (各条消息各自成轮)。
        let merge_anchor_title = chat_title.clone();
        let merge_title_ok = !merge_anchor_title.is_empty() && merge_anchor_title != "?";
        if merge_ms > 0 && merge_title_ok {
            let mut merge_round: usize = 0;
            let mut fires_seen = fires_at_round_start;
            'merge: loop {
                let fires_now = trigger_fires_total();
                if fires_now <= fires_seen {
                    break;
                }
                if merge_round >= MERGE_MAX_ROUNDS {
                    crate::runtime_log::warn(&format!(
                        "[watcher] 步骤6.5: 合并窗口到轮次上限 ({}), 按当前最新消息直接回复 (不吞不堆)",
                        merge_round
                    ));
                    break;
                }
                merge_round += 1;
                crate::runtime_log::info(&format!(
                    "[watcher] 步骤6.5: 本轮处理期间检测到新触发 (+{}), 会话 '{}' 内连发, 第 {} 轮等待 {}ms 看安静",
                    fires_now - fires_seen,
                    merge_anchor_title,
                    merge_round,
                    merge_ms
                ));
                std::thread::sleep(std::time::Duration::from_millis(merge_ms));
                // 重截图 + 重 OCR (跟步骤4同款 ROI 拼接), 先验会话再取"对方最新一条"
                let recapped = match crate::capture::capture_window(hwnd) {
                    Ok(c) => c,
                    Err(e) => {
                        crate::runtime_log::warn(&format!(
                            "[watcher] 步骤6.5: 重截图失败 ({}), 按现有结果继续", e
                        ));
                        break;
                    }
                };
                // P0-1 修复: 裁图带尺寸校验 — 尺寸变了 = 本轮几何 (w/h/roi/块坐标) 全失效,
                //   不能半信半疑地继续, 停止合并、保持本轮结果照常回复 (与"重截图失败"同处置)
                let new_roi_bgr = match build_roi_bgr(
                    &recapped.bgr, recapped.width, recapped.height, w as u32, h as u32,
                    roi.left, roi_w, ocr_top, title_band_h, split_y, roi.bottom,
                ) {
                    Ok(v) => v,
                    Err(e) => {
                        crate::runtime_log::warn(&format!(
                            "[watcher] 步骤6.5: 裁图失败 ({}), 停止合并, 按现有结果继续", e
                        ));
                        break 'merge;
                    }
                };
                match crate::ocr::ocr_run(&new_roi_bgr, roi_w, ocr_h) {
                    Ok(mut nb) => {
                        for b in nb.iter_mut() {
                            b.x += roi.left;
                            b.y = if b.y < title_band_h {
                                b.y + ocr_top
                            } else {
                                b.y - title_band_h + split_y
                            };
                        }
                        // 会话锁定校验: 重识别标题, 与本轮锚点不符 (含识别为空) → 前端会话
                        //   已被另一个人的消息切走 → 停止合并, 保持本轮 peer_latest 回复本会话,
                        //   新会话由其自身触发开火的独立轮次负责。
                        let recap_nav: Vec<OcrLine> = nb
                            .iter()
                            .filter(|b| b.y >= nav_top && b.y < nav_bot && b.x >= x_left && b.x < x_right)
                            .cloned()
                            .collect();
                        let recap_title = crate::whitelist::canonical_chat_title_for(
                            crate::target::round_target(),
                            &extract_chat_title(&recap_nav, roi.top, w),
                        );
                        if recap_title != merge_anchor_title {
                            crate::runtime_log::warn(&format!(
                                "[watcher] 步骤6.5: 会话切换 (锚 '{}' → 现 '{}'), 新触发来自他人会话, 停止合并, 本轮照常回复锚会话, 他人消息由其独立轮次回复",
                                merge_anchor_title,
                                if recap_title.is_empty() { "(空)" } else { &recap_title }
                            ));
                            break 'merge;
                        }
                        let p2 = extract_peer_latest_line(&nb, &recapped.bgr, w, h, roi.bottom);
                        if !p2.trim().is_empty() && p2.trim() != peer_latest.trim() {
                            crate::runtime_log::info(&format!(
                                "[watcher] 步骤6.5: peer_latest 更新 '{}' → '{}'",
                                peer_latest, p2
                            ));
                            peer_latest = p2;
                            blocks = nb;
                        } else if p2.trim().is_empty() && !peer_latest.trim().is_empty() {
                            // 新一波以图片/表情包收尾: 文字路拿不到 → 保留原结果交给队列下一轮图片路
                            crate::runtime_log::info("[watcher] 步骤6.5: 重 OCR 无对方文字 (可能图片消息), 按现有结果继续");
                        } else {
                            blocks = nb;
                        }
                    }
                    Err(e) => {
                        crate::runtime_log::warn(&format!(
                            "[watcher] 步骤6.5: 重 OCR 失败 ({}), 按现有结果继续", e
                        ));
                    }
                }
                fires_seen = fires_now;
            }
            if merge_round > 0 {
                crate::runtime_log::info(&format!(
                    "[watcher] 步骤6.5: 合并窗口结束 (等了 {} 轮), 会话 '{}' 最终 peer_latest='{}'",
                    merge_round, merge_anchor_title, peer_latest
                ));
            }
        }
    }

    // v5.17 (老板 8/31 18:10+ 拍板 B): OCR peer_latest vs 上次 LLM reply 比对剔除死循环
    //   sample_bubble_color 修了颜色判断 (v5.16), 但 OCR bbox 仍可能漏判 AI 自己的绿色气泡,
    //   runtime.log 18:08:28 实测: peer_latest='您好,有什么可以帮您?' (LLM 自己的回复)
    //   这里再补最后一道防线: 把 OCR 提取的文本与"该 chat 上次 LLM 回复"对比,
    //   包含关系就跳过本轮 (返回 Err 让 loop 静默)
    //   A27 逐气泡加固: 拆条 (D6) 后 OCR 可能只读到第 2/3 条气泡, 跟整条 last_reply
    //   比对不上 → 每条气泡发送时单独登记 (save_sent_bubble), 这里逐条双向包含比对
    if !peer_latest.is_empty() {
        let trimmed_peer = peer_latest.trim();
        // 防线 1: 整条 last_reply (v5.17 原有)
        if let Ok(Some(last_reply)) = crate::history_store::HISTORY.load_last_reply(&chat_title) {
            // 判定逻辑收进纯函数 `deadloop_reply_hit` (可单测): 双向包含, 反向仅在 peer≥4 字符生效。
            let trimmed_reply = last_reply.trim();
            if deadloop_reply_hit(trimmed_peer, trimmed_reply) {
                crate::runtime_log::warn(&format!(
                    "[watcher] v5.17 死循环剔除: chat='{}' peer_latest='{}' == 上次 LLM reply '{}' → 跳过本轮",
                    chat_title, trimmed_peer, trimmed_reply
                ));
                // 12-05 (老板令修「额度误判」P0): 错误串**绝不拼正文** ——
                //   正文 (客户消息/AI 上次回复) 一旦进 Err 串, 下游 humanize_skip_err 的
                //   关键词判定会被正文里的词劫持: 12-05 08:15 实锤, AI 回复正文含
                //   「额度用完…买加油包」→ 「死循环剔除」被误报成「本月额度已用完」。
                //   正文已在上一行 runtime_log 完整留档, 取证不受影响。
                return Err("peer_latest matches last LLM reply (死循环剔除)".to_string());
            }
        }
        // 防线 2 (A27): 逐气泡 — 最近 8 条已发送气泡任一命中即剔除
        if let Ok(bubbles) = crate::history_store::HISTORY.load_recent_sent_bubbles(&chat_title) {
            if crate::reply_pace::ocr_matches_any_bubble(trimmed_peer, &bubbles) {
                crate::runtime_log::warn(&format!(
                    "[watcher] A27 逐气泡死循环剔除: chat='{}' peer_latest='{}' 命中最近已发送气泡 → 跳过本轮",
                    chat_title, trimmed_peer
                ));
                // 12-05 同上: 错误串不带正文 (正文已在上一行 runtime_log 留档)
                return Err("peer_latest matches own sent bubble (逐气泡死循环剔除)".to_string());
            }
        }
        // 防线 3 (老板 9/8 拍板): 收藏定位卡片地址文本回环剔除
        //   定位卡片发出后, 地址文本会留在聊天区 → 下轮 OCR 抓到 → AI 自己回自己。
        //   9/11 发送功能已整体移除, 本防线保留: 历史会话已发出的卡片文本仍在聊天区/history.db。
        //   独立 key sent_card::{chat}, 不复用 save_sent_bubble (那个只留最近 8 条,
        //   写卡片会挤掉真实气泡, 削弱 A27 原有防线)。
        //   卡片真实地址文本拿不到 (老板拍板: 不做列表项 OCR), 落盘的是哨兵 →
        //   实际剔除靠 looks_like_address 特征判定 (地址很长, OCR 只读到片段也能命中, 防错别字)
        if let Ok(cards) = crate::history_store::HISTORY.load_recent_sent_cards(&chat_title) {
            if !cards.is_empty()
                && (crate::reply_pace::ocr_matches_any_bubble(trimmed_peer, &cards)
                    || looks_like_address(trimmed_peer))
            {
                crate::runtime_log::warn(&format!(
                    "[watcher] 9/8 定位卡片回环剔除: chat='{}' peer_latest='{}' 命中已发定位卡片/地址特征 → 跳过本轮",
                    chat_title, trimmed_peer
                ));
                // 12-05 同上: 错误串不带正文 (正文已在上一行 runtime_log 留档)
                return Err("peer_latest matches sent location card (回环剔除)".to_string());
            }
        }
    }

    // 防线 4 (v5.8.1, 老板 9/12 报 "回答有些碎 + 有重复回答前面的问题"): 语音占位文案紧窗去重
    //   v5.8.3 修正: 原按"客户文字 180s 去重"过粗 —— 9/12 14:11~14:13 实测把老板
    //   后续**同文本的新消息**也一并吞了 (peer_latest='OKOK,好的，好的。' 连跳 6 轮, 老板以为没回复)。
    //   现改为"画面没变才算重复"(见上一步 OCR 前的逐像素判定), 这里只保留语音占位这一条:
    //   占位文案每轮都相同、不代表消息身份, 13s 内刚回过本会话就不再重复发"没听清"。
    {
        let trimmed_peer = peer_latest.trim();
        let is_voice_placeholder = trimmed_peer == VOICE_UNCONVERTED_PLACEHOLDER;
        if is_voice_placeholder {
            let last_send = WATCHER
                .answered_inbound
                .lock()
                .unwrap()
                .get(&(hwnd.0 as i64))
                .and_then(|s| s.last_send);
            if let Some(ls) = last_send {
                let age = std::time::Instant::now().saturating_duration_since(ls);
                if age < std::time::Duration::from_secs(12) {
                    crate::runtime_log::warn(&format!(
                        "[watcher] v5.8.3 占位回复去重: chat='{}' {}s 前刚回复过本会话 → 不再重复发'语音没听清'占位",
                        chat_title, age.as_secs()
                    ));
                    return Err("刚回复过本会话, 跳过重复占位回复".to_string());
                }
            }
        }
    }

    // 7) pipeline 处理 (名单→dedup→KB→RAG→LLM→300→dead-loop→history)
    // v5.3 老板 8/25 17:45+ 拍板: 黑名单先查 + 群聊 @我检测, 命中直接 skip
    crate::runtime_log::info("[watcher] 步骤7: pipeline.process");
    if crate::whitelist::is_in_blacklist_for(crate::target::round_target(), &chat_title) {
        crate::runtime_log::warn(&format!("[watcher] chat='{}' 在黑名单, skip (老板 8/25 17:45+ 拍板 v5.3)", chat_title));
        crate::stats::record_blacklist_skip();
        // 老板 8/28 07:12+ 拍板: 在 Err 前 publish 带 chat 的 Skipped, 让事件流显示联系人
        publish_status(BotStage::Skipped, chat_title.clone(), "在黑名单, 跳过".to_string());
        return Err(format!("在黑名单, 跳过"));
    }
    // 2026-12-04 老板令: 人工接待停答闸 — 联系人待人工中 = 老板在个微/企微页面人工回复,
    //   AI 静默让位不抢话筒 (判定在 AI 调用之前, 硬拦截, 叮当同款思路)。
    //   3 分钟内人工没回复 → 客户再来消息时本闸自动清状态放行 (AI 接回, 老板 12-04 令)。
    //   本轮消息仍进 history (bot_reply 留空 = 待处理); 老板自己发的气泡由发送/读取路径记录。
    if crate::manual_takeover::is_pending(crate::target::round_target().key(), &chat_title) {
        crate::runtime_log::warn(&format!("[watcher] chat='{}' 待人工接待中 → AI 静默让位 (2026-12-04 老板令)", chat_title));
        let _ = crate::history_store::HISTORY.save(&chat_title, peer_latest.trim(), "", "manual_hold");
        publish_status(BotStage::Skipped, chat_title.clone(), "待人工接待中, AI 让位".to_string());
        return Err(format!("待人工接待中, AI 让位"));
    }
    // 2026-12-04 老板拍板 A: AI 互聊熔断 — 个微线与企微线互加好友时两个 AI 无限互聊
    //   (烧额度+滚雪球)。指纹 = 对方消息在复读另一条线我方 AI 的回复 (10 分钟窗);
    //   命中即静默 skip, 连续 3 次 → 该联系人自动进待人工 + 弹窗通知老板人工处置。
    {
        let line_key = crate::target::round_target().key();
        if crate::manual_takeover::self_chat_hit(line_key, &chat_title, peer_latest.trim()) {
            crate::runtime_log::warn(&format!("[watcher] chat='{}' AI 互聊检测命中 → 本轮静默 (2026-12-04 老板拍板 A)", chat_title));
            publish_status(BotStage::Skipped, chat_title.clone(), "疑似AI互聊, 本轮静默".to_string());
            return Err(format!("AI 互聊检测命中, 本轮静默"));
        }
    }
    // 群聊 @我检测: chat_title 含"群"字 → 群聊模式, 必须 OCR 消息区有 "@我的昵称" 才回
    if is_group_chat(&chat_title) {
        let my_nick = crate::whitelist::get_my_nickname();
        if my_nick.is_empty() {
            crate::runtime_log::warn(&format!("[watcher] 群聊 '{}' 但未配置 my_nickname, skip (老板 8/25 17:45+ 拍板 v5.3)", chat_title));
            crate::stats::record_group_skip();
            publish_status(BotStage::Skipped, chat_title.clone(), "群聊未配置我的昵称, 跳过".to_string());
            return Err(format!("群聊未配置我的昵称, 跳过"));
        }
        if !is_mentioned(&blocks, &my_nick) {
            crate::runtime_log::info(&format!("[watcher] 群聊 '{}' 未 @我 ('{}'), skip (老板 8/25 17:45+ 拍板 v5.3)", chat_title, my_nick));
            crate::stats::record_group_skip();
            publish_status(BotStage::Skipped, chat_title.clone(), "群聊未@我, 跳过".to_string());
            return Err(format!("群聊未@我, 跳过"));
        }
        crate::runtime_log::info(&format!("[watcher] 群聊 '{}' 检测到 @我 ('{}'), 继续", chat_title, my_nick));
    }
    // v5.8.4 (老板 9/12 "锁的问题一并解决"): 锁下沉到真正用流水线的这一处。
    //   旧版 process_once 从轮次开始就持有 PIPELINE, 而整条链只有这一行需要它
    //   → 那把锁被"截图/OCR/AI/发送 + 键鼠空闲闸(最长3分钟)"白白占着, 谁要读流水线状态都得陪等整轮。
    //   现在持锁范围 = 这一次决策 (含惰性同步白名单), 出块即释放。
    //   串行性不受影响: 轮次之间本来就有 PROCESS_LOCK (main_loop.rs) 保证"一次只有一轮"。
    let result = {
        let mut pipe = crate::main_loop::PIPELINE
            .try_lock_for(std::time::Duration::from_secs(30))
            .ok_or_else(|| {
                crate::runtime_log::err("[watcher] PIPELINE 锁 >30s 未释放, 本轮放弃 (不阻塞键鼠链)");
                "回复流水线忙 (上轮未释放), 本轮放弃".to_string()
            })?;
        crate::runtime_log::info("[watcher] 步骤7: pipeline.process (已持锁, 用完即放)");
        pipe.sync_whitelist_if_stale();
        // v5.9.8 (老板 9/18 "语音 100% 拟人"): 本轮会发语音时 (对方发语音 或 全语音模式),
        //   提前告诉 LLM 写「口语稿」(语气助词+标点停顿) — 读出来才有人味, 不然是播报腔。
        let voice_hint = {
            let vp = crate::voice::profile_load();
            crate::voice::reply_mode_of(&vp) == "all_voice" || in_voice
        };
        pipe.process_with_voice(&chat_title, &peer_latest, bubble_png_for_llm.as_deref(), voice_hint)
    };
    crate::runtime_log::info(&format!(
        "[watcher] 步骤8: pipeline action={} reason='{}' confidence={:.2} latency={}ms",
        result.action, result.reason, result.confidence, result.latency_ms
    ));
    if result.action == "skip" || result.action == "block" {
        // 老板 8/28 07:12+ 拍板: 规则跳过的原因给前端看, 但去英文内部术语
        publish_status(BotStage::Skipped, chat_title.clone(), format!("规则跳过: {}", pipeline_reason_zh(&result.reason)));
        return Err(format!("规则: {}", pipeline_reason_zh(&result.reason)));
    }
    if result.action == "dead_loop" {
        crate::stats::record_dead_loop();
        // v5.8.8 (9/13 P0-3 修复): **不再 return Err**。
        //   原实现: pipeline 步骤6 已经把 result.reply 换成拟人兜底文案
        //   (rot_pick 三个变体轮换 "这会儿有点事 晚点仔细回你" 等), 这里却直接 Err 返回
        //   → 那条文案永远发不出去 = 客户收到的是**沉默**, 兜底文案成了死代码。
        //   与产品铁律直接冲突: "100% 每条必回 / 沉默比复读更糟"
        //   (v5.38.6b 回声闸正是照这条从"拦截"改成"换说法")。
        //   现在: 兜底承接文案照常下发 (它不是复读客户原话, 是"我缓一下再聊"这类过渡句),
        //   同时保留 record_dead_loop 计数 + pipeline 内的 notify_boss_needed 告警
        //   (客户连问同题没人解决极易转差评, 真人必须知道并接手)。通知行为未改动。
        publish_status(
            BotStage::Skipped,
            chat_title.clone(),
            "客户连问同题, 已发承接回复并提醒你手动介入".to_string(),
        );
    }
    if result.action == "kb_direct" {
        crate::stats::record_kb_hit();
    }

    // 9) 发送 (input box 定位 + 剪贴板 + Ctrl+V + Enter)
    //    老板 8/27 17:14+ P0: 先剥离 [SEND_FILE:...]/[SEND_IMAGE:...] 标记,
    //    文字发送后逐个发素材文件 (之前标记无人执行 → 素材功能瘫痪)
    //    A27 (拍板 D8+D6): 节奏 + 拆条 — 25~90 字回复拆 2~3 条气泡依次发送;
    //      首条按 reply_pace 挡位打字延迟, 并保证从对方消息可见 (本轮开始) 起 ≥2s (秒回禁令);
    //      后续气泡间隔 1.5~3s 随机; 每条气泡发送后登记 sent_bubble (逐气泡回环加固);
    //      睡眠前后对触发器 fire 计数做差, 观测等待期间的排队消息
    //      (架构串行: mpsc 队列 + PROCESS_LOCK, 睡眠不吞消息, 只是延迟处理)
    let reply_text = result.reply.clone().unwrap_or_default();
    let (clean_text, mut media_refs) = crate::ai::extract_media_refs(&reply_text);
    // v5.38.8 (老板 9/10 拍板 A) 正文净化闸: LLM 把素材名当正文回时, 剥名 + 真发。
    //   真机铁证 (9/10 16:06:45): 问"发个图片看看" → 正文 "1.png" (文字 5 字, 素材 0 个) →
    //   客户收到字符串, 图一张没发。净化后: 正文不再出现内部文件名, 素材进 media_refs 真发。
    let send_lib = crate::media::media_list_send();
    let (clean_text, leaked_refs) = sanitize_reply_media_leak(&clean_text, &send_lib);
    for r in leaked_refs {
        if !media_refs.contains(&r) {
            media_refs.push(r);
        }
    }
    // ===== v5.9.15 (老板 9/20 凌晨拍板「完全让 AI 判断该发什么, 不用关键词, 应该相信 AI」) =====
    //   **关键词意图闸 (v5.38.5/v5.38.8 的代码补发) 整体移除**。
    //   死因: 9/19 22:58~22:59 对面 AI 的推销话术 "您发报价单是想看哪款呀" 被关键词
    //   判成客户索要 → 代码补发 → 71 秒误发 4 次报价单 (老板实锤)。关键词追不上话术
    //   变化, 误发的代价 (对 AI 连环、被教材学习放大) 远大于漏发。
    //   现在: 素材只由 LLM 吐 [SEND_FILE:/SEND_IMAGE:] 标记决定 (prompt 有发送库清单
    //   与"没要不主动发"铁律), 上面的 sanitize 只做"LLM 已表态要发"的格式纠偏。
    let send_text: String = if clean_text.is_empty() && !media_refs.is_empty() {
        "(给您发了一份资料, 请查收~)".to_string() // 纯素材无文字时给一句垫场话
    } else {
        clean_text
    };
    if send_text.trim().is_empty() {
        crate::runtime_log::warn("[watcher] 步骤9 FAIL: 回复内容为空");
        return Err("回复内容为空".to_string());
    }
    // v5.38.4 (老板 9/9 拍板): release 版 info 是 no-op, 素材链路必须留 WARN 级可观测日志,
    //   否则老板真机复测时无法判断"标记有没有被解析出来" (这次发字符串的排查就卡在这)
    crate::runtime_log::warn(&format!(
        "[watcher] 步骤9: 文字 {} 字, 素材 {} 个",
        send_text.chars().count(),
        media_refs.len()
    ));
    if media_refs.is_empty() && reply_text.contains("[SEND_") {
        crate::runtime_log::warn("[watcher] 步骤9: 回复含素材标记但未解析出路径 (格式异常, 标记会随正文发出)");
    }
    let bubbles = crate::reply_pace::split_bubbles(&send_text);
    // 12-04 老板令「回复需要尽量快速! 去除故意增加的延迟。链路本身时间就不确定, 不需要
    //   再人为增加耗时」: 原 pace 打字延迟 (fast 挡 1s+80ms/字+40% 抖动, 50 字干等 5~7s)
    //   与秒回禁令 2s 底整体退役 — 首条只留 ≤300ms 窗口稳定微等待 (compute 内置硬顶)。
    //   拟人感由拆条开关 (默认关) 的多气泡节奏承担, 不再拿客户等待时间换。
    let first_delay = crate::reply_pace::compute_send_delay_ms(&send_text);
    crate::runtime_log::info(&format!(
        "[watcher] 步骤9: 气泡 {} 条 (reply {} 字, 拆条开关={}, 首条延迟 {}ms, media_refs={:?})",
        bubbles.len(), send_text.chars().count(),
        crate::settings::split_bubbles(), first_delay, media_refs
    ));
    let fires_before = trigger_fires_total();
    crate::reply_pipeline::stage_mark(6); // A45 看门狗埋点: 微信发送段 (TSF/剪贴板/键鼠)
    // ============ v5.9.25 人工审核模式 (老板 9/22 深夜拍板"自动发送的开关补上") ============
    //   开关关 (默认开=老行为零感知): 纯文字轮把回复**打进微信输入框但不按回车**,
    //   桌面通知店主"过目后按 Enter 发出"。素材轮/语音轮不在此列 (边界口径 =
    //   settings::manual_stage 单测钉死): 文件通道与语音链根本不经过输入框回车,
    //   扣下来只会造成"文字说发而文件躺着"的穿帮 → 照旧自动发。
    //   ⚠ 假开关教训入档: 5.9.21 撤掉的旧"自动发送"开关是纯前端 state, 不连后端不落盘
    //   —— 本分支读的是 settings 进程权威态 (config.json 恢复), 拨了真的会停下。
    if crate::settings::manual_stage_for(crate::settings::reply_mode(), !media_refs.is_empty(), in_voice) {
        // 会话核对 (与首气泡 P0-1 同口径): LLM 那几秒老板可能切了聊天窗, 草稿不能打进别人会话。
        //   人工模式拦到切会话 → 直接放弃本轮草稿 (不降级自动发! 降级 = 把话打进老板正看的会话)
        let now_title = reidentify_chat_title_band(hwnd, roi.left, roi.right);
        if session_switched(&chat_title, &now_title) {
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤9 人工草稿: 锚 '{}' → 现 '{}' → 放弃本轮草稿 (防打进错误会话)",
                chat_title, now_title
            ));
            crate::stats::record_session_guard();
            rollback_unsent_reply(&chat_title, &reply_text, peer_latest.trim()); // v5.9.33 同上: 草稿没进框, 库里那行也不算数
            publish_status(BotStage::Skipped, chat_title.clone(), "会话已切走, 本轮草稿取消".to_string());
            return Err("会话已切走, 本轮草稿取消".to_string());
        }
        // 多气泡合并成一条多行草稿: 人工模式"一次过目一次回车"优先于拆条节奏感
        let draft = bubbles.join("\n");
        // 上一轮草稿还压框 (进程内记得; 只接管我们打进去的框) → 先清后打, 新回复覆盖旧草稿
        let had_pending = PENDING_MANUAL_DRAFT.swap(false, std::sync::atomic::Ordering::SeqCst);
        match stage_manual_draft(hwnd, &draft, had_pending) {
            Ok(()) => {
                PENDING_MANUAL_DRAFT.store(true, std::sync::atomic::Ordering::SeqCst);
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤9 人工审核: 草稿 {} 字已打进输入框未回车 (覆盖旧草稿={})",
                    draft.chars().count(),
                    had_pending
                ));
                publish_status(
                    BotStage::Waiting,
                    chat_title.clone(),
                    "回复已打进输入框，请过目后按回车发出".to_string(),
                );
                crate::reply_pipeline::notify_boss_needed(&chat_title, "有 1 条回复在输入框等你发送", "manual");
                // ⚠ 必须回 Err 不是 Ok: main_loop 收到 Ok 会 publish "已回复" (9/9 P0 教训) —
                //   草稿还没发出去, 报"已回复"就是骗店主。Err 的代价只是第 2 轮捞漏多跑一次,
                //   而该消息已被 dedup 标记 → 第 2 轮空转, 无害。trace 里这条原因反而如实可见。
                return Err("回复已打进输入框, 等你按回车发出".to_string());
            }
            // 打不进框 (窗口没了/前台被占) → 覆盖标记已消耗, 落回自动发送链 (永不丢单)
            Err(e) => crate::runtime_log::warn(&format!(
                "[watcher] 步骤9 人工草稿失败 ({}) → 本轮自动发送兜底 (永不丢单)",
                e
            )),
        }
    }
    // v5.8.18 (老板 9/14 拍板 单飞闸方案 B · 观察哨兵):
    //   发送前把"60s 内已发过的内容"取一次作基线 (整轮只读一次库, 不逐条查)。
    //   本轮内已发的气泡也累加进去 → 同一轮拆条出两条相同内容同样能被看到。
    //   **只打 WARN, 绝不拦截**: 客户连发两遍"在吗"是真实场景, 硬拦会吞真消息 (v5.8.1 已翻过车)。
    //   这条日志唯一目的是"下次再出现复读类反馈时自带铁证", 不必再整晚翻日志取证。
    let mut sent_recent_60s: Vec<String> = crate::history_store::HISTORY
        .load_recent_sent_bubbles_since(&chat_title, 60)
        .unwrap_or_default();
    for (i, bubble) in bubbles.iter().enumerate() {
        let delay_ms = if i == 0 { first_delay } else { crate::reply_pace::bubble_gap_ms() };
        if delay_ms > 0 {
            crate::runtime_log::info(&format!(
                "[watcher] 步骤9: 气泡 {}/{} 发送前等待 {}ms",
                i + 1, bubbles.len(), delay_ms
            ));
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            // 排队观测: 睡眠期间新触发的 fire 计数差 (事件进 mpsc 队列, 不会被吞)
            let queued = trigger_fires_total() - fires_before;
            if queued > 0 {
                crate::runtime_log::info(&format!(
                    "[watcher] 步骤9: 发送等待期间新增触发 {} 次, 已在 mpsc 队列排队 (PROCESS_LOCK 串行处理)",
                    queued
                ));
            }
        }
        // v5.6.1 P0-1 (老板目标模式): 发送前会话校验 — LLM 调用/首条延迟 (2~6s) 期间
        //   老板手动点开另一会话, 窗口仍在前台 (send 步骤3 前台防线拦不住), 直接发 = 把
        //   A 的回复打进 B 的聊天。重识别标题带, 与锚点不符 → 拦截发送。
        //   拦截走 Err: 前端事件流可见, 且不会把内容写进 history (不对错误会话留回复记录)。
        // 9/20 老板拍板(精简不必要的 OCR / 回复快更重要): 这次核对**只在首个气泡做一次**。
        //   旧写法把它放在气泡循环里 → 每多发一条就多一次全窗口截图 + 标题识别(OCR);
        //   而它要防的窗口 (LLM/首条延迟那几秒) 只存在于第一个气泡之前, 后续气泡之间
        //   只隔一个 bubble_gap 固定等待, 重复核对纯属拖慢回复。
        if i == 0 {
            let now_title = reidentify_chat_title_band(hwnd, roi.left, roi.right);
            if session_switched(&chat_title, &now_title) {
                let msg = format!(
                    "[watcher] 步骤9 P0-1 会话拦截: 锚 '{}' → 现 '{}', 前端会话已切走, 拦截发送 (防串聊)",
                    chat_title, now_title
                );
                crate::runtime_log::warn(&msg);
                crate::stats::record_session_guard();
                // v5.9.33 (真机 09:17 实锤): 上面那句"不会把内容写进 history"在旧实现里是**假的** ——
                //   pipeline 步骤7 生成时就已落 auto + last_reply, 拦截只是不发。不撤销的话:
                //   last_reply 会让下一轮把客户真消息误判成"我方说过的话"剔掉 (永久漏回),
                //   recent_bot_replies 还会把这条没发出去的话当"已说过"喂给 prompt。
                rollback_unsent_reply(&chat_title, &reply_text, peer_latest.trim());
                publish_status(BotStage::Skipped, chat_title.clone(), "会话已切走, 已拦截发送 (防止回复错人)".to_string());
                return Err("会话已切走, 已拦截发送".to_string());
            }
        }
        // v5.38.6b (老板 9/10 两次拍板): 回声闸 = **换个说法回, 不是拦截**。
        //   v1 跳过版实锤: 客户连发"在吗", KB 直答每次同款 8 字 → 第 2 条起全被闸 → "发任何信息都不回复"。
        //   沉默比复读更糟。现在: 命中后调 rewrite_variant 换说法 (最多 2 次), 仍相同才放行原回复。
        let recent_bubbles = crate::history_store::HISTORY
            .load_recent_sent_bubbles_since(&chat_title, 300)
            .unwrap_or_default();
        let mut bubble = bubble.clone();
        let mut bubble_rewritten = false; // v5.8.8: 改写过的文本要补一道出口净化 (见下)
        // v5.8.7 复读闸 (9/13 01:48 回声风暴实锤): 回复与对方本轮消息**归一化后完全一致**
        //   = 在原样复读对方 (OCR 回声把 AI 自己气泡当新消息, LLM 顺嘴复读) → 客户会看到
        //   自己的话被原样弹回来, 风暴滚雪球。换中性接话顶上 (绝不忘语)。
        //   归一化相等才拦 (正常承接式回复如"多少钱的话…"含对方词但不相等, 不误伤)。
        if !bubble.trim().is_empty()
            && normalize_for_echo(&bubble) == normalize_for_echo(peer_latest.trim())
        {
            let neutral = crate::ai::rot_pick(&["哈哈 是吧", "嗯嗯 是呢", "好嘞", "对的对的"]).to_string();
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤9 复读闸: 回复 '{}' 与对方本轮消息相同 → 换中性接话 '{}'",
                bubble, neutral
            ));
            bubble = neutral;
            bubble_rewritten = true;
        }
        if crate::history_store::HistoryStore::is_echo(&recent_bubbles, &bubble) {
            for attempt in 1..=2 {
                match crate::ai::rewrite_variant(&bubble) {
                    Ok(v) if !v.is_empty() && v != bubble && !crate::history_store::HistoryStore::is_echo(&recent_bubbles, &v) => {
                        crate::runtime_log::warn(&format!(
                            "[watcher] 步骤9 回声闸: 换说法 (第{}次) '{}' → '{}'",
                            attempt, bubble, v
                        ));
                        bubble = v;
                        bubble_rewritten = true;
                        break;
                    }
                    other => {
                        crate::runtime_log::warn(&format!(
                            "[watcher] 步骤9 回声闸: 换说法第{}次未果 ({:?}), {}",
                            attempt,
                            other.as_ref().map(|s| s.chars().take(20).collect::<String>()),
                            if attempt == 1 { "再试一次" } else { "放行原回复 (宁可复读不可沉默)" }
                        ));
                    }
                }
            }
        }
        // v5.8.8 (9/13 审计 P2): 改写过的文本补一道出口净化 —— 上面两道改写闸都发生在
        //   主链路三道闸(台账标记/出口闸/素材名)之后, rewrite_variant 又是新的一次 LLM 调用,
        //   可能把已办结话题带回来说, 或带出内部标记。只在改写发生时生效, 正常路径零变化。
        if bubble_rewritten {
            let before = bubble.clone();
            bubble = final_outlet_sanitize(&bubble, &chat_title, peer_latest.trim());
            if bubble != before {
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤9 改写后再净化: '{}' → '{}'",
                    before, bubble
                ));
            }
        }
        // α″: 每条气泡严格单次发送, 失败即中止+前台提示原因, 不再自动重试
        send_bubble_strict(hwnd, &bubble, &chat_title, in_voice)?;
        // v5.8.18 单飞闸观察哨兵 (方案 B): 与 60s 内已发内容完全一致 → 只告警, 不影响发送。
        //   放在这里 (发送成功之后 / 登记之前) 的原因是基线语义要准: 对比的是"之前发过的",
        //   不含本条自己。
        if sent_recent_60s.iter().any(|p| p.trim() == bubble.trim()) {
            crate::runtime_log::warn(&format!(
                "[watcher] 单飞闸观察哨兵: chat='{}' 60s 内重复发送同一内容 '{}' (仅告警不拦截 — 若客户反馈复读, 这条即铁证)",
                chat_title, bubble
            ));
        }
        sent_recent_60s.push(bubble.clone());
        // A27: 逐气泡登记 (回环加固 — OCR 下轮读到任一条都能被防线 2 剔除)
        if let Err(e) = crate::history_store::HISTORY.save_sent_bubble(&chat_title, &bubble) {
            crate::runtime_log::warn(&format!("[watcher] 步骤9: save_sent_bubble 失败 (不影响发送): {}", e));
        }
        crate::runtime_log::info(&format!(
            "[watcher] 步骤9 OK: 气泡 {}/{} 已发送 '{}'",
            i + 1, bubbles.len(), bubble
        ));
    }

    // v5.8.1: 记账 — 本轮已回复这条客户消息 (供占位紧窗判定用) + 最近发送时刻
    //   (放在文字气泡循环之后 = 真的发出去了才记, 发送被拦截/失败时不会误记账)
    remember_answered_inbound(hwnd, &chat_title, peer_latest.trim());
    // v5.9.26: 图片轮同时记"这张图回过" (指纹账) — 供下一轮放行判据排除同一张图 (all_voice 复读防护)。
    if let Some(png) = bubble_png_for_llm.as_deref() {
        remember_image_answered(hwnd, png);
    }
    // v5.9.11 (逐条回复): 画面里还有"没回过"的对方消息吗?
    //   有 → **不记本帧单飞闸**: 记了就等于宣布"这个画面处理完了", 下一轮早退会把剩下那几条
    //   一起挡掉 —— 这正是"只回了第一条"的另一半根因。全部回完才记账, 闸门照常生效防复读。
    let pending_left = {
        let msgs = extract_peer_messages(&blocks, &cap.bgr, w, h, roi.bottom, voice_icon_y.as_slice(), image_bubble.as_ref());
        let states: Vec<Option<bool>> = msgs
            .iter()
            .map(|m| {
                if m.is_voice && stalled_voice_y == Some(m.y) {
                    return Some(true); // 本轮定向转写失败过的那条: 不当候选 (防原地打转)
                }
                peer_msg_identity(&blocks, &cap.bgr, w, h, m)
                    .and_then(|id| answered_inbound_state(hwnd, &id))
            })
            .collect();
        pick_unanswered_target(&msgs, &states, ledger_nonempty(hwnd, &chat_title)).is_some()
    };
    PENDING_AFTER_REPLY.store(pending_left, std::sync::atomic::Ordering::SeqCst);
    if pending_left {
        crate::runtime_log::warn(
            "[watcher] 逐条回复: 画面里还有未回消息 → 本轮不记单飞闸帧 + 轮次循环继续补 (下一轮接着回)",
        );
    } else {
    // v5.8.3 / v5.8.10 单飞闸: 记账"回复这一刻的消息区画面" — 之后画面逐字节不变 = 同一条消息已回过 → 下一轮早退。
    //   记两帧: ①发送前 (这条客户消息的画面) ②**发送后** (我们自己气泡也画上了的画面) ——
    //   ②才是下一轮真正会看到的; 只记①的话, 我方气泡一出画面就变, 闸门永远失效 (老板实测重复回复的根因)。
    {
        let mut m = WATCHER.last_replied_frame.lock().unwrap_or_else(|e| e.into_inner());
        let e = m.entry(hwnd.0 as i64).or_default();
        e.push((frame_hash.clone(), std::time::Instant::now()));
        if e.len() > 4 {
            let rm = e.len() - 4;
            e.drain(0..rm);
        }
    }
    // 发完之后补记一帧 (等气泡渲染稳定再截, 避免抓到动画中间态)
    // 9/20 老板拍板(精简不必要等待 / 回复快更重要): 这 600ms 等待 + 一次全窗口截图原先是
    //   **同步**跑在本轮关键路径上的 —— 客户其实早已收到回复, 但本轮要卡满这 600ms 才能
    //   收尾/进入下一轮 (客户连发时直接变成下一条的等待时间)。现在整块挪到后台线程:
    //   记帧只是给"下一轮早退"用的状态, 与本轮结果无关, 晚几百毫秒记好不影响正确性
    //   (下一轮若抢在记帧前开跑, 最差退回旧行为 = 多跑一次, 不会少回)。
    //   HWND 不能直接跨线程 → 以 isize 过边界 (同 uia_send::SendHwnd 的既有做法)。
    {
        let hwnd_raw = hwnd.0 as isize;
        let w_u = w as u32;
        let h_u = h as u32;
        // build_roi_bgr 需要的坐标在 spawn 前取好 (跨线程只传 Copy 值)
        let (p_roi_left, p_roi_w, p_ocr_top, p_title_band_h, p_split_y, p_roi_bottom) =
            (roi.left, roi_w, ocr_top, title_band_h, split_y, roi.bottom);
        std::thread::Builder::new()
            .name("post-frame".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(600));
                let hwnd_bg = HWND(hwnd_raw as *mut _);
                match crate::capture::capture_window(hwnd_bg) {
                    Ok(c) => match build_roi_bgr(
                        &c.bgr, c.width, c.height, w_u, h_u,
                        p_roi_left, p_roi_w, p_ocr_top, p_title_band_h, p_split_y, p_roi_bottom,
                    ) {
                        Ok(post) => {
                            let post_hash = format!("{:x}", md5::compute(&post));
                            let mut mm = WATCHER.last_replied_frame.lock().unwrap_or_else(|e| e.into_inner());
                            let e = mm.entry(hwnd_raw as i64).or_default();
                            if !e.iter().any(|(h, _)| *h == post_hash) {
                                e.push((post_hash, std::time::Instant::now()));
                            }
                            if e.len() > 4 {
                                let rm = e.len() - 4;
                                e.drain(0..rm);
                            }
                            crate::runtime_log::warn("[watcher] 单飞闸: 已记账发送后画面 (后台线程, 不占本轮)");
                        }
                        Err(e2) => crate::runtime_log::warn(&format!(
                            "[watcher] 单飞闸: 发送后裁图失败 ({}) → 仅记发送前帧 (不致命)", e2
                        )),
                    },
                    Err(e2) => crate::runtime_log::warn(&format!(
                        "[watcher] 单飞闸: 发送后截图失败 ({}) → 仅记发送前帧 (不致命)", e2
                    )),
                }
            })
            .ok();
    }
    }

    // 9.5) 发送素材文件/图片 (老板 8/27 17:14+ 拍板: 素材 = AI 按需发给用户的文件)
    //   v5.6.1 P0-1: 文字气泡发完后会话仍可能被切走, 素材同样要过会话校验 (每个素材前查一次)
    for mref in &media_refs {
        let now_title = reidentify_chat_title_band(hwnd, roi.left, roi.right);
        // 9/28 审计 P0-4: 素材=图片/文件, 发出去**不可撤回** → 标题识别失败 (=OCR/截图失败,
        //   空串或占位符 "?") 不再按"没切走"放行, 改 fail-closed 中止 (宁可不发, 不给错人发
        //   收不回的东西)。文字气泡在同样情形下维持放行 (9/20 老板拍板"别吞回复", 且发错可
        //   人工补救) —— 两种口径的差别只在可撤回性, session_switched 的放行语义不动,
        //   由 title_unreadable 单独钉判据 + 回归测试。
        if title_unreadable(&now_title) {
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤9.5 标题不可识别 (OCR/截图失败), 拦截素材 {} (不可撤回物宁可不发)",
                mref
            ));
            crate::stats::record_session_guard();
            publish_status(BotStage::Skipped, chat_title.clone(), "当前会话识别失败, 已拦截素材发送 (防止发错人)".to_string());
            return Err("当前会话识别失败, 已拦截素材发送".to_string());
        }
        if session_switched(&chat_title, &now_title) {
            crate::runtime_log::warn(&format!(
                "[watcher] 步骤9.5 P0-1 会话拦截: 锚 '{}' → 现 '{}', 拦截素材 {} (防串聊)",
                chat_title, now_title, mref
            ));
            crate::stats::record_session_guard();
            publish_status(BotStage::Skipped, chat_title.clone(), "会话已切走, 已拦截素材发送 (防止回复错人)".to_string());
            return Err("会话已切走, 已拦截素材发送".to_string());
        }
        let abs_path = crate::media::media_abs(mref);
        let abs_str = abs_path.to_string_lossy().to_string();
        let file_name = abs_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| abs_str.clone());
        // A33 双库末闸 (老板 9/4 拍板: 物理隔绝"学习素材误发客户", 绝对不允许发生):
        // 只放行发送库 (data/media_send/) 在册素材, 学习库/编造路径一律拦截
        if !crate::media::is_sendable_ref(mref) {
            crate::runtime_log::warn(&format!("[watcher] 步骤9.5 末闸拦截非发送库素材: {}", mref));
            publish_status(
                BotStage::Skipped,
                chat_title.clone(),
                format!("素材 {} 不在发送库, 已跳过 (可在「资料 → 发送素材」里添加)", file_name),
            );
            continue;
        }
        if !abs_path.exists() {
            crate::runtime_log::warn(&format!("[watcher] 步骤9.5: 素材不存在 {}, skip", abs_path.display()));
            publish_status(
                BotStage::Skipped,
                chat_title.clone(),
                format!("素材 {} 不存在, 已跳过", file_name),
            );
            continue;
        }
        // v5.38.3 (老板 9/9 拍板): 扩展名判据加 bmp/gif/webp, 涵盖所有位图格式
        let lower_ext = abs_str.rsplit('.').next().map(str::to_ascii_lowercase);
        let is_image = mref.contains(":image")
            || matches!(
                lower_ext.as_deref(),
                Some("png") | Some("jpg") | Some("jpeg") | Some("bmp") | Some("gif") | Some("webp")
            );
        let send_result = if is_image {
            // 图片走 CF_BITMAP (老板 9/9 拍板: 跟你手动复制图片 Ctrl+V 完全一样)
            crate::input::send_image(&abs_str, hwnd)
        } else {
            // 文件走 CF_HDROP (老板 9/9 拍板: 跟你手动拖文件进微信一样)
            crate::input::send_file(&[&abs_str], hwnd)
        };
        match send_result {
            Ok(_) => {
                // 9/28 审计: 素材发送成功 = CF_BITMAP/CF_HDROP 留在剪贴板, 清 (best-effort)
                crate::input::clear_clipboard_quietly(hwnd);
                // v5.38.4 (老板 9/9 拍板): WARN 级 + 去掉内部机制名 (release 版 info 是 no-op)
                crate::runtime_log::warn(&format!(
                    "[watcher] 步骤9.5 OK: 已发送{} {}",
                    if is_image { "图片" } else { "文件" },
                    file_name
                ));
                if is_image {
                    publish_status(
                        BotStage::ImageSent,
                        chat_title.clone(),
                        format!("图片已发送: {}", file_name),
                    );
                } else {
                    publish_status(
                        BotStage::FileSent,
                        chat_title.clone(),
                        format!("文件已发送: {}", file_name),
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
            Err(e) => {
                // v5.38.3 (老板 9/9 拍板): 步骤 9.5 失败必须 publish + 改 return Err,
                //   阻断 main_loop.rs 的 publish_status(Replied), 让前端只看到 Skipped,
                //   不再像旧版一样 "看起来回复了但啥都没发" (老板原话: "你发的图片, 文件, 全部就是这样一串, 根本没有真正发过去")
                crate::runtime_log::err(&format!("[watcher] 步骤9.5 FAIL: 素材 {} 发送失败: {}", abs_path.display(), e));
                // v5.9.8 (老板 9/18 令): 给客户看的只说"哪个素材没发出去"; 技术原因进日志
                publish_status(
                    BotStage::Skipped,
                    chat_title.clone(),
                    format!("素材 {} 发送失败, 已跳过 (其余内容不受影响)", file_name),
                );
                return Err(format!("素材 {} 发送失败 (详情见运行日志)", file_name));
            }
        }
    }

    // 9.6) 收藏定位卡片发送 — 9/11 老板拍板整功能移除 (点收藏面板的坐标点击类, 出错概率高);
    //   历史已发卡片的回环剔除保留 (防线 3)。

    // 10) 计数
    *WATCHER.reply_sent_count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    crate::runtime_log::info(&format!("[watcher] reply_sent_count={}", *WATCHER.reply_sent_count.lock().unwrap_or_else(|e| e.into_inner())));

    // v5.3 统计埋点: reply 成功 + 延迟 (用 fire → now 的毫秒数)
    let latency_ms = crate::stats::millis_since_last_fire().unwrap_or(0);
    crate::stats::record_reply(latency_ms);

    Ok((chat_title, send_text.to_string()))
}

/// WindowCapture (BGR) → JPEG bytes (vision 输入用)
/// 老板 8/27 17:14+ 指出: 之前 capture.rs R/B 互换 bug 使 cap.bgr 实际是 RGB,
/// 这里直接塞 RgbImage 恰好正确 (老板说的"反色手法")。通道修复后这里必须 swap 补偿
/// P3 (老板 8/30 01:35 拍板 "按 .NET 方法对齐"): 裁 chat area ROI 转 JPEG
/// 对齐 .NET ClientWatcher.cs:541 — chatAreaRoiBgr = new Mat(bgr, new Rect(roiInfo.LeftX, 0, w, h2))
///
/// 旧版传**整窗** 953x777, 里面塞满侧边栏/输入框/历史消息 → 像素多 ~5 倍,
///   既拖慢 vision 推理, 又给模型一堆跟"最新一张图"无关的干扰。
/// 对齐后只传聊天区, 像素量降到约 1/5。
fn cap_roi_to_jpeg_bytes(
    cap: &crate::capture::WindowCapture,
    x0: u32, y0: u32, rw: u32, rh: u32,
) -> Result<Vec<u8>, String> {
    if rw == 0 || rh == 0 {
        return Err(format!("ROI 尺寸异常 {}x{}", rw, rh));
    }
    if x0 + rw > cap.width || y0 + rh > cap.height {
        return Err(format!(
            "ROI 越界 ({},{}) {}x{} > cap {}x{}", x0, y0, rw, rh, cap.width, cap.height
        ));
    }
    let cw = cap.width;
    let mut rgb = Vec::with_capacity((rw * rh * 3) as usize);
    for y in y0..(y0 + rh) {
        for x in x0..(x0 + rw) {
            let o = ((y * cw + x) * 3) as usize;
            rgb.push(cap.bgr[o + 2]); // R
            rgb.push(cap.bgr[o + 1]); // G
            rgb.push(cap.bgr[o]);     // B
        }
    }
    let img = image::RgbImage::from_raw(rw, rh, rgb).ok_or("RGB image 构造失败")?;
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Jpeg)
        .map_err(|e| format!("JPEG encode: {}", e))?;
    Ok(buf.into_inner())
}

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
/// v5.4.2 (老板 8/27 22:33+): 改用 nav bar 全宽 OCR (nav_blocks)
///   旧实现依赖 ROI 内 blocks (ROI left=280 把 '李' 字裁掉), 现在 nav bar 单独整宽 OCR, '张先生' 完整
/// v5.4.3 (老板 8/28 17:58+ 拍板 B): 子图 OCR 范围裁到标题区 (y∈[15,60], x∈[w*0.30, w*0.70])
///   跳过左侧搜索框 + 右侧按钮, filter 防御性兜底
/// 12-06 老板令 (事故: 「标题截取有问题…高度太高, 截取到了非标题区域的字」):
/// 标题块 Y/X 判据 (纯函数, 可单测)。
///
/// 根因: 旧判据只看**框顶** `b.y >= top && b.y < bot`。企微的消息区紧贴标题栏下沿
///   (老板截图实测: 标题墨迹 y∈[31,44], 首条消息「在吗」墨迹 y∈[64,71], 两者 x 还重叠),
///   OCR det 框顶只要向上扩几像素, 消息块就落进标题带 [15,60) → 被当成标题拼进去。
/// 判据演进 (5.9.86 真机实测修正):
///   ① 先改「整框在带内」→ 真机 22 条全灭 (runtime.log 实锤): det 框比墨迹大一圈,
///      标题自己的框底也常超 60, 严格判据对标题都过严 → 主路径失效、兜底刷屏。
///   ② 定稿「**框中心在带内**」: 对 det 框大小不敏感, 只要框大致对称包住墨迹就稳
///      (标题中心 ~37 ∈ 带; 消息中心 ~67 ∉ 带, 天然分开), 与拼接的同行护栏同口径。
/// 兜底 (老板红线: 标题读空 = 白名单查不到 = 漏回, 宁多字不漏回):
///   中心判据全灭时退回旧框顶判据, 绝不因收紧而把标题整个丢掉。
fn filter_title_blocks<'a>(
    blocks: &'a [OcrLine],
    top: i32,
    bot: i32,
    x_left: i32,
    x_right: i32,
) -> Vec<&'a OcrLine> {
    let strict: Vec<&OcrLine> = blocks
        .iter()
        .filter(|b| {
            let cy = b.y + b.h / 2;
            cy >= top && cy < bot && b.x >= x_left && b.x < x_right
        })
        .collect();
    if !strict.is_empty() {
        return strict;
    }
    let loose: Vec<&OcrLine> = blocks
        .iter()
        .filter(|b| b.y >= top && b.y < bot && b.x >= x_left && b.x < x_right)
        .collect();
    if !loose.is_empty() {
        crate::runtime_log::warn(&format!(
            "[title] 中心判据全灭 → 退回框顶判据 {} 块 (防标题读空漏回)",
            loose.len()
        ));
    }
    loose
}

/// 12-06 老板令: 标题块拼接的**同行**护栏 (100% DPI 像素, 调用点按 DPI 缩放)。
///   相邻块的垂直中心差超过此值 = 不在同一行 = 标题已结束, 后面是消息/图标, 不并入。
pub const TITLE_BLOCK_SAME_ROW_PX: i32 = 14;

fn extract_chat_title(nav_blocks: &[OcrLine], _roi_top: i32, w: i32) -> String {
    // 老板 8/28 17:58+ 拍板 B: 防御性 Y/X filter, 子图已按 Y+X 范围裁过, 这里再过滤一次
    // v5.6.4 (老板 9/7 拍板): 必传 w 加 X 过滤 — 之前只过滤 Y 范围, 右侧 [×][□][─] 三图标
    //   (实测约 w-110 到 w 区间) 进入 OCR 结果, PaddleOCR 把「×」识别为「目」、「、」识别为「、」,
    //   末尾多字 bug (runtime.log L93 铁证: '家电生态圈10群(465)目、' → 真名 '家电生态圈10群(465)').
    //   CHAT_TITLE_X_RIGHT_OFFSET=110 是这个窗口宽度的容差, 跟 roi_detector 的 nav 区一致
    // 12-06 老板令: 右边界不再用固定偏移, 改每帧实测 (探不到落兜底 240/自适应窗口宽)
    let top = crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_TOP);
    let bot = crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_BOTTOM);
    // v5.9.41: 标题 X 左锚 = 动态边界 + 5 (旧 CHAT_TITLE_X_LEFT=285 = 280+5 的动态化;
    //   新版微信会话列可拖动, 固定 285 在拖宽后会落进列表区读出杂讯)
    let x_left = crate::roi_detector::chat_list_left_cur() + crate::roi_detector::scaled_cur(5);
    let x_right = crate::roi_detector::chat_title_right_cur(w);
    // 12-06 老板令: 整框须在标题带内 + 空结果兜底 (见 filter_title_blocks 注释)
    let mut title_blocks: Vec<&OcrLine> = filter_title_blocks(nav_blocks, top, bot, x_left, x_right);
    title_blocks.sort_by(|a, b| a.x.cmp(&b.x));

    if title_blocks.is_empty() {
        return String::new();
    }

    // 合并 title 文字 (从左到右) — 只并入与前一标题块紧邻的块
    // 老板 9/9 拍板 (1): 右侧图标群 (免打扰铃铛 w-167 / 最小化 w-125 / 通话图标 w-137 / 箭头 w-115)
    //   离标题尾巴 ~450px, 间距阈值 60px 天然把它们挡在外面。旧实现无条件拼接所有通过
    //   X 过滤的块, OCR 把图标读成「目」「、」拼在标题尾部 (runtime.log 实锤 '张女士目、…')。
    //   阈值 60px 远小于图标间距, 又远大于标题内字间距, 对窗口缩放/DPI 变化都稳。
    const TITLE_BLOCK_MAX_GAP: i32 = 60;
    // 12-06 老板令: 追加**同行**护栏 —— 纵向中心差超阈值即停, 挡住任何"擦边进带"的下一行文字
    //   (企微首条消息与标题 x 重叠、间距为负, 单靠 gap 判据拦不住)。
    let same_row_px = crate::roi_detector::scaled_cur(TITLE_BLOCK_SAME_ROW_PX);
    let mut sb = String::new();
    let mut prev_right: Option<i32> = None;
    let mut prev_center_y: Option<i32> = None;
    for b in &title_blocks {
        let center_y = b.y + b.h / 2;
        if let Some(pr) = prev_right {
            if b.x - pr > TITLE_BLOCK_MAX_GAP {
                break; // 大间距 = 标题已结束, 后面是图标/其他区域, 不并入
            }
            if let Some(pcy) = prev_center_y {
                if (center_y - pcy).abs() > same_row_px {
                    break; // 不在同一行 = 标题已结束 (下一行是消息), 不并入
                }
            }
        }
        sb.push_str(&b.text);
        prev_right = Some(b.x + b.w);
        prev_center_y = Some(center_y);
    }
    sb.trim().to_string()
}

/// v5.3 (老板 8/25 17:45+ 拍板): 群聊检测 — chat_title 含"群"字
/// 微信个人聊天 title = "老婆"/"老板"; 群聊 title = "群名(123)"或带"群"字
fn is_group_chat(chat_title: &str) -> bool {
    chat_title.contains('群') || chat_title.contains("群聊") || chat_title.contains("Group")
}

/// 老板 8/28 07:12+ 拍板: 把 pipeline 内部英文 reason 翻成中文给前端事件流看
/// (内部 reason 仍保留英文供 runtime_log/debug 用, 这里只翻译展示用文本)
/// v5.11: 从 config.json 读 bool 开关 (缺失/解析失败 → None)
/// 用于 use_ime_inject 等可选特性开关
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn read_config_bool(key: &str) -> Option<bool> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    // 先查顶层, 再查 ai 子对象 (config.json 两种结构都兼容)
    if let Some(b) = v.get(key).and_then(|x| x.as_bool()) {
        return Some(b);
    }
    if let Some(ai) = v.get("ai") {
        if let Some(b) = ai.get(key).and_then(|x| x.as_bool()) {
            return Some(b);
        }
    }
    None
}

/// v5.6.0 (老板 9/6 拍板): 连发消息合并窗口配置读取 (config.json 顶层数字字段)
fn read_config_number(key: &str) -> Option<u64> {
    let path = crate::screenshot::data_path("config.json");
    let s = std::fs::read_to_string(&path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    v.get(key).and_then(|x| x.as_u64())
}

fn pipeline_reason_zh(reason: &str) -> String {
    let r = reason;
    // v5.8.18: 到期停发 —— 给店主看的原因里不能带 "license_expired" 这种内部代号, 直接一句话。
    if let Some(rest) = r.strip_prefix("license_expired: ") {
        return format!("套餐已到期，已停止自动回复（{}）", rest);
    }
    if r.starts_with("whitelist:") {
        // v5.30.1 (老板 9/1 00:37+ 拍板): 拿掉英文部分, 只保留中文。
        //   chat 名由 STATUS.publish 的 chat_title 参数单独传 (事件流分组头部已展示)。
        // v5.9.30 (老板 9/24 拍板"小白化"): 旧版"不在自动回复名单 (共 N 个)"是机制语 —
        //   客户看不懂"名单", 也无处可点。新文案直接指路: 事件行下方有「让它自动回」按钮,
        //   报错现场即设置现场。原始英文 reason 仍完整落 runtime.log/msg_trace (取证不受影响)。
        let count_zh = if r.contains("empty (most strict") {
            "还没设置自动回复的人"
        } else {
            "新面孔"
        };
        return format!("{} — 点下方「让它自动回」就开始回；不想回点「不回复它」", count_zh);
    }
    if r.starts_with("dedup_SkipDuplicate") {
        return "60 秒内已回复相同内容".to_string();
    }
    if r.starts_with("dedup_SkipCooldown") {
        return "冷却期内, 跳过".to_string();
    }
    if r.starts_with("dedup_SkipShortConfirm") {
        return "短确认跳过".to_string();
    }
    if r.starts_with("kb_direct:") {
        return "知识库直接命中".to_string();
    }
    if r.starts_with("kb_inprompt:") {
        return "知识库提示已加入".to_string();
    }
    // 12-02 (老板令「额度用完就不能自动回复了」): 撞墙停发的事件流文案 ——
    //   店主看得懂"额度用完"+知道下一步 (充值/升级), 不出现英文代号, 不再写"下周自动恢复"
    //   (周额度已取消)。
    if r.contains("quota_exhausted") {
        return "本月额度已用完, 已停止自动回复 — 购买加油包或升级套餐后立即恢复".to_string();
    }
    if r.contains("quota_daily") {
        return "今日回复已达上限, 明天自动恢复".to_string();
    }
    if r.contains("llm_fallback_mock") {
        return "AI 调用失败, 已用兜底回复".to_string();
    }
    if r.contains("dead_loop") {
        // v5.8.8 (9/13 P0-3): 不再是"暂停" —— 已改为发承接回复 + 提醒真人介入
        return "客户连问同题, 已发承接回复".to_string();
    }
    // 兜底: 透传原 reason (避免英文术语直接外露, 至少去掉典型关键词)
    r.replace("skip", "跳过")
        .replace("block", "拦截")
        .replace("pipeline", "规则")
        .to_string()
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

/// v5.38.5: 系统级距最后一次真实键鼠输入的毫秒数 (委托 input.rs 的 GetLastInputInfo 单点)
///   查询失败返回 u32::MAX = 当作久未活动 (不阻塞回复, 每条必回优先级更高)
fn human_idle_ms() -> u32 {
    crate::input::system_idle_ms()
}

/// v5.38.6 (老板 9/10 三报②): 键鼠闸判据纯函数 (可单测)。
///   bot 自己的 SendInput 会刷新系统"最后输入时间"(GetLastInputInfo 是系统级, 不分谁打的),
///   旧判据 `since_self > 500ms` 在一轮处理的 OCR/LLM 等待期 (两次注入间隔 0.5~12s) 必然误判
///   "老板在用电脑" → 每轮白挂 12s+, 老板"我没动鼠标它老说检测到"的实锤。
///   新判据: 有最近输入 且 **那次输入不是 bot 注入的** —— bot 注入后 t 时刻查询时
///   idle≈t 且 since_self≈t (两者同源), 只给 300ms 归零误差; 真人输入会落在 bot 上次注入
///   之后 → idle < since_self, 差距立判。老板拍板优先级: AI 回复微信优先, 人工会给 AI 让路,
///   交错瞬间 (老板刚动、bot 也刚注入) 按-bot-处理放行, 宁可少暂停不误停。
fn is_human_recent(idle_ms: u32, since_self_ms: u32) -> bool {
    const HUMAN_ACTIVE_WINDOW_MS: u32 = 5_000; // v5.8.14 (老板 9/14 拍板 B 档放宽): 12s 过激, 5s 足够识别真人当前操作
    idle_ms < HUMAN_ACTIVE_WINDOW_MS && since_self_ms > idle_ms.saturating_add(300)
}

/// v5.8.20 (老板 9/15 拍板"信息来了以后 100% 必须马上反应, 可以抢鼠标"):
///   有界等待"老板停手" —— **只**用在发送步骤6 的回车带 (见 send_reply_to_wechat)。
///   v5.38.5 的轮首让路闸 (hold_for_human_activity) 已按老板拍板整体删除: 它会在阶段1
///   把整轮按住最长 180s, 连"点任务栏/双击绿圆"都不发生 = 老板看到的"来信息没反应"。
///   这里为什么还要等: 回车是唯一会把**输入框里已有的内容**发出去的动作 —— 框里此刻既有
///   我们注入的回复, 也可能有老板正在打的半截话, 混在一起发出去就是把老板的草稿给客户看。
///   所以: 清框 (绝不留他的字) → 等他自己停手 (上限 15s, 有界不无限挂) → 重注入我们的回复
///   → 回车。期间每 500ms 刷一次 stage 心跳 (看门狗 120s 报警 / 420s 自愈不会把这段
///   正常等待误判成卡死自愈重启)。等不到空闲也照常往下走 (第二次判据仍会拦 Enter)。
/// v5.9.13 纯函数 (可单测): 回车带放行判定 — 已过首查静默窗 且 当前判"老板没在动"。
///   v5.9.13 (老板 9/19 晚 实锤"等了 0ms 就放行"): 清框/残段补完的 SendInput 会把系统
///   idle 和 since_bot_last_inject **同时**打到 ≈0 (is_human_recent 的 300ms 归零误差是按
///   "单次注入"设计的, 连续多次 bot 输入会反复刷新), 于是清框后第一次查询必然判出
///   "老板已停手 (等了 0ms)" —— 真机日志 19:16:55.074 "真人工 0s 前动过键鼠 → 不回车"
///   → 55.253 "已停手 (等了 0ms) 继续发送", 179ms 内不可能自然停手, 实为 bot 自己的
///   清框输入伪装的假空闲, 而老板当时正在打字。修: 静默满 PAUSE_MIN_QUIET_MS 才开始放行。
const PAUSE_MIN_QUIET_MS: u64 = 1_200;
fn pause_gate_ok(elapsed_ms: u64, human_recent: bool) -> bool {
    elapsed_ms >= PAUSE_MIN_QUIET_MS && !human_recent
}

fn wait_for_human_pause() {
    const MAX_WAIT_MS: u64 = 15_000;
    let t0 = std::time::Instant::now();
    loop {
        let elapsed = t0.elapsed().as_millis() as u64;
        if pause_gate_ok(elapsed, is_human_recent(human_idle_ms(), crate::input::since_bot_last_inject_ms())) {
            crate::runtime_log::warn(&format!(
                "[send] 回车带: 老板已停手 (等了 {}ms), 继续发送",
                elapsed
            ));
            return;
        }
        if elapsed >= MAX_WAIT_MS {
            crate::runtime_log::warn(&format!(
                "[send] 回车带: 等老板停手已 {}s 仍不空闲 → 有界放行 (不像旧闸无限挂)",
                MAX_WAIT_MS / 1000
            ));
            return;
        }
        crate::reply_pipeline::stage_mark(6); // 心跳: 发送段仍在推进 (看门狗据此不误判)
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}


/// source_ref ("kind:relative/path") → 相对路径部分 (sanitize 净化闸用)
fn item_rel(it: &crate::media::MediaItem) -> Option<String> {
    let rel = it.source_ref.splitn(2, ':').nth(1).unwrap_or("");
    if rel.is_empty() {
        None
    } else {
        Some(rel.to_string())
    }
}

/// v5.38.8 (老板 9/10 拍板 A): 正文净化闸 — 回复正文里出现发送库素材名时两种处置:
///   a) 出现全名 (带扩展名, 如 "1.png") → 从正文剥离 + 转成发送标记。
///      真机铁证 (9/10 16:06:45): 老板问"发个图片看看", LLM 正文就写 "1.png"
///      (当日志"文字 5 字, 素材 0 个") → 客户收到一串文件名, 图一张没发。
///   b) 只出现主名 (如 "自拍照") 且句中有发送动词 → 正文不动, 只补发。
///      铁证 (9/10 16:03): AI 说"自拍照发您啦"却什么都没发 → 说了就得真发。
///   只认发送库 (A33 双库铁律: 学习库素材永不外发)。
fn sanitize_reply_media_leak(
    text: &str,
    send_lib: &[crate::media::MediaItem],
) -> (String, Vec<String>) {
    let mut cleaned = text.to_string();
    let mut refs: Vec<String> = Vec::new();
    for it in send_lib {
        let rel = match item_rel(it) {
            Some(r) => r,
            None => continue,
        };
        let full = it.filename.trim();
        if full.is_empty() {
            continue;
        }
        // v5.9.15 (老板拍板「相信 AI」): 只保留全名形态的格式纠偏 — LLM 把内部文件名
        //   写进正文基本就是要发那一份, 转成标记真发。旧 b) 分支 (主名+发送动词→补发)
        //   删除: "需要的话给您发自拍照"这类假设/引用句也会被关键词强发 = 意图闸同款病。
        if cleaned.contains(full) {
            cleaned = cleaned.replace(full, " ");
            if !refs.contains(&rel) {
                refs.push(rel);
            }
        }
    }
    // 剥离后清掉空行/纯标点行 (纯文件名回复会变空串 → 上层自动补一句垫场话)
    let tidied: String = cleaned
        .lines()
        .map(|l| l.trim())
        .filter(|l| l.chars().any(|c| !" \t，,。.、!！?？~～-—:：;；".contains(c)))
        .collect::<Vec<_>>()
        .join("\n");
    (tidied, refs)
}

/// v5.9.33 (真机 09:17 实锤): 会话闸拦下发送时, 撤销 pipeline 在步骤7 就已经落库的
///   "本轮回复"记录 —— 那条回复**从未发出**, 留在库里会成为下一轮的死循环剔除依据
///   (把客户真消息误剔 = 永久漏回)。失败只 WARN, 排障设施不得反过来影响主链。
fn rollback_unsent_reply(chat_title: &str, reply_text: &str, user_msg: &str) {
    match crate::history_store::HISTORY.rollback_unsent_reply(chat_title, reply_text, user_msg) {
        Ok(0) => {} // 没有匹配行 = 本来就没写 (如缓存路径已发过), 正常
        Ok(n) => crate::runtime_log::warn(&format!(
            "[watcher] 拦截后撤销未发出的回复记录 {} 行 (chat='{}' — 防 next轮 死循环误剔): '{}'",
            n,
            chat_title,
            reply_text.chars().take(24).collect::<String>()
        )),
        Err(e) => crate::runtime_log::warn(&format!(
            "[watcher] 撤销未发出回复记录失败 (不影响拦截本身): {}",
            e
        )),
    }
}

/// v5.6.1 P0-1 (老板目标模式 9/7): 会话切换判定 (纯函数, 可单测)
///   锚点与当前标题都可识别 (非空非 '?') 且不相等 → 前端会话已被切走。
///   锚点不可识别 (''/ '?') → 无法证明切走, 放行 (每条必回优先级更高);
///   当前标题不可识别 (OCR 瞬时抖动) → 不判切走, 放行 (窗口级防线 = send 前台校验仍在)。
/// P13-A (老板 8/30 拍板"发送前 OCR 二次校验取消") 不违背: 那条撤的是"校验消息新旧"
///   (人类客服也回上一条话题); 这里只校验"会话身份", 不碰消息内容, 是 9/6 合并窗口
///   会话锁定铁律 ("绝不跨会话串消息") 延伸到发送瞬间。
///
/// v5.9.33 (老板 9/26 实报"提示会话已切走, 没有切走啊"): 比较**身份**而非**字节**。
///   真机事故: 同一会话被两次 OCR 读成 '张文宇' / '张文字' (宇/字 形近), 4/4 判切走,
///   该联系人当天回复全被丢。旧判据是严格字符串相等 → 一个字的 OCR 抖动就吞掉整轮回复。
///   现在: 两侧先过 canonical_chat_title (与白名单/画像同一口径) 再比 ——
///     · 名单能唯一定位到同一个名字 (含形近字, 如 '张文字'→'张文宇') → 判同一会话;
///     · 名单为空 / 两个不同客户 → 归一后仍不等 → 照常判切走 (防串聊核心场景不削弱);
///     · '张女士' vs '王先生' 这类真切换 → 依旧拦。
/// v5.9.33 (原会话判据, 比对逻辑**未改**): 为什么这里不自己做 OCR 抖动归一 ——
///   三个调用点的两侧取值**都已经过 canonical_chat_title**:
///     · 锚点: 步骤6 `let chat_title = canonical_chat_title(...)` (本函数上方);
///     · 现值: reidentify_chat_title_band 末尾 `canonical_chat_title(&extract_chat_title(...))`。
///   所以抖动归一的正确落点是 canonical_chat_title 本身 (v5.9.33 已在 whitelist.rs 加形近字规则),
///   在这里再加一层会**引入新风险**: canonical 的"尾部杂质"规则会把 '张女士2' 归成 '张女士',
///   于是"从张女士切到张女士2"这种真切换被判成同一会话 = 串聊 (watcher 里
///   test_session_switched_different_title 正是钉这条的, 第一版实现把它跑红了才拆出来)。
///   结论: 判据保持"两侧归一值严格相等", 容错全部下沉到 canonical 层 —— 那里有精确命中短路和
///   形近字表白名单双重护栏, 不会把两个真实客户并成一个。
fn session_switched(anchor: &str, current: &str) -> bool {
    let a = anchor.trim();
    let c = current.trim();
    if a.is_empty() || a == "?" {
        return false;
    }
    if c.is_empty() || c == "?" {
        return false;
    }
    a != c
}

/// 9/28 审计 P0-4: 「当前标题根本读不出来」判据 (截图/OCR 失败 → 空串; 占位符 "?")。
///   与 session_switched 的区别 = 语义故意相反: session_switched 里"读不出"算没切走
///   (文字放行, 9/20 老板拍板不吞回复); 素材/不可撤回物发送方必须把"读不出"当**中止信号**。
///   单独成函数是为了钉死这条: 未来谁改 session_switched 的空串语义, 不会顺手把素材闸改松。
fn title_unreadable(current: &str) -> bool {
    let c = current.trim();
    c.is_empty() || c == "?"
}

/// v5.6.1 P0-1: 发送前重识别当前会话标题 (轻量版 — 只 OCR 标题带 ~60 行, 不做整轮 OCR)
///   坐标系: 子图 (x_sub, y_sub) → 原窗口 (x_sub + roi_left, y_sub + CHAT_TITLE_Y_TOP)
///   失败 (截图/OCR 异常) 返回空串 = "当前不可识别" → session_switched 放行, 不吞回复
pub(crate) fn reidentify_chat_title_band(hwnd: HWND, roi_left: i32, roi_right: i32) -> String {
    let cap = match crate::capture::capture_window(hwnd) {
        Ok(c) => c,
        Err(_) => return String::new(),
    };
    let w = cap.width as i32;
    // v5.8.9: 60 也是 100% DPI 实测值 → 按当前会话 DPI 缩放 (96 DPI 下恒为 60)
    let band_h: i32 = crate::roi_detector::scaled_cur(60);
    let band_top = crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_TOP);
    let band_bot = band_top + band_h;
    let band_w = roi_right - roi_left;
    if band_w <= 0 {
        return String::new();
    }
    let mut band = Vec::with_capacity((band_w * band_h * 3) as usize);
    for y in band_top..band_bot.min(cap.height as i32) {
        let row_start = ((y * w + roi_left) * 3) as usize;
        let row_end = row_start + (band_w * 3) as usize;
        if row_end > cap.bgr.len() {
            return String::new();
        }
        band.extend_from_slice(&cap.bgr[row_start..row_end]);
    }
    // v5.9.34 (老板 9/26 拍板 方案A): 标题墨芯只有 12px, 「宇/字」这类宝盖头形近字在
    //   亚像素渲染相位差下会被 rec 崩向错字 (9/26 实测: 真机 张文字 4/4 全错, 合成矩阵
    //   原生档 7/9)。2× 放大后 rec 拿到更多边缘像素, 矩阵 9/9 全对, 耗时无差 (det 恒压
    //   max_side_len=540, 放大不加推理量)。失败 → 降级原生档, 绝不因提准步骤吞回复。
    let (band_ocr, ocr_w, ocr_h_up) = match crate::ocr::upscale_band_2x(
        &band,
        band_w,
        band_bot.min(cap.height as i32) - band_top,
    ) {
        Ok((buf, nw, nh)) => (buf, nw, nh),
        Err(e) => {
            crate::runtime_log::warn(&format!(
                "[watcher] 窄带 2× 放大失败 (降级原生档): {}",
                e
            ));
            (
                band,
                band_w,
                band_bot.min(cap.height as i32) - band_top,
            )
        }
    };
    let upscaled = ocr_w != band_w; // 放大成功 = 输出坐标需要除回 2
    let blocks = match crate::ocr::ocr_run(&band_ocr, ocr_w, ocr_h_up) {
        Ok(b) => b,
        Err(_) => return String::new(),
    };
    // v5.9.41: 标题 X 左锚 = 动态边界 + 5 (旧 CHAT_TITLE_X_LEFT=285 = 280+5 的动态化;
    //   新版微信会话列可拖动, 固定 285 在拖宽后会落进列表区读出杂讯)
    let x_left = crate::roi_detector::chat_list_left_cur() + crate::roi_detector::scaled_cur(5);
    // 12-06 老板令: 标题右边界每帧实测 (探不到落兜底)
    let x_right = crate::roi_detector::chat_title_right_cur(w);
    let mapped: Vec<OcrLine> = blocks
        .iter()
        .map(|b| {
            // 放大档: OCR 坐标在 2× 图上, 除回 2 再平移回窗口坐标
            let (bx, by, bw2, bh2) = if upscaled {
                (b.x / 2, b.y / 2, b.w / 2, b.h / 2)
            } else {
                (b.x, b.y, b.w, b.h)
            };
            OcrLine {
                text: b.text.clone(),
                confidence: b.confidence,
                x: bx + roi_left,
                y: by + band_top,
                w: bw2,
                h: bh2,
            }
        })
        .collect();
    // 12-06 老板令: 整框须在标题带内 + 空结果兜底 (与主链同一判据, 见 filter_title_blocks)
    let nav: Vec<OcrLine> = filter_title_blocks(
        &mapped,
        crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_TOP),
        crate::roi_detector::scaled_cur(crate::roi_detector::CHAT_TITLE_Y_BOTTOM),
        x_left,
        x_right,
    )
    .into_iter()
    .cloned()
    .collect();
    // P1-7: 归一基准按本轮归属线 (本函数只在轮内被调用 — 被动链 process_one_round /
    //   定时链 proactive_send 均已持 PROCESS_LOCK + 钉线; 探针链读到默认个微 = 旧行为)
    crate::whitelist::canonical_chat_title_for(
        crate::target::round_target(),
        &extract_chat_title(&nav, band_top, w),
    )
}

/// 发送回复到微信输入框 (对标 alpha9 WechatDemoSender.SendTextAsync L142-217)
/// 流程: 定位 input box → 点击 → 剪贴板 → Ctrl+V → Enter
/// P13-A 已删 (老板 8/30 22:46 拍板): 发送前 OCR 二次校验取消
///   理由: 人类客服也这样 — 回复的是上一条问题, 新问题下一条继续回复 (事件驱动会触发第二次处理)
///   v5.6.1 P0-1: 该拍板不覆盖"会话身份"校验 — 步骤9 每条气泡发送前由调用方
///   verify_send_session 校验 chat_title 锚点 (只防串聊, 不校验消息新旧)
/// v5.9.4 流式打字编排 (老板 9/17 拍板: "执行, 不怕慢. 要的就是模拟真人.
///   速度尽量极速, 减少停顿") — 把人回复像真人一样一拍一拍敲进微信输入框。
///
/// 返回值:
///   None        = 未走流式 (开关关 / 回复只一拍 / 探针拍失败) → 调用方走整段旧路径,
///                 此刻输入框**零字符**, 行为与旧版完全等价, 无残留
///   Some(Ok(_)) = 全文已逐拍注完 (或中途失败后**一次性补完残段** — TSF 插入在光标处,
///                 天然拼接不重字), Enter 由调用方步骤6 走既有回车带护栏
///   Some(Err)   = 中途断且 3 次补完仍败 → 尽力 clear_input_box 清残留, 本轮不发送
///
/// 护栏:
///   ① 探针拍先行: 失败面从"全文重发竞态"缩到 2~4 字未注 (框空回退)
///   ② 每拍前查 is_human_recent: 老板近 5s 动过真键鼠 (TSF 注入不更新
///      GetLastInputInfo, 判据只认真人) → 立即放弃节奏、一次性补完剩余全文
///      —— "绝不丢单"优先于"拟人节奏"
///   ③ 补完也失败 → 清框 (v5.8.14 原语, 内含严格前台闸) + 不发送; 绝不把半截话
///      或"半截+下轮堆叠"发给客户
fn typing_stream_inject(content: &str, wechat_pid: u32) -> Option<Result<usize, String>> {
    if !crate::tsf_client::TYPING_STREAM_ENABLED {
        return None;
    }
    let plan = crate::tsf_client::plan_typing_rhythm(content, &crate::emoji_codes::load_whitelist());
    if plan.len() < 2 {
        return None; // 一拍到位 = 旧路径一次提交即可
    }
    // ① 探针拍
    match crate::tsf_client::submit_text_via_tsf(&plan[0].0, wechat_pid) {
        crate::tsf_client::TsfResult::Committed => {}
        other => {
            // R2 观测项 (二轮审计 9/29): 3s 硬超时是"弃线程"语义 — DLL 内部 submit 线程被遗弃
            //   但仍可能晚些时候 commit 进输入框, "框内零字符"的假设对 TransportError 不成立;
            //   回退整段提交后框内变 "探针内容+整段内容", 步骤6 回车把重复拼接文本发给客户。
            //   回退前清一次框兜底 (幂等 ~50ms); 老板正接管键鼠时跳过 — 绝不删老板正在打的字。
            if !is_human_recent(human_idle_ms(), crate::input::since_bot_last_inject_ms()) {
                let _ = crate::input::clear_input_box();
            }
            crate::runtime_log::warn(&format!(
                "[send] 流式打字探针拍未成 ({:?}) → 清框后回退整段一次提交 (弃线程晚到 commit 风险已兜)",
                other
            ));
            return None;
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(plan[0].1));
    for idx in 1..plan.len() {
        // ② 老板动键鼠 = 拟人让位于绝不丢单: 剩余全文一次性补完
        if is_human_recent(human_idle_ms(), crate::input::since_bot_last_inject_ms()) {
            let rest: String = plan[idx..].iter().map(|(t, _)| t.as_str()).collect();
            crate::runtime_log::warn(&format!(
                "[send] 流式打字中检测到真人操作 → 剩余 {} 字一次性补完 (保回复不保节奏)",
                rest.chars().count()
            ));
            return Some(finish_stream(rest.as_str(), wechat_pid, idx));
        }
        let (tok, gap) = (&plan[idx].0, plan[idx].1);
        match crate::tsf_client::submit_text_via_tsf(tok, wechat_pid) {
            crate::tsf_client::TsfResult::Committed => {
                std::thread::sleep(std::time::Duration::from_millis(gap));
            }
            other => {
                let rest: String = plan[idx..].iter().map(|(t, _)| t.as_str()).collect();
                crate::runtime_log::warn(&format!(
                    "[send] 流式打字第 {}/{} 拍断 ({:?}) → 补完剩余 {} 字",
                    idx + 1,
                    plan.len(),
                    other,
                    rest.chars().count()
                ));
                return Some(finish_stream(rest.as_str(), wechat_pid, idx));
            }
        }
    }
    Some(Ok(plan.len()))
}

/// 流式中途失败/提前收尾: 把剩余全文补完 (3×200ms 有界重试)。
/// 全败 → 尽力清框并报错本轮不发。返回 Some(Ok)=注完, Some(Err)=放弃本轮。
fn finish_stream(rest: &str, wechat_pid: u32, beats_done: usize) -> Result<usize, String> {
    for attempt in 1..=3u32 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if let crate::tsf_client::TsfResult::Committed =
            crate::tsf_client::submit_text_via_tsf(rest, wechat_pid)
        {
            crate::runtime_log::warn(&format!(
                "[send] 流式打字残段补完成功 (第 {} 次, {} 字, 零重字拼接)",
                attempt,
                rest.chars().count()
            ));
            return Ok(beats_done + 1);
        }
    }
    // 极端: 框里挂着我们打的半截话且补不进去。清框后本轮放弃 (回车带护栏不会放行半截话)。
    match crate::input::clear_input_box() {
        Ok(()) => crate::runtime_log::err(&format!(
            "[send] 流式打字断链且补完失败 → 已清空输入框, 本轮不发送 (前 {} 拍的字不会发给客户)",
            beats_done
        )),
        Err(e2) => crate::runtime_log::err(&format!(
            "[send] 流式打字断链且清框失败 ({}): 输入框可能残留已注文字! 本轮不发送, 请检查",
            e2
        )),
    }
    Err("流式打字中途断链 (TSF 管道不可达), 本条未发送 (消息保留, 下轮自动重试)".to_string())
}

// ==================== v5.9.42 定时主动发送 (老板 9/28 拍板) ====================
// 与被动回复链完全分开的精简外发入口: **不复用 process_one_round** (被动链 90% 步骤
// 与全部护栏建立在"有一条来自对方的消息"前提上)。串行性: 与被动回复轮共用 PROCESS_LOCK。
// 切会话六步生产化自 live_send_image_to_filehelper (真机验证过的原型):
//   点顶部搜索框 → 粘贴名字 → 等 2500ms → (选择阶梯, 见 open_chat_by_name) → 标题核对。

/// 读当前会话标题 (截图 → ROI → 标题带 OCR)。读不出 = None (调用方 fail-closed)。
fn current_chat_title(hwnd: HWND) -> Option<String> {
    let cap = crate::capture::capture_window(hwnd).ok()?;
    let gray = image::GrayImage::from_raw(cap.width, cap.height, cap.gray.clone())?;
    let roi = crate::roi_cache::ROI_CACHE
        .get_or_detect(&gray, hwnd.0 as i64)
        .ok()?;
    let t = reidentify_chat_title_band(hwnd, roi.left, roi.right);
    if t.trim().is_empty() {
        None
    } else {
        Some(t)
    }
}

/// OCR 标题是否就是目标联系人 (归一比对, **不用 contains** — 弱匹配 = 给错人发消息的事故源)。
/// 归一走白名单同一套护栏 (精确命中短路 + ≤2 尾部杂质 + 形近字唯一候选)。
fn title_matches_target(title: &str, name: &str) -> bool {
    let t = title.trim();
    let n = name.trim();
    if t.is_empty() || n.is_empty() {
        return false;
    }
    if t.to_lowercase() == n.to_lowercase() {
        return true;
    }
    // P1-7 (12-04): 归一基准按本轮归属线 (本函数只在轮内被调用 — 被动链 process_one_round /
    //   定时链 proactive_send 均已持 PROCESS_LOCK + 钉线; 探针链读到默认个微 = 旧行为)
    let names: Vec<String> = crate::whitelist::get_whitelist_for(crate::target::round_target());
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let ct = crate::whitelist::canonical_chat_title_with(t, &refs);
    let cn = crate::whitelist::canonical_chat_title_with(n, &refs);
    ct.to_lowercase() == cn.to_lowercase()
}

/// v5.9.42b (老板 9/28 真机反馈): 搜索词映射。
///   「文件传输助手」搜全名在微信下拉里排不到第一行, 搜「文件传输」才置顶;
///   其他人名全名正常 (老板原话)。只改搜索词, 标题核对仍用全名。
fn search_query_for(name: &str) -> String {
    if name.replace(' ', "").contains("文件传输助手") {
        "文件传输".to_string()
    } else {
        name.to_string()
    }
}

/// v5.9.42b 失败存证: 把主窗截图落 data/sched_fail_*.png (PrintWindow 不含下拉弹层,
///   但能钉死"当时停在哪个会话"这类争议, 不再靠猜)。失败只 WARN 不影响主流程。
///   联系人名可能含 Windows 非法文件名字符 (/ \ : * ? " < > |), 一律换成 _ 再拼名。
fn dump_sched_fail_shot(hwnd: HWND, name: &str, attempt: u32) {
    if let Ok(cap) = crate::capture::capture_window(hwnd) {
        let safe: String = name
            .chars()
            .map(|c| match c {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                _ => c,
            })
            .collect();
        let path = crate::screenshot::data_path(&format!("sched_fail_{}_{}.png", safe, attempt));
        let (w, h) = (cap.width as u32, cap.height as u32);
        if let Err(e) = image::save_buffer(&path, &cap.bgr, w, h, image::ColorType::Rgb8) {
            crate::runtime_log::warn(&format!("[sched] 失败存证截图未落盘: {}", e));
        }
    }
}

/// 按名字把微信切到指定联系人的会话。
/// v5.9.42b 选择阶梯 (老板真机两观察定案):
///   ① 下拉第一项**默认就带预选高亮** — 旧版无条件多按一次 ↓, 选中位被推到
///     「人名下面一个」(老板 13:55 目击), 所以第 1 次尝试直接 Enter, 不再盲按 ↓;
///   ② 第 2 次 ↓+Enter (无预选版本的兜底); 第 3 次 ↓↓+Enter (目标排第二行的场景);
///   ③ 文件传输助手用简名查询 (见 search_query_for)。
///   每一步都有 OCR 标题核对把关, 对不上绝不发送 — 阶梯只影响"试哪种选法", 不影响红线。
/// 红线: 3 次尝试后标题仍不是目标 → Err, 调用方绝不发送 (防错发)。
pub(crate) fn open_chat_by_name(hwnd: HWND, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("目标联系人为空".to_string());
    }
    let query = search_query_for(name);
    let t0 = std::time::Instant::now();
    let mut rect = windows::Win32::Foundation::RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.map_err(|e| format!("取微信窗口位置失败: {}", e))?;
    if rect.right - rect.left <= 0 || rect.bottom - rect.top <= 0 {
        return Err("微信窗口尺寸异常".to_string());
    }
    // v5.38.9 红线: 粘贴/↓/Enter 都是全局注入, 必须 arm 作用域 (中途切走即拒, 绝不灌别的程序)
    let _fg = crate::input::ForegroundScope::arm(hwnd);

    let mut last_err = String::new();
    for attempt in 1..=3u32 {
        if attempt > 1 {
            std::thread::sleep(std::time::Duration::from_millis(900));
        }
        // 1) 点顶部搜索框 (157,55 = 100% DPI 实测位 → 按会话 DPI 缩放, 与标题带宽 5.8.9
        //    同口径: roi_detector::scaled_cur 在全项目里就是"物理像素=基准值×缩放"的唯一来源。
        //    9/28 审计修: 原裸 157/55 在高 DPI 客户机物理偏移不同 → 点空 → 整条切换失败。
        //    Ctrl+F 在焦点位于会话时是"聊天记录搜索", 全局搜索必须点搜索框本体)
        //    v0.3.1 老板 11-30 明令: 搜索框重试链显式豁免同位置点击禁令 (合法重点)
        // v0.3.5 零注入改造: 搜索框点击 → PostMessage 直投 (不产生注入签名)
        {
            crate::zero_inject::post_click_at(
                hwnd,
                rect.left + crate::roi_detector::scaled_cur(157),
                rect.top + crate::roi_detector::scaled_cur(55),
            )?;
        }
        std::thread::sleep(std::time::Duration::from_millis(700));
        if attempt > 1 {
            // 上次尝试可能在搜索框留了字: 全选删除再粘贴
            let _ = crate::input::clear_input_box();
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        crate::input::set_clipboard_text(&query, hwnd)?;
        crate::input::send_paste().map_err(|e| format!("搜索词粘贴被拒: {}", e))?;
        // 9/28 审计: 搜索词 (联系人姓名) 已进搜索框, 剪贴板即刻清空 (等下拉的 2500ms 里不留名)
        crate::input::clear_clipboard_quietly(hwnd);
        // 2) 粘贴后下拉不即时渲染 (真机 1.1s 时还没有, Enter 会被吞) → 等 2500ms
        std::thread::sleep(std::time::Duration::from_millis(2500));
        // 3) 选择阶梯: 阶段二/三零注入优先 —— UIA SelectionItem 直接选中会话项
        //    (3s 硬超时/隔离线程, 不按键不注入); 探不到才降级原有 ↓+Enter 阶梯。
        //   无论哪条路, 下面 4) 的 OCR 标题红线一律照验, 绝不因 UIA 报成功就放行。
        let selected_by_uia = crate::uia_nav::select_chat_item(hwnd, &query).unwrap_or(false);
        if selected_by_uia {
            crate::runtime_log::info("[sched] UIA 会话项选中成功 (零注入, 跳过键盘阶梯)");
        } else {
            for _ in 1..attempt {
                crate::input::send_down().map_err(|e| format!("选择搜索下拉被拒: {}", e))?;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            crate::input::send_enter().map_err(|e| format!("确认搜索结果被拒: {}", e))?;
        }
        std::thread::sleep(std::time::Duration::from_millis(1400));

        // 4) 红线校验: OCR 标题带 == 目标名
        match current_chat_title(hwnd) {
            Some(t) if title_matches_target(&t, name) => {
                crate::runtime_log::warn(&format!(
                    "[sched] 切会话成功: '{}' (第{}次尝试, {}ms)",
                    name,
                    attempt,
                    t0.elapsed().as_millis()
                ));
                return Ok(());
            }
            Some(t) => {
                last_err = format!("当前会话是「{}」, 不是「{}」", t, name);
            }
            None => {
                last_err = "无法识别当前会话标题".to_string();
            }
        }
        crate::runtime_log::warn(&format!(
            "[sched] 切会话未命中 (第{}次): {}",
            attempt, last_err
        ));
        dump_sched_fail_shot(hwnd, name, attempt);
        // Esc 收起搜索下拉/误开的会话干扰, 准备重试
        let _ = crate::input::send_esc();
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    Err(format!("没找到联系人「{}」, 本次未发送 ({})", name, last_err))
}

/// 定时任务外发单目标: 登录态 → PROCESS_LOCK (与被动回复轮串行) → 额度自查 → 门卫置前
/// → 切会话 → 拟人节奏逐气泡发送 (仅文字)。调用方: scheduled::tick / sched_test_send。
pub(crate) fn proactive_send(target: &str, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("发送内容为空".to_string());
    }
    // R2-P1-K3 (二轮审计 9/29): 到期/未登录不得动作 — 被动链有 license_blocked
    //   (reply_pipeline.rs:462), 定时链 5.9.42 新写时漏接: 套餐到期/登出后界面横幅说
    //   "已停止", 定时任务却照常到点抢屏外发 (新链路没套旧闸, 与第一轮 P0-1 同事故形态)。
    //   与云端 express/weather 到期闸 (R2-P1-C2) 互为纵深。
    if let Some(reason) = crate::limits::license_blocked() {
        return Err(format!("套餐已到期/未激活 ({}), 定时任务暂停外发", reason));
    }
    if !crate::auth::is_logged_in() {
        return Err("未登录, 定时任务暂停外发".to_string());
    }
    // 停止闸豁免标记: 监控停着时定时任务照发 (用户显式建了任务); RAII 覆盖整轮
    let _pro = crate::main_loop::ProactiveRoundGuard::enter();
    // 登录态 (与 process_once 同判据; 微信没开/未登录 = 瞬时失败, 由调度器择机重试)
    let hwnd = match wechat_login_state() {
        WechatLoginState::LoggedIn(h) => h,
        WechatLoginState::ScanQr => return Err("微信未登录".to_string()),
        WechatLoginState::NotFound => return Err("微信未运行".to_string()),
    };
    // 与被动回复轮串行 (两把鼠标抢输入框 = 双开输入框事故源)
    // 12-04 盘查 P0-1/F3 修复 (老板令): 旧版只拿 PROCESS_LOCK, 不钉线归属也不拿跨进程
    //   桌面锁 → 本链多处 round_target() 读到"恰好默认个微"才碰巧正确 (隐式耦合)。
    //   改用三合一守卫: 显式钉个微 + 补跨进程桌面互斥 (与独立版企微软件同机并发时不互踩)。
    let _lock = crate::main_loop::DesktopRoundGuard::acquire(crate::target::Target::Weixin, 180_000)
        .ok_or_else(|| "上一条消息处理未结束, 本次稍后重试".to_string())?;
    // 额度闸 (绕过 pipeline 的外发必须自查: 否则白烧商家额度且不撞墙)
    //   12-02: 错误串会原样进「定时任务·运行记录」表格 (scheduled.rs 把它写进 trace reason,
    //   前端 r.reason 直显), 所以**绝不嵌英文代号** (旧版 "额度已用尽 (quota_exhausted)" 是既有泄露);
    //   原始 reason 只进 runtime.log 供排查。
    if let Some(reason) = crate::limits::reply_blocked_cached() {
        let zh = match reason {
            "quota_daily" => "今日回复已达上限, 明天自动恢复",
            _ => "本月额度已用完, 已停止自动回复 — 买加油包或升级后立即恢复",
        };
        crate::runtime_log::warn(&format!("[sched] 额度闸拦截 ({reason}) → 本次未发送"));
        return Err(format!("已停止外发: {zh}"));
    }
    let t0 = std::time::Instant::now();
    crate::taskbar_actuator::prepare_wechat_foreground(hwnd)?;
    open_chat_by_name(hwnd, target)?;
    // 拆条 (开关, 默认关) + ≤300ms 窗口稳定等待 — 12-04 老板令人为延迟全砍后与被动链同口径
    let bubbles = crate::reply_pace::split_bubbles(text);
    let first_delay = crate::reply_pace::compute_send_delay_ms(text);
    std::thread::sleep(std::time::Duration::from_millis(first_delay));
    for (i, bubble) in bubbles.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(
                crate::reply_pace::bubble_gap_ms(),
            ));
        }
        // R2-P0-1 (二轮审计 9/29): open_chat_by_name 的标题红线通过后还要睡 first_delay
        //   (旧版按字数可达 10s+; 12-04 全砍后 ≤300ms), 这几秒里用户在微信点开另一个客户
        //   → 微信仍前台、全部闸照过 → 定时文案打进错误会话, 回车不可撤回。被动链同窗口期
        //   有这道闸 (v5.6.1 步骤9 P0-1), 5.9.42 新写定时链时漏接 —— 首个气泡前重识别一次;
        //   不符/读不出一律中止 (主动外发不可撤回, 比被动链文字 fail-open 更严, 与素材链
        //   fail-closed 同口径)。
        if i == 0 {
            let verified = match current_chat_title(hwnd) {
                Some(t) if title_matches_target(&t, target) => true,
                Some(t) => {
                    crate::runtime_log::warn(&format!(
                        "[sched] 会话复核拦截: 目标='{}' 当前会话='{}' (首条延迟期间被切走) → 中止, 本次未发送",
                        target, t
                    ));
                    false
                }
                None => {
                    crate::runtime_log::warn(&format!(
                        "[sched] 会话复核拦截: 目标='{}' 标题读不出 (画面已变) → 中止, 本次未发送",
                        target
                    ));
                    false
                }
            };
            if !verified {
                crate::stats::record_session_guard();
                publish_status(
                    BotStage::Skipped,
                    target.to_string(),
                    "会话已切走, 定时消息已拦截 (防止发错人)".to_string(),
                );
                return Err(format!(
                    "会话已切走, 定时消息已拦截 (防串聊), 目标「{}」本次未发送",
                    target
                ));
            }
        }
        // in_voice=false → 语音闸直接跳过, 走文字 (send_reply_to_wechat 唯一文字出口:
        // IME 切换/前台硬闸/真人键鼠闸/发送成功判据全在内)
        send_bubble_strict(hwnd, bubble, target, false)?;
        let _ = crate::history_store::HISTORY.save_sent_bubble(target, bubble);
    }
    // 额度自记 (1 文字 = 1)
    crate::limits::note_llm_reply_weighted(1);
    crate::runtime_log::warn(&format!(
        "[sched] 定时消息已发送: 目标='{}' 气泡={} 耗时={}ms",
        target,
        bubbles.len(),
        t0.elapsed().as_millis()
    ));
    publish_status(
        BotStage::Replied,
        target.to_string(),
        "定时消息已发送".to_string(),
    );
    Ok(())
}

/// v5.9.68 (老板 11/29 拍板, 参考企微线 KEYEVENTF_UNICODE 方案): 兜底通道 = **逐字键入优先**,
///   剪贴板粘贴只作最后兜底。逐字键入零剪贴板 (客户对话全文不再落全局剪贴板)、零 DLL 注入,
///   字间随机间隔拟人 (reply_pace::type_char_gap_ms)。只有它被系统拒绝 (UIPI/安全桌面/前台切走)
///   时才退回 Ctrl+V, 保证"不漏回"的旧契约不倒退。
/// 文字发送通道选择 (纯函数, 供单测钉死)。
///
/// MERGE-20261130 回归修复 (企微线漏搬 `is_process_wow64_32bit` 调用点的后果):
///   本机只装 **64 位** IME DLL (WechatAIBotIme64.dll, PE machine 0x8664),
///   而 WXWork.exe 是 **32 位** (PE machine 0x014C) —— 32 位进程装不进 64 位 TIP,
///   TSF 命名管道**永不出现**; 强行走 TSF 流式注入 + IME 会话级切换
///   (ActivateProfile FORSESSION) 会让企微 32 位进程反复重载渲染 → **客户端异常下线**
///   (老板 12-01 实机: 企微自动点一次就异常下线)。
///
///   企微仓原口径 (watcher.rs:5109): 32 位目标 → 直接走逐字 unicode 键入
///   (KEYEVENTF_UNICODE, 零剪贴板零注入), 不白试 TSF。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendChannel {
    /// 走 TSF 命名管道注入 (仅 64 位目标 + IME 已启用)
    Tsf,
    /// 走逐字 unicode 键入 (32 位目标, 或 IME 未启用)
    UnicodeKeying,
}

/// 发送通道决策 (纯函数): 32 位目标一律逐字键入, 绝不碰 TSF。
pub(crate) fn send_channel_for(is_32bit_target: bool, ime_engine_enabled: bool) -> SendChannel {
    if is_32bit_target {
        return SendChannel::UnicodeKeying;
    }
    if ime_engine_enabled {
        SendChannel::Tsf
    } else {
        SendChannel::UnicodeKeying
    }
}

fn fill_input_fallback(content: &str, hwnd: HWND) -> Result<(), String> {
    match crate::input::type_text_only(content, hwnd) {
        Ok(_) => Ok(()),
        Err(e) => {
            crate::runtime_log::warn(&format!(
                "[send] 逐字键入失败: {} → 清残字后回退剪贴板粘贴 (最后兜底)",
                e
            ));
            // 键入到一半被拒时框里已有残字, 直接粘贴会拼成 "内容内容" 发出 —— 先清框
            //   (清框同样受严格前台闸约束: 前台已切走时会被拒, 后面的粘贴也会被拒, 无副作用)
            let _ = crate::input::clear_input_box();
            crate::input::paste_text_only(content, hwnd)
        }
    }
}

pub(crate) fn send_reply_to_wechat(hwnd: HWND, content: &str) -> Result<(), String> {
    crate::runtime_log::info(&format!("[send] send_reply_to_wechat 内容长度={}", content.len()));

    // v5.9.7 (老板 9/17 "开始运行-停止运行按钮好像没有作用: 按了停止运行, 但并没有停止回答"):
    //   点停止那一刻, 本轮往往已经跑到"AI 想好了, 正要打字" —— 用户看到的还是"它接着回"。
    //   这条闸门放在**唯一的文字发送出口**上: 监控已停 且 本轮不是用户主动点的「立即回复」
    //   → 直接丢弃, 一个字都不发 (宁可少回一条, 也不能让用户觉得"停了还在回")。
    if !crate::core_trigger::is_running()
        && !crate::main_loop::manual_round_active()
        && !crate::main_loop::proactive_round_active()
    {
        crate::runtime_log::warn(
            "[send] 停止闸: 用户已停止运行 → 丢弃本条已生成的回复 (不发送)",
        );
        return Err("已停止运行, 本条未发送".to_string());
    }

    // 阶段一-6「延迟激活」(施工手册): 唯一文字发送出口 = 真正生成回复、即将打字/发送前一刻。
    //   轮首已改为只读预检 (0 次激活), 这里才做唯一一次温和激活:
    //   - 窗口藏在其他软件后面 → 此刻带到前台 (SwitchToThisWindow/Alt trick, 零注入)
    //   - 最小化/托盘/挂起/冷却 → 拒绝 + 强提醒, 本轮跳过 (绝不还原、绝不重试风暴)
    //   已在前台时门卫内部快捷返回, 不产生额外激活 (主动外发链上游已激活过的场景)。
    crate::taskbar_actuator::prepare_wechat_foreground(hwnd)?;

    // v5.13 (老板 8/31 16:17+ 拍板): 100% 自动切换 IME
    //   进入函数瞬间 → 切到「微客 AI 输入」(TSF 管道可用)
    //   函数退出 / panic → guard 自动 Drop → 恢复老板原 IME
    // v5.8.2 (老板 9/12 P0「卡死其他软件必须 100% 解决」): 改走 enter_for_wechat —
    //   前台不是微信时**绝不切输入法** (会话级切换会把老板正在用的程序切到我们 IME,
    //   那个程序的界面线程随即被 TIP 激活阻塞 = "聊天时其他软件卡死")。
    let wechat_pid_for_ime: u32 = unsafe {
        let mut p = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut p));
        p
    };
    // MERGE-20261130 回归修复 (企微线漏搬): 目标是 **32 位** 进程时**绝不切输入法**。
    //   `ImeGuard::enter` 走的是 `ActivateProfile(FORSESSION)` = 会话级切换当前前台程序的
    //   输入法 profile。本机只装 64 位 TIP (WechatAIBotIme64.dll, machine 0x8664), 而
    //   企微 WXWork.exe 是 32 位 (machine 0x014C) —— 32 位进程装不进这个 TIP, 企微收到
    //   「会话 profile 被切成外来的微客 AI 输入」后会重载输入子系统/渲染, 表现为
    //   「自动点一次就异常下线」。企微仓 19ffd58 已在发送入口按 32 位闸掉了这一段。
    //   32 位目标走逐字 unicode 键入 (KEYEVENTF_UNICODE), 零输入法切换零剪贴板, 最稳。
    let target_is_32bit_early = crate::target::is_process_wow64_32bit(wechat_pid_for_ime);
    let _ime_guard = if target_is_32bit_early {
        crate::runtime_log::info(
            "[ime_switch] 目标是 32 位进程 → 跳过输入法会话级切换 (32 位装不进 64 位 TIP, 切了会让企微重载渲染)",
        );
        crate::ime_switcher::ImeGuard::noop()
    } else {
        crate::ime_switcher::ImeGuard::enter_for_wechat(wechat_pid_for_ime)
    };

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

    // 2) input box 中心
    //   Weixin: 老板 8/26 23:53+ 拍板 = 右下角固定偏移 (100, 100) (零回归)。
    //   WeCom: 12-02 企微不回复根因修复 —— 右下-100 在企微布局落在「快速会议」按钮列
    //     (本机实测 client(1075,736) 点了个空), 会话没切换时键入全落空 → 回复发不出。
    //     改走 Target::input_focus_point 动态中心 (探针实锤 client(500,750) 必进框)。
    //   坐标口径收敛到 target.rs 纯函数, 三处发送链 (本函数/语音链/手动草稿) 共用。
    let target = crate::target::round_target();
    let list_right_opt = crate::roi_detector::current_list_boundary_opt_for(target);
    let (fdx, fdy) = target.input_focus_point(win_w, win_h, list_right_opt);
    // MERGE-20261130 回归修复 (企微线搬回): 输入框点击坐标加**微幅拟人偏移**。
    //   合并版固定坐标每轮一模一样 → 企微风控一眼看出机器轨迹。
    let input_x = rect.left + fdx + (crate::input::jitter_ms(0, 36) as i32 - 18);
    let input_y = rect.top + fdy + (crate::input::jitter_ms(0, 24) as i32 - 12);
    crate::runtime_log::info(&format!(
        "[send] 步骤2: input box 中心 ({},{}) target={} 窗口 {}x{} (右下-100/动态中心)",
        input_x, input_y, target.key(), win_w, win_h
    ));

    // 3) 点击 input box 前的最后防线 —— 12-06 老板令改造:
    //    旧版「前台不是本线窗口 → 立即中止」在个微侧音频触发抢焦点时 = 企微必漏回
    //    (老板 12-06 报「企微还没有回复成功, 就被个微来信息切走了」)。
    //    现在: 先只读排队等待 (不动任何窗口) → 超时则限流恢复激活 → 抢回成功照常发送;
    //    抢不回才中止 (宁可不回复, 绝不乱点/灌错窗口)。
    if unsafe { GetForegroundWindow() } != hwnd {
        if crate::foreground::wait_for_foreground(hwnd, crate::foreground::FG_QUEUE_WAIT_MS) {
            crate::runtime_log::warn("[send] 前台被外部抢走 → 排队等待后已回到本线窗口, 继续发送");
        } else {
            match crate::foreground::ensure_in_foreground_recover(hwnd) {
                Ok(()) => {
                    crate::runtime_log::warn("[send] 前台被外部抢走 → 限流恢复激活成功, 继续发送");
                }
                Err(kind) => {
                    let msg = format!(
                        "发送前窗口已不在前台且无法恢复 ({:?}), 中止回复 (防乱点)",
                        kind
                    );
                    crate::runtime_log::warn(&format!("[send] {}", msg));
                    return Err(msg);
                }
            }
        }
    }
    // v5.38.9 P0 (老板 9/10 真机: 发文字过程中 ZCode + 千牛同时卡死):
    //   从这一行往下, 整段发送 (click_at → TSF/剪贴板 → Ctrl+V → **无条件全局 Enter**) 都登记在
    //   "只能进 hwnd 这个窗口" 的作用域里。旧版没有这个作用域 → 严格闸只能拒绝,
    //   而旧的宽松闸对未登记一律放行 = 老板 Alt+Tab 之后, Enter 就交给了 ZCode/千牛。
    //   现在: 中途切窗 → Ctrl+V/Enter 被严格闸拒绝 (这一轮回复失败但绝不灌错窗口)。
    let _fg = crate::input::ForegroundScope::arm(hwnd);
    // 12-06 老板令: 本段注入期间若前台被外部抢走又抢回, 原语闸恢复后顺带重新聚焦聊天输入框
    //   (窗口回来 ≠ 光标还在输入框, 不重聚焦则 Ctrl+V/Enter 落空 = 这条还是发不出去)。
    let _refocus = crate::input::RefocusOnRecoverGuard::enter();
    // v0.3.1 老板 11-30 明令: 发送链输入框聚焦点击显式豁免同位置点击禁令 (每次发送都点同一输入框 = 正常人行为)
    // v0.3.5 零注入改造 (老板 2026-12-01 C24 拍板 A): 真实鼠标点击 → PostMessage 直投。
    //   注入鼠标 (SendInput → LLMHF_INJECTED) 是 12-01 企微「设备环境异常」确证触发源,
    //   低级钩子一眼可见。PostMessage 直接投目标窗口消息队列: 无注入标志、不动老板光标、
    //   窗口藏在别的软件后面照样生效 (老板 12-01 令: 不要最小化, 藏后面可以)。
    //   ⚠ 输入框聚焦改走 UIA SetFocus (目标进程内部自设焦点, 语义最准), 探不到才降级 PostMessage。
    let focus_ok = crate::uia_nav::focus_edit(hwnd).unwrap_or(false);
    if focus_ok {
        crate::runtime_log::info("[send] 步骤3: UIA SetFocus 输入框 OK (零注入)");
    } else {
        crate::zero_inject::post_click_at(hwnd, input_x, input_y)?;
        crate::runtime_log::info("[send] 步骤3: UIA 未探到输入框, PostMessage 兜底 OK (零注入)");
    }
    // MERGE-20261130 回归修复 (企微线搬回): 等待时长抖动化 (固定 300ms = 机器节拍特征)
    std::thread::sleep(std::time::Duration::from_millis(crate::input::jitter_ms(220, 420)));

    // 4) v5.11 (老板 8/31 13:36 拍板): 优先 TSF 输入法注入 (抗微信风控)
    //    路径: Rust tsf_client → 命名管道 WechatAIBotImeSubmit → WechatAIBotIme64.dll
    //          → ITfInsertAtSelection → 当前焦点窗口
    //    失败自动 fallback 到剪贴板 + Ctrl+V (原方案)
    let mut injected = false;
    // α″ 支柱② (老板 9/10 拍板): TSF 管道钉死微信 PID — 候选集只含微信进程的激活实例,
    //   前台哪怕切到 ZCode/浏览器, 结构上也不可能把文本插进别的软件 (9/10 根因#2 根治)。
    let wechat_pid: u32 = unsafe {
        let mut p = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut p));
        p
    };
    if wechat_pid == 0 {
        return Err("取微信进程 PID 失败, 中止发送 (TSF 无处可注)".to_string());
    }
    // v5.9.7 (老板 9/17 客户实报 "用户安装了, TSF 输入法有问题: 一句回复都没发出去"):
    //   拟人输入引擎**没启用** (机器级输入法档案缺失 = 用户在安装器里点了"否"/取消了 UAC/没装成)
    //   → 直接走兜底键入通道, 不再白试 TSF (省 ~1s, 也绝不会弹任何提权)。
    //   这正是安装器授权说明里写明的约定: "点否软件照常工作, 打字改用逐字键入方式"。
    //   ⚠ 引擎**已启用**时通道瞬时故障仍守 9/12 红线 (重试后宁愿漏发一条也不降级)。
    // MERGE-20261130 回归修复 (企微线 watcher.rs 漏搬): 目标进程是 **32 位** 时
    //   **绝不能**走 TSF 命名管道注入 —— 本机只装 64 位 DLL (WechatAIBotIme64.dll, machine 0x8664),
    //   32 位进程 (WXWork.exe 实测 machine 0x014C) 装不进 64 位 TIP, 管道永不出现;
    //   企微仓早已据此加 `is_process_wow64_32bit(pid)` 闸: 32 位 → 直接走逐字 unicode 键入
    //   (KEYEVENTF_UNICODE, 零剪贴板零注入), 不白试 TSF 也不误报「管道不可达」。
    //   合并时该闸只搬到了 target.rs (函数还在), **调用点没搬** → 合并版对 32 位企微
    //   仍强行走 TSF 流式注入 + IME 会话级切换 (ActivateProfile FORSESSION) →
    //   企微 32 位进程被会话级输入法切换反复重载渲染 → 客户端异常下线。
    //   这里按企微仓原口径把闸接回来 (决策收敛到 send_channel_for, 纯函数可单测)。
    let target_is_32bit = crate::target::is_process_wow64_32bit(wechat_pid);
    let ime_enabled = crate::ime_register::engine_enabled();
    match send_channel_for(target_is_32bit, ime_enabled) {
        SendChannel::UnicodeKeying => {
            if target_is_32bit {
                crate::runtime_log::info(
                    "[send] 目标是 32 位进程 → 走逐字 unicode 键入 (零剪贴板零 TSF 注入; 32 位进程装不进 64 位 TIP)",
                );
            } else {
                crate::runtime_log::warn(
                    "[send] 拟人输入引擎未启用 → 本条走逐字键入通道 (安装器授权说明的约定); 建议提示用户一键启用",
                );
            }
            fill_input_fallback(content, hwnd)?;
            injected = true;
            if !target_is_32bit {
                publish_status(
                    BotStage::InputEngineOff,
                    "",
                    "回复已用「逐字键入方式」发出。点这里启用「拟人输入」: 打字像真人一样一个字一个字敲, 降低被微信限制的风险",
                );
            }
        }
        SendChannel::Tsf => {}
    }

    // v5.9.29 (王某 9/24 事故, 老板拍板): 通道已被判降级 (连续硬失败≥2) → 直接粘贴,
    //   不再让客户白等 ~10s 的死通道重试链 (解析 1.2s + 3×(200ms+3s 硬超时));
    //   每 5 轮回探管道, 活了自动回 TSF 并清零 (channel_bypass_paste 内部完成)。
    if !injected && channel_bypass_paste(wechat_pid) {
        crate::runtime_log::warn("[send] 输入通道已降级 (连续硬失败) → 本条直接走逐字键入通道 (100%必回优先)");
        // R2 观测项: 键入是光标处**追加**写入 — 若此前的弃 TSF 线程晚到 commit 过, 框内残留
        //   会与整条拼接成 "内容内容" 发出。键入前清框兜底; 老板活跃时跳过 (不抢人输入)。
        if !is_human_recent(human_idle_ms(), crate::input::since_bot_last_inject_ms()) {
            let _ = crate::input::clear_input_box();
        }
        fill_input_fallback(content, hwnd)?;
        injected = true;
        publish_status(
            BotStage::InputEngineOff,
            "",
            "拟人输入通道异常, 回复已先用「逐字键入方式」发出 (不漏回)。软件会自动尝试恢复打字通道, 无需操作; 长时间未恢复可点主界面「一键启用」。",
        );
    }

    // v5.9.4 (老板 9/17 拍板): 流式打字 — 先探针拍 (2~4字), 成功=逐拍"敲"进去,
    //   失败=退回整段一次提交 (此刻输入框零字符, 与旧路径完全等价, 无残留风险)。
    // v5.9.7: 必须挂 `!injected` —— 上面粘贴通道已经把整条放进输入框了, 这里再走 TSF 会把同一句
    //   打进第二次 (输入框里变 "内容内容")。
    if !injected {
        if let Some(stream) = typing_stream_inject(content, wechat_pid) {
            match stream {
                Ok(beats) => {
                    crate::runtime_log::info(&format!(
                        "[send] 步骤4-5: 流式打字完成 ({} 拍, {} 字符, 输入法通道抗指纹)",
                        beats,
                        content.chars().count()
                    ));
                    injected = true;
                    note_channel_ok(); // v5.9.29: 拟人通道走通 → 清零降级计数
                }
                Err(e) => return Err(e),
            }
        }
    }
    if !injected {
        let t0 = std::time::Instant::now();
        let tsf_outcome = crate::tsf_client::submit_text_via_tsf(content, wechat_pid);
        let tsf_cost_ms = t0.elapsed().as_millis() as u64;
        match &tsf_outcome {
            crate::tsf_client::TsfResult::Committed => {
                crate::runtime_log::info(&format!(
                    "[send] 步骤4-5: TSF DLL 注入 OK ({} 字符, 耗时 {}ms, 抗指纹)",
                    content.chars().count(),
                    tsf_cost_ms
                ));
                injected = true;
                note_channel_ok(); // v5.9.29: 通道恢复实锤 (哪怕上轮刚降级过) → 清零
            }
            crate::tsf_client::TsfResult::Rejected(code) => {
                crate::runtime_log::warn(&format!(
                    "[send] TSF DLL rejected: {} ({}ms) → fallback 剪贴板",
                    code, tsf_cost_ms
                ));
            }
            crate::tsf_client::TsfResult::TransportError(err) => {
                // 常见原因: DLL 未注册 / 输入法未激活 / 焦点窗口非 TSF-aware
                // v5.5.5: 未注册类错误 → 自注册后重试一次 (客户机首启自愈, 10s 节流)
                let mut healed = false;
                if crate::ime_register::selfheal_after_transport_error(err) {
                    let t1 = std::time::Instant::now();
                    match crate::tsf_client::submit_text_via_tsf(content, wechat_pid) {
                        crate::tsf_client::TsfResult::Committed => {
                            crate::runtime_log::warn(&format!(
                                "[send] 步骤4-5: TSF DLL 注入 OK (自愈重试, {} 字符, 耗时 {}ms, 抗指纹)",
                                content.chars().count(),
                                t1.elapsed().as_millis() as u64
                            ));
                            injected = true;
                            healed = true;
                            note_channel_ok(); // v5.9.29: 自愈走通同样清零
                        }
                        other => {
                            crate::runtime_log::warn(&format!(
                                "[send] TSF 自愈重试仍失败: {:?} → fallback 剪贴板",
                                other
                            ));
                        }
                    }
                }
                if !healed {
                    crate::runtime_log::warn(&format!(
                        "[send] TSF DLL 不可用: {} ({}ms) → fallback 剪贴板",
                        err, tsf_cost_ms
                    ));
                }
            }
        }
        if !injected {
            // v5.8.2 (老板 9/12 拍板): **TSF 必须用, 绝不降级剪贴板** (TSF 是抗封号通道, 红线)。
            //   DLL 侧已改为不再阻塞宿主 UI 线程 → 管道就绪有个极短窗口期,
            //   这里用有界重试兜住 (3 次 × 200ms, 每次顺带试一次注册自愈);
            //   全部失败则本轮不发送 + 前台明文报错 (宁可漏发一条, 也不破坏抗风控通道)。
            for attempt in 1..=3u32 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if let crate::tsf_client::TsfResult::TransportError(e) = &tsf_outcome {
                    if crate::ime_register::selfheal_after_transport_error(e) {
                        crate::runtime_log::warn("[send] TSF 通道: 已触发注册自愈, 继续重试");
                    }
                }
                let t = std::time::Instant::now();
                match crate::tsf_client::submit_text_via_tsf(content, wechat_pid) {
                    crate::tsf_client::TsfResult::Committed => {
                        crate::runtime_log::warn(&format!(
                            "[send] 步骤4-5: TSF 注入 OK (第 {} 次重试, {} 字符, {}ms, 抗指纹)",
                            attempt,
                            content.chars().count(),
                            t.elapsed().as_millis() as u64
                        ));
                        injected = true;
                        break;
                    }
                    other => crate::runtime_log::warn(&format!(
                        "[send] TSF 第 {} 次重试未成: {:?} ({}ms)",
                        attempt,
                        other,
                        t.elapsed().as_millis() as u64
                    )),
                }
            }
        }
        if !injected {
            // v5.9.7: 走到这里说明引擎**已启用**但输入通道此刻真的不可用 (DLL 缺失/注册漂移/管道断)。
            // v5.9.8: Err 文案去掉内部话术 ("红线"等), 人话进事件流 (humanize 会认这个串)。
            // v5.9.29 (王某 9/24 事故, 老板拍板"全部修复" — 覆盖 9/12"宁可漏发也不降级"老口径):
            //   首轮仍守红线漏一条 (防瞬时误判); 连续 ≥2 轮 = 真坏了, 100%必回优先,
            //   本条降级粘贴发出, 后续轮由上方 channel_bypass_paste 直接旁路 (不再白等 ~10s),
            //   每 5 轮回探管道, 活了自动回 TSF (CHANNEL_HARD_FAILS 归零)。
            let fails =
                CHANNEL_HARD_FAILS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if fails >= CHANNEL_DEGRADE_AFTER {
                crate::runtime_log::err(&format!(
                    "[send] 输入通道异常 (引擎已启用, 连续第 {} 轮) → 降级逐字键入发出本条 (100%必回优先)",
                    fails
                ));
                fill_input_fallback(content, hwnd)?;
                injected = true;
                publish_status(
                    BotStage::InputEngineOff,
                    "",
                    format!(
                        "输入通道已连续异常 {} 次, 本条已先用「逐字键入方式」发出 (不漏回)。软件会自动尝试恢复打字通道, 无需操作; 长时间未恢复可点主界面「一键启用」。",
                        fails
                    ),
                );
            } else {
                crate::runtime_log::err(&format!(
                    "[send] 输入通道异常 (引擎已启用, 第 {} 次, 本轮守红线未发)",
                    fails
                ));
                publish_status(
                    BotStage::InputEngineOff,
                    "",
                    "输入引擎异常, 这一条没能发出。若再次出现将自动改用「逐字键入」保送达; 软件会自动尝试恢复。",
                );
                return Err("输入通道异常, 本条未发出".to_string());
            }
        }
    }
    // MERGE-20261130 回归修复 (企微线搬回): 回车前等待抖动化 (固定 300ms = 机器节拍特征)
    std::thread::sleep(std::time::Duration::from_millis(crate::input::jitter_ms(240, 480)));

    // 6) Enter 发送
    //    v5.8.14 (老板 9/14 拍板 B + "必须只认真人"): 全局 Enter 是最后一道最危险注入 ——
    //    TSF 文字此刻已在输入框, 若真人正在打字 (idle<5s 且那次输入**不是** bot 自己注的,
    //    判据 is_human_recent), 这一下 Enter 会把框里**他的半截话**连同我们的回复整体发出去。
    //    **这道护栏保留** (老板 9/15 只否决了"阶段1 让路闸", 没否决"别把我的草稿发给客户")。
    //    v5.8.20 (老板 9/15 拍板"信息来了 100% 必须马上反应"): 但动作从"捡到人工活动就丢本轮"
    //    改成「清框 → 有界等停手(≤15s) → 重注入我们的回复 → 回车」——
    //    可见动作 (激活/双击/读屏/生成) 早已发生, 这里只是把最后一下按在对的时机:
    //    既不把老板的字发出去, 也不再把整条回复丢给下一轮 (旧版是老板 9/15 "没回复"的来源之一)。
    let mut enter_count = 0u32;
    for attempt in 0..2u32 {
        // 9/20 老板拍板: "不为用户自己的操作做防呆" —— 原"回车前一瞬再 OCR 一次会话标题"的
        //   复核已撤除。用户使用软件的前提就是把鼠标键盘交给我们操作; 他自己乱动导致发错会话,
        //   责任不在我们。而那次复核每个气泡要多花一次 OCR (最坏每轮 2 次) = 直接拖慢回复,
        //   回复快更重要, 也更少打扰用户。会话核对只保留步骤 9 开头那一次。
        let (idle_now, since_self_now) = (human_idle_ms(), crate::input::since_bot_last_inject_ms());
        if !is_human_recent(idle_now, since_self_now) {
            enter_count = crate::input::send_enter()?;
            break;
        }
        crate::runtime_log::warn(&format!(
            "[send] 键鼠闸·回车带: 真人工 {}s 前动过键鼠 → 不回车 (第 {} 次判据)",
            idle_now / 1000,
            attempt + 1
        ));
        // 清输入框 (Ctrl+A+Del): 框里可能混着老板的半截话, 绝不能整体发出去
        // 9/20 老板拍板: 清框保持"尽力而为" —— 失败只记一行 warn, 不中止本轮。
        //   中途一度改成"清不干净就中止发送", 已撤回: 那属于替用户自己的操作兜底,
        //   而中止等于白丢一条回复 (下轮才补), 与"迅速回复更重要"相悖。
        if let Err(e) = crate::input::clear_input_box() {
            crate::runtime_log::warn(&format!("[send] 回车带清空输入框失败: {} (未回车, 文字可能留在框内)", e));
        }
        if attempt == 1 {
            return Err("检测到您在操作电脑, 本条回复未发送 (消息保留, 稍后自动重试)".to_string());
        }
        wait_for_human_pause();
        // 框已清空 → 把我们的回复重新注入 (等不到空闲也照注: 上面的第二次判据仍会拦 Enter)
        // v5.9.7: 重新注入也要跟主注入走**同一条通道** —— 引擎没启用时这里必须用兜底通道,
        //   否则"真人动过键鼠"这一支每次都会重注入失败 → 白丢一条回复 (客户实报那类"没回复")。
        // v5.9.68: 兜底改为逐字键入优先 (fill_input_fallback), 剪贴板仅作其失败后的最后兜底。
        let reinjected: Result<(), String> = if crate::ime_register::engine_enabled() {
            match crate::tsf_client::submit_text_via_tsf(content, wechat_pid) {
                crate::tsf_client::TsfResult::Committed => Ok(()),
                other => Err(format!("{:?}", other)),
            }
        } else {
            fill_input_fallback(content, hwnd)
        };
        match reinjected {
            Ok(()) => crate::runtime_log::warn(&format!(
                "[send] 回车带: 已重新注入回复 ({} 字符), 准备回车",
                content.chars().count()
            )),
            Err(e) => {
                let msg = format!("等待停手期间输入框被清空, 重新注入失败: {} → 本轮不发送", e);
                crate::runtime_log::err(&format!("[send] {}", msg));
                return Err(msg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    // v5.8.8 (9/13 P1-8 修复): sent==0 = SendInput **一个事件都没送进去** —— 交互桌面不可用
    //   (锁屏/UAC 安全桌面/会话切换)、被 UIPI 拦下、或用户把微信设成 Ctrl+Enter 发送
    //   (此时 Enter 只换行)。这种情况下文字还留在输入框里, **客户什么都没收到**,
    //   而旧代码只记一行 info 就返回 Ok, 上层照旧保存气泡 + 记"已回复" + 前端显示已回复
    //   —— 正是"AI 说发了实际没发"的温床 (素材链路早就有 sent==0 硬闸, 文本链路漏了)。
    //   现在返 Err: 前端事件流可见, 且不会把内容记成已发送 (宁可下一轮重试, 不可假成功)。
    if enter_count == 0 {
        let msg = "[send] 步骤6: Enter 注入 0 个事件 — 客户未收到, 中止本次发送 (不记已回复)".to_string();
        crate::runtime_log::err(&msg);
        return Err("回车未送达, 已中止本次发送".to_string());
    }
    crate::runtime_log::info(&format!("[send] 步骤6: send_enter OK, sent={}", enter_count));
    // 9/28 审计 (数据落盘面): 回复文本刚被 Ctrl+V 用过 = 整段客户对话内容留在系统剪贴板,
    //   任意程序/剪贴板同步工具 (Win+V 历史/输入法云/远控) 可读走。发完即清, best-effort:
    //   抢不到剪贴板不报错, 绝不因此拖发送链。
    crate::input::clear_clipboard_quietly(hwnd);
    // 9/20 老板拍板(精简不必要等待): 此处原有 200ms 固定等待, 已删。
    //   回车已注入 = 客户已经收到, 这 200ms 只是拖住"本轮返回" → 拆两条气泡就白付 400ms,
    //   客户连发时还会顺延成下一条的等待。删它没有任何依赖: 后续记账/画面帧都用已有数据,
    //   发后帧记录本身在后台线程里另有 600ms 等待 (见步骤9 收尾)。
    Ok(())
}

// ═══ 地址特征判定 (原 fav_card 模块判据; 发送功能 9/11 移除后留下服务防线 3) ═══

/// 地址特征字 (looks_like_address 判定用)
const ADDR_FEATURE_CHARS: [char; 7] = ['省', '市', '区', '路', '号', '街', '道'];

/// 地址特征判定 (防 OCR 错别字漏网):
///   命中 省|市|区|路|号|街|道 中 **不同字** ≥2 个 且 文本长度 ≥8 → true
fn looks_like_address(text: &str) -> bool {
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

/// v5.17 死循环剔除 · 防线 1 判定 (纯函数, 可单测)。
/// 双向包含: peer 含 reply(=OCR 读到整段 AI 回复) 或 reply 含 peer(=OCR 漏字读到片段)。
/// v5.7.5 单字误伤根治: 反向 `reply.contains(peer)` 对极短 peer 高误报
///   (客户发"发/好/在/吗/嗯", 只要该字是 AI 上条回复子串即被吞 → 违反 100% 每条必回)。
///   故反向仅在 peer ≥ 4 字符时生效; peer<4 的字/短词天然绕过 → 正常进 pipeline 按内容回。
///   正向 `peer.contains(reply)` 要求 peer ≥ reply 长度, 本就伤不到短消息, 不设下限。
/// v5.8.7 回声风暴加固 (9/13 01:48 真机实锤): OCR 读回 AI 气泡时常丢 [表情] 标记、
///   变标点/空白 → 原文严格 contains 全部漏检 (死循环剔除打点整夜 0 次)。
///   修: 原文比对不变, 再加**归一化比对** (去空白/标点/括号), 长度门槛语义保持。
pub(crate) fn deadloop_reply_hit(peer: &str, reply: &str) -> bool {
    if reply.is_empty() || peer.is_empty() {
        return false;
    }
    if peer.contains(reply) || (peer.chars().count() >= 4 && reply.contains(peer)) {
        return true;
    }
    let p = normalize_for_echo(peer);
    let r = normalize_for_echo(reply);
    if p.is_empty() || r.is_empty() {
        return false;
    }
    p.contains(&r) || (p.chars().count() >= 4 && r.contains(&p))
}

/// 回声比对归一化: ①成对括号整段剥掉 ([强] [咖啡] 这类表情标记渲染成图片后
///   OCR 读不到, 文本里的表情名必须连同括号一起消失才能对齐) ②再剥空白/标点。
///   例: "还没呢 刚忙完 您也早点休息哈 [咖啡]"(原文) vs "还没呢刚忙完您也早点休息哈"(OCR) → 归一化后相等。
pub(crate) fn normalize_for_echo(text: &str) -> String {
    // ① 剥成对括号整段 (单层, 微信表情标记无嵌套)
    const OPEN: [char; 4] = ['[', '【', '(', '（'];
    const CLOSE: [char; 4] = [']', '】', ')', '）'];
    let mut stripped = String::with_capacity(text.len());
    let mut close_pending: Option<char> = None;
    for c in text.chars() {
        if let Some(i) = OPEN.iter().position(|&o| o == c) {
            close_pending = Some(CLOSE[i]);
            continue;
        }
        if let Some(close) = close_pending {
            if c == close {
                close_pending = None;
            }
            continue; // 括号内内容一律不参与比对
        }
        stripped.push(c);
    }
    // ② 剩余的空白与标点剥掉, 只留字面序列
    stripped
        .chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '，' | '。' | '！' | '？' | '；' | '：' | '、' | '“' | '”' | '‘' | '’' | ',' | '.'
                        | '!' | '?' | ';' | ':' | '~' | '…' | '-' | '_' | '"' | '\''
                )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MERGE-20261130 回归闸: 32 位目标进程**绝不走 TSF 命名管道注入**。
    ///
    /// 背景 (企微「自动点一次就异常下线」根因之一): 本机只装 64 位 IME DLL
    /// (WechatAIBotIme64.dll, PE machine 0x8664), 而 WXWork.exe 是 32 位
    /// (PE machine 0x014C) —— 32 位进程装不进 64 位 TIP, TSF 管道永不出现。
    /// 合并版把企微仓的 32 位闸 (is_process_wow64_32bit) 只搬了函数、没搬调用点,
    /// 导致合并版对 32 位企微仍强行 TSF 流式注入 + IME 会话级切换 (FORSESSION),
    /// 企微 32 位进程被反复重载渲染 → 客户端异常下线。
    ///
    /// 本测试钉死"32 位 → 逐字 unicode 键入, 不得走 TSF"这条决策。
    #[test]
    fn self_reveal_human_agent_words_are_rewritten() {
        // 12-03 老板拍板 (微客≠电商客服): 「转人工/人工客服」本身就是自曝 (暗示之前不是
        //   真人在聊), 一律洗成"安排人"的词根; 旧映射 (机器人客服→人工客服) 是把自曝词
        //   洗成另一个自曝词, 已废。
        assert_eq!(sanitize_self_reveal("咱们有机器人客服全天在线"), "咱们有客服全天在线");
        assert_eq!(sanitize_self_reveal("我帮您转人工客服"), "我帮您转负责人");
        assert_eq!(sanitize_self_reveal("要不要转人工?"), "要不要找负责人?");
        assert_eq!(sanitize_self_reveal("可以帮您转真人客服"), "可以帮您转负责人");
        assert_eq!(sanitize_self_reveal("这有人工客服吗"), "这有负责人吗");
        // 「人工智能客服」先被 智能客服→客服 洗成「人工客服」, 再被兜成 负责人
        assert_eq!(sanitize_self_reveal("我们是人工智能客服"), "我们是负责人");
        // 机器人裸词不拦 (可能真在卖扫地机器人)
        assert_eq!(sanitize_self_reveal("这款扫地机器人很好用"), "这款扫地机器人很好用");
    }

    #[test]
    fn send_channel_policy_forces_unicode_for_32bit_target() {
        // 32 位目标 → 必须逐字键入 (Unicode), 绝不许走 TSF 管道
        assert_eq!(
            send_channel_for(true, true),
            SendChannel::UnicodeKeying,
            "32 位目标 + IME 已启用: 必须逐字键入 (TSF 对 32 位进程不可达)"
        );
        assert_eq!(
            send_channel_for(true, false),
            SendChannel::UnicodeKeying,
            "32 位目标: 无论 IME 是否启用, 一律逐字键入"
        );
        // 个微 64 位 + IME 已启用 → TSF 照旧 (零回归)
        assert_eq!(
            send_channel_for(false, true),
            SendChannel::Tsf,
            "64 位目标 + IME 已启用: TSF 通道照旧 (个微零回归)"
        );
        // 64 位 + IME 未启用 → 逐字键入兜底
        assert_eq!(
            send_channel_for(false, false),
            SendChannel::UnicodeKeying,
            "64 位但 IME 未启用: 逐字键入兜底"
        );
    }

    /// v5.9.58 (老板 2026-10-15 拍板): 标题判据收紧 —— 「以微信开头 且 不含企业」。
    ///   真凶回归钉死: 「企业微信」绝不再被当微信主窗; 微信各正常形态一个不误伤。
    #[test]
    fn title_gate_rejects_wxwork_and_keeps_wechat() {
        // —— 必须拒绝 (企微全形态 + 合成标题) ——
        assert!(!title_is_wechat_main("企业微信"), "企微主窗标题 (用户机真凶)");
        assert!(!title_is_wechat_main("企业微信(1)"), "企微带角标");
        assert!(!title_is_wechat_main("企业微信 - 李晶·上海由杉"), "企微合成标题");
        assert!(!title_is_wechat_main("xx-企业微信"), "任意位置含企业都拒");
        assert!(!title_is_wechat_main(""), "空标题拒");
        assert!(title_is_wechat_main("微信群发助手设置"), "含微信但非企微仍放行 (老板8/25口径: 标题含微信即微信窗, 收紧只排除企业)");
        // —— 必须放行 (微信各形态, 回归最大风险) ——
        assert!(title_is_wechat_main("微信"), "微信 4.x 主窗整串 (老板机实测)");
        assert!(title_is_wechat_main("微信(1)"), "微信带未读角标 (不误伤)");
        assert!(title_is_wechat_main("微信(12)"), "多位角标");
        assert!(title_is_wechat_main("微信 【文件传输助手】"), "历史见过的窗内标题形态");
    }

    /// v5.9.58: 企微进程黑名单 —— 全形态承载进程一个不漏, 大小写不敏感。
    #[test]
    fn wxwork_process_blacklist_covers_all_forms() {
        assert_eq!(WXWORK_PROCESS_BLACKLIST.len(), 4);
        for name in ["WXWork", "WXWorkWeb", "WXWorkWebView", "WXWorkUpdate"] {
            assert!(
                WXWORK_PROCESS_BLACKLIST.iter().any(|p| p.eq_ignore_ascii_case(name)),
                "黑名单必须含 {name}"
            );
        }
        // 模拟枚举闸的大小写不敏感比较 (进程名实际取自文件名, 大小写可能不同)
        assert!("wxwork".eq_ignore_ascii_case(WXWORK_PROCESS_BLACKLIST[0]));
        // 微信进程绝不能进黑名单
        assert!(!WXWORK_PROCESS_BLACKLIST.iter().any(|p| p.eq_ignore_ascii_case("Weixin")));
    }

    /// v5.9.42b (老板 9/28 真机): 「文件传输助手」搜全名在下拉里排不到第一行,
    ///   必须降级成简名「文件传输」; 其他人名一律原样 (含空格变体也要命中)。
    #[test]
    fn search_query_maps_filehelper_only() {
        assert_eq!(search_query_for("文件传输助手"), "文件传输");
        assert_eq!(search_query_for(" 文件传输助手 "), "文件传输");
        assert_eq!(search_query_for("文件 传输 助手"), "文件传输"); // 去空格后仍命中
        assert_eq!(search_query_for("张文宇"), "张文宇");
        assert_eq!(search_query_for("小奥A007@奥乐齐"), "小奥A007@奥乐齐");
        // 只命中含完整「文件传输助手」子串的名字; 部分重合不误伤
        assert_eq!(search_query_for("文件传输"), "文件传输");
        assert_eq!(search_query_for("传输助手"), "传输助手");
    }

    /// v5.9.29 (王某 9/24 事故): 通道降级状态机边界 —
    ///   0/1 轮硬失败仍守红线试 TSF; 第 2 轮起降级粘贴; 每 5 轮回探, 探活即恢复。
    #[test]
    fn channel_bypass_decision_matrix() {
        assert_eq!(channel_bypass_decision(0, true), "tsf");
        assert_eq!(channel_bypass_decision(1, true), "tsf"); // 未达阈值, 探活也不提前恢复
        assert_eq!(channel_bypass_decision(2, false), "paste");
        assert_eq!(channel_bypass_decision(4, false), "paste");
        assert_eq!(channel_bypass_decision(5, false), "paste"); // 回探没活 → 继续降级
        assert_eq!(channel_bypass_decision(5, true), "recover");
        assert_eq!(channel_bypass_decision(10, true), "recover");
        assert_eq!(channel_bypass_decision(7, true), "paste"); // 非回探节拍不提前恢复
    }

    /// v5.9.26 (老板 9/22 令"哈少用"): 半句尾/句尾孤字哈确定性剥离。
    ///   边界钉死: 连串哈哈 (玩笑) 与词内哈 (哈士奇) 一个字都不许动。
    #[test]
    fn strip_clause_tail_ha_boundaries() {
        assert_eq!(strip_clause_tail_ha("我真不跟别家比哈，咱就说实在的"), "我真不跟别家比，咱就说实在的");
        assert_eq!(strip_clause_tail_ha("行哈"), "行");
        assert_eq!(strip_clause_tail_ha("那就先这样哈~"), "那就先这样~");
        // 保留: 玩笑连串 / 词内哈 / 句尾两个哈
        assert_eq!(strip_clause_tail_ha("哈哈 这图太魔性了"), "哈哈 这图太魔性了");
        assert_eq!(strip_clause_tail_ha("哈哈哈"), "哈哈哈");
        assert_eq!(strip_clause_tail_ha("你养的是哈士奇吗"), "你养的是哈士奇吗");
        assert_eq!(strip_clause_tail_ha("哈利波特那种"), "哈利波特那种");
        // 句中单独哈 (非句尾) 不动 — 只治口头禅尾音, 不做无根据改写
        assert_eq!(strip_clause_tail_ha("咱哈一声就行"), "咱哈一声就行");
    }

    // ══ v5.9.3 语音标记剥离 (老板 9/17 拍板: 带表情的短句要能上语音) ══
    fn emoji_wl() -> Vec<String> {
        ["微笑", "呲牙", "流泪"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn strip_emoji_bracket_keeps_body() {
        assert_eq!(strip_voice_markers_with("好的[微笑]", &emoji_wl()), "好的");
        assert_eq!(
            strip_voice_markers_with("收到啦[呲牙]稍等[微笑]", &emoji_wl()),
            "收到啦稍等"
        );
    }

    #[test]
    fn strip_send_file_protocol_lines() {
        let src = "这是资料\n[SEND_FILE:data/media/files/价格表.pdf]\n[SEND_IMAGE:data/media/images/a.png]\n请查收";
        assert_eq!(strip_voice_markers_with(src, &emoji_wl()), "这是资料\n请查收");
    }

    #[test]
    fn strip_placeholder_markers() {
        assert_eq!(
            strip_voice_markers_with(
                "[客户发了一条语音消息, 语音转文字没成功, 你没听清内容]",
                &emoji_wl()
            ),
            ""
        );
        assert_eq!(strip_voice_markers_with("好的[图片消息]", &emoji_wl()), "好的");
    }

    #[test]
    fn strip_keeps_unknown_brackets_for_gate() {
        // 未知方括号原样保留 → 上层闸见 '[' 仍降级文字 (绝不把机器协议念给客户)
        assert_eq!(strip_voice_markers_with("价格[待定]哦", &emoji_wl()), "价格[待定]哦");
        // 白名单外表情名不剥 (可能不是表情, 不猜)
        assert_eq!(strip_voice_markers_with("好的[旺柴]", &emoji_wl()), "好的[旺柴]");
    }

    #[test]
    fn strip_empty_whitelist_disables_emoji_removal() {
        // 探测表为空 = 表情功能整体关闭; 占位/协议标记照剥
        assert_eq!(strip_voice_markers_with("好的[微笑]", &[]), "好的[微笑]");
        assert_eq!(strip_voice_markers_with("好的\n[SEND_FILE:a.txt]", &[]), "好的");
    }

    #[test]
    fn pause_gate_blocks_first_second_after_own_keystrokes() {
        // v5.9.13 (老板 9/19 晚 实锤"等了 0ms 就放行"): 清框自己的 SendInput 会把
        //   is_human_recent 打成 false (假空闲), 旧逻辑第一次查询即放行 — 老板正在
        //   打字也被抢发。修后: 首查静默窗 (1.2s) 内即使 human_recent=false 也不放行。
        //   真机日志回放: 55.074 判"动过键鼠" → 55.253 (elapsed=179ms, human_recent=false
        //   由 bot 清框输入造成) → 旧逻辑放行, 新逻辑必须拦住。
        assert!(!pause_gate_ok(179, false), "179ms 假空闲不许放行 (9/19 实锤场景)");
        assert!(!pause_gate_ok(0, false));
        assert!(!pause_gate_ok(1_199, false), "静默窗未满不许放行");
        assert!(pause_gate_ok(1_200, false), "静默窗满且无真人活动 → 放行");
        assert!(pause_gate_ok(5_000, false));
        // 老板真在动键鼠 → 无论过了多久都不放行 (交给 15s 有界上限兜底)
        assert!(!pause_gate_ok(10_000, true));
    }

    #[test]
    fn strip_for_speech_removes_emoji_and_parens() {
        // v5.9.14 (老板 9/19 深夜令「语音回复绝对不能带表情文字」): 实锤语音念出"微笑" —
        //   emoji unicode 与圆括号形态是 strip_voice_markers 的漏网路, TTS 把它们念成表情名。
        use super::strip_for_speech;
        assert_eq!(strip_for_speech("好的😊"), "好的");
        assert_eq!(strip_for_speech("好的(微笑)"), "好的");
        assert_eq!(strip_for_speech("好的（微笑）呀"), "好的呀");
        assert_eq!(strip_for_speech("标准版68(一个月)能接受吗😊"), "标准版68能接受吗");
        assert_eq!(strip_for_speech("收到⭐️了→这边给您发🧧"), "收到了这边给您发");
        // 正常话术零误伤
        assert_eq!(strip_for_speech("咱看下装架子的地址时间和型号呗"), "咱看下装架子的地址时间和型号呗");
        // 剥完只剩 emoji+圆括号 = 只剩方括号本体职责外内容 ([咖啡] 由 strip_voice_markers 剥/gate 拒)
        assert_eq!(strip_for_speech("😊(微笑)[咖啡]"), "[咖啡]");
    }

    #[test]
    fn inbound_text_drift_ocr_jitter_and_misdamage_guards() {
        // v5.9.14: 账本模糊匹配 — OCR 局部抖字的两轮读数要认成同一条 (9/19 22:58 实锤
        //   同一句两次读出不同字符 → 已回消息被反复接话), 但不同消息不许误杀 (100% 必回)。
        use super::{inbound_text_drift, normalize_inbound};
        let ledger = normalize_inbound("说明语音识别和话术匹配都在正常运行。您发语音它确实能听懂内容再按您的话术回过去");
        // 同一条消息的局部抖字读数 (真机 22:58:37 原样形态: 多字被读错但框架还在)
        let jitter = normalize_inbound("说明语音识别和话术匹配都在正常运行。您发语音它确实能听懂内容再按您的话术回过去,").replace("话术", "话树");
        assert!(inbound_text_drift(&ledger, &jitter), "局部抖字必须认成同一条");
        // 完全不同的话题不许误判
        let other = normalize_inbound("您发报价单是想看哪款呀标准版一个月能回多少 用户说这个价格能不能再低点");
        assert!(!inbound_text_drift(&ledger, &other), "不同消息不许误杀 (会漏回)");
        // 短文本 (<10 字) 一律走精确匹配, 不模糊
        assert!(!inbound_text_drift("多少钱一个月", "多少钱一年了"), "短文本不参与模糊");
        // 长度差过大 = 两条不同消息
        let long = normalize_inbound("这是一个特别长的消息里头说了很多很多事情根本不是同一条对话内容整体长度差异很大");
        assert!(!inbound_text_drift(&ledger, &long), "长度差过大不判同条");
    }

    #[test]
    fn extract_peer_messages_image_bubble_swallows_inner_text() {
        // v5.9.15: 图片气泡内的 OCR 块 (截图画面文字) 不许当"对方文字消息",
        //   该位置产出一条 is_image 消息, 选靶/直传走 PNG 看图直答。
        crate::roi_detector::set_current_dpi_scale(1.0);
        // h=500: 气泡 rect 到 y=430, 气泡下方文字块在 y=470 — peer_img_with_bands 写死
        //   h=400 会把该块滤在边界外, 故此处内联一块 600x500 同款底图
        let (w, h) = (600i32, 500i32);
        let mut bgr = vec![255u8; (w * h * 3) as usize];
        for (y0, y1) in [(60i32, 100i32), (260, 300)] {
            for yy in y0..y1 {
                for xx in 340..540 {
                    let idx = (yy * w + xx) as usize * 3;
                    bgr[idx] = 220;
                    bgr[idx + 1] = 220;
                    bgr[idx + 2] = 220;
                }
            }
        }
        let blocks = vec![
            line("上面的文字", 390, 70, 80, 20),
            // 截图气泡内的两块"画面文字" (y 330/350 都落在气泡矩形 300..430 内)
            line("这图22:58是电脑版", 340, 330, 120, 18),
            line("微信界面说明文字", 340, 352, 110, 18),
            line("气泡下面的文字", 390, 470, 80, 20),
        ];
        let bub = crate::image_detect::ImageBubbleRoi {
            rect: (300, 300, 200, 130),
            png_bytes: vec![1, 2, 3],
        };
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[], Some(&bub));
        assert_eq!(msgs.len(), 3, "文字2条+图片1条: {:?}", msgs);
        assert_eq!(msgs[1].text, "[图片消息]");
        assert!(msgs[1].is_image);
        assert!(!msgs[1].is_voice);
        assert!(
            msgs.iter().all(|m| !m.text.contains("这图22:58")),
            "图片内文字绝不能出现在任何消息里: {:?}", msgs
        );
        // 无气泡参数 → 旧行为 (图内文字被当消息 — 保留回归对照)
        let old = extract_peer_messages(&blocks, &bgr, w, h, h, &[], None);
        assert!(old.iter().any(|m| m.text.contains("这图22:58")), "无气泡时保持旧行为");
    }

    #[test]
    fn deadloop_single_char_not_swallowed() {
        // v5.7.5 回归: 单字/短词即使出现在 AI 上条回复里, 也不应判为死循环被吞。
        assert!(!deadloop_reply_hit("发", "自拍照发您啦"), "单字'发'不应被吞");
        assert!(!deadloop_reply_hit("好", "好的收到啦马上处理"), "单字'好'不应被吞");
        assert!(!deadloop_reply_hit("在", "在的哈您说"), "单字'在'不应被吞");
        assert!(!deadloop_reply_hit("嗯", "嗯呢好的我看下"), "单字'嗯'不应被吞");
        assert!(!deadloop_reply_hit("？", "好的？没问题"), "单标点不应被吞");
    }

    /// v5.8.7 回声风暴加固: OCR 丢 [表情]/变标点 → 归一化比对兜住
    #[test]
    fn deadloop_normalized_hit_catches_stripped_emoji_and_punct() {
        // 真机 01:48 场景: bot 发"还没呢 刚忙完 您也早点休息哈 [咖啡]",
        // 微信把 [咖啡] 渲染成图片 → OCR 读回无表情文本 → 旧严格 contains 漏检
        assert!(deadloop_reply_hit(
            "还没呢 刚忙完 您也早点休息哈",
            "还没呢 刚忙完 您也早点休息哈 [咖啡]",
        ), "OCR 丢表情必须命中");
        assert!(deadloop_reply_hit(
            "厉害啊,辛苦啦!",
            "厉害啊 辛苦啦 [强]",
        ), "标点差异归一化后命中");
        // 单字/短词语义保持: 归一化不引入新的误吞
        assert!(!deadloop_reply_hit("发", "自拍照发您啦"));
        assert!(!deadloop_reply_hit("嗯", "嗯呢好的我看下"));
        // 无关文本不命中
        assert!(!deadloop_reply_hit("今天天气不错", "还没呢 刚忙完"));
    }

    /// v5.8.7 复读闸: 归一化完全一致才算复读; 承接式回复不误伤
    #[test]
    fn normalize_for_echo_parrot_detection() {
        assert_eq!(normalize_for_echo("睡觉吧，睡觉了没有？"), "睡觉吧睡觉了没有");
        assert_eq!(
            normalize_for_echo("厉害啊 辛苦啦 [强]"),
            normalize_for_echo("厉害啊辛苦啦"),
            "丢表情后归一化应相等"
        );
        // 承接式回复: 含对方词但整体不同 → 不相等 → 复读闸不拦
        assert_ne!(normalize_for_echo("在的哈"), normalize_for_echo("在吗"));
    }

    #[test]
    fn roi_build_rejects_changed_frame_size_instead_of_panicking() {
        // P0-1 回归: 重截图尺寸与首帧不一致时必须返 Err, 绝不允许越界切片
        //   (release panic="abort" → 越界 = 进程瞬间消失且无崩溃弹窗)
        let bgr = vec![128u8; 400 * 300 * 3];
        // 尺寸一致 + 合法 ROI → Ok, 且字节数严格等于 roi_w * ocr_h * 3 (ocr_h = 60 + (290-200))
        let ok = build_roi_bgr(&bgr, 400, 300, 400, 300, 10, 100, 15, 60, 200, 290)
            .expect("同尺寸 + 合法 ROI 应通过");
        assert_eq!(ok.len(), 100 * 150 * 3, "行数/字节数必须与 ocr_h 严格一致");
        // 新帧比首帧小 (用户缩小窗口 / 旧强制还原常量 把最大化窗还原成更小尺寸) → Err 而非 panic
        let small = vec![128u8; 200 * 150 * 3];
        assert!(
            build_roi_bgr(&small, 200, 150, 400, 300, 10, 100, 15, 60, 200, 290).is_err(),
            "缩小后的帧必须被拒绝"
        );
        // 尺寸同但 ROI 超出帧高 → Err
        assert!(build_roi_bgr(&bgr, 400, 300, 400, 300, 10, 100, 15, 60, 200, 999).is_err());
        // 参数退化 (roi_w<=0 / split 早于 top) → Err
        assert!(build_roi_bgr(&bgr, 400, 300, 400, 300, 10, 0, 15, 60, 200, 290).is_err());
        assert!(build_roi_bgr(&bgr, 400, 300, 400, 300, 10, 100, 15, 60, 5, 290).is_err());
    }

    fn ocr_line(text: &str, y: i32) -> OcrLine {
        OcrLine {
            text: text.to_string(),
            confidence: 0.9,
            x: 100,
            y,
            w: 200,
            h: 20,
        }
    }

    /// 灰底合成帧 (RGB 230) — 采样后 own=false, 模拟对方气泡/白底转写
    fn grey_bgr() -> Vec<u8> {
        vec![230u8; 600 * 800 * 3]
    }

    #[test]
    fn voice_duration_marker_including_misread() {
        // v5.7.9 回归: OCR 误读 '刃で"' (で 不是数字) 也必须判为时长标记
        // (9/12 02:15 实测: 旧判定要求含数字 → 乱码直接喂 LLM → "这字看着像乱码哈")
        assert!(is_voice_duration_marker("刃で\""));
        assert!(is_voice_duration_marker("\"6\""));
        assert!(is_voice_duration_marker("5\""));
        assert!(is_voice_duration_marker("刃2\""));
        assert!(!is_voice_duration_marker("好的"));
        assert!(!is_voice_duration_marker("看到了吗?"));
        assert!(!is_voice_duration_marker("这是一条正常的消息\""));
        assert!(!is_voice_duration_marker(""));
    }

    #[test]
    fn voice_wait_budget_scales_with_duration() {
        // v5.9.5 (老板 9/17 晚 "语音稍长就读不到转写"): 等待预算必须随语音时长增长,
        //   且封顶防长语音按住整条队列。公式: clamp(6000 + secs*600, 6000, 24000)。
        let budget = |secs: u64| -> u64 {
            if secs > 0 { (6000 + secs * 600).min(24_000) } else { 6_000 }
        };
        assert_eq!(budget(0), 6_000, "无角标 → 6s 基线 (与旧行为一致)");
        assert!(budget(5) > 6_000, "5 秒语音必须比基线宽");
        assert_eq!(budget(5), 9_000);
        assert_eq!(budget(20), 18_000);
        assert_eq!(budget(60), 24_000, "长语音封顶 24s");
        assert_eq!(budget(600), 24_000, "超长语音同样封顶");
    }

    #[test]
    fn parse_duration_handles_ocr_misread() {
        // 角标里混进误读壳也必须抠出秒数 (只拿它做帧间比较)
        assert_eq!(parse_duration_secs("5\""), 5);
        assert_eq!(parse_duration_secs("12\""), 12);
        assert_eq!(parse_duration_secs("刃3\""), 3);
        assert_eq!(parse_duration_secs("\"6\""), 6);
        assert_eq!(parse_duration_secs("好的"), 0, "无数字 → 0 (保守不触发延长)");
        assert_eq!(parse_duration_secs(""), 0);
        // 9/21 事故回归: 非角标文本一律 0 — "12:42" 曾被抠成 1242s → 等待预算顶满 24s
        assert_eq!(parse_duration_secs("12:42"), 0);
        assert_eq!(parse_duration_secs("2026-09-21"), 0);
        assert_eq!(parse_duration_secs("在吗，中午吃饭了吗？"), 0);
    }

    // ==== v5.8.0 语音转写直读 (老板 9/12 "转出文字了但 AI 没看到" 根治) ====
    fn ocr_line_at(text: &str, x: i32, y: i32) -> OcrLine {
        OcrLine {
            text: text.to_string(),
            confidence: 0.9,
            x,
            y,
            w: 160,
            h: 20,
        }
    }

    // ==== v5.8.1 客户消息身份去重 (老板 9/12 "回答碎+重复前面的问题") ====
    #[test]
    fn inbound_dedup_catches_same_question_twice() {
        // 9/12 10:51:46 / 10:51:58 铁证: 同一句被两次 fire 各回一次 → 第二遍必须被剔除
        let now = std::time::Instant::now();
        let prev = vec![("我问你一些其他的新业务".to_string(), now)];
        // 标点/空白抖动不影响判定
        assert!(inbound_already_answered(
            &prev, "我问你一些其他的新业务。", now, std::time::Duration::from_secs(180)
        ));
        assert!(!inbound_already_answered(
            &prev, "保洁上门多少钱?", now, std::time::Duration::from_secs(180)
        ));
    }

    #[test]
    fn inbound_dedup_window_expires_and_ignores_short_text() {
        let now = std::time::Instant::now();
        let old = now - std::time::Duration::from_secs(400);
        let prev = vec![("吃早饭了吗".to_string(), old)];
        // 超窗 (180s) → 不再剔除 (客户 7 分钟后再问同一句要正常回答)
        assert!(!inbound_already_answered(
            &prev, "吃早饭了吗？", now, std::time::Duration::from_secs(180)
        ));
        // 短文本 (<2 字) 永不参与去重, 防误伤 "在" / "好"
        let prev2 = vec![("好".to_string(), now)];
        assert!(!inbound_already_answered(
            &prev2, "好", now, std::time::Duration::from_secs(180)
        ));
        assert_eq!(normalize_inbound(" 在，吗？ "), "在吗");
    }

    #[test]
    fn voice_anchor_uses_marker_when_icon_missing() {
        // v5.8.0: 声波图标没扫到 → 用时长标记块当锚 (9/12 那轮失败没留下任何图标日志)
        let blocks = vec![ocr_line_at("”3\"", 120, 520), ocr_line("很早的消息", 300)];
        assert_eq!(voice_anchor_y(&blocks, 600, None), Some(520));
        assert_eq!(voice_anchor_y(&blocks, 600, Some(480)), Some(480));
    }

    #[test]
    fn transcription_direct_read_takes_longest_peer_block() {
        // v5.8.0 核心回归: 转写文字就挂在屏上 → 直读出来喂 AI (不再走占位文案)
        let blocks = vec![
            ocr_line_at("”3\"", 120, 520),                  // 时长角标 → 排除
            ocr_line_at("09:04", 60, 545),                  // 时间戳 → 排除
            ocr_line_at("明天下午三点上门装架子", 100, 570),   // 转写 ← 命中
            ocr_line_at("好的没问题", 100, 900),              // 窗口外 (vy+110 之外)
        ];
        let hit = find_transcription_near_voice(&blocks, &grey_bgr(), 600, 800, 520);
        assert_eq!(hit.as_deref(), Some("明天下午三点上门装架子"));
    }

    #[test]
    fn transcription_direct_read_skips_own_bubble() {
        // 自己(绿气泡)那侧的文字不算客户转写
        let mut green = vec![0u8; 600 * 800 * 3];
        for px in green.chunks_exact_mut(3) {
            px[0] = 165;
            px[1] = 230;
            px[2] = 155;
        }
        let blocks = vec![ocr_line_at("明天下午三点上门装架子", 100, 570)];
        assert_eq!(find_transcription_near_voice(&blocks, &green, 600, 800, 520), None);
    }

    #[test]
    fn transcription_direct_read_merges_wrapped_lines() {
        // 转写折行 (y 差 <25) 必须拼成一句
        let blocks = vec![
            ocr_line_at("明天下午三点我们", 100, 570),
            ocr_line_at("上门给您装架子", 100, 588),
        ];
        let hit = find_transcription_near_voice(&blocks, &grey_bgr(), 600, 800, 520);
        assert_eq!(hit.as_deref(), Some("明天下午三点我们上门给您装架子"));
    }

    #[test]
    fn transcription_direct_read_ignores_stray_noise() {
        // 只有角标/时间戳/我方文字时不能瞎读 (宁可不回复, 也不能喂错内容)
        let blocks = vec![
            ocr_line_at("”3\"", 120, 520),
            ocr_line_at("星期日", 60, 560),
            ocr_line_at("好", 100, 575),
        ];
        assert_eq!(find_transcription_near_voice(&blocks, &grey_bgr(), 600, 800, 520), None);
        assert!(is_timestamp_like("星期日"));
        assert!(is_timestamp_like("09:04"));
        assert!(!is_timestamp_like("明天下午三点"));
    }

    #[test]
    fn expanded_transcription_found_near_icon() {
        let blocks = vec![
            ocr_line("刃2\"", 500),                          // 气泡时长角标 (<4 字, 不参与)
            ocr_line("再发一下你们的地址。", 530),            // 转写 (vy+30)
            ocr_line("很早以前的历史消息内容啊", 400),        // 窗口外 (vy-100)
        ];
        let done = vec!["再发一下你们的地址。".to_string()];
        let hit = find_expanded_transcription(&blocks, &grey_bgr(), 600, 800, 500, &done);
        assert_eq!(hit.as_deref(), Some("再发一下你们的地址。"));
    }

    #[test]
    fn expanded_transcription_short_5char() {
        // v5.7.9 回归: 5 字转写 "看到了吗?" (≥4) 必须能命中 — 旧阈值 ≥6 漏掉
        let blocks = vec![ocr_line("看到了吗?", 530)];
        let done = vec!["看到了吗?".to_string()];
        let hit = find_expanded_transcription(&blocks, &grey_bgr(), 600, 800, 500, &done);
        assert_eq!(hit.as_deref(), Some("看到了吗?"));
    }

    #[test]
    fn expanded_transcription_skips_own_bubble() {
        // v5.7.9 回归: 绿色 own 块即使文本匹配已记录转写也不参与 (防记录污染后自命中)
        let blocks = vec![ocr_line("再发一下你们的地址。", 530)];
        let done = vec!["再发一下你们的地址。".to_string()];
        // 绿底帧 (BGR: B=165 G=230 R=155 → 采出绿色 → own=true)
        let mut green = vec![0u8; 600 * 800 * 3];
        for px in green.chunks_exact_mut(3) {
            px[0] = 165;
            px[1] = 230;
            px[2] = 155;
        }
        assert!(find_expanded_transcription(&blocks, &green, 600, 800, 500, &done).is_none());
    }

    #[test]
    fn expanded_transcription_not_matched_without_record() {
        // voice_done 没记录 (从未转过) → None → 走右键转换路径, 不误伤
        let blocks = vec![ocr_line("一条从未转换过的转写", 530)];
        let done: Vec<String> = vec![];
        assert!(find_expanded_transcription(&blocks, &grey_bgr(), 600, 800, 500, &done).is_none());
    }

    #[test]
    fn expanded_transcription_window_bounds() {
        // 窗口边界: vy-12 以上 / vy+110 以下的块不算 (老转写都在 vy 上方, 一刀切断)
        //   9/21 放宽: 原 56 下界漏掉渲染在 ~57-61px 的转写 → 防折叠闸失效 (12:42 张女士轮铁证)
        let blocks = vec![
            ocr_line("上一条语音的老转写文本", 470), // vy-30: 窗口上方 → 排除
            ocr_line("放在很下面的一条转写", 620),   // vy+120: 窗口下方 → 排除
        ];
        let done = vec![
            "上一条语音的老转写文本".to_string(),
            "放在很下面的一条转写".to_string(),
        ];
        assert!(find_expanded_transcription(&blocks, &grey_bgr(), 600, 800, 500, &done).is_none());
        // 9/21 回归: 57-61px 的转写必须命中 (此前 56px 闸漏判 → 再右键 = 折叠)
        let hit = find_expanded_transcription(
            &[ocr_line("在吗，中午吃饭了吗？", 560)],
            &grey_bgr(), 600, 800, 500,
            &["在吗，中午吃饭了吗？".to_string()],
        );
        assert_eq!(hit.as_deref(), Some("在吗，中午吃饭了吗？"));
    }

    #[test]
    fn expanded_transcription_merges_wrapped_lines() {
        // 转写折行成两块 (y 差 <25) → 自上而下拼接;
        //   9/21 窗口放宽到 vy+110 后, vy+100 的"更下面的独立文字消息"进了窗口 —
        //   但"取最下面一组折行 (y 差 >25 断开)"的合并语义保证它不会被并进上一段
        //   (600 与 550 差 50 > 25 → 断开), 拼接结果只含折行两块。
        let blocks = vec![
            ocr_line("再发一下你们的地址和", 528),
            ocr_line("收货的城市名称呗", 550),      // 与上行差 22 → 同段折行
            ocr_line("更下面的独立文字消息", 600),   // 与上行差 50 → 独立段, 取最下面一组
        ];
        let done = vec![
            "再发一下你们的地址和".to_string(),
            "收货的城市名称呗".to_string(),
            "更下面的独立文字消息".to_string(),
        ];
        let hit = find_expanded_transcription(&blocks, &grey_bgr(), 600, 800, 500, &done);
        assert_eq!(hit.as_deref(), Some("再发一下你们的地址和收货的城市名称呗"));
    }

    #[test]
    fn deadloop_long_ai_fragment_still_swallowed() {
        // 反向锁死: OCR 把 AI 自己的长回复漏字读回 (peer≥4 且为 reply 子串) 仍须命中剔除,
        // 证明加 ≥4 前置没削弱死循环治理。
        assert!(deadloop_reply_hit("请问有什么可以帮", "您好, 请问有什么可以帮您"));
        // 正向: OCR 读到整段 reply (peer 含 reply) 命中。
        assert!(deadloop_reply_hit("您好 请问有什么可以帮您", "请问有什么可以帮"));
        // 对方正常新消息 → 不命中。
        assert!(!deadloop_reply_hit("那你们几点下班", "您好, 请问有什么可以帮您"));
    }

    #[test]
    fn looks_like_address_hits() {
        assert!(looks_like_address("广东省深圳市南山区科技园路1号"));
        assert!(looks_like_address("杭州市西湖区文三路 100 号"));
    }

    #[test]
    fn looks_like_address_misses() {
        assert!(!looks_like_address("中山路1号"));
        assert!(!looks_like_address("这是一条很长的普通聊天消息没有地址"));
        assert!(!looks_like_address(""));
    }

    // v5.38.9 P0 内核句柄泄漏回归闸。
    //   背景: get_process_name 每次调用都 OpenProcess, 而旧版成功路径直接 return、从不 CloseHandle
    //   → 实测空闲状态每秒漏 20 个句柄 (30 秒 +597, 折算 7.2 万/小时)。它由窗口扫描每轮调用,
    //   泄漏会一直持续到内核池见底, 而 CPU/内存全都看不出异常 —— 只能靠"句柄数"这把尺子。
    //   容差说明: 同进程里其他并行单测也会开关句柄, 所以放宽到 +100; 有 bug 时是 +300, 分得开。
    #[test]
    fn test_get_process_name_does_not_leak_handles() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        fn count() -> u32 {
            let mut c = 0u32;
            unsafe {
                let _ = GetProcessHandleCount(GetCurrentProcess(), &mut c);
            }
            c
        }
        let pid = std::process::id();
        let _ = get_process_name(pid); // 预热 (首次会加载 psapi)
        let before = count();
        for _ in 0..300 {
            let _ = get_process_name(pid);
        }
        let after = count();
        assert!(
            after <= before + 100,
            "get_process_name 泄漏内核句柄: {} → {} (300 次调用) — 必须 CloseHandle (含成功路径的提前 return)",
            before,
            after
        );
    }

    #[test]
    fn test_is_human_recent_excludes_bot_injection() {
        // 老板 9/10 实锤误判: bot 注入后 t 时刻查询, idle≈since_self≈t (同源) → 不是人
        assert!(!is_human_recent(2_000, 2_000), "bot 注入后 2s 查询, 不算人工");
        assert!(!is_human_recent(500, 500), "bot 注入后 0.5s 查询, 不算人工");
        // 交错瞬间: 老板动了但 bot 注入更晚 → 按 bot 处理 (AI 优先, 老板让路拍板)
        assert!(!is_human_recent(300, 300), "bot 刚注入刷新了系统时间, 放行");
    }

    #[test]
    fn test_is_human_recent_detects_real_human() {
        // v5.8.14 B 档: 真人工窗口 12s → 5s。老板 4s 前动了鼠标, bot 上次注入是 120s 前 → 真人工, 让路
        assert!(is_human_recent(4_000, 120_000));
        // 老板 1s 前动, bot 上次注入 30s 前 → 人工
        assert!(is_human_recent(1_000, 30_000));
    }

    #[test]
    fn test_is_human_recent_idle_window_and_overflow() {
        // v5.8.14 边界钉死: 4.999s 算人工, 5s 整起即放行 (放宽档防回退)
        assert!(is_human_recent(4_999, 120_000));
        assert!(!is_human_recent(5_000, 120_000), "5s 窗口: 恰好 5s 不再拦 (旧 12s 过激, 老板 9/14 拍板放宽)");
        // 空闲超窗 → 放行 (不管 since_self)
        assert!(!is_human_recent(20_000, 120_000));
        // 查询失败 idle=u32::MAX → saturating_add 防溢出, 放行 (每条必回优先)
        assert!(!is_human_recent(u32::MAX, 60_000));
    }

    #[test]
    fn test_unmarked_injection_would_false_positive() {
        // v5.8.14 根因防回退 (9/14 客户"重复回复"投诉): send_down 曾是唯一没刷自注入时间戳的
        //   注入原语 → 它注入 3s 后查询: idle=3s 而 since_self=120s (时间戳没更新) → 判成"真人在动"
        //   → 轮首键鼠闸白挂, 消息留在列表, 下轮重生成 → 重复发送的放大器。
        //   现在 input.rs::send_down 已补 mark_bot_input_activity(), 此用例钉死判据语义:
        //   注入被正确登记时 (idle≈since_self) 必须放行。
        assert!(!is_human_recent(3_000, 3_000), "bot 注入后 3s: 同源时间戳 → 不是人");
        assert!(is_human_recent(3_000, 120_000), "漏标注入 (本场景) 会长这样 — 所以每个原语必须 mark");
    }

    /// v5.8.20 (老板 9/15 拍板"轮首让路闸直接取消, 信息来了 100% 必须马上反应, 可以抢鼠标"):
    ///   防回退用例 —— 源码级钉死"激活路径上不许再有任何人工活动判据"。
    ///   背景: v5.38.5 的 hold_for_human_activity 在阶段1 就把整轮按住 (最长 180s 后放弃本轮),
    /// v5.9.17: 渲染挂死检测阈值 (9/20 下午事故: 白屏十几轮无人知晓)。
    ///   保守侧钉死: 2 轮 (消息气泡在别屏/刚点开未渲染完的正常过渡) 不报, 3 轮起报。
    #[test]
    fn render_stuck_suspect_threshold() {
        assert!(!render_stuck_suspect(0));
        assert!(!render_stuck_suspect(1));
        assert!(!render_stuck_suspect(2));
        assert!(render_stuck_suspect(3));
        assert!(render_stuck_suspect(10));
    }

    ///   导致"点任务栏/双击绿圆"这些可见动作一次都没发生 = 老板 9/15 三报的"来信息没反应"。
    ///   这个用例的价值: 谁哪天"顺手"把人工避让加回轮首, 测试立刻红 (比真机复现快 20 分钟)。
    #[test]
    fn test_round_start_has_no_human_gate() {
        let full = include_str!("watcher.rs");
        // 只看**生产代码段**: 测试段本身必然写着这些禁用字面量 (断言/注释),
        // 不切掉就变成"自指"——用例永远红。切点 = 第一个 #[cfg(test)] 模块声明。
        let cut = full
            .find("#[cfg(test)]")
            .expect("找不到测试模块声明 — 用例锚点失效, 请同步更新");
        let src = &full[..cut];
        // ① 已删的闸 (调用形式 + 定义形式) 不许回来
        assert!(
            !src.contains("hold_for_human_activity(round_start)"),
            "轮首让路闸调用又出现了 — 老板 9/15 明确取消 (激活必须零延迟)"
        );
        assert!(
            !src.contains("fn hold_for_human_activity"),
            "轮首让路闸函数又出现了 — 老板 9/15 明确取消"
        );
        assert!(
            !src.contains("本轮已等待 3 分钟仍无空闲"),
            "『等 3 分钟放弃本轮』的文案又出现了 — 老板 9/15 明确取消"
        );
        // ② process_one_round 从进入 到 步骤2「只读预检」之间, 不许出现任何人工作判据,
        //    也绝不许出现温和激活 —— 阶段一-6 延迟激活: 轮首 0 次窗口激活,
        //    真正发送前一刻才 prepare_wechat_foreground (见 send_reply_to_wechat)。
        let s = src
            .find("fn process_one_round(hwnd: HWND)")
            .expect("process_one_round 不见了 — 用例锚点失效, 请同步更新");
        let rest = &src[s..];
        let e = rest
            .find("步骤2: 只读预检 (延迟激活, 轮首不抢前台)")
            .expect("步骤2 只读预检锚点不见了 — 用例锚点失效, 请同步更新");
        let head = &rest[..e];
        assert!(
            !head.contains("is_human_recent") && !head.contains("hold_for_human"),
            "激活路径 (阶段1) 里又出现了人工活动判据 — 会让激活延迟/整轮被按住, 老板 9/15 否决过"
        );
        assert!(
            !head.contains("prepare_wechat_foreground"),
            "轮首出现温和激活 — 阶段一-6 延迟激活要求 0 次窗口激活, 必须推到真正发送前"
        );
        // ③ 回车带护栏改为"有界等停手", 必须有上限且必须刷看门狗心跳 (否则 420s 自愈会误杀正常等待)
        assert!(src.contains("fn wait_for_human_pause()"), "回车带有界等待函数不见了");
        assert!(
            src.contains("const MAX_WAIT_MS: u64 = 15_000;"),
            "回车带等待上限必须是明确的有界常量 (老板 9/15 否决『无限挂住本轮』)"
        );
        assert!(
            src.contains("crate::reply_pipeline::stage_mark(6); // 心跳"),
            "回车带等待期必须刷 stage 心跳 — 否则看门狗会把这 15s 误判成卡死并自愈重启"
        );
    }

    fn line(text: &str, x: i32, y: i32, w: i32, h: i32) -> OcrLine {
        OcrLine { text: text.to_string(), confidence: 0.9, x, y, w, h }
    }

    #[test]
    fn test_extract_peer_filters_own_green() {
        // 构造: 白底图 + 对方灰色消息 (y=200) + 自己绿色消息 (y=300)
        // 自己: 绿底 BGR (155, 230, 165) → G > R+30 & G > B+20 & G > 200 → 排除
        // 对方: 灰底 BGR (250, 250, 250) → 保留
        // v5.6.1: 气泡画在 x>=CHAT_LIST_WIDTH(311) 右侧 — 老板 8/27 P0 左侧栏过滤会
        //   拦掉旧测试画在 x=100..300 的气泡 (中心 200 < 311)
        let w = 600;
        let h = 400;
        let mut bgr = vec![255u8; (w * h * 3) as usize]; // 白色背景

        // 画对方灰色气泡 (y=200 区域)
        for yy in 180..230 {
            for xx in 340..540 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 220;
                bgr[idx + 1] = 220;
                bgr[idx + 2] = 220;
            }
        }
        // 画自己绿色气泡 (y=300 区域)
        for yy in 280..330 {
            for xx in 340..540 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 155;
                bgr[idx + 1] = 230;
                bgr[idx + 2] = 165;
            }
        }

        let blocks = vec![
            line("对方消息", 390, 205, 80, 20),
            line("自己回复", 390, 305, 80, 20),
        ];
        let peer = extract_peer_latest_line(&blocks, &bgr, w, h, h);
        // 只应提取对方 (灰色, y=205)
        assert_eq!(peer, "对方消息");
    }

    #[test]
    fn test_extract_peer_sorts_by_y_desc() {
        // 两条对方消息, Y 倒序 → 最新 (Y 大) 优先
        // v5.6.1: 气泡画在 x>=CHAT_LIST_WIDTH(311) 右侧 (同上)
        let w = 600;
        let h = 400;
        let mut bgr = vec![255u8; (w * h * 3) as usize];
        // 两条对方消息 y 差 = 25:
        //   > 25 会触发"孤立时间戳"启发式 (top1 被当成时间戳降级), < 25 会触发同行合并;
        //   恰好 25 两个分支都不进 → 纯测 Y 倒序取最新
        for yy in 100..150 {
            for xx in 340..540 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 220; bgr[idx+1] = 220; bgr[idx+2] = 220;
            }
        }
        for yy in 125..175 {
            for xx in 340..540 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 220; bgr[idx+1] = 220; bgr[idx+2] = 220;
            }
        }
        let blocks = vec![
            line("旧消息", 390, 125, 60, 20),
            line("新消息", 390, 150, 60, 20),
        ];
        let peer = extract_peer_latest_line(&blocks, &bgr, w, h, h);
        assert_eq!(peer, "新消息");
    }

    // ================= v5.9.11 逐条回复 (老板 9/18 拍板): 全量对方消息 + 选靶 =================

    /// 造 600x400 白底图, 在给定 y 带画对方灰气泡
    fn peer_img_with_bands(bands: &[(i32, i32)]) -> Vec<u8> {
        let (w, h) = (600i32, 400i32);
        let mut bgr = vec![255u8; (w * h * 3) as usize];
        for (y0, y1) in bands {
            for yy in *y0..*y1 {
                for xx in 340..540 {
                    if yy < 0 || yy >= h || xx >= w { continue; }
                    let idx = (yy * w + xx) as usize * 3;
                    bgr[idx] = 220; bgr[idx + 1] = 220; bgr[idx + 2] = 220;
                }
            }
        }
        bgr
    }

    #[test]
    fn extract_peer_messages_old_to_new_and_voice_flagged() {
        // DPI 全局钉 1.0 (避免前置 DPI 测试污染 → chat_left 漂移把块滤掉)
        crate::roi_detector::set_current_dpi_scale(1.0);
        let (w, h) = (600i32, 400i32);
        let bgr = peer_img_with_bands(&[(60, 100), (160, 200), (260, 300)]);
        let blocks = vec![
            line("第一条", 390, 70, 60, 20),
            line("3\"", 390, 170, 40, 20), // 未转写语音的时长角标
            line("第三条", 390, 270, 60, 20),
        ];
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[], None);
        assert_eq!(msgs.len(), 3, "三条对方消息都要出来 (旧代码只出最后一条)");
        assert_eq!(msgs[0].text, "第一条");
        assert!(!msgs[0].is_voice);
        assert!(msgs[1].is_voice, "时长角标必须标成语音");
        assert_eq!(msgs[1].text, VOICE_UNCONVERTED_PLACEHOLDER, "语音未转写 = 占位文案");
        assert_eq!(msgs[2].text, "第三条");
        assert!(msgs[0].y < msgs[1].y && msgs[1].y < msgs[2].y, "顺序必须是 老 → 新");
    }

    #[test]
    fn extract_peer_messages_voice_icon_graphic_catches_ocr_dropped_marker() {
        // v5.9.13 (老板 9/19 晚"对面发语音还是回文字"): OCR 把时长角标的引号丢了 ("3\"" 读成 "3")
        //   → 文本判据失效 → 语音被当文字 → in_voice=false → 回文字。图形判据兜底:
        //   步骤4.5 声波图标 (模板匹配, 不依赖 OCR 文本) 命中 y 与锚 y 同高 (±45px) → 判语音。
        crate::roi_detector::set_current_dpi_scale(1.0);
        let (w, h) = (600i32, 400i32);
        let bgr = peer_img_with_bands(&[(60, 100)]);
        let blocks = vec![line("3", 390, 70, 30, 20)]; // 引号被 OCR 吃掉 (单数字, 不命中角标)
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[], None);
        assert!(!msgs[0].is_voice, "无图标无角标 → 保持文字判定 (不许误判)");
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[70], None);
        assert!(msgs[0].is_voice, "声波图标同高 → 判语音 (兜底 OCR 丢引号)");
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[110], None);
        assert!(msgs[0].is_voice, "差 40px 仍在 ±45px 气泡窗口内");
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[130], None);
        assert!(!msgs[0].is_voice, "差 60px = 别的消息的图标, 不许误判");
    }

    #[test]
    fn extract_peer_messages_merges_lines_and_skips_own() {
        crate::roi_detector::set_current_dpi_scale(1.0);
        let (w, h) = (600i32, 400i32);
        let mut bgr = peer_img_with_bands(&[(60, 120)]);
        for yy in 240..300 { // 自己的绿色气泡
            for xx in 340..540 {
                let idx = (yy * w + xx) as usize * 3;
                bgr[idx] = 155; bgr[idx + 1] = 230; bgr[idx + 2] = 165;
            }
        }
        let blocks = vec![
            line("第一行", 390, 70, 60, 20),
            line("第二行", 390, 90, 60, 20),    // 与上行 y 差 20 (<25) → 同一条折行
            line("我的回复", 390, 265, 60, 20), // 自己 → 不进列表
        ];
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[], None);
        assert_eq!(msgs.len(), 1, "折行合并成一条 + 自己气泡排除");
        assert_eq!(msgs[0].text, "第一行第二行", "折行按读序拼 (老行在前)");
    }

    #[test]
    fn pick_unanswered_target_rules() {
        use super::{pick_unanswered_target, PeerMsg};
        let mk = |t: &str, y: i32, v: bool| PeerMsg { text: t.to_string(), y, is_voice: v, is_image: false };

        // 账本为空 (本次运行还没回过任何一条) → 一律不选: 重启后不翻旧账
        let m2 = vec![mk("A", 100, false), mk("B", 200, false)];
        assert_eq!(pick_unanswered_target(&m2, &[Some(false), Some(false)], false), None);

        // 正常连发: 选最老的那条没回过的 (逐条回复, 先早后晚)
        assert_eq!(pick_unanswered_target(&m2, &[Some(false), Some(false)], true), Some(0));

        // 遇"已回过"当边界 → 边界以上的历史不再看 (防翻旧账)
        let m3 = vec![mk("旧账", 60, false), mk("边界", 160, false), mk("新的", 260, false)];
        assert_eq!(
            pick_unanswered_target(&m3, &[Some(false), Some(true), Some(false)], true),
            Some(2),
            "0 号在已回过那条之上 → 不许选"
        );

        // 短句/占位 (None 且非语音): 跳过不判, 但不当边界
        assert_eq!(
            pick_unanswered_target(&m3, &[Some(false), None, Some(false)], true),
            Some(0),
            "中间一条无从判断 → 继续往上找, 老的未回消息仍要回"
        );

        // 语音没转写 (None + is_voice) → 也是候选 (调用方负责定向转写)
        let mv = vec![mk("1\"", 100, true), mk("新消息", 220, false)];
        assert_eq!(pick_unanswered_target(&mv, &[None, Some(false)], true), Some(0));

        // 状态数组长度不符 → 保守不选 (宁可漏, 不可错)
        assert_eq!(pick_unanswered_target(&m2, &[Some(false)], true), None);
    }

    #[test]
    fn pick_unanswered_target_scan_caps() {
        use super::{pick_unanswered_target, PeerMsg, PEER_SCAN_MAX, PEER_SCAN_MAX_GAP};
        let mk = |t: &str, y: i32, v: bool| PeerMsg { text: t.to_string(), y, is_voice: v, is_image: false };

        // 设计值钉死: 两道上限是拍板过的防翻旧账设计, 改动必须是有意识的
        assert_eq!(PEER_SCAN_MAX, 6);
        assert_eq!(PEER_SCAN_MAX_GAP, 520);

        // 扫窗上限: 一波连发 8 条全没回过 → 从底部只往上扫 6 条 (i=7..2),
        //   窗口内最老的 i=2 入选; 第 7 条以外的更老消息 (i=1/0) 不许选
        //   (留给后续补轮/下一次触发 — 防 OCR 把屏上远端历史误当未回)
        let burst: Vec<PeerMsg> = (0..8).map(|k| mk(&format!("第{k}"), 100 + k as i32 * 100, false)).collect();
        let all_un: Vec<Option<bool>> = vec![Some(false); 8];
        assert_eq!(pick_unanswered_target(&burst, &all_un, true), Some(2), "扫窗上限: 只到第 6 条");

        // 距离上限: 恰好 520px = 还在窗口内 (判据是 > 才截断, 边界取等); 521px = 出窗
        let edge = vec![mk("老消息", 280, false), mk("新消息", 800, false)];
        assert_eq!(pick_unanswered_target(&edge, &[Some(false), Some(false)], true), Some(0),
            "整 520px = 边界取等, 老消息仍在窗内");
        let beyond = vec![mk("老消息", 279, false), mk("新消息", 800, false)];
        assert_eq!(pick_unanswered_target(&beyond, &[Some(false), Some(false)], true), Some(1),
            "521px = 出窗, 只能选窗内的新消息");

        // 语音候选同样受距离上限约束 (语音优先 ≠ 可以翻得更远)
        let v_far = vec![mk("5\"", 100, true), mk("文字", 700, false)];
        assert_eq!(pick_unanswered_target(&v_far, &[None, Some(false)], true), Some(1),
            "出窗语音 (差 600px) 不当候选");

        // 组合: 距离上限先于扫窗上限截断 — 窗内逐条向上取最老, 一出 520px 即停
        let mixed = vec![
            mk("远老", 100, false),  // gap 900 > 520 → 截断
            mk("近老1", 520, false), // gap 480 → 候选
            mk("近老2", 600, false), // gap 400 → 候选
            mk("最新", 1000, false),
        ];
        assert_eq!(pick_unanswered_target(&mixed, &[Some(false); 4], true), Some(1),
            "窗内最老可回 = 近老1");
    }

    #[test]
    fn extract_peer_latest_line_agrees_with_messages_tail() {
        // 重构 collect_peer_blocks 后: "最下面一条" 必须与全量列表的最后一条一致
        crate::roi_detector::set_current_dpi_scale(1.0);
        let (w, h) = (600i32, 400i32);
        let bgr = peer_img_with_bands(&[(60, 100), (160, 200)]);
        let blocks = vec![
            line("上一条", 390, 70, 60, 20),
            line("最新一条", 390, 170, 60, 20),
        ];
        let latest = extract_peer_latest_line(&blocks, &bgr, w, h, h);
        let msgs = extract_peer_messages(&blocks, &bgr, w, h, h, &[], None);
        assert_eq!(latest, msgs.last().unwrap().text);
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

    // ==================== v5.8.12: 归属判据 (浅色/深色主题) 真像素 fixture ====================
    // 全部数值取自真机截图测得的像素 (不是合成色块):
    //   浅色主题 (老板机): 自己绿 BGR(155,230,165) / 对方灰 BGR(220,220,220) / 背景白 (255,255,255)
    //   深色主题 (老板朋友机 9/13 21:20 截图): 自己绿 BGR(138,206,52) / 对方灰 BGR(48,47,47) / 背景 BGR(31,30,30)

    /// 造一张 w x h 的画布, 用给定 BGR 填 [x1,x2)x[y1,y2) 区域
    fn canvas(w: i32, h: i32, bg: (u8, u8, u8)) -> Vec<u8> {
        let mut v = vec![0u8; (w * h * 3) as usize];
        for i in 0..(w * h) as usize {
            v[i * 3] = bg.0;
            v[i * 3 + 1] = bg.1;
            v[i * 3 + 2] = bg.2;
        }
        v
    }
    fn fill(bgr: &mut [u8], w: i32, x1: i32, y1: i32, x2: i32, y2: i32, c: (u8, u8, u8)) {
        for y in y1..y2 {
            for x in x1..x2 {
                let i = (y * w + x) as usize * 3;
                bgr[i] = c.0;
                bgr[i + 1] = c.1;
                bgr[i + 2] = c.2;
            }
        }
    }

    /// 深色主题下自己的绿气泡必须判成"自己" —— 老板 9/13 P0 (朋友机深色主题) 的回归测试。
    ///   旧判据 (G>180 && R∈[100,220]) 在深色主题下 R=52 必然判 False → 这次修的就是它。
    #[test]
    fn dark_theme_own_green_bubble_is_own() {
        let w = 200;
        let h = 60;
        let mut bgr = canvas(w, h, (31, 30, 30)); // 深色背景
        fill(&mut bgr, w, 0, 0, w, h, (138, 206, 52)); // 自己绿 (BGR)
        // 中心 (100,30), 文字 bbox 80x20
        let (old_rule_own, ar, ag, ab, n) = sample_bubble_color(&bgr, w, h, 100, 30, 80, 20);
        assert!(n > 100, "样本数应足够: {}", n);
        assert!(ag > 100.0, "深色主题绿气泡 G={} 应 > 100, RGB=({},{},{})", ag, ar, ag, ab);
        assert!(old_rule_own, "深色主题自己的绿气泡必须判成自己 (旧绝对量判据会判 False)");
    }

    /// 深色主题下对方的灰气泡 / 深色背景都必须判成"不是自己" (否则客户消息会被当成自己发的丢掉)
    #[test]
    fn dark_theme_peer_gray_and_bg_are_not_own() {
        let w = 200;
        let h = 60;
        let mut peer = canvas(w, h, (31, 30, 30));
        fill(&mut peer, w, 0, 0, w, h, (48, 47, 47)); // 对方灰 (BGR)
        let (own_peer, _, _, _, _) = sample_bubble_color(&peer, w, h, 100, 30, 80, 20);
        assert!(!own_peer, "深色主题对方灰气泡不能判成自己");

        let bg = canvas(w, h, (31, 30, 30));
        let (own_bg, _, _, _, _) = sample_bubble_color(&bg, w, h, 100, 30, 80, 20);
        assert!(!own_bg, "深色背景不能判成自己");
    }

    /// 浅色主题回归 (老板机): 绿=自己 / 灰=对方 / 白背景=不是自己
    #[test]
    fn light_theme_green_own_gray_peer() {
        let w = 200;
        let h = 60;
        let mut own = canvas(w, h, (255, 255, 255));
        fill(&mut own, w, 0, 0, w, h, (155, 230, 165));
        assert!(sample_bubble_color(&own, w, h, 100, 30, 80, 20).0, "浅色主题绿=自己");

        let mut peer = canvas(w, h, (255, 255, 255));
        fill(&mut peer, w, 0, 0, w, h, (220, 220, 220));
        assert!(!sample_bubble_color(&peer, w, h, 100, 30, 80, 20).0, "浅色主题灰=对方");

        let bg = canvas(w, h, (255, 255, 255));
        assert!(!sample_bubble_color(&bg, w, h, 100, 30, 80, 20).0, "白背景不是自己");
    }

    /// 字密的长气泡 (文字像素占 35%) 仍要判成自己 —— 守住绿色占比阈值 0.50 的余量
    #[test]
    fn own_green_survives_dense_text_pixels() {
        let w = 200;
        let h = 60;
        let mut bgr = canvas(w, h, (138, 206, 52));
        // 在文字 bbox 内画 35% 的"白字"像素 (每 3 个像素取 1 个)
        let mut painted = 0;
        for y in 22..38 {
            for x in 62..138 {
                if (x + y) % 3 == 0 {
                    let i = (y * w + x) as usize * 3;
                    bgr[i] = 255;
                    bgr[i + 1] = 255;
                    bgr[i + 2] = 255;
                    painted += 1;
                }
            }
        }
        assert!(painted > 150, "要真画上足够的字像素: {}", painted);
        let (ratio, n, _, _, _) = green_pixel_stats(&bgr, w, h, 100, 30, 80, 20);
        assert!(n > 100);
        assert!(ratio >= 0.55, "字密时要留余量, 实测占比 {} 应 ≥ 0.55", ratio);
        assert!(sample_bubble_color(&bgr, w, h, 100, 30, 80, 20).0);
    }

    /// 位置判据与主题无关: 贴右的**灰色**块判自己, 贴左的**绿色**块判对方 (位置说了算)
    #[test]
    fn position_beats_color() {
        let w = 1400;
        let _h = 400;
        let chat_left = 280;
        // 贴右 (自己的位置), 但像素是深色主题的对方灰 → 仍判自己
        let b_own = line("x", 1100, 300, 250, 20);
        assert_eq!(bubble_side_is_own(&b_own, w, chat_left), Some(true));
        // 贴左 (对方的位置), 但像素是自己绿 → 仍判对方
        let b_peer = line("x", 350, 300, 400, 20);
        assert_eq!(bubble_side_is_own(&b_peer, w, chat_left), Some(false));
        // 超长气泡两侧都贴边 → 判不出, 交给颜色 (真机: 我方长消息也能占满整行)
        let b_long = line("x", 360, 300, 1000, 20);
        assert_eq!(bubble_side_is_own(&b_long, w, chat_left), None);
    }

    /// 超长气泡 (位置判不出) 靠主题无关的颜色判据兜底 —— 深色/浅色都要对
    #[test]
    fn long_bubble_falls_back_to_color() {
        let w = 1400;
        let h = 400;
        let chat_left = 280;
        let b = line("x", 360, 300, 1000, 20); // 整行气泡
        let mut dark_own = canvas(w, h, (31, 30, 30));
        fill(&mut dark_own, w, 360, 290, 1360, 330, (138, 206, 52));
        assert!(bubble_is_own(&b, &dark_own, w, h, chat_left), "深色主题超长自己气泡");
        let mut dark_peer = canvas(w, h, (31, 30, 30));
        fill(&mut dark_peer, w, 360, 290, 1360, 330, (48, 47, 47));
        assert!(!bubble_is_own(&b, &dark_peer, w, h, chat_left), "深色主题超长对方气泡");
        let mut light_own = canvas(w, h, (255, 255, 255));
        fill(&mut light_own, w, 360, 290, 1360, 330, (155, 230, 165));
        assert!(bubble_is_own(&b, &light_own, w, h, chat_left), "浅色主题超长自己气泡");
        let mut light_peer = canvas(w, h, (255, 255, 255));
        fill(&mut light_peer, w, 360, 290, 1360, 330, (220, 220, 220));
        assert!(!bubble_is_own(&b, &light_peer, w, h, chat_left), "浅色主题超长对方气泡");
    }

    /// 防复读闸门: 最下面一条是自己发的 → 跳过本轮; 最下面一条是对方的 → 必须照常回
    #[test]
    fn newest_bubble_gate_detects_own_and_peer() {
        let w = 1400;
        let h = 900;
        let chat_left = 280;
        let roi_bottom = 760; // 输入框上沿
        let mut bgr = canvas(w, h, (31, 30, 30));
        // 对方一条 (左, y=200) + 自己一条 (右, y=500, 深色主题绿)
        fill(&mut bgr, w, 340, 190, 700, 230, (48, 47, 47));
        fill(&mut bgr, w, 1050, 490, 1350, 530, (138, 206, 52));
        let blocks = vec![
            line("客户的问题", 350, 195, 300, 20),
            line("我们的回复", 1100, 495, 240, 20),
        ];
        assert!(
            newest_bubble_is_own(&blocks, &bgr, w, h, chat_left, roi_bottom, None),
            "最下面一条是自己发的 → 闸门应当跳过本轮 (防复读)"
        );
        // 去掉自己那条 → 最下面是客户消息 → 不能跳过
        let only_peer = vec![line("客户的问题", 350, 195, 300, 20)];
        assert!(
            !newest_bubble_is_own(&only_peer, &bgr, w, h, chat_left, roi_bottom, None),
            "最下面一条是客户的 → 必须照常回复"
        );
    }

    /// v5.9.26 (提示词三遍审查): 成对星号剥离 (穿帮防护)。单个 * 不动。
    #[test]
    fn strip_md_stars_pairs_only() {
        assert_eq!(strip_md_stars("**必须**追加标记"), "必须追加标记");
        assert_eq!(strip_md_stars("好嘞 这就发你"), "好嘞 这就发你");
        assert_eq!(strip_md_stars("3*4 等于 12"), "3*4 等于 12");
        assert_eq!(strip_md_stars("__重点__"), "重点");
    }

    #[test]
    fn strip_meta_paren_whole_line_only() {
        // v5.9.32 实锤 c02: 结尾整段括号自述必须剥
        assert_eq!(
            strip_meta_paren("50真砍不动了\n\n（店里没授权随意降价，不能替老板应承50的折扣）"),
            "50真砍不动了"
        );
        // 半角同理
        assert_eq!(strip_meta_paren("好的\n(此价格需老板确认)"), "好的");
        // 行内正常括号一个字不动
        assert_eq!(strip_meta_paren("好的（稍等）马上回你"), "好的（稍等）马上回你");
        // 中间行整行括号也剥 (决策旁白不分位置)
        assert_eq!(strip_meta_paren("收到\n（先记一下）\n这就办"), "收到\n这就办");
        // 空壳防护: 剥空由调用方 rot_pick 兜底, 本函数只剥
        assert_eq!(strip_meta_paren("（就一句自述）"), "");
    }

    /// v5.9.26 (all_voice 边界): 图片指纹账 — 同一张图 5 分钟内不再放行 (防同图复读),
    ///   换一张图/隔久了 = 新消息, 必须照常回 (100%必回铁律优先)。
    #[test]
    fn image_recently_answered_distinguishes_png() {
        let hwnd = HWND(4242usize as *mut core::ffi::c_void);
        let png_a = vec![1u8, 2, 3, 4, 5];
        let png_b = vec![9u8, 8, 7];
        assert!(!image_recently_answered(hwnd, &png_a), "没记过 → 不是刚回过");
        remember_image_answered(hwnd, &png_a);
        assert!(image_recently_answered(hwnd, &png_a), "同一张图 → 刚回过, 不放行");
        assert!(!image_recently_answered(hwnd, &png_b), "换了一张图 → 新消息, 必须回");
        assert!(!image_recently_answered(HWND(99usize as *mut core::ffi::c_void), &png_a), "别的会话窗口的账不串");
        assert_eq!(image_png_fingerprint(&png_a), image_png_fingerprint(&[1u8, 2, 3, 4, 5]));
        assert_ne!(image_png_fingerprint(&png_a), image_png_fingerprint(&[5u8, 4, 3, 2, 1]));
    }


    ///   图片气泡不进 OCR 文字块 → 只看文字会误判"最下面是我们自己发的" → 整轮跳过。
    ///   判据: 图片气泡顶端在最后一条文字中线之下 = 图片更新 → 闸门必须放行 (图片要有人回)。
    #[test]
    fn newest_bubble_gate_lets_peer_image_through() {
        let w = 1400;
        let h = 900;
        let chat_left = 280;
        let roi_bottom = 760;
        let mut bgr = canvas(w, h, (31, 30, 30));
        // 自己旧回复 (右, y=500) —— 文字只有这一条, 会被判成"自己发的"
        fill(&mut bgr, w, 1050, 490, 1350, 530, (138, 206, 52));
        let blocks = vec![line("我们的旧回复", 1100, 495, 240, 20)];
        // 无图片 → 照旧跳过 (防复读行为不能松)
        assert!(
            newest_bubble_is_own(&blocks, &bgr, w, h, chat_left, roi_bottom, None),
            "无图片时维持原判: 最下面是自己发的 → 跳过"
        );
        // 客户图片气泡在文字之下 (y=600) → 最新一条是客户图片 → 不跳过
        assert!(
            !newest_bubble_is_own(&blocks, &bgr, w, h, chat_left, roi_bottom, Some(600)),
            "客户图片比所有文字都新 → 必须放行, 图片要有人回"
        );
        // 图片在文字之上 (y=300, 是旧图) → 最新一条仍是自己的回复 → 照旧跳过 (不复读)
        assert!(
            newest_bubble_is_own(&blocks, &bgr, w, h, chat_left, roi_bottom, Some(300)),
            "图片在文字上方=旧图 → 维持跳过 (防复读)"
        );
    }

    /// 采样区越界/缓冲区不合法绝不能 panic (release 是 panic=abort → 越界索引=软件直接消失)
    #[test]
    fn green_pixel_stats_is_bounds_safe() {
        let bgr = vec![0u8; 100];
        assert_eq!(green_pixel_stats(&bgr, 0, 0, 0, 0, 10, 10).1, 0);
        assert_eq!(green_pixel_stats(&bgr, 1000, 1000, 5, 5, 10, 10).1, 0);
        assert_eq!(green_pixel_stats(&bgr, 10, 10, -5, -5, 10, 10).1, 0);
        assert_eq!(green_pixel_stats(&bgr, 10, 10, 99, 99, 10, 10).1, 0);
    }

    #[test]
    fn test_extract_chat_title() {
        // v5.4.2 (老板 8/27 22:33+ R8): 改用 nav bar 全宽 OCR, nav_blocks 里只有 nav bar 文字
        // 步骤 4.7 已经把 nav_blocks.y 偏移回窗口坐标 (加过 NAV_BAR_HEIGHT=32)
        // v5.4.3 (老板 8/28 17:58+ 拍板 B): 起点改成 15, X 范围裁到中间 1/3, 跳搜索框+按钮
        let nav_blocks = vec![
            line("张", 290, 32, 12, 16),    // v5.6.4 X 过滤: ≥ X_LEFT=285 才保留
            line("先生", 305, 32, 30, 16),  // nav bar '先生'
        ];
        let title = extract_chat_title(&nav_blocks, 32, 1180); // roi.top=32 兼容旧调用, filter 用 CHAT_TITLE_Y_TOP=15
        assert_eq!(title, "张先生");
    }

    /// v5.4.3 测试: 子图 OCR 起点 y=15 时的标题提取 (老板画框实测范围)
    #[test]
    fn test_extract_chat_title_v5_4_3() {
        let nav_blocks = vec![
            line("[\"飞虹北村]", 400, 15, 120, 28),  // 群名第一部分
            line(" 美团拼好饭群", 520, 15, 130, 28), // 群名第二部分
            line(" (94)", 650, 15, 60, 28),          // 群人数
        ];
        let title = extract_chat_title(&nav_blocks, 15, 1180); // roi_top=15 (CHAT_TITLE_Y_TOP)
        assert_eq!(title, "[\"飞虹北村] 美团拼好饭群 (94)");
    }

    /// v5.4.3 测试: filter 跳过 nav bar 外文字块 (防御性兜底)
    #[test]
    fn test_extract_chat_title_filter_y_range() {
        let nav_blocks = vec![
            line("正确标题", 400, 30, 80, 20),  // y=30 在 [15,60] 内
            line("误识别", 400, 80, 60, 20),    // y=80 在 [15,60] 外, 应该被过滤
        ];
        let title = extract_chat_title(&nav_blocks, 15, 1180);
        assert_eq!(title, "正确标题");
    }

    /// 12-06 老板令回归 (事故: 「标题截取有问题…高度太高, 截取到了非标题区域的字」):
    /// 企微消息区紧贴标题栏下沿, 首条消息的 det 框顶**擦边**落进标题带 [15,60),
    /// 旧判据只看框顶 → 消息文字被当成标题拼进去。框中心判据必须挡掉。
    #[test]
    fn title_center_band_blocks_message_block_whose_top_sneaks_in() {
        // 老板截图实测: 标题墨迹 y∈[31,44] x∈[321,485]; 首条消息「在吗」墨迹 y∈[64,71] x∈[331,356]
        let blocks = vec![
            line("crocodile tears", 320, 29, 120, 16), // 中心 37 ∈ 带 → 标题
            line("在吗", 331, 57, 26, 15),              // 框顶 57 擦边进带, 中心 64 ∉ 带 → 消息
        ];
        let got = filter_title_blocks(&blocks, 15, 60, 300, 930);
        assert_eq!(got.len(), 1, "框顶擦边进带但中心在带外的消息块必须挡掉 (旧框顶判据会放进)");
        assert_eq!(got[0].text, "crocodile tears");
    }

    /// 12-06: det 框比墨迹大一圈是常态 (真机 5.9.86 实锤, 旧「整框在带内」判据 22 条全灭) ——
    /// 标题框底超出带底但中心在带内, 中心判据必须直接命中, 绝不落到兜底路径。
    #[test]
    fn title_center_band_accepts_tall_det_box_of_real_title() {
        let blocks = vec![line("crocodile tears @微信", 320, 24, 160, 44)]; // 中心 46 ∈ 带, 框底 68 > 60
        let got = filter_title_blocks(&blocks, 15, 60, 300, 930);
        assert_eq!(got.len(), 1, "真实 det 框 (比墨迹大一圈) 必须走主判据, 不靠兜底");
    }

    /// 12-06: 中心判据全灭时必须退回框顶判据 —— 老板红线: 标题读空 = 白名单查不到 = 漏回。
    #[test]
    fn title_falls_back_to_loose_when_center_is_empty() {
        let blocks = vec![line("偏低标题", 320, 55, 80, 20)]; // 中心 65 ∉ 带, 框顶 55 < 60 → 只能靠兜底
        let got = filter_title_blocks(&blocks, 15, 60, 300, 930);
        assert_eq!(got.len(), 1, "中心判据全灭必须兜底, 绝不把标题整个丢掉");
        assert_eq!(got[0].text, "偏低标题");
    }

    /// 12-06: 同行护栏 —— 纵向中心差超阈值的块不并入标题 (挡"擦边进带"的下一行文字)。
    #[test]
    fn title_same_row_guard_drops_lower_line_block() {
        let nav_blocks = vec![
            line("标题", 300, 30, 60, 16),   // 中心 38
            line("下一行", 340, 46, 60, 14), // 中心 53 ∈ 带, 但与上一块中心差 15 > 14 → 不并入
        ];
        let title = extract_chat_title(&nav_blocks, 15, 1200);
        assert_eq!(title, "标题", "不在同一行的块不得拼进标题");
    }

    /// v5.6.4 测试: filter 跳过窗口右侧 [×][□][─] 三图标 OCR 误识别
    ///   老板 9/7 拍板: runtime.log L93 铁证 '家电生态圈10群(465)目、'
    ///   真实群名是 '家电生态圈10群(465)', OCR 把窗口右侧 × 按钮识别成「目」、「、」是噪声
    ///   修复: extract_chat_title 加 X 过滤, x_right = w - 110 (CHAT_TITLE_X_RIGHT_OFFSET)
    #[test]
    fn test_extract_chat_title_filter_x_range_right_icons() {
        let w = 1180_i32;
        let nav_blocks = vec![
            line("家电生态圈10群", 300, 30, 120, 20),  // x=300 在 [285, 1070) 内, 真实标题第一段
            line("(465)", 430, 30, 60, 20),           // x=430 在区间内, 群人数
            line("目", 1075, 30, 20, 20),             // x=1075 ≥ 1070, 应被过滤 (窗口按钮 × 误识别)
            line("、", 1100, 30, 20, 20),             // x=1100 ≥ 1070, 应被过滤 (噪声)
        ];
        let title = extract_chat_title(&nav_blocks, 15, w);
        assert_eq!(title, "家电生态圈10群(465)",
            "右侧窗口按钮 OCR 误识别的 '目'、'、' 必须被 X 过滤掉, 不应混入 chat_title");
    }

    /// 老板 9/9 拍板 (1): 块间距合并 — 右侧图标群即使通过了 X 过滤, 也因间距过大被丢弃
    ///   实测 (微信 1073x849): 标题尾巴 x≈460, 右侧图标 906(铃铛)/936(通话)/948(最小化)/958(箭头)
    ///   本测试用 w=1200 让图标全部通过 X 过滤 (x_right=1010), 单独验证间距规则
    #[test]
    fn test_extract_chat_title_gap_drops_right_icons() {
        let w = 1200_i32;
        let nav_blocks = vec![
            line("张女士", 300, 30, 60, 20),  // 标题, 右边缘 360
            line("目", 906, 30, 16, 20),      // 免打扰铃铛 OCR 误识别, 间距 546 > 60
            line("、", 936, 30, 16, 20),      // 通话气泡图标, 同样超距
            line("…", 958, 30, 16, 20),       // 下拉箭头
        ];
        let title = extract_chat_title(&nav_blocks, 15, w);
        assert_eq!(title, "张女士", "右侧图标距标题 546px, 必须被间距规则丢弃");
    }

    /// 标题被 OCR 拆成多块 (字间距小) → 仍要完整合并, 不能误截断
    #[test]
    fn test_extract_chat_title_merges_tight_blocks() {
        let w = 1200_i32;
        let nav_blocks = vec![
            line("金山闲置转让", 300, 30, 90, 20),  // 右边缘 390
            line("便民群", 395, 30, 45, 20),        // 间距 5 ≤ 60 → 并入
            line("(385)", 442, 30, 45, 20),         // 间距 2 → 并入
        ];
        let title = extract_chat_title(&nav_blocks, 15, w);
        assert_eq!(title, "金山闲置转让便民群(385)");
    }

    /// 老板 9/9 实测的右侧图标位置必须落在 X 过滤之外 (常量回归护栏)
    ///   微信 1073x849: 最左的右侧图标是免打扰铃铛 x=906
    /// 12-06 起这是兜底档的护栏: 兜底值 (w-240) 与实测模式 (探不到才用兜底)
    ///   都必须罩住 906 这个实测最左图标。
    #[test]
    fn test_chat_title_right_offset_covers_measured_icons() {
        use crate::roi_detector::CHAT_TITLE_X_RIGHT_OFFSET;
        let w = 1073_i32;
        assert!(
            w - CHAT_TITLE_X_RIGHT_OFFSET <= 906,
            "兜底 x_right={} 必须 ≤ 实测最左右侧图标 906, 否则 OCR 会把图标读成「目」「、」拼进标题",
            w - CHAT_TITLE_X_RIGHT_OFFSET
        );
        // 兜底档消费口同语义: 探不到时也无图标混入
        crate::roi_detector::clear_title_right_for(crate::target::Target::Weixin);
        crate::roi_detector::set_current_dpi_scale(1.0);
        assert!(
            crate::roi_detector::chat_title_right_cur(w) <= 906,
            "兜底消费口 x_right 必须 ≤ 906"
        );
        crate::roi_detector::clear_title_right_for(crate::target::Target::Weixin);
    }

    // ── v5.38.5 (老板 9/9 拍板 P0-2) 意图闸纯函数 ──

    // v5.38.8 测试素材工厂: kind 默认 image, is_default 默认 false
    fn mk_asset(filename: &str, rel: &str) -> crate::media::MediaItem {
        mk_asset_full(filename, rel, "image", false)
    }
    fn mk_asset_full(filename: &str, rel: &str, kind: &str, is_default: bool) -> crate::media::MediaItem {
        crate::media::MediaItem {
            source_ref: format!("{}:{}", kind, rel),
            kind: kind.into(),
            filename: filename.into(),
            hash: String::new(),
            kb_q: String::new(),
            kb_a: String::new(),
            kb_keywords: vec![],
            is_default,
            uploaded_at: 0,
            size: 0,
            file_missing: false,
        }
    }

    // v5.38.8 (老板 9/10 拍板 A) 真机回归: 9/10 老板问"发个图片看看" 什么都没发出去。
    //   库里三个素材 (自拍照/1.png/产品报价单) 与他那句话零名字重合, 旧闸全放空。
    #[test]
    fn test_sanitize_reply_leak_strips_filename_and_yields_ref() {
        let lib = vec![
            mk_asset("测试图片.png", "data/media_send/images/测试图片.png"),
            mk_asset_full("产品报价单.txt", "data/media_send/产品报价单.txt", "txt", false),
        ];
        // 铁证: 正文只有一个文件名 → 剥成空串 + 转标记 (上层会补垫场话)
        let (t, refs) = sanitize_reply_media_leak("1.png", &[mk_asset("1.png", "data/media_send/images/1.png")]);
        assert_eq!(t, "");
        assert_eq!(refs, vec!["data/media_send/images/1.png".to_string()]);
        // 正常句子里的文件名同样剥掉, 但正文其余部分保留
        let (t2, refs2) = sanitize_reply_media_leak("发您 产品报价单.txt 请查收", &lib);
        assert!(!t2.contains("产品报价单.txt"), "内部文件名不得外泄: {}", t2);
        assert!(t2.contains("请查收"));
        assert_eq!(refs2, vec!["data/media_send/产品报价单.txt".to_string()]);
        // 普通正文不受影响
        let (t3, refs3) = sanitize_reply_media_leak("好的 有问题随时找我", &lib);
        assert_eq!(t3, "好的 有问题随时找我");
        assert!(refs3.is_empty());
    }

    // v5.33 (老板 9/1 10:34+ 拍 C): pipeline_reason_zh 单元测试
    //   v5.9.30 (小白化定稿): whitelist 分支断言从"共 N 个/名单为空"改为"新面孔+指路按钮"。
    //   不变的底线: 绝不外漏英文 (whitelist / not in) — 内部细节只进 runtime.log。
    #[test]
    fn test_pipeline_reason_zh_whitelist_with_count() {
        // 老板截图里的真实场景: chat='日语圈(...)' not in auto-reply list (in 3 chats)
        let reason = "whitelist: chat='日语圈(行业资源/日语疑难杂症)(358)' not in auto-reply list (in 3 chats)";
        let out = pipeline_reason_zh(reason);
        assert!(!out.contains("whitelist"), "不应残留英文 whitelist: {}", out);
        assert!(!out.contains("not in"), "不应残留英文 not in: {}", out);
        assert!(out.contains("新面孔"), "应提示新面孔: {}", out);
        assert!(out.contains("让它自动回"), "应指路到事件行按钮: {}", out);
    }

    #[test]
    fn test_pipeline_reason_zh_whitelist_empty_list() {
        // 严格模式: 空名单
        let reason = "whitelist: chat='张三' not in auto-reply list (empty (most strict, v2.2.2 boss))";
        let out = pipeline_reason_zh(reason);
        assert!(!out.contains("whitelist"), "不应残留英文: {}", out);
        assert!(out.contains("还没设置自动回复的人"), "应提示名单为空(人话): {}", out);
    }

    #[test]
    fn test_pipeline_reason_zh_non_whitelist_passthrough() {
        // 非 whitelist 走兜底替换
        let reason = "dedup_SkipCooldown: fired 30s ago";
        let out = pipeline_reason_zh(reason);
        // "冷却期内, 跳过" 是 hardcoded, 透传不替换
        assert_eq!(out, "冷却期内, 跳过");
    }

    // ===== v5.6.1 P0-1 (老板目标模式 9/7): 发送前会话校验 session_switched 单元测试 =====
    #[test]
    fn test_session_switched_same_title() {
        assert!(!session_switched("张女士", "张女士"), "同会话不应判定切走");
        assert!(!session_switched("老乡群(12)", "老乡群(12)"), "群名带人数同会话不判切走");
        // trim 容错: OCR 常见首尾空白
        assert!(!session_switched("张女士", " 张女士 "), "trim 后相同不判切走");
    }

    #[test]
    fn test_session_switched_different_title() {
        assert!(session_switched("张女士", "王先生"), "不同会话必须判切走 (防串聊核心场景)");
        assert!(session_switched("张女士", "张女士2"), "不同名 (即使近似) 判切走");
        assert!(session_switched("  张女士", "王先生  "), "trim 后仍不同判切走");
    }

    #[test]
    fn test_session_switched_unreadable_fails_open() {
        // 每条必回优先级高于防串聊: 任一侧不可识别 (''/ '?') 放行 (宁回错话题不吞回复)
        assert!(!session_switched("张女士", ""), "当前标题空 (OCR 抖动) 放行");
        assert!(!session_switched("张女士", "?"), "当前标题占位符放行");
        assert!(!session_switched("", "王先生"), "锚点空 (vision 路径没拿到) 放行");
        assert!(!session_switched("?", "王先生"), "锚点占位符放行");
        assert!(!session_switched("", ""), "双侧空放行");
        // 带空白字符的 '?' 也要识别为占位符
        assert!(!session_switched("张女士", " ? "), "空白包裹的占位符放行");
    }

    /// v5.9.33 (老板 9/26 实报"提示会话已切走, 没有切走啊"): 真机那对文本原样钉住。
    ///   事实 (2026-09-26 09:17 日志 4/4): 锚 = 开轮整图 OCR '张文宇', 现值 = 发送前窄带 OCR
    ///   '张文字' —— 同一会话被读成两种形近写法, 旧版判 4/4 "切走" 拦下, 该联系人回复全丢。
    ///
    ///   ⚠ 修在 canonical 层 (两侧取值上游都已归一, 见 session_switched 头注释):
    ///   这里直接验证"归一后相等", 即会话判据实际看到的输入已经一致。
    #[test]
    fn test_session_flow_confusable_jitter_normalized_before_guard() {
        let names = ["张女士", "张文宇", "王某"];
        let anchor = crate::whitelist::canonical_chat_title_with("张文宇", &names);
        let current = crate::whitelist::canonical_chat_title_with("张文字", &names);
        assert_eq!(anchor, "张文宇");
        assert_eq!(current, "张文宇", "窄带 OCR 误读必须归一到真名 (否则每轮都判切走)");
        assert!(
            !session_switched(&anchor, &current),
            "归一后两侧相等 → 同一会话, 不得判切走"
        );
    }

    /// 防串聊核心场景**不得**被抖动容忍削弱: 真正切走的会话必须照旧拦下。
    ///   老板真机名单里同时有 张女士/张先生 (只差 1 个汉字) —— 绝不能当同一会话。
    #[test]
    fn test_session_switched_still_blocks_real_switches() {
        let names = ["张女士", "张先生", "张文宇"];
        // 归一不得把两个真实客户并成一个
        assert_eq!(crate::whitelist::canonical_chat_title_with("张女士", &names), "张女士");
        assert_eq!(crate::whitelist::canonical_chat_title_with("张先生", &names), "张先生");
        // 会话判据对真切换仍要拦 (上游已归一, 这里给归一后的值)
        assert!(session_switched("张女士", "王先生"), "换成别人必须拦 (防串聊)");
        assert!(session_switched("张文宇", "张女士"), "换成名单里另一个人也要拦");
        assert!(
            session_switched("张女士", "张先生"),
            "士/生 是两个真人, 必须判切走 (误判同一人 = 串聊灾难)"
        );
    }

    /// 名单为空 (未配置白名单) 时不得凭空归一 —— 无佐证不猜, 与旧版行为一致。
    #[test]
    fn test_session_switched_empty_roster_is_strict() {
        let empty: [&str; 0] = [];
        assert_eq!(
            crate::whitelist::canonical_chat_title_with("张文字", &empty),
            "张文字",
            "名单空 → 无从判断误读, 原样返回"
        );
        assert!(session_switched("张文宇", "张文字"), "没有名单佐证时不能猜, 照旧判切走");
        assert!(!session_switched("张女士", "张女士"));
    }
}

#[cfg(test)]
mod login_state_tests {
    use super::*;

    #[test]
    fn test_login_size_ok_thresholds() {
        // 9/9 真机实测: 扫码窗 296x388, 主窗 1069x849
        assert!(!login_size_ok(296, 388), "扫码窗必须判未登录");
        assert!(login_size_ok(1069, 849), "主窗必须判已登录");
        assert!(login_size_ok(800, 600), "小屏主窗也要过");
        assert!(!login_size_ok(0, 0));
    }
}

#[cfg(test)]
mod answered_inbound_tests {
    use super::*;

    /// 测试用假窗口句柄 (远离真实 hwnd, 也远离别的用例)
    const FAKE: isize = 0x5EED_0001;

    fn h() -> HWND {
        HWND(FAKE as *mut _)
    }

    #[test]
    fn v5912_ledger_gate_is_per_chat() {
        // v5.9.11 逐条回复的前置闸: 必须是"**这个会话**里回过"才放行 ——
        //   否则机器人扫多未读切到别的会话时, 会把整屏旧消息当成连发一口气回掉。
        let hw = HWND(0x5EED_0002 as *mut _);
        assert!(!ledger_nonempty(hw, "会话A"), "账本为空 (刚启动) → 不开逐条回复");
        remember_answered_inbound(hw, "会话A", "这个多少钱");
        assert!(ledger_nonempty(hw, "会话A"), "本会话回过 → 放行逐条回复");
        assert!(
            !ledger_nonempty(hw, "会话B"),
            "切到没回过的会话 → 闸门必须关上 (防把整屏旧消息连回)"
        );
    }

    #[test]
    fn test_answered_state_three_valued() {
        // 1) 账本为空 (刚重启) → 无从判断 (None) → 调用方从严跳过
        assert_eq!(answered_inbound_state(h(), "这个多少钱"), None);

        // 2) 回过一条 → 同文本命中 true; 另一条文本 → false (新到, 该回)
        remember_answered_inbound(h(), "会话A", "这个多少钱");
        assert_eq!(answered_inbound_state(h(), "这个多少钱"), Some(true));
        // 归一化: 标点/空白差异不影响身份判定
        assert_eq!(answered_inbound_state(h(), "这个多少钱？"), Some(true));
        assert_eq!(answered_inbound_state(h(), "发什么快递"), Some(false));

        // 3) 短句/占位/时长标记 → 无从判断 (不判重, 保持旧行为)
        assert_eq!(answered_inbound_state(h(), "在"), None);
        assert_eq!(answered_inbound_state(h(), ""), None);
        assert_eq!(
            answered_inbound_state(h(), VOICE_UNCONVERTED_PLACEHOLDER),
            None
        );
        assert_eq!(answered_inbound_state(h(), "5\""), None);

        // 4) 别的窗口互不影响 (账本按 hwnd 分)
        let other = HWND(0x5EED_0002 as *mut _);
        assert_eq!(answered_inbound_state(other, "这个多少钱"), None);
    }

    #[test]
    fn v5923_ledger_key_strips_peitu_placeholder() {
        // 9/22 老板真机实测"一句话回复两遍"根因回归:
        //   记账侧 remember 的是 peer_latest — 文字+图片混合时 watcher 步骤5.6 拼了 "\n[配图]"
        //   (真机 LLM 入参铁证 "在吗？吃饭了吗？\n[配图]"); 查询侧身份是纯转写/纯 OCR 文本。
        //   旧 normalize 保留 "[配图]" → 记 "在吗吃饭了吗[配图]" / 查 "在吗吃饭了吗" 永不相等,
        //   且短句 <10 字连模糊兜底都不启用 → 账本恒判 Some(false)="没回过" → 逐条回复循环
        //   把同一条反复回 (真机连回 5 轮, 补轮预算 4 才刹住; 第4/5轮回声闸换说法失败按
        //   铁律放行原回复 = 老板看到的同一句回两遍)。修法: 归一化两侧统一剥占位。
        let hw = HWND(0x5EED_0003 as *mut _);
        assert_eq!(answered_inbound_state(hw, "在吗？吃饭了吗？"), None, "账本空");
        remember_answered_inbound(hw, "会话A", "在吗？吃饭了吗？\n[配图]");
        assert_eq!(
            answered_inbound_state(hw, "在吗？吃饭了吗？"),
            Some(true),
            "带 [配图] 记的账, 纯转写查询必须命中 (否则同一条被当新消息反复回)"
        );
        // 图片消息同理: 记 "[图片消息]\n[配图]" / 查 "[图片消息]"
        remember_answered_inbound(hw, "会话A", "[图片消息]\n[配图]");
        assert_eq!(answered_inbound_state(hw, "[图片消息]"), Some(true));
        // 没带占位的正常记账不受影响
        remember_answered_inbound(hw, "会话A", "这个多少钱");
        assert_eq!(answered_inbound_state(hw, "这个多少钱"), Some(true));
        assert_eq!(answered_inbound_state(hw, "发什么快递"), Some(false));
    }
}

// ===== v5.38.6 (老板 9/10 目标③) 真机发图全链验证 =====
// 背景: v5.38.3~5 发图链 (CF_BITMAP/前台闸) 只做过单测, 从未真机实发 — 老板"说发了实际没发"阴影。
// 手动跑 (需微信已登录 + 发送库已登记素材):
//   powershell -File scripts/run-live-send-image.ps1
// 边界: 目标会话钉死「文件传输助手」, 零真实客户打扰 (铁律)。
#[cfg(test)]
mod live_send_image_tests {
    use super::*;

    unsafe fn tap_key(vk: u16) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY};
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(vk), ..Default::default() };
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: KEYEVENTF_KEYUP, ..Default::default() };
        SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32);
    }
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    unsafe fn chord_ctrl(vk: u16) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY};
        let mut inputs: [INPUT; 4] = std::mem::zeroed();
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(0x11), ..Default::default() }; // VK_CONTROL
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(vk), ..Default::default() };
        inputs[2].r#type = INPUT_KEYBOARD;
        inputs[2].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(vk), dwFlags: KEYEVENTF_KEYUP, ..Default::default() };
        inputs[3].r#type = INPUT_KEYBOARD;
        inputs[3].Anonymous.ki = KEYBDINPUT { wVk: VIRTUAL_KEY(0x11), dwFlags: KEYEVENTF_KEYUP, ..Default::default() };
        SendInput(&mut inputs, std::mem::size_of::<INPUT>() as i32);
    }

    #[test]
    #[ignore] // 真机验证, 常规测试集不跑
    fn live_send_image_to_filehelper() {
        let hwnd = find_wechat_main_window().expect("微信主窗未找到 (请先登录微信并保持前台可见)");
        crate::taskbar_actuator::prepare_wechat_foreground(hwnd).expect("门卫激活失败");
        std::thread::sleep(std::time::Duration::from_millis(500));

        let save_proof = |cap: &crate::capture::WindowCapture, name: &str| {
            let (w, h) = (cap.width as u32, cap.height as u32);
            let mut rgba = vec![255u8; (w * h * 4) as usize];
            for i in 0..(w * h) as usize {
                rgba[i * 4] = cap.bgr[i * 3 + 2];
                rgba[i * 4 + 1] = cap.bgr[i * 3 + 1];
                rgba[i * 4 + 2] = cap.bgr[i * 3];
            }
            image::save_buffer(crate::screenshot::data_path(name), &rgba, w, h, image::ColorType::Rgba8)
                .expect("存证截图失败");
        };
        // 标题区像素指纹 (x 300..640, y 40..80) — 切会话成功与否的判据
        let title_fingerprint = |cap: &crate::capture::WindowCapture| -> String {
            let w = cap.width as i32;
            let mut buf = Vec::new();
            for y in 40..80 {
                for x in 300..640 {
                    let o = ((y * w + x) as usize) * 3;
                    buf.push(cap.bgr[o]);
                    buf.push(cap.bgr[o + 1]);
                    buf.push(cap.bgr[o + 2]);
                }
            }
            format!("{:x}", md5::compute(&buf))
        };

        let mut rect = windows::Win32::Foundation::RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.expect("GetWindowRect 失败");

        // 1) 切到文件传输助手: 点搜索框 (窗口相对 157,55 — 微信4.0 顶部搜索框实测位) → 粘贴 → Enter
        //    v2 教训: Ctrl+F 在焦点位于会话时是"聊天记录搜索", 全局搜索必须点搜索框本体
        crate::zero_inject::post_click_at(hwnd, rect.left + 157, rect.top + 55).expect("点搜索框失败");
        std::thread::sleep(std::time::Duration::from_millis(700));
        crate::input::set_clipboard_text("文件传输助手", hwnd).expect("写剪贴板失败");
        crate::input::send_paste().expect("搜索词粘贴失败 (原语闸拒绝?)");
        // v3 (step1 截图实证): 粘贴后下拉结果不即时渲染, 1.1s 时还无下拉, Enter 被吞 → 没切会话
        std::thread::sleep(std::time::Duration::from_millis(2500));
        let cap_step1 = crate::capture::capture_window(hwnd).expect("step1 截图失败");
        save_proof(&cap_step1, "live_step1_search.png");
        unsafe { tap_key(0x28) }; // ↓ 选中下拉第一项
        std::thread::sleep(std::time::Duration::from_millis(250));
        crate::input::send_enter().expect("选中搜索结果失败");
        std::thread::sleep(std::time::Duration::from_millis(1400));
        let cap_step2 = crate::capture::capture_window(hwnd).expect("step2 截图失败");
        save_proof(&cap_step2, "live_step2_opened.png");

        // 2) 切会话校验 (红线保护): 标题区无变化 = 没切走 → **立即终止, 绝不发图** (防误发真实联系人)
        if title_fingerprint(&cap_step1) == title_fingerprint(&cap_step2) {
            panic!("RED_LINE: 搜索未切换会话 (标题区像素未变), 终止不发图 — 防止素材发给真实联系人");
        }

        // 3) 点输入框 (窗口底部中间) → 全链发图: ensure 前台×2 → CF_BITMAP → Ctrl+V → Enter
        let bx = (rect.left + rect.right) / 2;
        let by = rect.bottom - 70;
        crate::zero_inject::post_click_at(hwnd, bx, by).expect("点击输入框失败");
        std::thread::sleep(std::time::Duration::from_millis(400));
        let img = r"C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\data\media_send\images\测试图片.png";
        crate::input::send_image(img, hwnd).expect("send_image 全链失败");
        crate::input::clear_clipboard_quietly(hwnd);
        std::thread::sleep(std::time::Duration::from_millis(1500));

        // 4) 落图证据: 整窗截图存证 (人眼复核图是否真出现在会话里)
        let cap = crate::capture::capture_window(hwnd).expect("截图失败");
        save_proof(&cap, "live_send_image_proof.png");
        println!("LIVE_SEND_IMAGE_OK — 截图: data/live_send_image_proof.png");
    }

    /// α″ 支柱③ 真机探针 (老板 9/10 批准, 半日预算): OLE 完整手势 (O) vs CF_DIB/CF_HDROP 粘贴 (V)
    /// 前置: 微信已登录, 且**人工点进「文件传输助手」会话并保持** (红线校验不过 = panic 终止,
    ///   绝不往非文件传输助手的窗口发任何东西 — 零真实客户铁律)。
    /// 跑法: WEIKEAI_TEST_MANIFEST=1 cargo test --release --lib live_probe_media -- --ignored --nocapture
    /// 产出: 每条一行 PROBE_RESULT mode=... kind=... ok/err + 整窗存证截图 probe_after_*.png
    /// 判定: O/V 都过 → 生产钉 ole (老板方案偏好); 只 V 过 → 钉 paste; 都挂 → 存证回炉。
    #[test]
    #[ignore]
    fn live_probe_media_ole_vs_paste() {
        use std::time::Instant;
        let hwnd = find_wechat_main_window().expect("微信主窗未找到 — 请先启动并登录微信");
        crate::taskbar_actuator::prepare_wechat_foreground(hwnd).expect("门卫激活失败");
        std::thread::sleep(std::time::Duration::from_millis(500));

        // 红线: 当前会话标题必须含「文件传输」
        let mut rect = windows::Win32::Foundation::RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.expect("GetWindowRect 失败");
        let title = reidentify_chat_title_band(hwnd, rect.left, rect.right);
        assert!(
            title.contains("文件传输"),
            "RED_LINE: 当前会话标题='{}' 不是文件传输助手, 终止探针 (请人工点开文件传输助手再跑)",
            title
        );

        // 探针素材: 300x200 棋盘 png + 带时间戳 txt
        let dir = crate::screenshot::data_path("probe_assets");
        std::fs::create_dir_all(&dir).ok();
        let png_path = dir.join("probe_img.png");
        {
            let img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>> =
                image::ImageBuffer::from_fn(300, 200, |x, y| {
                    if ((x / 25 + y / 25) % 2) == 0 { image::Rgba([220, 40, 40, 255]) }
                    else { image::Rgba([40, 80, 220, 255]) }
                });
            img.save(&png_path).expect("存探针图失败");
        }
        let txt_path = dir.join(format!("probe_file_{}.txt", std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()));
        std::fs::write(&txt_path, "微客AI α″ 探针文件 (收到即链路通)\n").expect("存探针文件失败");
        let png_str = png_path.to_string_lossy().to_string();
        let txt_str = txt_path.to_string_lossy().to_string();

        let save_shot = |hwnd: HWND, name: &str| {
            if let Ok(cap) = crate::capture::capture_window(hwnd) {
                let (w, h) = (cap.width, cap.height);
                let mut rgba = vec![255u8; (w as usize) * (h as usize) * 4];
                for i in 0..(w as usize * h as usize) {
                    rgba[i * 4] = cap.bgr[i * 3 + 2];
                    rgba[i * 4 + 1] = cap.bgr[i * 3 + 1];
                    rgba[i * 4 + 2] = cap.bgr[i * 3];
                }
                let _ = image::save_buffer(dir.join(name), &rgba, w, h, image::ColorType::Rgba8);
            }
        };

        let cases = [
            ("paste", "image", &png_str),
            ("paste", "file", &txt_str),
        ];
        let mut summary = Vec::new();
        for (idx, (mode, kind, path)) in cases.iter().enumerate() {
            // 每条前重过红线 (探针中途老板切窗 = 立即停)
            let t = reidentify_chat_title_band(hwnd, rect.left, rect.right);
            assert!(t.contains("文件传输"), "RED_LINE: 第{}条前会话变 '{}', 终止", idx + 1, t);
            let t0 = Instant::now();
            let r = if *kind == "image" {
                crate::input::send_image(path, hwnd)
            } else {
                crate::input::send_file(&[path.as_str()], hwnd)
            };
            let ms = t0.elapsed().as_millis();
            let line = match &r {
                Ok(()) => format!("PROBE_RESULT #{} mode={} kind={} OK {}ms", idx + 1, mode, kind, ms),
                Err(e) => format!("PROBE_RESULT #{} mode={} kind={} FAIL {}ms err={}", idx + 1, mode, kind, ms, e),
            };
            println!("{}", line);
            summary.push(line);
            save_shot(hwnd, &format!("probe_after_{}.png", idx + 1));
            std::thread::sleep(std::time::Duration::from_millis(2500));
        }
        println!("=== α″ 探针汇总 (存证: data/probe_assets/) ===");
        for s in &summary { println!("{}", s); }
    }
}
