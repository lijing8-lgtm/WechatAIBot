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
// MERGE-20261130 阶段2d: 以下个微裸常量在生产路径已由 detect_for 改读 target.rs 访问器
//   (单一真相源), 这里保留是给单测锚点 (constants_are_correct / synthetic 帧构造) 与老板实测史。
#[allow(dead_code)] // 9/16 发布体检同款: 遗留未引用, 测试锚点保留
pub const INPUT_BOX_HEIGHT: i32 = 138;       // 老板 8/15 01:19+ 实测 + 8/27 22:35+ 拍板确认
/// v5.9.41 起降级为**兜底值**: 新版微信 (实测 4.1.15.13) 放开会话列表宽度拖动,
/// 8/27 拍板"列表宽 280 永远不变"的前提被打破 —— 左边界改为每帧逐列台阶扫描
/// (detect_chat_list_boundary), 探不到时才回落本常量 (与旧行为逐像素一致)。
#[allow(dead_code)] // 阶段2d: 生产走 target.chat_list_width_fallback (个微仍=280)
pub const CHAT_LIST_WIDTH: i32 = 280;        // 老板 8/27 22:33+ 三图实测 279-280
#[allow(dead_code)] // 阶段2d: 生产走 target.nav_bar_height (个微仍=32)
pub const NAV_BAR_HEIGHT: i32 = 32;          // 老板 8/27 22:33+ 三图实测 30-33
pub const RIGHT_BORDER_WIDTH: i32 = 4;       // 老板 8/27 22:33+ 三图实测 3-4 (两线共用, 生产仍读)
#[allow(dead_code)] // 阶段2d: 生产走 target.bottom_border_height (个微仍=5)
pub const BOTTOM_BORDER_HEIGHT: i32 = 5;     // 保持
/// nav bar 文字区下边界 (含 "李先生" 标题), 给 extract_chat_title 单独 OCR 用
/// 老板 8/27 22:33+ 三图实测: nav bar 文字区 y=32..70
#[allow(dead_code)] // 阶段2d: 生产走 target.nav_bar_text_bottom (个微仍=70)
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
pub const CHAT_TITLE_X_RIGHT_OFFSET: i32 = 240; // v5.40+ (老板 9/3 17:42+): 旧=2 → 110 避右侧 [×][□][─]; v5.41 (9/9 实测): → 190; 12-06 老板令 ("快速会议目" 复发, 客户机 DPI/窗口宽与 9/9 实测不同) → 240
                                                // ⚠ 12-06 起这只是**兜底值**: 生产链已改每帧实测 (detect_title_right_bound,
                                                //   与左边界 v5.9.41 同思路, 窗口大小/DPI 随变随测); 实测探不到才落到这个常数。
                                                // 9/9 截图量像素 (微信 1073x849): 免打扰铃铛 w-167 / 通话气泡图标 w-137 / 最小化 w-125 / 下拉箭头 w-115
                                                //   → OCR 读成「目」「、」拼在标题尾 (log 实锤 '张女士目、…'), 会话校验据此误判"会话切走"拦截发送

// ===== 2026-12-06 老板令: 标题右边界每帧实测 (窗口大小/DPI 随变随测) =====
// 背景: 客户窗口随时拖大拖小, 且 DPI 缩放/企微头部图标组与 9/9 个微实测不同 —— 固定
// 偏移必然漏 (12-06 实锤 '快速会议目')。方案: 每帧对标题带从右缘向左扫右侧图标簇,
// 簇左端 - 余量 = 右边界; 探不到 → 兜底 CHAT_TITLE_X_RIGHT_OFFSET 常数。
pub const TITLE_RIGHT_SCAN_MAX: i32 = 500;  // 从右缘最多向左扫 500 物理像素
const TITLE_RIGHT_MIN_CLUSTER: usize = 8;   // 图标簇最少字形列 (防单列噪点误判)
const TITLE_RIGHT_MAX_CLUSTER: i32 = 260;   // 图标簇最宽字形列 —— 超过 = 标题与图标熔连,
                                            //   接缝找不到, 边界会把标题整条切掉 → 宁可 None 落兜底。
                                            //   (个微实测簇 ~60px; 企微图标多放宽到 260 上限)
const TITLE_RIGHT_MAX_GAP: i32 = 26;        // 簇内列间隙容忍 (图标间小空隙)
const TITLE_RIGHT_MARGIN: i32 = 12;         // 簇左端再往左留的余量
const TITLE_RIGHT_GLYPH_FRAC: f32 = 0.08;   // 列内偏离底色像素占比 ≥ 此值算字形列
const TITLE_RIGHT_DARK_DELTA: i32 = 36;     // 与带内底色差 ≥ 此值算字形像素 (亮暗主题通吃)

/// 当帧实测标题右边界 (物理像素)。0 = 还没探到过。per-target 双槽 (同左边界)。
static CURRENT_TITLE_RIGHT: [std::sync::atomic::AtomicI32; 2] = [
    std::sync::atomic::AtomicI32::new(0),
    std::sync::atomic::AtomicI32::new(0),
];

/// 只在探测成功时写入 (失败保留上帧值 —— 图标位置不随聊天内容变, 上帧值仍对)。
pub fn set_title_right_cur_for(t: crate::target::Target, x: i32) {
    if x > 0 {
        CURRENT_TITLE_RIGHT[boundary_slot(t)].store(x, std::sync::atomic::Ordering::Release);
    }
}

/// 测试/失效清零用。
pub fn clear_title_right_for(t: crate::target::Target) {
    CURRENT_TITLE_RIGHT[boundary_slot(t)].store(0, std::sync::atomic::Ordering::Release);
}

/// 标题右边界消费口: 有实测值且不越界 (离右缘 ≥40px, 给标题文字留最小空间) → 用实测;
/// 否则兜底 `w - scaled_cur(CHAT_TITLE_X_RIGHT_OFFSET)`。窗口缩小后上帧实测值若越界
/// 会被这里自动否掉 (等下一帧重测), 不可能切进标题文字。
pub fn title_right_cur_for(t: crate::target::Target, w: i32) -> i32 {
    let x = CURRENT_TITLE_RIGHT[boundary_slot(t)].load(std::sync::atomic::Ordering::Acquire);
    if x > 0 && x <= w - scaled_cur(40) {
        x
    } else {
        w - scaled_cur(CHAT_TITLE_X_RIGHT_OFFSET)
    }
}

/// 标题右边界消费口 (当轮线, 轮内调用 round_target 已钉)。
pub fn chat_title_right_cur(w: i32) -> i32 {
    title_right_cur_for(crate::target::round_target(), w)
}

/// 每帧实测标题右边界 (与 detect_chat_list_boundary_for 同图同 DPI, 亚毫秒零 OCR):
/// 1. 行带 = 标题带 (y∈[CHAT_TITLE_Y_TOP+2, CHAT_TITLE_Y_BOTTOM-2), 已按 DPI 缩放)
/// 2. 带内底色 = 右四分之一众数 (亮暗主题自适应)
/// 3. 从右缘向左逐列扫"字形列" (|亮度-底色| ≥ DARK_DELTA 的占比 ≥ GLYPH_FRAC)
/// 4. 右起第一个簇 (列间隙 ≤ MAX_GAP): 簇宽 ≥ MIN_CLUSTER → 簇左端 - MARGIN
///    扫满 SCAN_MAX 仍没分出大间隙 (标题与图标连成一片) / 簇太小 → None
///    (宁可不探用兜底, 绝不把真标题字形当图标切掉)。
pub fn detect_title_right_bound(gray: &image::GrayImage, dpi_scale: f64) -> Option<i32> {
    let (w, h) = (gray.width() as i32, gray.height() as i32);
    let y_top = scaled(CHAT_TITLE_Y_TOP + 2, dpi_scale).max(0);
    let y_bot = scaled(CHAT_TITLE_Y_BOTTOM - 2, dpi_scale).min(h);
    if y_bot - y_top < 12 || w < 200 {
        return None;
    }
    let raw = gray.as_raw();
    let w_usz = w as usize;
    // 2) 带内底色 = **全带宽**中位灰度 (12-06 探针两连教训: 右 1/4 局部众数/中位数都会被
    //    伸进采样区的长标题或熔连暗区拉走; 真实标题带内容占比 ≤35%, 全带中位数必落真
    //    底色上, 亮暗主题通吃)
    let mut samples: Vec<u8> =
        Vec::with_capacity((((y_bot - y_top) / 2) as usize) * ((w / 2) as usize));
    for y in (y_top..y_bot).step_by(2) {
        let row = (y as usize) * w_usz;
        for x in 0..w {
            samples.push(raw[row + x as usize]);
        }
    }
    samples.sort_unstable();
    let bg = match samples.get(samples.len() / 2) {
        Some(&v) => v as i32,
        None => return None, // 带采样为空 (异常帧), 兜底
    };
    // 3) 右起逐列字形标记 (index 0 = x=w-3, 向左)
    let x_min = (w - scaled(TITLE_RIGHT_SCAN_MAX, dpi_scale)).max(0);
    let nrows = (((y_bot - y_top) / 2).max(1)) as f32;
    let mut cols: Vec<bool> = Vec::with_capacity(((w - 3 - x_min).max(0)) as usize);
    for x in (x_min..w - 2).rev() {
        let mut dark = 0u32;
        let col = x as usize;
        for y in (y_top..y_bot).step_by(2) {
            let v = raw[(y as usize) * w_usz + col] as i32;
            if (v - bg).abs() >= TITLE_RIGHT_DARK_DELTA {
                dark += 1;
            }
        }
        cols.push(dark as f32 / nrows >= TITLE_RIGHT_GLYPH_FRAC);
    }
    // 4) 右起第一个簇
    let n = cols.len();
    let mut i = 0;
    while i < n && !cols[i] {
        i += 1;
    }
    if i >= n {
        return None; // 扫描区无任何字形 → 无图标 (异常帧), 兜底
    }
    let right_end = i;
    let mut left_end = i;
    let mut gap = 0i32;
    let mut broke = false;
    i += 1;
    while i < n {
        if cols[i] {
            left_end = i;
            gap = 0;
        } else {
            gap += 1;
            if gap > TITLE_RIGHT_MAX_GAP {
                broke = true;
                break;
            }
        }
        i += 1;
    }
    if !broke {
        return None; // 到扫描头都没分出间隙 = 标题与图标连成一片, 探测不可信
    }
    // usize 回绕修复 (12-06, 与千牛线同步修同源): 扫描自右向左 (index 0 = 最右列),
    //   right_end=右端首字形列 (索引小), left_end=簇左端 (索引大), 簇宽 = left_end - right_end + 1;
    //   原式方向算反, 多列簇必 usize 回绕 — release 下 MIN/MAX 两道闸全哑 (回绕巨数 as i32 为负,
    //   两比较恒 false), debug 构建减法溢出直接 panic。
    let cluster_w = left_end - right_end + 1;
    if cluster_w < TITLE_RIGHT_MIN_CLUSTER {
        return None; // 簇太小 = 噪点, 不可信
    }
    // 12-06 探针 (title_right_none 连片画像): 亮色 UI 下标题+图标熔连时, 簇会吃进整段
    //   标题文字 → 若按"簇左端-12"当边界, 会把整条标题切掉 (chat_title 空 → 白名单不回)。
    //   首个字形可以在扫描区内部的任意位置开始, 但熔连巨簇必须拦住: 簇宽超上界 = 接缝
    //   找不到 = 探测不可信 → None, 消费口落兜底常数。
    if cluster_w as i32 > TITLE_RIGHT_MAX_CLUSTER {
        return None;
    }
    let cluster_left_x = (w - 3) - left_end as i32;
    let boundary = cluster_left_x - scaled(TITLE_RIGHT_MARGIN, dpi_scale);
    if boundary <= 0 {
        return None;
    }
    Some(boundary)
}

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
/// MERGE-20261130 阶段2d: **per-target 双槽** [Weixin, WeCom]。
///   单槽时双端并发会互相冲掉: 个微轮的 switch_to_unread 若读到上一轮企微残留的 411,
///   row1 兜底 x 直接点偏 (411-60 落在企微列表, 对个微窗是错误列)。PROCESS_LOCK 只保证
///   串行执行, 不保证"边界值归属正确" —— 归属靠 target 索引分槽。
///   消费方 (气泡左右判定/标题 X 锚/row1 点击) 全在轮内 (round_target 已钉), 读当轮槽即可。
static CURRENT_LIST_BOUNDARY: [std::sync::atomic::AtomicI32; 2] = [
    std::sync::atomic::AtomicI32::new(0),
    std::sync::atomic::AtomicI32::new(0),
];

fn boundary_slot(t: crate::target::Target) -> usize {
    match t {
        crate::target::Target::Weixin => 0,
        crate::target::Target::WeCom => 1,
    }
}

/// 只在扫描置信度达标时写入; 失败保留上一帧值 (列表宽度在窗口缩放间不变, 上帧值仍是对的)。
/// per-target 版 (阶段2d): 写归属线的那一槽。
pub fn set_current_list_boundary_for(t: crate::target::Target, x: i32) {
    CURRENT_LIST_BOUNDARY[boundary_slot(t)].store(x, std::sync::atomic::Ordering::Release);
}

/// 个微既有写入口 (测试锚点): 转发 Weixin 槽。生产链已统一走 _for (阶段2d 分槽)。
#[allow(dead_code)] // 9/16 发布体检同款: 测试锚点保留, 生产走 _for
pub fn set_current_list_boundary(x: i32) {
    set_current_list_boundary_for(crate::target::Target::Weixin, x);
}

/// 探到过的左边界; 没探到过 → None。per-target 版 (阶段2d)。
pub fn current_list_boundary_opt_for(t: crate::target::Target) -> Option<i32> {
    match CURRENT_LIST_BOUNDARY[boundary_slot(t)].load(std::sync::atomic::Ordering::Acquire) {
        0 => None,
        x => Some(x),
    }
}

/// 个微既有读入口 (engine_status/测试): 转发 Weixin 槽。
/// ⚠ engine_status 的 roi_boundary 字段目前只报个微线; 双端各自边界的全量上报留到 UI 阶段。
pub fn current_list_boundary_opt() -> Option<i32> {
    current_list_boundary_opt_for(crate::target::Target::Weixin)
}

/// 消费方统一入口: **当轮归属线**的动态边界; 没探到过 → 该线兜底列宽按 DPI 缩放。
/// 读 round_target() 的槽 —— 所有调用点都在 PROCESS_LOCK 轮内 (归属已钉), 与旧单槽行为
/// 对个微逐像素一致 (个微槽 = 旧全局槽); 企微轮则读自己的 411 系边界, 不再串到个微。
pub fn chat_list_left_cur() -> i32 {
    let t = crate::target::round_target();
    current_list_boundary_opt_for(t).unwrap_or_else(|| scaled_cur(t.chat_list_width_fallback()))
}

/// 当轮归属线的 nav bar 高度 (物理像素, 已 scaled_cur)。
/// 个微 32 / 企微 64 —— 气泡过滤 (collect_peer_blocks 的 nav_text_top) 必须按线取,
/// 否则企微轮用个微的 32 会把 y∈[32,64) 的企微标题栏当成聊天区 → 误判 peer。
pub fn nav_bar_height_cur() -> i32 {
    scaled_cur(crate::target::round_target().nav_bar_height())
}

/// 当轮归属线的 nav bar 文字区下边界 (物理像素, 已 scaled_cur)。个微 70 / 企微 60。
pub fn nav_bar_text_bottom_cur() -> i32 {
    scaled_cur(crate::target::round_target().nav_bar_text_bottom())
}

/// 逐列"底色占比"台阶扫描 → Some((边界 x 物理像素, 置信度 0..1))。
/// 个微既有入口 (测试锚点): 转发 Weixin 行带 (70/138/5), 行为逐像素不变。
/// 生产链已改调 detect_chat_list_boundary_for (roi_cache/detect_for 带 target)。
#[allow(dead_code)] // 9/16 发布体检同款: 测试锚点保留, 生产走 _for
pub fn detect_chat_list_boundary(gray: &image::GrayImage, dpi_scale: f64) -> Option<(i32, f64)> {
    detect_chat_list_boundary_for(gray, dpi_scale, crate::target::Target::Weixin)
}

/// 逐列"底色占比"台阶扫描 → Some((边界 x 物理像素, 置信度 0..1))。
/// 算法 (9/28 以真帧钉过, 常数即真帧实测值):
///   1. 行带 = 标题带之下、输入框之上 (避开窗口 chrome 与输入框杂区) —— **行带按 target 取**
///      (个微 nav_text_bottom=70/输入框=138/下边框=5; 企微 60/137/17, MERGE 阶段2d)
///   2. 聊天区底色 = 行带右半亮度的众数 (主题自适应: 亮色 250, 暗色主题同理)
///   3. 逐列统计 |亮度-底色| ≤ 4 的像素占比 (列表灰底/头像/文字全偏离底色)
///   4. 边界 = 相邻 ±3 列占比台阶最大处; 置信度 = 台阶值 (真帧 1.0)
pub fn detect_chat_list_boundary_for(
    gray: &image::GrayImage,
    dpi_scale: f64,
    target: crate::target::Target,
) -> Option<(i32, f64)> {
    let (w, h) = (gray.width() as i32, gray.height() as i32);
    let min_x = scaled(BOUNDARY_SEARCH_MIN, dpi_scale);
    let max_x = w - scaled(BOUNDARY_MIN_CONTENT, dpi_scale);
    if max_x - min_x < 40 {
        return None; // 窗口太窄, 搜索区间不存在 (调用方另有最小窗口闸)
    }
    let y_top = scaled(target.nav_bar_text_bottom(), dpi_scale) + scaled(20, dpi_scale);
    let y_bot = h
        - scaled(target.input_box_height() + target.bottom_border_height(), dpi_scale)
        - scaled(20, dpi_scale);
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
/// MERGE-20261130 阶段2d: 个微既有入口 = Weixin 包装 (单测零回归锚点)。
/// 生产链 (roi_cache 双实例) 已统一走 detect_for(gray, tpl, dpi, target)。
#[allow(dead_code)] // 9/16 发布体检同款: 测试锚点保留, 生产走 detect_for
pub fn detect(gray: &image::GrayImage, template_path: Option<&str>, dpi_scale: f64) -> Option<RoiInfo> {
    detect_for(gray, template_path, dpi_scale, crate::target::Target::Weixin)
}

/// per-target 主实现 (阶段2d): 垂直度量 / 行带 / 兜底列宽 / 边界槽 / 报错文案全按 target 取。
/// - 个微: nav 32 / 输入框 138 / 下边框 5 / 兜底列宽 280 / 文案「微信」
/// - 企微: nav 64 / 输入框 137 / 下边框 17 / 兜底列宽 411 / 文案「企业微信」
///   (RIGHT_BORDER_WIDTH=4 与 MIN_WINDOW=700x500 两线相同, 沿用常量)
pub fn detect_for(
    gray: &image::GrayImage,
    _template_path: Option<&str>,
    dpi_scale: f64,
    target: crate::target::Target,
) -> Option<RoiInfo> {
    let (w, h) = (gray.width() as i32, gray.height() as i32);
    // 记录本次会话的缩放系数, 供 watcher 里直接读常量的地方 (标题带 Y/X 等) 使用
    set_current_dpi_scale(dpi_scale);
    // 最小尺寸同样按 DPI 缩放: 125% 机器上"联系人列可见"所需的物理像素本来就更多
    let min_w = scaled(MIN_WINDOW_WIDTH, dpi_scale);
    let min_h = scaled(MIN_WINDOW_HEIGHT, dpi_scale);

    // 大窗口: 垂直度量纯算术 (老板 8/27 01:57+ 拍板) + 左边界当帧动态扫描 (v5.9.41 老板 9/28 拍板)
    if w >= min_w && h >= min_h {
        // v5.9.41: 左边界逐列台阶扫描; 没探到 → 上一帧成功值 → 再不行该线兜底列宽。
        //   降级链 fail-open 不挡回复链; method/confidence 落日志与 engine_status 供远程排障。
        //   边界读写走 target 分槽 (阶段2d): 个微槽 = 旧全局槽, 企微槽独立, 两窗交替不互冲。
        let (left, method, confidence) =
            match detect_chat_list_boundary_for(gray, dpi_scale, target) {
                Some((bx, conf)) => {
                    set_current_list_boundary_for(target, bx);
                    (bx, "v41_dynamic", conf)
                }
                None => {
                    // R2 观测项 (二轮审计 9/29): 降级在 release 下 info no-op, 客户机长期跑兜底值
                    //   远程零证据 (engine_status 只有数值没有原因)。60s 节流 warn 留痕。
                    let (left, method, how) = match current_list_boundary_opt_for(target) {
                        Some(prev) => (prev, "v41_fallback_last", "沿用上一帧值"),
                        None => (
                            scaled(target.chat_list_width_fallback(), dpi_scale),
                            "v41_fallback_default",
                            "默认宽度",
                        ),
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
        let top = scaled(target.nav_bar_height(), dpi_scale);
        let right = w - scaled(RIGHT_BORDER_WIDTH, dpi_scale);
        let input_box_bottom_y = h - scaled(target.bottom_border_height(), dpi_scale);
        let bottom = input_box_bottom_y - scaled(target.input_box_height(), dpi_scale);

        crate::runtime_log::info(&format!(
            "[roi] ✅ ROI({}): window={}x{}, dpi_scale={:.3}, left={} (conf={:.2} {}), top={}, right={}, ibb={}, bottom={}",
            target.key(), w, h, dpi_scale, left, confidence, method, top, right, input_box_bottom_y, bottom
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
    // 阶段2d: 主语按线换 (个微「微信」逐字保留, 企微「企业微信」) — C8 客户文案禁英文代号
    let app_word = match target {
        crate::target::Target::Weixin => "微信",
        crate::target::Target::WeCom => "企业微信",
    };
    let msg = format!(
        "{}窗口太小 ({}x{}), 请把窗口拉大到 ≥{}x{} (侧边栏联系人列表要可见)",
        app_word, w, h, min_w, min_h
    );
    crate::runtime_log::err(&format!("[roi] ❌ {}", msg));
    // 老板 8/27 02:11+ + 02:13+ + 02:25+ 拍板:
    //   - 信息流提示 (STATUS.publish 推到 dashboard 显示, 不弹窗)
    //   - 用 BotStage::WindowTooSmall (kind=Error), 关联 5 秒节流, 不刷屏
    crate::status::STATUS.publish_for(
        target,
        crate::status::BotStage::WindowTooSmall,
        "",
        msg,
    );

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12-06 老板令测试床: 造标题带灰图 —— **白底** (真实亮色 UI), 标题文字块 + 右侧图标簇。
    /// 列暗判定 = |v-bg|≥36 且列内占比≥0.08; 带高 (60-2)-(15+2)=41, 采样行 ~21,
    /// 图标列画 8 行暗 (占比 0.38) 稳过 GLYPH_FRAC。
    /// ⚠ 必须铺白 255 底 (探针教训: GrayImage::new 默认黑底 0)。
    /// title_cols 语义 = 标题**文字字形列** (周期 3 列: 2 暗 1 白, 贴合真实文字形态);
    /// 实心大块物理上不存在 ( rendering 也是笔画列), 连片场景按字形列造, 探针两连教训。
    fn title_band_gray(w: i32, title_cols: (i32, i32), icon_cols: &[(i32, i32)]) -> image::GrayImage {
        let mut img = image::GrayImage::new(w as u32, 100);
        for px in img.as_mut() { *px = 255; }
        for y in (CHAT_TITLE_Y_TOP + 2)..(CHAT_TITLE_Y_BOTTOM - 2) {
            // 标题: 周期 3 列 (2 暗 1 白) 的字形条纹
            for x in title_cols.0..title_cols.1 {
                if x % 3 != 2 {
                    img.put_pixel(x as u32, y as u32, image::Luma([60]));
                }
            }
            for (a, b) in icon_cols {
                for x in *a..*b {
                    img.put_pixel(x as u32, y as u32, image::Luma([60]));
                }
            }
        }
        img
    }

    /// 12-06 老板令 ("快速会议目"): 右侧图标簇必须被实测边界挡在标题外, 且窗口拖大拖小都跟手。
    #[test]
    fn title_right_tracks_icon_cluster_across_window_widths() {
        // 窄窗 900: 标题 200..420, 图标 800..858 (簇宽 58) → 边界 = 800-12 = 788
        let g = title_band_gray(900, (200, 420), &[(800, 858)]);
        let bx = detect_title_right_bound(&g, 1.0).expect("窄窗应探到图标簇");
        assert!((770..=800).contains(&bx), "边界应落在图标簇左端-余量附近, got {}", bx);
        assert!(bx > 420, "绝不能切进标题文字 (标题右端 420)");
        // 拖大 1300: 同布局右移 → 边界跟手 (1198 附近), 不再是固定 190/240 偏移
        let g2 = title_band_gray(1300, (200, 420), &[(1200, 1258)]);
        let bx2 = detect_title_right_bound(&g2, 1.0).expect("宽窗应探到图标簇");
        assert!((1180..=1210).contains(&bx2), "宽窗边界应跟到 1200 附近, got {}", bx2);
    }

    #[test]
    fn title_right_none_on_empty_band_or_chained_title() {
        // 全白带 (无图标) → None → 消费口落兜底常数
        let g = title_band_gray(900, (0, 0), &[]);
        assert!(detect_title_right_bound(&g, 1.0).is_none(), "无图标应返回 None");
        // 标题与图标连成一片 (无 ≥26px 间隙) → 探测不可信 → None (绝不误切标题)
        let g2 = title_band_gray(900, (200, 858), &[]);
        let r = detect_title_right_bound(&g2, 1.0);
        if let Some(bx) = r {
            panic!("连片应返回 None, got boundary={bx}");
        }
    }

    /// usize 回绕修复 (12-06) 回归钉: 修复前簇宽方向算反 → 多列簇 usize 回绕巨数,
    ///   release 下 MIN/MAX 两道闸全哑 (巨数 <8 恒 false / 巨数 as i32 为负 >260 恒 false),
    ///   debug 构建减法溢出直接 panic。修复后两道闸真正生效。
    #[test]
    fn title_right_rejects_noise_and_melted_clusters() {
        // 噪点: 图标簇仅 5 列 (<MIN_CLUSTER=8) → None (修复前回绕漏过 → 误探 788)
        let g = title_band_gray(900, (200, 420), &[(800, 805)]);
        assert!(detect_title_right_bound(&g, 1.0).is_none(), "噪点簇应返回 None");
        // 熔连带缝: 字形条纹 530..858 连到扫描右缘 (簇内间隙全 ≤26), 500..530 有 30px 缝
        //   → broke=true 但簇宽 ~326 (>MAX_CLUSTER=260) → None (修复前回绕漏过 → 误切 519)
        let mut img = title_band_gray(900, (530, 858), &[]);
        for y in (CHAT_TITLE_Y_TOP + 2)..(CHAT_TITLE_Y_BOTTOM - 2) {
            for x in 200..500 {
                if x % 3 != 2 {
                    img.put_pixel(x as u32, y as u32, image::Luma([60]));
                }
            }
        }
        assert!(detect_title_right_bound(&img, 1.0).is_none(), "熔连宽簇应返回 None");
    }

    #[test]
    fn title_right_consumer_falls_back_when_unset_or_stale() {
        set_current_dpi_scale(1.0);
        clear_title_right_for(crate::target::Target::Weixin);
        // 未探测 → 兜底 w - 240
        assert_eq!(title_right_cur_for(crate::target::Target::Weixin, 1000), 1000 - CHAT_TITLE_X_RIGHT_OFFSET);
        // 探测值存在且不越界 → 用实测
        set_title_right_cur_for(crate::target::Target::Weixin, 788);
        assert_eq!(title_right_cur_for(crate::target::Target::Weixin, 1000), 788);
        // 窗口缩到 900: 上帧 870 距右缘仅 30px (<40) = 越界 → 必须落兜底, 不可切进标题
        set_title_right_cur_for(crate::target::Target::Weixin, 870);
        assert_eq!(
            title_right_cur_for(crate::target::Target::Weixin, 900),
            900 - CHAT_TITLE_X_RIGHT_OFFSET,
            "实测值距右缘 <40px = 越界, 必须落兜底"
        );
        clear_title_right_for(crate::target::Target::Weixin);
    }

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

    // ===== MERGE-20261130 阶段2d: detect_for per-target 几何 =====

    #[test]
    fn detect_for_wecom_uses_wecom_geometry() {
        // 企微 5.x 标定 (B 仓 roi_detector.rs:45-52): nav=64, 输入框=137, 下边框=17,
        //   兜底列宽=411。黑合成图无底色差 → 边界扫描 None → 全走兜底, 逐值可断言。
        set_current_list_boundary_for(crate::target::Target::WeCom, 0);
        let gray = image::GrayImage::new(1342, 831);
        let roi = detect_for(&gray, None, 1.0, crate::target::Target::WeCom)
            .expect("1342x831 >= 700x500");
        assert_eq!(roi.left, 411, "企微兜底列宽 411 (非个微 280)");
        assert_eq!(roi.top, 64, "企微 nav=64 (非个微 32)");
        assert_eq!(roi.right, 1338, "1342 - 4 (RIGHT_BORDER_WIDTH 两线相同)");
        assert_eq!(roi.input_box_bottom_y, 814, "831 - 17 (企微下边框 17)");
        assert_eq!(roi.bottom, 677, "814 - 137 (企微输入框 137)");
        assert_eq!(roi.method, "v41_fallback_default");
        // 个微槽不受影响 (双槽独立性)
        assert_eq!(current_list_boundary_opt_for(crate::target::Target::Weixin), None);
    }

    #[test]
    fn detect_for_wecom_boundary_scan_finds_divider_with_wecom_band() {
        // 企微合成帧 (分隔线 411) 经 detect_for(WeCom): 行带上沿=60 (企微 nav_text_bottom),
        //   竖分隔线主路径命中 → RoiInfo.left=411 且写入 **企微槽** (个微槽保持空)。
        set_current_list_boundary_for(crate::target::Target::Weixin, 0);
        set_current_list_boundary_for(crate::target::Target::WeCom, 0);
        let img = synthetic_wecom_frame(1342, 831, 411);
        let roi = detect_for(&img, None, 1.0, crate::target::Target::WeCom).expect("过最小闸");
        assert_eq!(roi.left, 411);
        assert_eq!(roi.method, "v41_dynamic");
        assert!(roi.confidence >= 0.9);
        assert_eq!(current_list_boundary_opt_for(crate::target::Target::WeCom), Some(411));
        assert_eq!(current_list_boundary_opt_for(crate::target::Target::Weixin), None);
        set_current_list_boundary_for(crate::target::Target::WeCom, 0);
    }

    #[test]
    fn detect_wrapper_still_uses_weixin_geometry() {
        // 零回归锚: detect() = detect_for(Weixin) 逐像素一致 (黑图全兜底链)
        set_current_list_boundary(0);
        let gray = image::GrayImage::new(1236, 916);
        let a = detect(&gray, None, 1.0).expect("个微兜底");
        let b = detect_for(&gray, None, 1.0, crate::target::Target::Weixin).expect("显式个微");
        assert_eq!((a.left, a.top, a.right, a.input_box_bottom_y, a.bottom),
                   (b.left, b.top, b.right, b.input_box_bottom_y, b.bottom));
        set_current_list_boundary(0);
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