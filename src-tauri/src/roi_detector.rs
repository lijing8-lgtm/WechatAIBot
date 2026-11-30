// roi_detector.rs - v5.3.9 纯算术 (老板 8/27 01:57+ 拍板: 微信 4.x 边框宽度永远不变)
//
// 老板洞察 (8/27 01:57+):
//   - 微信 4.x 边框宽度永远不变:
//     * 右边 border: 2px (硬编码 W-2)
//     * 下边 border: 5px (input box 底 = 窗口底 - 5)
//     * 顶部 nav bar 高度: 30px (硬编码)
//     * 左侧 chat list 宽度: 311px (硬编码, chat list 接缝 X=308-311)
//   - input box 高度 138 永远不变 (老板 8/15 01:19+ 实测)
//   - 因此 ROI 可以纯算术算出, 不需要色差扫描/模板匹配/HoughCircles
//   - 算法从 217 行简化到 ~50 行, 0 算法失败风险
//
// 老板 8/27 02:01+ 加约束 (在帮助/函数注释说明):
//   - 微信窗口必须留出联系人列 (左侧 chat list 区可见)
//   - 窗口不能缩得太小 (≥ 500x500, 防止 DPI 缩放边缘值错位)
//   - DPI 100% (硬编码值是 100% DPI 实测, 其他 DPI 需重新校准)
//
// 数据来源:
//   - 老板 8/15 01:46+ 实测 4 个图都有 X=308-311 (chat list 接缝)
//   - 老板 8/15 01:19+ 实测 input box 高 138 恒定
//   - 老板 8/27 01:57+ "微信界面右边边框的宽度永远不变, 下方边框的宽度也不变, 顶部稍宽的边框高度也永远不变"

/// 微信 4.x 固定值 (100% DPI, 老板 8/27 22:35+ 拍板修正)
///   - 老板 8/15 01:19+ 实测 INPUT_BOX_HEIGHT = 138 像素 (固定常量, 跟窗口尺寸无关)
///   - 老板 8/27 22:35+ 拍板: "输入框高度138像素" → INPUT_BOX_HEIGHT = 138
///   - 老板 8/27 22:33+ 三图实测:
///     * CHAT_LIST_WIDTH = 280 (旧 311 多算 31px 把 "李" 字裁掉)
///     * NAV_BAR_HEIGHT = 32 (旧 30 漏算 2px)
///     * RIGHT_BORDER_WIDTH = 4 (旧 2 漏算 2px chrome 拖影)
///     * BOTTOM_BORDER_HEIGHT = 5 (保持)
pub const INPUT_BOX_HEIGHT: i32 = 138;       // 老板 8/15 01:19+ 实测 + 8/27 22:35+ 拍板确认
/// v5.9.41 起降级为**兜底值**: 新版微信 (实测 4.1.15.13) 放开会话列表宽度拖动,
/// 8/27 拍板"列表宽 280 永远不变"的前提被打破 —— 左边界改为每帧逐列台阶扫描
/// (detect_chat_list_boundary), 探不到时才回落本常量 (与旧行为逐像素一致)。
pub const CHAT_LIST_WIDTH: i32 = 280;        // 老板 8/27 22:33+ 三图实测 279-280
pub const NAV_BAR_HEIGHT: i32 = 32;          // 老板 8/27 22:33+ 三图实测 30-33
pub const RIGHT_BORDER_WIDTH: i32 = 4;       // 老板 8/27 22:33+ 三图实测 3-4
pub const BOTTOM_BORDER_HEIGHT: i32 = 5;     // 保持
/// nav bar 文字区下边界 (含 "李先生" 标题), 给 extract_chat_title 单独 OCR 用
/// 老板 8/27 22:33+ 三图实测: nav bar 文字区 y=32..70
pub const NAV_BAR_TEXT_BOTTOM: i32 = 70;

/// 老板 8/28 17:58+ 拍板 B: chat_title 提取区域 (按老板画框实测)
///   旧 ROI: y∈[32, 70] 整宽 (会包含搜索框 + 右侧按钮)
///   新 ROI: y∈[15, 60] 中间 1/3 宽 (只取标题文字, 跳过搜索框和右侧按钮)
///   旧 NAV_BAR_HEIGHT=32 漏算了标题顶部 ~17px, 导致 "(94)" 等数字被裁
///   X 比例裁剪: 跳过左侧搜索框 (x<30%*w) 和右侧按钮 (x>70%*w)
///
/// v5.29 (老板 8/31 22:11+ 拍板): X_LEFT 改绝对值 (chat list 右边沿 + 5px),
///   之前 w*0.30 是相对比例, 窗口变大后 x_left 也变大 (971→291, 1064→319),
///   导致标题块 (绝对 x≈291) 被错误过滤掉 (老板实测 1064 窗口 OCR 识别到
///   '超盒算NB-...' x=291, 但 x_left=319 把它排除). 用绝对值后任意宽度都 OK.
pub const CHAT_TITLE_Y_TOP: i32 = 15;
pub const CHAT_TITLE_Y_BOTTOM: i32 = 60;
pub const CHAT_TITLE_X_LEFT: i32 = 285;       // CHAT_LIST_WIDTH (280) + 5 padding, 跟窗口宽度无关
pub const CHAT_TITLE_X_RIGHT_OFFSET: i32 = 190; // v5.40+ (老板 9/3 17:42+): 旧=2 → 110 避右侧 [×][□][─]; v5.41 (老板 9/9 实测): 110 仍不够 → 190
                                                // 9/9 截图量像素 (微信 1073x849): 免打扰铃铛 w-167 / 通话气泡图标 w-137 / 最小化 w-125 / 下拉箭头 w-115 全在 110 容差内
                                                //   → OCR 读成「目」「、」拼在标题尾 (log 实锤 '张女士目、…'), 会话校验据此误判"会话切走"拦截发送
                                                // 190 覆盖当前全部右侧图标; 与 extract_chat_title 的 60px 块间距合并双保险 (DPI/微信改版仍稳)

/// ROI 检测最小窗口尺寸
/// v5.9.40 (老板 9/27 拍板): 800x600 → **700x500** — 客户实报"已全屏仍报窗口太小":
///   真机账 = 1920x1080@125% 屏上微信被贴靠成半屏 (976x1028 物理), ROI 扣掉侧栏
///   389 (=311×1.25) 还有 587px 聊天区, 完全可干活却被 800×1.25=1000 的线拒掉。
///   检测算术本身无错 (物理像素 vs 物理阈值, 两侧同为 PMv2), 错在阈值过严。
/// 设计依据 (700x500):
///   - 左侧 chat list 区 311@100% + 右侧 content ≥ 380 → 宽 700
///   - nav 30 + chat content ≥ 320 + 输入框 138 + 边框 ≈ 500
///   ⚠ 老板 8/27 拍板"小窗口不 fallback"原则不变 — 只是"太小"的线放低。
pub const MIN_WINDOW_WIDTH: i32 = 700;
pub const MIN_WINDOW_HEIGHT: i32 = 500;

/// 兼容性保留 (老代码引用, 现在没用, 但删了会破坏其他模块编译)
pub const CONTACTS_TEMPLATE_PATH: &str = "data/templates/wechat_contacts_icon.png";

/// ROI 检测结果
#[derive(Clone, Debug)]
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
pub struct RoiInfo {
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    pub rect: (i32, i32, i32, i32),
    pub top: i32,
    pub bottom: i32,
    pub left: i32,
    pub right: i32,
    pub input_box_bottom_y: i32,
    /// 历史字段 (不再使用, 保留兼容)
    pub contacts_radius: f64,
    pub window_w: i32,
    pub window_h: i32,
    pub confidence: f64,
    pub method: String,
    /// v5.8.9: 本 ROI 计算所用的 DPI 缩放系数 (96 DPI = 1.0)。
    ///   调用方在读取 `roi_detector` 里其它 100% DPI 常量 (如 CHAT_TITLE_X_LEFT) 时,
    ///   必须用 `scaled(常量, roi.dpi_scale)` 换算, 否则在非 100% DPI 上会错位。
    pub dpi_scale: f64,
}

/// 按 DPI 缩放一个"100% DPI 实测常量" (v5.8.9 根治 DPI 硬编码)。
///   96 DPI (scale=1.0) → **原值返回**, 与修复前逐字节等价 (既有单测就是这条证据)。
///   125% → ×1.25; 150% → ×1.5。四舍五入到整数像素。
pub fn scaled(v: i32, scale: f64) -> i32 {
    if (scale - 1.0).abs() < 1e-9 {
        return v;
    }
    (v as f64 * scale).round() as i32
}

/// 当前会话的 DPI 缩放系数 (由 `detect()` 在算出 ROI 时写入)。
///
/// 为什么用进程级原子而不是层层传参: 本进程只监控一个微信窗口, 全局只有一个缩放系数
/// 是成立的; 这样 watcher 里那几处**直接读常量**的地方可以零改签名地拿到它。
/// 未设置时读作 1.0 → 与修复前行为完全一致 (含单测环境)。
static CURRENT_DPI_SCALE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn set_current_dpi_scale(s: f64) {
    CURRENT_DPI_SCALE.store(s.to_bits(), std::sync::atomic::Ordering::Release);
}

pub fn current_dpi_scale() -> f64 {
    let bits = CURRENT_DPI_SCALE.load(std::sync::atomic::Ordering::Acquire);
    if bits == 0 {
        1.0
    } else {
        f64::from_bits(bits)
    }
}

/// 按**当前会话** DPI 缩放常量 —— watcher 里直接引用 ROI 常量的地方统一走这个
pub fn scaled_cur(v: i32) -> i32 {
    scaled(v, current_dpi_scale())
}

// ===== v5.9.41 (老板 9/28 拍板"开干"): 会话列表/聊天区左边界动态探测 =====
// 客户实报 (9/28): 新版微信拖宽会话列后, ROI 截图混进联系人列, OCR 出一堆别家聊天
// 杂讯, AI 答非所问 (王某机器整晚实录: 裸发"王某："/"城市天气→城币大气"/英文乱串)。
// 真帧实测 (927x739, 机器人 9/27 23:43 自存): 列表灰底 224-244 → 聊天区底色 250 的
// 逐列"底色占比"台阶在 x=279 **满格跳变 (0.000→1.000)**, 是全图最强的稳定信号;
// 图标栏右沿 (x≈58) 在搜索区间外天然排除。每轮对当帧重扫, 亚毫秒、零 OCR
// (9/20 老板铁律"回复快优先"不受影响), 微信怎么拖、以后默认宽度怎么改都按真实像素重新量。

/// 搜索范围下限: 图标栏 (~58) + 会话列表最窄拖动余量 (180@100% DPI)
pub const BOUNDARY_SEARCH_MIN: i32 = 180;
/// 搜索范围上限给聊天区保留的最小宽度 (380@100% DPI)
pub const BOUNDARY_MIN_CONTENT: i32 = 380;
/// 台阶置信度门槛: 真帧满格 1.0; 低于它视为没探到 (图片铺满/渲染中/主题异常) → 走降级链
pub const BOUNDARY_MIN_CONF: f64 = 0.5;

// ===== MERGE-20261130 阶段1b: 竖分隔线检测 (企微 5.x 主路径, 从企微仓 roi_detector.rs:61 搬入) =====
// 企微会话列表底色 #F0F3F7 (gray 243) 与聊天区 #F5F7FA (gray 247) 只差 4 级,
// 台阶法 (容差 ≤4) 会把列表底色也算成聊天区 → 必失败。但两者之间那条 1px 分隔线
// #DFE1E2 (gray 225) 比聊天区底色暗 22 级, 是全图最干净的信号 → 用它作主判据。
// 微信 4.x 无此分隔线, 该路径自然不触发, 回落台阶法 (老行为零回归)。
pub const DIVIDER_DARK_GAP: i32 = 12;              // 分隔线须比聊天区底色暗 ≥12 灰阶
pub const DIVIDER_MIN_FRAC: f64 = 0.80;            // 且该列 ≥80% 采样行都满足 (企微真帧实测 1.000)
pub const DIVIDER_MAX_NEIGHBOR_FRAC: f64 = 0.30;   // 邻列(±1..3)必须不暗 → 只认 1-3px 窄线, 拒绝整块深色区

/// 当帧动态左边界 (物理像素)。0 = 还没探到过。
/// 为什么用进程级原子: 本进程只监控一个微信窗口, 全局只有一个左边界成立 (同 CURRENT_DPI_SCALE);
/// 消费方 (气泡左右判定/标题 X 锚/row1 点击) 零改签名地拿到它。
static CURRENT_LIST_BOUNDARY: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// 只在扫描置信度达标时写入; 失败保留上一帧值 (列表宽度在窗口缩放间不变, 上帧值仍是对的)。
pub fn set_current_list_boundary(x: i32) {
    CURRENT_LIST_BOUNDARY.store(x, std::sync::atomic::Ordering::Release);
}

/// 探到过的左边界; 没探到过 → None。engine_status/测试用。
pub fn current_list_boundary_opt() -> Option<i32> {
    match CURRENT_LIST_BOUNDARY.load(std::sync::atomic::Ordering::Acquire) {
        0 => None,
        x => Some(x),
    }
}

/// 消费方统一入口: 当帧动态边界; 没探到过 → CHAT_LIST_WIDTH 按 DPI 缩放 (与旧行为逐像素一致)。
pub fn chat_list_left_cur() -> i32 {
    current_list_boundary_opt().unwrap_or_else(|| scaled_cur(CHAT_LIST_WIDTH))
}

/// 逐列"底色占比"台阶扫描 → Some((边界 x 物理像素, 置信度 0..1))。
/// 算法 (9/28 以真帧钉过, 常数即真帧实测值):
///   1. 行带 = 标题带之下、输入框之上 (避开窗口 chrome 与输入框杂区)
///   2. 聊天区底色 = 行带右半亮度的众数 (主题自适应: 亮色 250, 暗色主题同理)
///   3. 逐列统计 |亮度-底色| ≤ 4 的像素占比 (列表灰底/头像/文字全偏离底色)
///   4. 边界 = 相邻 ±3 列占比台阶最大处; 置信度 = 台阶值 (真帧 1.0)
pub fn detect_chat_list_boundary(gray: &image::GrayImage, dpi_scale: f64) -> Option<(i32, f64)> {
    let (w, h) = (gray.width() as i32, gray.height() as i32);
    let min_x = scaled(BOUNDARY_SEARCH_MIN, dpi_scale);
    let max_x = w - scaled(BOUNDARY_MIN_CONTENT, dpi_scale);
    if max_x - min_x < 40 {
        return None; // 窗口太窄, 搜索区间不存在 (调用方另有最小窗口闸)
    }
    let y_top = scaled(NAV_BAR_TEXT_BOTTOM, dpi_scale) + scaled(20, dpi_scale);
    let y_bot = h - scaled(INPUT_BOX_HEIGHT + BOTTOM_BORDER_HEIGHT, dpi_scale) - scaled(20, dpi_scale);
    if y_bot - y_top < 60 {
        return None;
    }
    let raw = gray.as_raw();
    let w_usz = w as usize;

    // 2) 聊天区底色众数 (右半行带, 256 桶直方图)
    let mut hist = [0u32; 256];
    for y in (y_top..y_bot).step_by(2) {
        let row = (y as usize) * w_usz;
        for x in (w / 2..w - 4).step_by(2) {
            hist[raw[row + x as usize] as usize] += 1;
        }
    }
    let chat_bg = hist
        .iter()
        .enumerate()
        .max_by_key(|(_, &c)| c)
        .map(|(i, _)| i as i32)?;

    // 3) 搜索区间内逐列占比 —— 一次遍历同时算两条判据:
    //    frac     = |v - chat_bg| <= 4  的占比 → 台阶法 (微信 4.x 主路径, 列表底色与聊天区差距大时有效)
    //    div_frac = chat_bg - v >= DIVIDER_DARK_GAP 的占比 → 竖分隔线法 (企微 5.x 主路径, MERGE-20261130)
    let nrows = ((y_bot - y_top + 1) / 2) as f32;
    let mut frac = vec![0f32; (max_x + 1) as usize];
    let mut div_frac = vec![0f32; (max_x + 1) as usize];
    for x in min_x..=max_x {
        let mut hits = 0u32;
        let mut dark = 0u32;
        for y in (y_top..y_bot).step_by(2) {
            let v = raw[(y as usize) * w_usz + x as usize] as i32;
            if (v - chat_bg).abs() <= 4 {
                hits += 1;
            }
            if chat_bg - v >= DIVIDER_DARK_GAP {
                dark += 1;
            }
        }
        frac[x as usize] = hits as f32 / nrows;
        div_frac[x as usize] = dark as f32 / nrows;
    }

    // 4) 主路径 (企微 5.x): 竖直 1px 分隔线。找 div_frac ≥ DIVIDER_MIN_FRAC 且 ±1..3 邻列
    //    div_frac ≤ DIVIDER_MAX_NEIGHBOR_FRAC 的列 = 一条窄竖线, 取最左命中, 返回其右邻列
    //    (分隔线属列表侧, 右邻才是聊天区内容起点)。真帧: x=410 div_frac=1.000, 邻列 0.076/0.000 → 411。
    //    "邻列不暗"约束是关键: 否则暗色主题/整块深色区 (列表底色本身够暗) 会误触发 →
    //    合成微信夹具列表底 238 vs 聊天区 250 = 12 级差恰越 DIVIDER_DARK_GAP, 但整块都暗
    //    → 被邻列约束否决 → 自然回落到台阶法, 老测试语义不变。
    for x in min_x..=max_x {
        if (div_frac[x as usize] as f64) < DIVIDER_MIN_FRAC {
            continue;
        }
        let mut neighbor_dark = 0f32;
        for i in (x - 3).max(min_x)..x {
            neighbor_dark = neighbor_dark.max(div_frac[i as usize]);
        }
        for i in (x + 1)..=(x + 3).min(max_x) {
            neighbor_dark = neighbor_dark.max(div_frac[i as usize]);
        }
        if (neighbor_dark as f64) > DIVIDER_MAX_NEIGHBOR_FRAC {
            continue; // 不是窄线, 是深色区块 → 交给台阶法
        }
        return Some((x + 1, div_frac[x as usize] as f64));
    }

    // 5) 次选 (微信 4.x 原路径): 台阶: 右 3 列均值 - 左 3 列均值, 取最大
    let mut best_x = -1;
    let mut best_step = 0f32;
    for x in (min_x + 3)..=(max_x - 3) {
        let l = (frac[(x - 3) as usize] + frac[(x - 2) as usize] + frac[(x - 1) as usize]) / 3.0;
        let r = (frac[(x + 1) as usize] + frac[(x + 2) as usize] + frac[(x + 3) as usize]) / 3.0;
        if r - l > best_step {
            best_step = r - l;
            best_x = x;
        }
    }
    if best_x < 0 || (best_step as f64) < BOUNDARY_MIN_CONF {
        return None;
    }
    Some((best_x, best_step as f64))
}

/// 老板 8/27 01:57+ 拍板: 纯算术 ROI detect (v5.3.9)
/// 老板 8/27 02:07+ 拍板: **不要 fallback**, 小窗口直接报错, 提示用户把窗口拉大
///
/// ## 策略 (老板 8/27 02:07+ 拍板):
///
/// **大窗口 (≥ 500x500)**: 纯算术
/// - left=311, top=30, right=W-2, bottom=H-5-138
/// - 适合: 联系人列可见的标准窗口
///
/// **小窗口 (< 500x500)**: 直接返回 None, 推送 STATUS 警告
/// - 老板原话: "不要fallback。改为提示用户把窗口拉大。"
/// - 失败冒泡到 watcher.rs, 整轮消息处理终止
/// - 用户在 dashboard 看到警告: "微信窗口太小 (xxx), 请拉到 ≥500x500"
///
/// **DPI**: 常量仍是 100% DPI 实测值, 但通过 `dpi_scale` 等比缩放 (v5.8.9)。
///   96 DPI 时 scale=1.0 → 结果与修复前**完全一致**; 125%/150% 时才放大。
///   缩放系数的唯一来源是 `capture::dpi_scale_for_window(hwnd)` (roi_cache 里注入)。
pub fn detect(gray: &image::GrayImage, _template_path: Option<&str>, dpi_scale: f64) -> Option<RoiInfo> {
    let (w, h) = (gray.width() as i32, gray.height() as i32);
    // 记录本次会话的缩放系数, 供 watcher 里直接读常量的地方 (标题带 Y/X 等) 使用
    set_current_dpi_scale(dpi_scale);
    // 最小尺寸同样按 DPI 缩放: 125% 机器上"联系人列可见"所需的物理像素本来就更多
    let min_w = scaled(MIN_WINDOW_WIDTH, dpi_scale);
    let min_h = scaled(MIN_WINDOW_HEIGHT, dpi_scale);

    // 大窗口: 垂直度量纯算术 (老板 8/27 01:57+ 拍板) + 左边界当帧动态扫描 (v5.9.41 老板 9/28 拍板)
    if w >= min_w && h >= min_h {
        // v5.9.41: 左边界逐列台阶扫描; 没探到 → 上一帧成功值 → 再不行 CHAT_LIST_WIDTH。
        //   降级链 fail-open 不挡回复链; method/confidence 落日志与 engine_status 供远程排障。
        let (left, method, confidence) = match detect_chat_list_boundary(gray, dpi_scale) {
            Some((bx, conf)) => {
                set_current_list_boundary(bx);
                (bx, "v41_dynamic", conf)
            }
            None => {
                // R2 观测项 (二轮审计 9/29): 降级在 release 下 info no-op, 客户机长期跑兜底值
                //   远程零证据 (engine_status 只有数值没有原因)。60s 节流 warn 留痕。
                let (left, method, how) = match current_list_boundary_opt() {
                    Some(prev) => (prev, "v41_fallback_last", "沿用上一帧值"),
                    None => (scaled(CHAT_LIST_WIDTH, dpi_scale), "v41_fallback_default", "默认宽度"),
                };
                static LAST_DEGRADE_WARN: std::sync::atomic::AtomicI64 =
                    std::sync::atomic::AtomicI64::new(0);
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                if now - LAST_DEGRADE_WARN.load(std::sync::atomic::Ordering::Relaxed) >= 60 {
                    LAST_DEGRADE_WARN.store(now, std::sync::atomic::Ordering::Relaxed);
                    crate::runtime_log::warn(&format!(
                        "[roi] ⚠ 边界扫描未命中 → 降级: {} — 长期出现 = 换肤/壁纸/遮挡在干扰扫描, OCR 左界可能混入联系人列",
                        how
                    ));
                }
                (left, method, 0.0)
            }
        };
        let top = scaled(NAV_BAR_HEIGHT, dpi_scale);
        let right = w - scaled(RIGHT_BORDER_WIDTH, dpi_scale);
        let input_box_bottom_y = h - scaled(BOTTOM_BORDER_HEIGHT, dpi_scale);
        let bottom = input_box_bottom_y - scaled(INPUT_BOX_HEIGHT, dpi_scale);

        crate::runtime_log::info(&format!(
            "[roi] ✅ ROI: window={}x{}, dpi_scale={:.3}, left={} (conf={:.2} {}), top={}, right={}, ibb={}, bottom={}",
            w, h, dpi_scale, left, confidence, method, top, right, input_box_bottom_y, bottom
        ));

        return Some(RoiInfo {
            rect: (left, top, right - left, bottom - top),
            top,
            bottom,
            left,
            right,
            input_box_bottom_y,
            contacts_radius: 0.0,
            window_w: w,
            window_h: h,
            confidence,
            method: method.to_string(),
            dpi_scale,
        });
    }

    // 小窗口: 不要 fallback (老板 8/27 02:07+ 拍板), 直接报错 + 信息流提示
    let msg = format!(
        "微信窗口太小 ({}x{}), 请把窗口拉大到 ≥{}x{} (侧边栏联系人列表要可见)",
        w, h, min_w, min_h
    );
    crate::runtime_log::err(&format!("[roi] ❌ {}", msg));
    // 老板 8/27 02:11+ + 02:13+ + 02:25+ 拍板:
    //   - 信息流提示 (STATUS.publish 推到 dashboard 显示, 不弹窗)
    //   - 用 BotStage::WindowTooSmall (kind=Error), 关联 5 秒节流, 不刷屏
    crate::status::STATUS.publish(crate::status::BotStage::WindowTooSmall, "", msg);

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_are_correct() {
        // 老板 8/27 22:33+ 三图实测值 (v5.6.x 现行); 8/15 旧值 311/30/2 已废弃
        assert_eq!(INPUT_BOX_HEIGHT, 138);
        assert_eq!(CHAT_LIST_WIDTH, 280);
        assert_eq!(NAV_BAR_HEIGHT, 32);
        assert_eq!(RIGHT_BORDER_WIDTH, 4);
        assert_eq!(BOTTOM_BORDER_HEIGHT, 5);
        // v5.9.41 (老板 9/27 拍板): 700x500 (半屏贴靠窗也可用; 原 800x600 过严见常量注释)
        assert_eq!(MIN_WINDOW_WIDTH, 700);
        assert_eq!(MIN_WINDOW_HEIGHT, 500);
        // v5.9.41: 动态边界扫描参数 (真帧 927x739 钉过: 台阶在 x=279 满格 1.0)
        assert_eq!(BOUNDARY_SEARCH_MIN, 180);
        assert_eq!(BOUNDARY_MIN_CONTENT, 380);
        assert_eq!(BOUNDARY_MIN_CONF, 0.5);
    }

    #[test]
    fn detects_hardcoded_roi() {
        // 老板机器 1236x916 窗口 (100% DPI → dpi_scale = 1.0)
        // 公式: top=NAV_BAR_HEIGHT(32), right=w-4, ibb=h-5, bottom=ibb-138
        // v5.9.41: 全黑合成图上台阶扫描探不到 (无底色差) → 回落 CHAT_LIST_WIDTH(280),
        //   与旧行为逐像素一致; method/confidence 如实标记降级来源
        set_current_list_boundary(0); // 显式清零, 不依赖测试执行顺序 (跑批是全局单例)
        let gray = image::GrayImage::new(1236, 916);
        let roi = detect(&gray, None, 1.0).expect("1236x916 >= 700x500");
        assert_eq!(roi.left, 280);
        assert_eq!(roi.top, 32);
        assert_eq!(roi.right, 1232); // 1236 - 4 (RIGHT_BORDER_WIDTH)
        assert_eq!(roi.input_box_bottom_y, 911); // 916 - 5
        assert_eq!(roi.bottom, 773); // 911 - 138
        assert_eq!(roi.method, "v41_fallback_default");
        assert_eq!(roi.confidence, 0.0);
        assert_eq!(roi.dpi_scale, 1.0);
    }

    // ===== v5.9.41: 动态左边界扫描 =====

    /// 造一帧合成微信窗口: 左侧 [0,bx) 列表灰底 238 + 深色"文字"条, 右侧聊天区底色 250
    /// (颜色常数 = 9/28 真帧 927x739 实测: 列表 224-244, 聊天区 250, 台阶满格)
    fn synthetic_wechat_frame(w: i32, h: i32, boundary_x: i32, dpi: f64) -> image::GrayImage {
        let mut img = image::GrayImage::new(w as u32, h as u32);
        let y_top = scaled(NAV_BAR_TEXT_BOTTOM, dpi) + scaled(20, dpi);
        let y_bot = h - scaled(INPUT_BOX_HEIGHT + BOTTOM_BORDER_HEIGHT, dpi) - scaled(20, dpi);
        for y in 0..h {
            for x in 0..w {
                let v: u8 = if x < boundary_x {
                    if y >= y_top && y < y_bot && (y / 40) % 2 == 0 {
                        60 // 会话行"文字"条
                    } else {
                        238 // 列表灰底 (真帧实测)
                    }
                } else {
                    250 // 聊天区底色 (真帧实测)
                };
                img.put_pixel(x as u32, y as u32, image::Luma([v]));
            }
        }
        img
    }

    #[test]
    fn boundary_scan_finds_real_frame_geometry_279() {
        // 9/28 真帧 (927x739) 的几何复刻: 边界 279, 台阶应满格命中 ±2px
        let img = synthetic_wechat_frame(927, 739, 279, 1.0);
        let (bx, conf) = detect_chat_list_boundary(&img, 1.0).expect("真帧几何必须探到");
        assert!((bx - 279).abs() <= 2, "边界应≈279, 实际 {}", bx);
        assert!(conf >= 0.9, "真帧台阶应满格, 实际 {}", conf);
    }

    #[test]
    fn boundary_scan_tracks_dragged_wider_and_narrower() {
        // 用户拖宽: 默认 280 → 320; 拖窄 → 240 (微信允许的拖动范围内都应跟随)
        let wide = synthetic_wechat_frame(1000, 700, 320, 1.0);
        let (bx, conf) = detect_chat_list_boundary(&wide, 1.0).expect("拖宽帧必须探到");
        assert!((bx - 320).abs() <= 2, "拖宽边界应≈320, 实际 {}", bx);
        assert!(conf >= 0.9);
        let narrow = synthetic_wechat_frame(1000, 700, 240, 1.0);
        let (bx, conf) = detect_chat_list_boundary(&narrow, 1.0).expect("拖窄帧必须探到");
        assert!((bx - 240).abs() <= 2, "拖窄边界应≈240, 实际 {}", bx);
        assert!(conf >= 0.9);
    }

    /// 造一帧合成企微窗口 (MERGE-20261130 阶段1b, 从企微仓 roi_detector.rs:505 搬入):
    /// 列表底 #F0F3F7 (243) | 1px 分隔线 #DFE1E2 (225) 在 bx-1 | 聊天区 #F5F7FA (247)
    fn synthetic_wecom_frame(w: i32, h: i32, boundary_x: i32) -> image::GrayImage {
        let mut img = image::GrayImage::new(w as u32, h as u32);
        for y in 0..h {
            for x in 0..w {
                let v: u8 = if x == boundary_x - 1 {
                    225 // 1px 竖分隔线 #DFE1E2
                } else if x < boundary_x {
                    243 // 会话列表底 #F0F3F7
                } else {
                    247 // 聊天区底 #F5F7FA
                };
                img.put_pixel(x as u32, y as u32, image::Luma([v]));
            }
        }
        img
    }

    #[test]
    fn boundary_scan_wecom_divider_hits_411() {
        // 企微真帧复刻 (1342x831): chat_bg=247, 分隔线在 x=410 (225), 聊天区自 411 起。
        // 台阶法在此帧必返回 None (列表底 243 vs 聊天区 247 差 4 级, 实测 best_step=0.389<0.5)
        // → 只能靠竖分隔线主路径。
        let img = synthetic_wecom_frame(1342, 831, 411);
        let (bx, conf) = detect_chat_list_boundary(&img, 1.0)
            .expect("企微帧必须靠竖分隔线探到");
        assert_eq!(bx, 411, "分隔线右邻列 = 聊天区左界");
        assert!(conf >= 0.9, "真帧分隔线满格 (实测 1.000), 实际 {}", conf);
    }

    #[test]
    fn boundary_scan_wecom_whole_dark_block_does_not_trigger_divider() {
        // 列表整块比聊天区暗 47 级 —— 不是 1-3px 窄线, 邻列约束必须否掉, 回落台阶法。
        // (防止暗色主题/深色皮肤下把整个列表当成"分隔线", 把左界误设到列表最左)
        let mut img = image::GrayImage::new(1000, 700);
        let bx_true = 320;
        for y in 0..700u32 {
            for x in 0..1000u32 {
                let v: u8 = if (x as i32) < bx_true { 200 } else { 247 };
                img.put_pixel(x, y, image::Luma([v]));
            }
        }
        let (bx, _conf) = detect_chat_list_boundary(&img, 1.0).expect("台阶法应接管");
        assert!((bx - bx_true).abs() <= 2, "整块暗区不得当分隔线, 实际 {}", bx);
    }

    #[test]
    fn boundary_scan_scales_search_range_with_dpi() {
        // 125% DPI: 物理 1250px 宽, 用户拖到物理 400 (=320@100%) — 搜索区间也按 DPI 缩放
        let img = synthetic_wechat_frame(1250, 875, 400, 1.25);
        let (bx, conf) = detect_chat_list_boundary(&img, 1.25).expect("125% 帧必须探到");
        assert!((bx - 400).abs() <= 3, "125% 边界应≈400, 实际 {}", bx);
        assert!(conf >= 0.9);
    }

    #[test]
    fn boundary_scan_dark_theme_no_false_boundary() {
        // 9/28 审计: 扫描判据是**绝对灰阶台阶** (列表灰底 238 到聊天区 250)。深色主题
        //   整体灰阶约 30/35 (35-30=5 级相对差)。
        let mut img = image::GrayImage::from_pixel(1000, 700, image::Luma([30]));
        for y in 0..700u32 {
            for x in 320..1000u32 {
                img.put_pixel(x, y, image::Luma([35]));
            }
        }
        // 扫描判据是**相对台阶** (非绝对灰阶): 深色的 5 级差同样构成边界, 探到 = 正确行为。
        //   这推翻审计初稿"合成夹具把浅色假设写死"的判断 -- 5.9.41 实现对深色主题本来就鲁棒。
        //   断言方向反过来钉: 若未来有人把判据改成绝对灰阶 (238/250 白名单式), 此测试变 None
        //   会报红提醒 = 深色客户机 ROI 退化事故的闸。
        let (bx, conf) = detect_chat_list_boundary(&img, 1.0).expect("深色相对台阶必须照探 (判据不依赖浅色)");
        assert!((bx - 320).abs() <= 2, "深色边界应≈320, 实际 {}", bx);
        assert!(conf > 0.0, "置信度非零: {}", conf);
    }

        #[test]
    fn boundary_scan_rejects_uniform_frame() {
        // 整帧同色 (启动瞬间/被遮挡): 无台阶 → None → 调用方走降级链
        let img = image::GrayImage::from_pixel(1000, 700, image::Luma([250]));
        assert!(detect_chat_list_boundary(&img, 1.0).is_none(), "无底色差必须返回 None");
    }

    #[test]
    fn fallback_chain_last_good_then_default() {
        // 降级链: 上帧成功值 (320) 优先于默认 280; 清零后回到默认 280
        let uniform = image::GrayImage::from_pixel(1000, 700, image::Luma([250]));
        set_current_list_boundary(320);
        let roi = detect(&uniform, None, 1.0).expect("uniform 1000x700 过最小闸");
        assert_eq!(roi.left, 320, "应回落上一帧成功值");
        assert_eq!(roi.method, "v41_fallback_last");
        set_current_list_boundary(0);
        let roi = detect(&uniform, None, 1.0).expect("uniform 1000x700 过最小闸");
        assert_eq!(roi.left, 280, "无历史值回落默认 280");
        assert_eq!(roi.method, "v41_fallback_default");
    }

    #[test]
    fn detect_wires_dynamic_boundary_into_roi_and_global() {
        // 拖宽到 320: detect() 应把扫描结果写进 RoiInfo.left + 进程级全局 (消费方读同一值)
        //   ⚠ 台阶窗口是 ±3 列, 扫描天然命中边界本身或边界前 1-2 列 (并列最大取最先),
        //   断言用 ±2 容差, 不能 assert_eq (9/28 首跑就因 319≠320 红过一次)
        let img = synthetic_wechat_frame(1000, 700, 320, 1.0);
        let roi = detect(&img, None, 1.0).expect("合成帧过最小闸");
        assert!((roi.left - 320).abs() <= 2, "left 应≈320, 实际 {}", roi.left);
        assert_eq!(roi.method, "v41_dynamic");
        assert!(roi.confidence >= 0.9);
        assert_eq!(chat_list_left_cur(), roi.left, "消费方入口应读到动态值");
        // 9/28 三处标题 X 锚的新口径: 动态边界 + 5 (旧 CHAT_TITLE_X_LEFT=285 = 280+5 的动态化)
        assert_eq!(chat_list_left_cur() + scaled(5, 1.0), roi.left + 5);
        set_current_list_boundary(0); // 收尾恢复, 防全局泄漏给后续测试
    }

    #[test]
    fn chat_list_left_cur_defaults_to_legacy_constant() {
        // 未探到过 → 与旧代码 scaled_cur(CHAT_LIST_WIDTH) 逐像素一致 (零回归保证)
        assert_eq!(chat_list_left_cur(), scaled_cur(CHAT_LIST_WIDTH));
        set_current_dpi_scale(1.25);
        assert_eq!(chat_list_left_cur(), 350, "125% 下 = 280*1.25");
        set_current_dpi_scale(1.0);
    }

    #[test]
    fn dpi_125_scales_the_100pct_constants_proportionally() {
        // v5.8.9 根治回归: 125% 缩放时, 100% DPI 实测常量必须等比放大 ——
        //   修复前它们恒定不变, 于是 ROI 每条边界都错位 (A36 "坐标越界" 的真根)。
        // 模拟 125% 下的物理像素窗口: 1236x916 的 1.25 倍
        set_current_list_boundary(0); // 黑图走默认降级, 显式清零不依赖执行顺序
        let gray = image::GrayImage::new(1545, 1145);
        let roi = detect(&gray, None, 1.25).expect("125% 下应能算出 ROI");
        assert_eq!(roi.left, 350, "280 * 1.25 = 350");
        assert_eq!(roi.top, 40, "32 * 1.25 = 40");
        assert_eq!(roi.right, 1545 - 5, "右边框 4 * 1.25 = 5");
        assert_eq!(roi.input_box_bottom_y, 1145 - 6, "下边框 5 * 1.25 = 6.25 → 6");
        assert_eq!(roi.bottom, roi.input_box_bottom_y - 173, "输入框 138 * 1.25 = 172.5 → 173");
        assert_eq!(roi.dpi_scale, 1.25);
    }

    #[test]
    fn scaled_is_identity_at_96dpi() {
        // 零回归保证: 96 DPI 下所有常量原值返回 (既有行为一个像素都不变)
        for v in [0, 1, 4, 5, 15, 32, 60, 70, 138, 190, 280, 285, 600, 800] {
            assert_eq!(scaled(v, 1.0), v, "96 DPI 下 {} 必须原样返回", v);
        }
        assert_eq!(scaled(280, 1.25), 350);
        assert_eq!(scaled(32, 1.5), 48);
        assert_eq!(scaled(4, 1.5), 6);
    }

    #[test]
    fn detects_hardcoded_roi_1064_width() {
        // ROI 右边界 = 窗宽 - RIGHT_BORDER_WIDTH(4)。
        // 注意: CHAT_TITLE_X_RIGHT_OFFSET(110) 只是标题 OCR 的 X 过滤, 不参与 ROI 计算
        let gray = image::GrayImage::new(1064, 916);
        let roi = detect(&gray, None, 1.0).expect("1064x916 >= 800x600");
        assert_eq!(roi.right, 1060); // 1064 - 4
    }

    #[test]
    fn rejects_window_too_small() {
        // v5.9.40: 700x500. 窗口太小应该 return None (不 fallback)
        // 测试临界值: 699/500 (差 1) 和 700/499 (差 1)
        for (w, h) in [(400, 400), (699, 500), (700, 499), (100, 100)] {
            let gray = image::GrayImage::new(w, h);
            assert!(
                detect(&gray, None, 1.0).is_none(),
                "expected None for {}x{} (老板 8/27 02:07+: 不要 fallback, 直接报错)",
                w,
                h
            );
        }
    }

    #[test]
    fn accepts_min_window_size() {
        // 700x500 边界应该 OK (>= MIN_WINDOW_WIDTH/HEIGHT)
        set_current_list_boundary(0); // 黑图走默认降级, 显式清零不依赖执行顺序
        let gray = image::GrayImage::new(700, 500);
        let roi = detect(&gray, None, 1.0).expect("700x500 >= MIN");
        assert_eq!(roi.left, 280);
        assert_eq!(roi.right, 696); // 700 - 4
        assert_eq!(roi.input_box_bottom_y, 495); // 500 - 5
        assert_eq!(roi.bottom, 357); // 495 - 138
    }

    #[test]
    fn accepts_half_snap_window_at_125_dpi() {
        // v5.9.40 回归 (客户实报 9/27): 1920x1080@125% 屏, 微信贴靠半屏 = 976x1028 物理.
        //   旧阈值 800x1.25=1000 把它拒了 (客户看到"全屏仍报窗口太小");
        //   新阈值 700x1.25=875 → 放行。
        set_current_list_boundary(0); // 黑图走默认降级, 显式清零不依赖执行顺序
        let gray = image::GrayImage::new(976, 1028);
        let roi = detect(&gray, None, 1.25).expect("976x1028@125% 必须放行 (客户实报形态)");
        assert_eq!(roi.left, 350); // 280 * 1.25
        assert_eq!(roi.right, 971); // 976 - 5 (4 * 1.25 = 5)
    }

    // ===== v5.8.13 收尾: 非 100% DPI 离线验证补全 (125%/150%/200% = 120/144/192 DPI) =====
    //   v5.8.9 只带了 1.25 一档的等比单测; 150%/200% 此前标注"未真机验过"。
    //   这里用合成物理像素窗口把三档钉死; 真机手测清单见 docs/DPI-真机手测清单-20260914.md。
    // ⚠ detect() 会写进程级"当前会话 DPI"全局 (生产=单 watcher 线程, 语义成立);
    //   测试套件必须串行运行 (run-tests.ps1 已固定 --test-threads=1), 否则并行的
    //   watcher 测试会被 1.5/2.0 全局污染 (9/14 夜实测 8 个测试因此翻红)。
    //   每个测试收尾恢复 1.0, 兜底保护后续新增测试。

    #[test]
    fn dpi_150_and_200_scale_constants_proportionally() {
        // 模拟 150%: 1236x916 的 1.5 倍物理像素
        set_current_list_boundary(0); // 黑图走默认降级, 显式清零不依赖执行顺序
        let gray = image::GrayImage::new(1854, 1374);
        let roi = detect(&gray, None, 1.5).expect("150% 下应能算出 ROI");
        assert_eq!(roi.left, 420, "280 * 1.5 = 420");
        assert_eq!(roi.top, 48, "32 * 1.5 = 48");
        assert_eq!(roi.right, 1854 - 6, "右边框 4 * 1.5 = 6");
        assert_eq!(roi.input_box_bottom_y, 1374 - 8, "下边框 5 * 1.5 = 7.5 → round 8");
        assert_eq!(roi.bottom, roi.input_box_bottom_y - 207, "输入框 138 * 1.5 = 207");
        assert_eq!(roi.dpi_scale, 1.5);

        // 模拟 200% (192 DPI): 2 倍物理像素
        let gray = image::GrayImage::new(2472, 1832);
        let roi = detect(&gray, None, 2.0).expect("200% 下应能算出 ROI");
        assert_eq!(roi.left, 560, "280 * 2 = 560");
        assert_eq!(roi.top, 64, "32 * 2 = 64");
        assert_eq!(roi.right, 2472 - 8, "4 * 2 = 8");
        assert_eq!(roi.input_box_bottom_y, 1832 - 10, "5 * 2 = 10");
        assert_eq!(roi.bottom, roi.input_box_bottom_y - 276, "138 * 2 = 276");
        assert_eq!(roi.dpi_scale, 2.0);
        set_current_dpi_scale(1.0); // 收尾恢复, 防全局 DPI 泄漏给后续测试
    }

    #[test]
    fn roi_edges_monotonic_and_in_bounds_across_dpi() {
        // 同一 100% 布局在 1.0/1.25/1.5/2.0 的物理像素窗口下:
        //   ROI 每条边随 DPI 单调不减, 且全部落在图像界内 (越界 = 下游切片越界 abort 的入口)
        let base = (1236i32, 916i32);
        let mut prev = (0i32, 0i32, 0i32, 0i32);
        for s in [1.0f64, 1.25, 1.5, 2.0] {
            let w = (base.0 as f64 * s).round() as u32;
            let h = (base.1 as f64 * s).round() as u32;
            let gray = image::GrayImage::new(w, h);
            let roi = detect(&gray, None, s).expect("窗口尺寸随 DPI 等比放大, 应始终过最小门槛");
            assert!(roi.left >= 0 && roi.top >= 0, "{}%: 左/上边界非负", s * 100.0);
            assert!(
                roi.right <= w as i32 && roi.bottom <= h as i32 && roi.input_box_bottom_y <= h as i32,
                "{}%: ROI 越界 right={} bottom={} ibb={} 图像 {}x{}",
                s * 100.0, roi.right, roi.bottom, roi.input_box_bottom_y, w, h
            );
            assert!(
                roi.left >= prev.0 && roi.top >= prev.1 && roi.right >= prev.2 && roi.bottom >= prev.3,
                "{}%: ROI 边界必须随 DPI 单调不减", s * 100.0
            );
            prev = (roi.left, roi.top, roi.right, roi.bottom);
        }
        set_current_dpi_scale(1.0); // 收尾恢复, 防全局 DPI 泄漏给后续测试
    }

    #[test]
    fn min_window_gate_scales_with_dpi_150() {
        // v5.9.40: 150% 下最小门槛 = 1050x750 (700*1.5 / 500*1.5)。
        //   1049 差 1px 必须拒绝 —— 不能沿用 100% 的 700 门槛 (否则小物理窗被误判够大)
        let gray = image::GrayImage::new(1049, 750);
        assert!(detect(&gray, None, 1.5).is_none(), "1049 宽 < 150% 门槛 1050, 应拒绝");
        let gray = image::GrayImage::new(1050, 750);
        assert!(detect(&gray, None, 1.5).is_some(), "1050x750 恰好达到 150% 门槛, 应通过");
        set_current_dpi_scale(1.0); // 收尾恢复, 防全局 DPI 泄漏给后续测试
    }
}