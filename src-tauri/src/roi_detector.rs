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
                                                //   → OCR 读成「目」「、」拼在标题尾 (log 实锤 '李女士目、…'), 会话校验据此误判"会话切走"拦截发送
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

    // 大窗口: 纯算术 (老板 8/27 01:57+ 拍板)
    if w >= min_w && h >= min_h {
        let left = scaled(CHAT_LIST_WIDTH, dpi_scale);
        let top = scaled(NAV_BAR_HEIGHT, dpi_scale);
        let right = w - scaled(RIGHT_BORDER_WIDTH, dpi_scale);
        let input_box_bottom_y = h - scaled(BOTTOM_BORDER_HEIGHT, dpi_scale);
        let bottom = input_box_bottom_y - scaled(INPUT_BOX_HEIGHT, dpi_scale);

        crate::runtime_log::info(&format!(
            "[roi] ✅ 纯算术 ROI (大窗口): window={}x{}, dpi_scale={:.3}, left={}, top={}, right={}, ibb={}, bottom={}",
            w, h, dpi_scale, left, top, right, input_box_bottom_y, bottom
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
            confidence: 1.0,
            method: "v11_hardcoded".to_string(),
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
        // v5.9.40 (老板 9/27 拍板): 700x500 (半屏贴靠窗也可用; 原 800x600 过严见常量注释)
        assert_eq!(MIN_WINDOW_WIDTH, 700);
        assert_eq!(MIN_WINDOW_HEIGHT, 500);
    }

    #[test]
    fn detects_hardcoded_roi() {
        // 老板机器 1236x916 窗口 (100% DPI → dpi_scale = 1.0)
        // 公式: left=CHAT_LIST_WIDTH(280), top=NAV_BAR_HEIGHT(32), right=w-4,
        //       ibb=h-5, bottom=ibb-138
        let gray = image::GrayImage::new(1236, 916);
        let roi = detect(&gray, None, 1.0).expect("1236x916 >= 800x600");
        assert_eq!(roi.left, 280);
        assert_eq!(roi.top, 32);
        assert_eq!(roi.right, 1232); // 1236 - 4 (RIGHT_BORDER_WIDTH)
        assert_eq!(roi.input_box_bottom_y, 911); // 916 - 5
        assert_eq!(roi.bottom, 773); // 911 - 138
        assert_eq!(roi.method, "v11_hardcoded");
        assert_eq!(roi.confidence, 1.0);
        assert_eq!(roi.dpi_scale, 1.0);
    }

    #[test]
    fn dpi_125_scales_the_100pct_constants_proportionally() {
        // v5.8.9 根治回归: 125% 缩放时, 100% DPI 实测常量必须等比放大 ——
        //   修复前它们恒定不变, 于是 ROI 每条边界都错位 (A36 "坐标越界" 的真根)。
        // 模拟 125% 下的物理像素窗口: 1236x916 的 1.25 倍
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