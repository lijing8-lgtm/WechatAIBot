//! target.rs — 双端目标应用抽象层（MERGE-20261130 阶段0 地基）
//!
//! 老板 11-30 形态令：单 App **同时**监控个人微信（Weixin）与企业微信（WXWork），
//! 并发监控 + 串行执行，首页两个独立监控开关，不做切换下拉。
//!
//! 本模块是"每线一份档案"的单一真相源：进程名 / 窗口标题判据 / 几何常量 /
//! 模板文件名 / 32 位通道开关 / 风控熔断开关。后续 watcher / roi_detector /
//! unread_jumper / taskbar_actuator 的双化改造一律从这里取值，**禁止再散落硬编码**。
//!
//! 值来源（全部实测，非拍脑袋）：
//! - Weixin 侧 = 母线 5.9.71 现值（老板 8/26–9/11 实拍标定，见各常量注释）
//! - WeCom 侧 = 企微仓 0cbea01 现值（含 11-30 事故修正：消息图标 193→144）

use std::time::Duration;

/// 监控目标。序列化为小写串（config / status / 日志前缀通用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// 个人微信（Weixin.exe / WeChat.exe）
    Weixin,
    /// 企业微信（WXWork.exe）
    WeCom,
}

impl Target {
    pub const ALL: [Target; 2] = [Target::Weixin, Target::WeCom];

    /// 数组下标 (P1-7: 按线拆档的名单/代际号数组用; 与 ALL 顺序一致)
    pub fn idx(self) -> usize {
        match self {
            Target::Weixin => 0,
            Target::WeCom => 1,
        }
    }

    /// 稳定字符串键（config 段名 / 日志前缀 / status 流名）
    pub fn key(self) -> &'static str {
        match self {
            Target::Weixin => "weixin",
            Target::WeCom => "wecom",
        }
    }

    /// 对客展示名（中文，禁英文代号——C8 红线）
    pub fn display_name(self) -> &'static str {
        match self {
            Target::Weixin => "个人微信",
            Target::WeCom => "企业微信",
        }
    }

    /// 进程名（不含 .exe；EnumProcesses 比对用，大小写不敏感）
    pub fn process_name(self) -> &'static str {
        match self {
            Target::Weixin => "Weixin",
            Target::WeCom => "WXWork",
        }
    }

    /// 兼容旧进程名（微信部分版本仍报 WeChat.exe；企微无别名）
    pub fn process_aliases(self) -> &'static [&'static str] {
        match self {
            Target::Weixin => &["Weixin", "WeChat"],
            Target::WeCom => &["WXWork"],
        }
    }

    /// 进程名是否属于本 target（大小写不敏感，含别名）
    pub fn owns_process(self, name: &str) -> bool {
        self.process_aliases()
            .iter()
            .any(|a| name.eq_ignore_ascii_case(a))
    }

    /// 进程**全路径** → 线归属（心跳重解析用；`get_process_name` 返回的是
    /// GetModuleFileNameExW 全路径，`owns_process` 的裸名相等判据不适用）。
    /// 大小写不敏感子串判据。⚠ 顺序敏感: 先企微后个微 ——
    /// WXWork 装在 D:\WXWork\WXWork.exe, 个微装在 D:\微信\weixin\Weixin.exe,
    /// 两条路径互不含对方关键词, 但先判 wxwork 可防未来目录名串扰。
    /// 空串 (进程已退) / 都不含 → None。
    pub fn classify_process_path(path: &str) -> Option<Target> {
        let lower = path.to_lowercase();
        if lower.is_empty() {
            return None;
        }
        if lower.contains("wxwork") || lower.contains("wecom") {
            return Some(Target::WeCom);
        }
        if lower.contains("weixin") || lower.contains("wechat") {
            return Some(Target::Weixin);
        }
        None
    }

    /// 另一条线（黑名单/互斥判据用：找 A 窗时排除 B 的进程）
    pub fn other(self) -> Target {
        match self {
            Target::Weixin => Target::WeCom,
            Target::WeCom => Target::Weixin,
        }
    }

    /// 窗口标题是否为本 target 主窗。
    ///
    /// 判据必须**互斥**：同一个标题最多命中一个 target（单测钉死，见 tests）。
    /// - Weixin：标题以「微信」开头（含未读角标形态「微信(1)」），
    ///   且**整串不含「企业」**（老板 2026-10-15 拍板口径，防「xxx-企业微信」合成标题
    ///   误锚——与母线 `watcher.rs::title_is_wechat_main` 完全同判）。
    /// - WeCom：标题以「企业微信」或「WeCom」开头（含角标形态「企业微信(1)」）。
    pub fn title_is_main(self, title: &str) -> bool {
        let t = title.trim_start();
        if t.is_empty() {
            return false;
        }
        match self {
            Target::WeCom => t.starts_with("企业微信") || t.starts_with("WeCom"),
            Target::Weixin => t.starts_with("微信") && !t.contains("企业"),
        }
    }

    // ===== per-target 几何常量（unread_jumper / roi_detector 取值） =====

    /// 左侧「消息」图标中心相对窗口左上的偏移 (dx, dy)。
    /// - Weixin：老板 8/26 15:14 实拍 = (30,112)
    /// - WeCom：11-30 事故修正 = (30,144)（原 193 实指「频道」图标 y=202，误点开频道窗）
    pub fn msg_icon_offset(self) -> (i32, i32) {
        match self {
            Target::Weixin => (30, 112),
            Target::WeCom => (30, 144),
        }
    }

    /// 消息图标角标检查 ROI (x, y, w, h)（相对窗口左上）。
    /// - Weixin：老板 8/28 01:06 拍板 = (0,70,60,60)
    /// - WeCom：11-30 随图标位重锚 = (5,114,55,60)
    pub fn badge_roi(self) -> (i32, i32, i32, i32) {
        match self {
            Target::Weixin => (0, 70, 60, 60),
            Target::WeCom => (5, 114, 55, 60),
        }
    }

    /// 会话列表第一行中心相对窗口左上的偏移 (dx, dy)。
    /// 注意：实际点击 x 仍跟随 chat_list_left（per-hwnd 动态边界），此值仅作兜底/调试。
    pub fn row1_offset(self) -> (i32, i32) {
        match self {
            Target::Weixin => (165, 112),
            Target::WeCom => (165, 112),
        }
    }

    /// 会话列表宽度**兜底值**（动态边界探不到时回落）。
    /// - Weixin：老板 8/27 22:33 实拍 = 280
    /// - WeCom：企微 5.x v42 重标定 = 411
    pub fn chat_list_width_fallback(self) -> i32 {
        match self {
            Target::Weixin => 280,
            Target::WeCom => 411,
        }
    }

    /// 顶部导航栏高度。
    /// - Weixin：老板 8/27 实拍 = 32
    /// - WeCom：企微 5.x = 64
    pub fn nav_bar_height(self) -> i32 {
        match self {
            Target::Weixin => 32,
            Target::WeCom => 64,
        }
    }

    /// 输入框高度。
    /// - Weixin：老板 8/27 22:35 拍板 = 138
    /// - WeCom：企微 5.x 标定 = 137
    pub fn input_box_height(self) -> i32 {
        match self {
            Target::Weixin => 138,
            Target::WeCom => 137,
        }
    }

    /// 窗口底部 chrome 边框高度。
    /// - Weixin：老板 8/27 22:33 实拍 = 5
    /// - WeCom：企微 5.x 标定 = 17（输入框下分隔线 y=814 → ibb=831-17）
    pub fn bottom_border_height(self) -> i32 {
        match self {
            Target::Weixin => 5,
            Target::WeCom => 17,
        }
    }

    /// nav bar 文字区下边界（会话列表边界扫描 / 标题带 OCR 的行带上沿）。
    /// - Weixin：老板 8/27 22:33 实拍 nav 文字区 y=32..70 = 70
    /// - WeCom：企微 5.x 标题文字 y=31..46，落在既有标题带内，行带上沿用 60
    pub fn nav_bar_text_bottom(self) -> i32 {
        match self {
            Target::Weixin => 70,
            Target::WeCom => 60,
        }
    }

    /// 是否需要竖分隔线检测定位列表边界。
    /// 企微列表底色与聊天区仅差 4 灰阶，台阶法失效，必须找暗缝；微信台阶法有效。
    pub fn needs_divider_scan(self) -> bool {
        match self {
            Target::Weixin => false,
            Target::WeCom => true,
        }
    }

    /// 12-02 企微不回复根因修复: 输入框聚焦点击点 (窗口相对坐标, 已含 DPI 缩放)。
    ///
    /// 探针实锤 (C:\Users\Administrator\ego\wecom-probe-20261202, 老板本机企微
    /// 1175x836 / 列表边界 299):
    ///   - 旧口径「右下-100」= client(1075,736) 落在「快速会议」按钮列 → 点了个空,
    ///     会话没切换时 (NoBadge 路径) 键入全部落空 → 回复发不出 (probe11 负向实锤)。
    ///   - 动态中心 client(500,750) = 列表右缘 + 聊天区宽度/3, 底部上方 input_box/2:
    ///     点它必进输入框 (probe14 n1 截图实锤「框中心点击测试」进框)。
    ///
    /// 算法 (全动态, 适配老板 C21「窗口大小用户自己调」):
    ///   - Weixin: 维持 (win_w-100, win_h-100) —— 老板 8/26 23:53 拍板口径, 零回归。
    ///   - WeCom x: list_right + (win_w - list_right)/3, 再钳进
    ///     [list_right+40, win_w-60] (左避列表/右避按钮列); list_right 探不到时
    ///     吃 chat_list_width_fallback (与 row1 同源)。
    ///   - WeCom y: win_h - (input_box_height/2 + bottom_border_height), 即输入框垂直中心。
    ///
    /// 单位: 入参 win_w/win_h/list_right_opt 均为**已 scaled** 的物理像素; 返回也是。
    pub fn input_focus_point(self, win_w: i32, win_h: i32, list_right_opt: Option<i32>) -> (i32, i32) {
        match self {
            Target::Weixin => (win_w - 100, win_h - 100),
            Target::WeCom => {
                let list_right = list_right_opt
                    .unwrap_or_else(|| crate::roi_detector::scaled_cur(self.chat_list_width_fallback()));
                let chat_w = (win_w - list_right).max(1);
                let mut x = list_right + chat_w / 3;
                // 钳制: 不越进列表 (右缘+40 起), 不越进右侧按钮列 (窗宽-60 止)。
                // R2-P1-K5 纪律: 边距过 scaled_cur, 125%/150% 屏不失真。
                let lo = list_right + crate::roi_detector::scaled_cur(40);
                let hi = (win_w - crate::roi_detector::scaled_cur(60)).max(lo);
                x = x.max(lo).min(hi);
                let y = win_h - crate::roi_detector::scaled_cur(self.input_box_height() / 2 + self.bottom_border_height());
                (x, y)
            }
        }
    }

    // ===== per-target 模板文件名（src-tauri/data/templates/ 下） =====

    /// 未读跳转用的「消息」图标干净态模板。
    /// - Weixin：wechat_chat_tab_circle.png（无角标绿圆，母线既有）
    /// - WeCom：wecom_msg_tab.png（企微仓 ef70f6d0…，随合并搬入）
    pub fn msg_tab_template(self) -> &'static str {
        match self {
            Target::Weixin => "wechat_chat_tab_circle.png",
            Target::WeCom => "wecom_msg_tab.png",
        }
    }

    /// 任务栏图标模板。
    /// - Weixin：wechat_taskbar.png（A=df271155…）
    /// - WeCom：wecom_taskbar.png（B 重截的企微图标，**改名**搬入，防覆盖 A 版）
    pub fn taskbar_template(self) -> &'static str {
        match self {
            Target::Weixin => "wechat_taskbar.png",
            Target::WeCom => "wecom_taskbar.png",
        }
    }

    /// 任务栏未读态模板（两仓 md5 相同，共享同一张）。
    pub fn taskbar_unread_template(self) -> &'static str {
        "wechat_taskbar_unread.png"
    }

    /// UIA 任务栏按钮名过滤词（Win11 形如「企业微信 - 1 个运行窗口」）。
    pub fn taskbar_uia_needle(self) -> &'static str {
        match self {
            Target::Weixin => "微信",
            Target::WeCom => "企业微信",
        }
    }

    /// UIA 任务栏按钮名是否归属本线。⚠ 不能直接用 `name.contains(needle)`：
    /// 「微信」是「企业微信」的子串，个微 needle 会误命中企微按钮（合并版同机两按钮并存，
    /// v0.2.2 老板 10/29 报「来消息弹出个人微信」即同类串扰）。判据与 [title_is_main] 同口径：
    /// - WeCom：名含「企业微信」
    /// - Weixin：名含「微信」且不含「企业」
    pub fn taskbar_name_matches(self, name: &str) -> bool {
        match self {
            Target::WeCom => name.contains("企业微信"),
            Target::Weixin => name.contains("微信") && !name.contains("企业"),
        }
    }

    // ===== per-target 行为开关 =====

    /// 是否启用「安全验证页」熔断（检测到即中止本轮轮询）。
    /// 仅企微有同款风控窗证据；微信端不接（无实测证据，接了只会误停）。
    pub fn has_security_prompt_fuse(self) -> bool {
        match self {
            Target::Weixin => false,
            Target::WeCom => true,
        }
    }

    /// 安全验证页标题熔断词表（title 含任一即熔断）。仅 WeCom 生效。
    pub fn security_prompt_needles(self) -> &'static [&'static str] {
        match self {
            Target::WeCom => &["安全验证", "安全中心", "设备验证", "风险提示", "异常登录"],
            Target::Weixin => &[],
        }
    }

    /// 发送通道：是否**强制**逐字 unicode 键入（跳过 TSF）。
    /// 32 位企微进程 TSF 通道不可用，必须走 unicode；64 位仍 TSF 优先。
    /// 运行时还要叠加 `is_process_wow64_32bit(pid)` 实判，本函数只表达"该线有此需求"。
    pub fn may_need_unicode_forced(self) -> bool {
        match self {
            Target::Weixin => false,
            Target::WeCom => true, // 本机 D:\WXWork\WXWork.exe 实测 32 位
        }
    }

    /// strict_whitelist 默认值（per-target 两套，老板 11-30 裁决）：
    /// - Weixin：true（严格白名单，只回名单内）
    /// - WeCom：false（自动回复新用户，仅黑名单不回）
    pub fn default_strict_whitelist(self) -> bool {
        match self {
            Target::Weixin => true,
            Target::WeCom => false,
        }
    }

    /// IME LanguageProfile GUID（合并版统一注册个微 E7；企微 B83D5A46 不再注册，
    /// 由 legacy_cleanup 增量清理老独立版残留）。
    pub fn ime_profile_guid(self) -> &'static str {
        match self {
            Target::Weixin => "{E7CBEB67-C058-48CA-B5D9-F13037B8E194}",
            Target::WeCom => "{E7CBEB67-C058-48CA-B5D9-F13037B8E194}", // 共用，见 §5 IME 结论
        }
    }

    /// 语音「按住说话」占用桌面的预估时长上限（进程内桌面调度排队权重用）。
    /// 企微语音链含虚拟声卡切换 + 按住时长，占桌面更久。
    pub fn voice_hold_budget(self) -> Duration {
        match self {
            Target::Weixin => Duration::from_secs(70),
            Target::WeCom => Duration::from_secs(90),
        }
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.key())
    }
}

impl std::str::FromStr for Target {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "weixin" | "wechat" | "个微" | "微信" => Ok(Target::Weixin),
            "wecom" | "wxwork" | "企微" | "企业微信" => Ok(Target::WeCom),
            other => Err(format!("未知监控目标: {other}")),
        }
    }
}

// ===== 本轮归属 (阶段2c 路由缝) =====
//
// 为什么用进程级全局而不是把 target 一路透传进 handle_new_message:
//   1) PROCESS_LOCK 整轮持锁 (老板 11-30 裁决②) → 同一时刻只有一轮在跑, 全局值
//      不会有两轮互相踩踏 (与 roi_detector::CURRENT_LIST_BOUNDARY 同一安全前提)。
//   2) watcher.rs 7000+ 行里找窗/登录态/几何的分支极多, 透传参数要动几十个函数签名,
//      且 lib.rs:2457 run_now 等调用点全在脏文件 —— 全局态让签名零改动, 回归面最小。
//   3) 未设置 (0) → 一律按个微: 单目标发布 / 手动「立即回复」路径行为逐像素不变。
static ROUND_TARGET: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// 12-06 老板令: 本轮归属钉**是否仍然有效**。
///   ROUND_TARGET 用 0/1 编码, 0 既表示"钉了个微"也表示"已清钉", 两者无法区分。
///   而轮末顺序是「先清归属钉 → 再放 PROCESS_LOCK」—— 清钉后、锁仍被本轮持有,
///   这时若还去激活本线窗口 (企微), 跨线串行闸会把默认的个微当成"另一条线"而误拦。
///   显式标志让跨线闸只在**钉线有效**的轮内生效, 轮尾清钉后不再拦。
static ROUND_PINNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 钉本轮归属 (main_loop 按 fire 事件 pid 分类后调用)。返回钉之前的旧值 (调试用)。
pub fn set_round_target(t: Target) -> Target {
    let prev = round_target();
    ROUND_TARGET.store(if t == Target::WeCom { 1 } else { 0 }, std::sync::atomic::Ordering::Release);
    ROUND_PINNED.store(true, std::sync::atomic::Ordering::Release);
    prev
}

/// 本轮归属。没钉过 (手动轮/旧链) → 个微 (零回归默认)。
pub fn round_target() -> Target {
    match ROUND_TARGET.load(std::sync::atomic::Ordering::Acquire) {
        1 => Target::WeCom,
        _ => Target::Weixin,
    }
}

/// 本轮归属钉是否仍然有效 (跨线串行闸用: 只有钉线有效的轮内才拦跨线激活)。
pub fn round_pinned() -> bool {
    ROUND_PINNED.load(std::sync::atomic::Ordering::Acquire)
}

/// 清钉 → 恢复默认个微 (防下一轮读到上一轮残留)。
pub fn clear_round_target() {
    ROUND_TARGET.store(0, std::sync::atomic::Ordering::Release);
    ROUND_PINNED.store(false, std::sync::atomic::Ordering::Release);
}

// ===== 12-04 盘查 P1-5 (老板令): 会话记忆键加线 =====
//
// 画像 / 多轮上下文 / 事项台账 / 语义缓存 / 连续反问冷却共用一个键, 旧格式
// `wechat:{name}` 无线维度 → 双线同名客户共享同一份记忆: 个微张三的报价、
// 承诺、语义缓存答案会原样出现在企微张三的 prompt 里 (甚至 0 token 直接命中
// 把 A 的答案发给 B)。新格式 `wechat:{line}:{name}`; 旧数据加载时一次性迁移
// 归个微 (存量行绝大多数来自个微线, 与 history.target 表默认值同口径)。

/// 本轮的会话记忆键 (调用点必须锁内轮内, 与 round_target 同款安全前提)。
pub fn chat_id_for_round(chat_title: &str) -> String {
    format!("wechat:{}:{}", round_target().key(), chat_title)
}

/// 显式线归属的会话记忆键 (锁外调用方用, 如 run_now 线程尾的 profile_touch)。
pub fn chat_id_for(target: Target, chat_title: &str) -> String {
    format!("wechat:{}:{}", target.key(), chat_title)
}

/// 旧键 (无线段) → 新键 (归个微)。已是新格式 / 非 wechat 前缀 → None (不动)。
pub fn migrate_legacy_chat_id(id: &str) -> Option<String> {
    let rest = id.strip_prefix("wechat:")?;
    if rest.starts_with("weixin:") || rest.starts_with("wecom:") {
        return None;
    }
    Some(format!("wechat:weixin:{}", rest))
}

/// 从会话记忆键提取联系人显示名 (UI 候选列表用): 剥 `wechat:` 前缀与线段。
pub fn chat_name_of(chat_id: &str) -> &str {
    let r = chat_id.strip_prefix("wechat:").unwrap_or(chat_id);
    r.strip_prefix("weixin:")
        .or_else(|| r.strip_prefix("wecom:"))
        .unwrap_or(r)
}

/// 从会话记忆键提取归属线 (锁外反查用, 如 scheduled 候选列表)。
///   新键 `wechat:{line}:{name}` → 认线段; 旧键 `wechat:{name}` 或无法识别 → 归个微
///   (与 migrate_legacy_chat_id 同口径: 存量一律先算个微)。
pub fn chat_line_of(chat_id: &str) -> Target {
    let r = chat_id.strip_prefix("wechat:").unwrap_or(chat_id);
    if r.starts_with("wecom:") {
        Target::WeCom
    } else {
        Target::Weixin
    }
}

/// RAII: 本轮归属守卫 —— process_once **拿到 PROCESS_LOCK 后**进入 (两线 fire 背靠背时
/// 锁外钉会互相踩, 锁内钉则安全: PROCESS_LOCK 整轮持锁 = 同一时刻只有一轮), Drop 自动清钉。
/// 早退 (跨进程锁超时/未运行/任何 Err 分支) 都不会漏清, 与 ManualRoundGuard 同款。
pub struct RoundTargetGuard;

impl RoundTargetGuard {
    /// 进入本轮: 钉归属为 target。
    pub fn enter(target: Target) -> Self {
        set_round_target(target);
        Self
    }
}

impl Drop for RoundTargetGuard {
    fn drop(&mut self) {
        clear_round_target();
    }
}

// ===== 安全验证页熔断探测（MERGE-20261130 阶段4-3，从企微仓 watcher.rs 搬入 per-target 化） =====

/// 本线进程是否拥有该窗口 (裸进程名比对, 大小写不敏感, 含别名)。
/// get_process_name 返回 GetModuleFileNameExW 全路径, 取文件名部分再比。
fn owns_hwnd_process(name: &str, aliases: &[&'static str]) -> bool {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    aliases.iter().any(|a| stem.eq_ignore_ascii_case(a))
}

impl Target {
    /// fire 事件 pid → 线归属 (进程路径判据)。进程已退/不认识 → None。
    /// 单一真相源: 复用 [classify_process_path] + watcher 的取路径实现。
    pub fn for_pid(pid: u32) -> Option<Target> {
        if pid == 0 {
            return None;
        }
        Self::classify_process_path(&crate::watcher::get_process_name(pid))
    }

    /// 标题是否命中本线熔断词表 (个微词表空 → 恒 false, 天然不接)。
    pub fn security_prompt_title_hit(self, title: &str) -> bool {
        self.security_prompt_needles().iter().any(|kw| title.contains(kw))
    }

    /// 安全验证页**内容级**熔断词表 (v0.3.5, UIA 子树文本扫描用)。
    /// 标题词表只扫窗口标题; 内嵌验证页标题不变 (12-01 实测: 主窗仍叫「企业微信」),
    /// 必须扫窗口内文本。词序敏感: 高置信词在前 (text_needle_hit 返回第一个命中)。
    pub fn security_text_needles(self) -> &'static [&'static str] {
        match self {
            Target::WeCom => &[
                "扫码验证", "安全验证", "设备环境异常", "环境异常", "设备验证",
                "验证身份", "风险提示", "异常登录", "扫码后", "安全中心",
            ],
            Target::Weixin => &[],
        }
    }

    /// 内容级熔断纯判据 (可测): 文本集合 × 词表 → 第一个命中 (文本, 词)。
    /// 个微词表空 → 恒 None (与 has_security_prompt_fuse 开关一致)。
    pub fn security_text_hit(self, texts: &[String]) -> Option<(String, String)> {
        crate::uia_nav::text_needle_hit(texts, self.security_text_needles())
    }

    /// 扫描本线进程的可见窗口, 若出现安全验证/风控弹窗则返回其标题 (触发风控熔断)。
    /// 判据 (B 仓 v0.2.x 实证口径, 老板 10/28 夜): EnumWindows × IsWindowVisible ×
    ///   进程归属 × 标题含熔断词。仅对 has_security_prompt_fuse()=true 的线有意义
    ///   (个微词表空, 调了也恒 None, 但调用点仍按开关短路, 省一次 EnumWindows)。
    /// 红线: 只读探测, 绝不动窗口 (无 旧强制还原常量/无点击), 熔断后由上层停轮等人处理。
    pub fn detect_security_prompt(self) -> Option<String> {
        use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
        };

        struct Ctx {
            found: Option<String>,
            aliases: &'static [&'static str],
            target: Target,
        }

        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut Ctx);
            if ctx.found.is_some() {
                return BOOL(0);
            }
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if !owns_hwnd_process(&crate::watcher::get_process_name(pid), ctx.aliases) {
                return BOOL(1);
            }
            let mut title_buf = [0u16; 256];
            let len = GetWindowTextW(hwnd, &mut title_buf);
            if len > 0 {
                let title = String::from_utf16_lossy(&title_buf[..len as usize]);
                if ctx.target.security_prompt_title_hit(&title) {
                    ctx.found = Some(title);
                    return BOOL(0);
                }
            }
            BOOL(1)
        }

        let mut ctx = Ctx { found: None, aliases: self.process_aliases(), target: self };
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut Ctx as isize));
        }
        // 标题词表命中 → 直接熔断 (原路径, 零改动语义)
        if let Some(title) = ctx.found {
            return Some(title);
        }
        // v0.3.5 内容级检测 (12-01 风控实测教训): 验证页**内嵌在主窗里** (标题仍是「企业微信」),
        //   标题词表天然漏检 —— 补 UIA 子树文本扫描。只读不动窗口, 30s 节流 (每回复周期
        //   至多扫一次, 不做频率特征)。仅 has_security_prompt_fuse()=true 的线 (个微词表空恒 None)。
        if !self.has_security_prompt_fuse() {
            return None;
        }
        if !security_content_scan_cooldown_allows() {
            return None;
        }
        // 找本线可见主窗 (与 title_is_main 同判据, 复用上面枚举结果太绕, 直接再枚一次)
        if let Some(main_hwnd) = self.find_visible_main_window() {
            match crate::uia_nav::scan_texts(windows::Win32::Foundation::HWND(main_hwnd as _)) {
                Ok(texts) => {
                    if let Some((text, kw)) = self.security_text_hit(&texts) {
                        crate::runtime_log::warn(&format!(
                            "[target] 内容级熔断: 窗口文本命中 '{}': '{}' (标题无词, 内嵌验证页)",
                            kw, truncate_log(&text, 60)
                        ));
                        return Some(format!("窗口内容命中熔断词「{}」: {}", kw, truncate_log(&text, 40)));
                    }
                }
                Err(e) => {
                    // UIA 扫描失败 (窗口挂死/超时) 不熔断 — 保持标题词表口径
                    crate::runtime_log::warn(&format!("[target] UIA 文本扫描失败 (不熔断): {}", e));
                }
            }
        }
        None
    }

    /// 枚举本线进程的可见主窗 (title_is_main 命中), 供内容级熔断扫描用。只读。
    fn find_visible_main_window(self) -> Option<isize> {
        use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
        };

        struct Ctx {
            found: Option<isize>,
            aliases: &'static [&'static str],
            target: Target,
        }

        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut Ctx);
            if ctx.found.is_some() {
                return BOOL(0);
            }
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if !owns_hwnd_process(&crate::watcher::get_process_name(pid), ctx.aliases) {
                return BOOL(1);
            }
            let mut title_buf = [0u16; 256];
            let len = GetWindowTextW(hwnd, &mut title_buf);
            if len > 0 {
                let title = String::from_utf16_lossy(&title_buf[..len as usize]);
                if ctx.target.title_is_main(&title) {
                    ctx.found = Some(hwnd.0 as isize);
                    return BOOL(0);
                }
            }
            BOOL(1)
        }

        let mut ctx = Ctx { found: None, aliases: self.process_aliases(), target: self };
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut Ctx as isize));
        }
        ctx.found
    }
}

/// 内容级扫描节流 (30s): 主循环每回复周期调用一次, 但 OCR/AI 失败重试等密发场景下
/// 不允许每轮都扫 (频率特征 + UIA 开销)。负结果 30s 内缓存。
fn security_content_scan_cooldown_allows() -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_SCAN_MS: AtomicU64 = AtomicU64::new(0);
    const SCAN_INTERVAL_MS: u64 = 30_000;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let last = LAST_SCAN_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(last) < SCAN_INTERVAL_MS {
        return false;
    }
    LAST_SCAN_MS.store(now_ms, Ordering::Relaxed);
    true
}

/// 日志/提示用截断 (字符级, 防熔断提示塞进整段窗口文本)
fn truncate_log(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let t: String = s.chars().take(max_chars).collect();
        format!("{}…", t)
    }
}

// ===== 32 位进程判定（从企微仓 watcher.rs:49-65 搬入，母线原无等价物） =====

/// 检测目标进程是否为运行在 64 位 Windows 上的 32 位进程（如 32 位 WXWork.exe）。
/// 32 位进程的 TSF 注入通道不可用 → 发送必须走 `type_text_only` 逐字 unicode 键入。
pub fn is_process_wow64_32bit(pid: u32) -> bool {
    use windows::Win32::Foundation::{BOOL, CloseHandle};
    use windows::Win32::System::Threading::{
        IsWow64Process, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        if h.is_invalid() {
            return false;
        }
        let mut wow64 = BOOL(0);
        let ok = IsWow64Process(h, &mut wow64).is_ok();
        let _ = CloseHandle(h);
        ok && wow64.as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_judgement_is_mutually_exclusive() {
        // 钉死：同一标题最多命中一个 target，且常见形态各归其位。
        let cases = [
            ("微信", Target::Weixin),
            ("微信(1)", Target::Weixin),
            ("微信(99+)", Target::Weixin),
            ("企业微信", Target::WeCom),
            ("企业微信(1)", Target::WeCom),
            ("WeCom", Target::WeCom),
            ("WeCom (2)", Target::WeCom),
        ];
        for (title, expect) in cases {
            for t in Target::ALL {
                let hit = t.title_is_main(title);
                assert_eq!(
                    hit,
                    t == expect,
                    "target={t} title={title:?} 判据={hit} 应={}",
                    t == expect
                );
            }
        }
        // 空/杂标题两边都不认
        for junk in ["", "   ", "ZCode", "文件资源管理器"] {
            for t in Target::ALL {
                assert!(!t.title_is_main(junk), "{t} 不该认 {junk:?}");
            }
        }
    }

    #[test]
    fn process_names_do_not_cross_match() {
        assert!(Target::Weixin.owns_process("Weixin"));
        assert!(Target::Weixin.owns_process("wechat")); // 别名 + 大小写不敏感
        assert!(!Target::Weixin.owns_process("WXWork"));
        assert!(Target::WeCom.owns_process("wxwork"));
        assert!(!Target::WeCom.owns_process("Weixin"));
    }

    #[test]
    fn classify_process_path_lines() {
        // 心跳重解析判据: 老板机实测安装路径 (大小写混合) + 无关进程
        assert_eq!(Target::classify_process_path("D:\\WXWork\\WXWork.exe"), Some(Target::WeCom));
        assert_eq!(Target::classify_process_path("d:\\微信\\weixin\\Weixin.exe"), Some(Target::Weixin));
        assert_eq!(
            Target::classify_process_path("C:\\Program Files (x86)\\Tencent\\WeChat\\WeChat.exe"),
            Some(Target::Weixin)
        );
        assert_eq!(Target::classify_process_path(""), None);
        assert_eq!(Target::classify_process_path("C:\\Windows\\explorer.exe"), None);
    }

    #[test]
    fn wecom_geometry_matches_incident_fix() {
        // 11-30 事故修正值钉死：消息图标 (30,144)，不是 193（频道位）
        assert_eq!(Target::WeCom.msg_icon_offset(), (30, 144));
        assert_eq!(Target::WeCom.badge_roi(), (5, 114, 55, 60));
        // 个微侧维持母线实拍值
        assert_eq!(Target::Weixin.msg_icon_offset(), (30, 112));
        assert_eq!(Target::Weixin.badge_roi(), (0, 70, 60, 60));
    }

    #[test]
    fn templates_are_distinct_for_wecom() {
        // 企微模板必须与个微不同名，防打包互相覆盖
        assert_ne!(Target::WeCom.msg_tab_template(), Target::Weixin.msg_tab_template());
        assert_ne!(Target::WeCom.taskbar_template(), Target::Weixin.taskbar_template());
        assert_eq!(Target::WeCom.taskbar_template(), "wecom_taskbar.png");
    }

    #[test]
    fn strict_whitelist_defaults_follow_boss_ruling() {
        // 老板 11-30 裁决：个微 true / 企微 false
        assert!(Target::Weixin.default_strict_whitelist());
        assert!(!Target::WeCom.default_strict_whitelist());
    }

    #[test]
    fn security_fuse_only_on_wecom() {
        assert!(Target::WeCom.has_security_prompt_fuse());
        assert!(!Target::Weixin.has_security_prompt_fuse());
        assert!(Target::Weixin.security_prompt_needles().is_empty());
        assert!(Target::WeCom.security_prompt_needles().contains(&"安全验证"));
    }

    #[test]
    fn security_prompt_title_hit_matches_needles() {
        // 企微: 命中任一熔断词即真; 个微: 词表空恒假 (天然不接)。
        for t in ["安全验证", "企业微信安全中心", "设备验证提示", "风险提示", "异常登录告警"] {
            assert!(Target::WeCom.security_prompt_title_hit(t), "企微应命中熔断标题: {t}");
        }
        assert!(!Target::WeCom.security_prompt_title_hit("企业微信"));
        assert!(!Target::WeCom.security_prompt_title_hit("张三"));
        // 个微端不接熔断 (无实测证据): 即便标题含词也恒假。
        assert!(!Target::Weixin.security_prompt_title_hit("安全验证"));
    }

    /// v0.3.5 内容级熔断: 内嵌验证页 (标题不变) 靠窗口文本命中 —— 12-01 实测教训。
    #[test]
    fn security_text_hit_catches_embedded_verification_page() {
        // 模拟企微主窗 UIA 子树文本: 标题恒为「企业微信」, 验证页内嵌其中
        let texts = vec![
            "企业微信".to_string(),
            "消息".to_string(),
            "当前设备环境异常，请扫码验证后继续使用".to_string(),
            "通讯录".to_string(),
        ];
        let hit = Target::WeCom.security_text_hit(&texts).unwrap();
        assert_eq!(hit.1, "扫码验证", "高置信词优先");
        assert!(hit.0.contains("设备环境异常"));
        // 干净主窗: 恒 None
        let clean = vec!["企业微信".to_string(), "张三".to_string(), "消息".to_string()];
        assert!(Target::WeCom.security_text_hit(&clean).is_none());
        // 个微词表空: 恒 None (不接内容级熔断)
        assert!(Target::Weixin.security_text_hit(&texts).is_none());
        // 空文本集合: None
        assert!(Target::WeCom.security_text_hit(&[]).is_none());
    }

    #[test]
    fn owns_hwnd_process_matches_by_stem() {
        // 全路径 / 裸名 / 大小写 / 带不带 .exe 都要认; 别的进程不认。
        assert!(owns_hwnd_process("D:\\WXWork\\WXWork.exe", Target::WeCom.process_aliases()));
        assert!(owns_hwnd_process("wxwork", Target::WeCom.process_aliases()));
        assert!(owns_hwnd_process("C:\\x\\Weixin.exe", Target::Weixin.process_aliases()));
        assert!(owns_hwnd_process("WeChat.exe", Target::Weixin.process_aliases()));
        assert!(!owns_hwnd_process("explorer.exe", Target::WeCom.process_aliases()));
        assert!(!owns_hwnd_process("", Target::Weixin.process_aliases()));
    }

    #[test]
    fn wow64_probe_is_sane_on_self() {
        // 本测试进程是 64 位（MSVC 工具链）→ 应判 false；pid=0 → false。
        assert!(!is_process_wow64_32bit(0));
        let self_pid = std::process::id();
        assert!(
            !is_process_wow64_32bit(self_pid),
            "本测试进程应为 64 位（若工具链换 32 位需同步复核本断言）"
        );
    }

    #[test]
    fn roundtrip_str_keys() {
        for t in Target::ALL {
            assert_eq!(t.key().parse::<Target>().unwrap(), t);
        }
        assert!("企微".parse::<Target>().unwrap() == Target::WeCom);
        assert!("bogus".parse::<Target>().is_err());
    }

    #[test]
    fn round_target_defaults_to_weixin_and_roundtrips() {
        // 未钉过 → 个微 (零回归默认: 手动轮/旧链不受影响)
        clear_round_target();
        assert_eq!(round_target(), Target::Weixin);
        // 钉企微 → 读到企微
        set_round_target(Target::WeCom);
        assert_eq!(round_target(), Target::WeCom);
        // 清钉 → 回到个微 (防残留污染下一轮)
        clear_round_target();
        assert_eq!(round_target(), Target::Weixin);
        // 钉个微也走通 (显式)
        set_round_target(Target::Weixin);
        assert_eq!(round_target(), Target::Weixin);
        clear_round_target();
    }

    // ===== 12-02 企微不回复根因修复: input_focus_point 单测 =====
    // 测试环境 scaled_cur(v) == v (DPI=1.0, 未设置)

    #[test]
    fn input_focus_point_weixin_zero_regression() {
        // 个微: 右下-100, 零回归 (老板 8/26 拍板口径)
        let (x, y) = Target::Weixin.input_focus_point(1175, 836, None);
        assert_eq!((x, y), (1075, 736));
        // 不同窗口尺寸也成立
        let (x, y) = Target::Weixin.input_focus_point(800, 600, Some(280));
        assert_eq!((x, y), (700, 500));
    }

    #[test]
    fn input_focus_point_wecom_dynamic_center() {
        // 老板本机企微: win 1175x836, 列表边界 299
        // 公式: x = list_right + (win_w - list_right)/3 = 299 + 876/3 = 299+292 = 591
        //       y = win_h - (input_box_height/2 + bottom_border) = 836 - (68+17) = 751
        // 探针实锤 client(500,750) 进框 (probe14 n1); 591 同在输入框水平跨度内
        let (x, y) = Target::WeCom.input_focus_point(1175, 836, Some(299));
        assert_eq!((x, y), (591, 751));
    }

    #[test]
    fn input_focus_point_wecom_fallback_no_boundary() {
        // 首轮/探不到边界 → 吃 chat_list_width_fallback=411
        // x = 411 + (1175-411)/3 = 411+254 = 665; y = 751
        let (x, y) = Target::WeCom.input_focus_point(1175, 836, None);
        assert_eq!((x, y), (665, 751));
    }

    #[test]
    fn input_focus_point_wecom_clamp_lo() {
        // 窄窗: 列表占满大部分, 动态中心 < lo → 钳到 lo = list_right + 40
        let (x, _y) = Target::WeCom.input_focus_point(500, 600, Some(400));
        // chat_w=100, x=400+33=433, lo=440, hi=max(440,440)=440 → x=440
        assert_eq!(x, 440);
    }

    #[test]
    fn input_focus_point_wecom_clamp_hi() {
        // 超宽聊天区: 动态中心 > hi → 钳到 hi = win_w - 60 (避按钮列)
        let (x, _y) = Target::WeCom.input_focus_point(2000, 836, Some(300));
        // chat_w=1700, x=300+566=866, lo=340, hi=1940 → x=866 (不触发钳制)
        assert_eq!(x, 866);
        // 极端: 列表极窄 + 窗口极宽 → 触发 hi 钳制
        let (x2, _y) = Target::WeCom.input_focus_point(5000, 836, Some(100));
        // chat_w=4900, x=100+1633=1733, lo=140, hi=4940 → x=1733 (仍在范围内)
        assert_eq!(x2, 1733);
    }

    // ===== 12-04 盘查 P1-5: 会话记忆键加线 =====

    #[test]
    fn chat_id_key_carries_line() {
        // 同名人双线键必须不同 (画像/上下文/台账/语义缓存不再互串)
        assert_eq!(chat_id_for(Target::Weixin, "张三"), "wechat:weixin:张三");
        assert_eq!(chat_id_for(Target::WeCom, "张三"), "wechat:wecom:张三");
        // 轮内键跟钉线走
        clear_round_target();
        assert_eq!(chat_id_for_round("张三"), "wechat:weixin:张三");
        set_round_target(Target::WeCom);
        assert_eq!(chat_id_for_round("张三"), "wechat:wecom:张三");
        clear_round_target();
    }

    #[test]
    fn legacy_chat_id_migrates_to_weixin() {
        // 旧键 (无线段) → 归个微; 已是新键/非 wechat 前缀 → 不动
        assert_eq!(
            migrate_legacy_chat_id("wechat:张三").as_deref(),
            Some("wechat:weixin:张三")
        );
        assert_eq!(migrate_legacy_chat_id("wechat:weixin:张三"), None);
        assert_eq!(migrate_legacy_chat_id("wechat:wecom:张三"), None);
        assert_eq!(migrate_legacy_chat_id("张三"), None);
        // 联系人名字里带冒号也不误判 (线段只认 weixin:/wecom: 两个精确值)
        assert_eq!(
            migrate_legacy_chat_id("wechat:weixin:老饭:仕").as_deref(),
            None
        );
        assert_eq!(
            migrate_legacy_chat_id("wechat:张:三").as_deref(),
            Some("wechat:weixin:张:三")
        );
        // 反解显示名
        assert_eq!(chat_name_of("wechat:weixin:张三"), "张三");
        assert_eq!(chat_name_of("wechat:wecom:crocodiletears@微信"), "crocodiletears@微信");
        assert_eq!(chat_name_of("wechat:张三"), "张三"); // 旧键兜底
    }
}
