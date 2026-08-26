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

/// 微信 4.x 固定值 (100% DPI, 老板 8/15 实测)
pub const INPUT_BOX_HEIGHT: i32 = 138;       // 老板 8/15 01:19+ 实测恒定
pub const CHAT_LIST_WIDTH: i32 = 311;        // 老板 8/15 01:46+ 实测 308-311
pub const NAV_BAR_HEIGHT: i32 = 30;          // 老板 8/15 01:46+ 实测 30-40
pub const RIGHT_BORDER_WIDTH: i32 = 2;       // 硬编码 (跟 .NET v11 一致)
pub const BOTTOM_BORDER_HEIGHT: i32 = 5;     // 老板 8/15 01:46+ 实测 窗口底-5

/// ROI 检测最小窗口尺寸 (老板 8/27 02:11+ 拍板 P2: 800x600)
/// 微信窗口小于这个尺寸 → 直接报错, 提示用户把窗口拉大到 ≥800x600
/// 设计依据:
///   - 左侧 chat list 区宽度 311 (固定)
///   - 右侧 chat content 区宽度至少 ~480 (够显示聊天内容)
///   - 右边距 8 + 左边距 0 = 8 → 最小宽度 311 + 480 + 8 = 799 ≈ 800
///   - 顶部 nav bar 30 + 输入框 138 + chat content ≥ 420 + 底部边框 5 ≈ 593 ≈ 600
pub const MIN_WINDOW_WIDTH: i32 = 800;
pub const MIN_WINDOW_HEIGHT: i32 = 600;

/// 兼容性保留 (老代码引用, 现在没用, 但删了会破坏其他模块编译)
pub const CONTACTS_TEMPLATE_PATH: &str = "data/templates/wechat_contacts_icon.png";

/// ROI 检测结果
#[derive(Clone, Debug)]
pub struct RoiInfo {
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
/// **DPI 100%** (硬编码值是 100% DPI 实测, 其他 DPI 需重新校准)
pub fn detect(gray: &image::GrayImage, _template_path: Option<&str>) -> Option<RoiInfo> {
    let (w, h) = (gray.width() as i32, gray.height() as i32);

    // 大窗口: 纯算术 (老板 8/27 01:57+ 拍板)
    if w >= MIN_WINDOW_WIDTH && h >= MIN_WINDOW_HEIGHT {
        let left = CHAT_LIST_WIDTH;
        let top = NAV_BAR_HEIGHT;
        let right = w - RIGHT_BORDER_WIDTH;
        let input_box_bottom_y = h - BOTTOM_BORDER_HEIGHT;
        let bottom = input_box_bottom_y - INPUT_BOX_HEIGHT;

        crate::runtime_log::info(&format!(
            "[roi] ✅ 纯算术 ROI (大窗口): window={}x{}, left={}, top={}, right={}, ibb={}, bottom={}",
            w, h, left, top, right, input_box_bottom_y, bottom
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
        });
    }

    // 小窗口: 不要 fallback (老板 8/27 02:07+ 拍板), 直接报错 + 信息流提示
    let msg = format!(
        "微信窗口太小 ({}x{}), 请把窗口拉大到 ≥{}x{} (侧边栏联系人不消失, ROI 才准)",
        w, h, MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT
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
        // 老板 8/15 01:19+ + 01:46+ 实测值不能动
        assert_eq!(INPUT_BOX_HEIGHT, 138);
        assert_eq!(CHAT_LIST_WIDTH, 311);
        assert_eq!(NAV_BAR_HEIGHT, 30);
        assert_eq!(RIGHT_BORDER_WIDTH, 2);
        assert_eq!(BOTTOM_BORDER_HEIGHT, 5);
        // 老板 8/27 02:11+ 拍板 P2: 800x600 (保证联系人列可见 + chat content 够用)
        assert_eq!(MIN_WINDOW_WIDTH, 800);
        assert_eq!(MIN_WINDOW_HEIGHT, 600);
    }

    #[test]
    fn detects_hardcoded_roi() {
        // 老板机器 1236x916 窗口
        let gray = image::GrayImage::new(1236, 916);
        let roi = detect(&gray, None).expect("1236x916 >= 800x600");
        assert_eq!(roi.left, 311);
        assert_eq!(roi.top, 30);
        assert_eq!(roi.right, 1234);  // 1236 - 2
        assert_eq!(roi.input_box_bottom_y, 911);  // 916 - 5
        assert_eq!(roi.bottom, 773);  // 911 - 138
        assert_eq!(roi.method, "v11_hardcoded");
        assert_eq!(roi.confidence, 1.0);
    }

    #[test]
    fn rejects_window_too_small() {
        // 老板 8/27 02:11+ P2: 800x600. 窗口太小应该 return None (不 fallback)
        // 测试临界值: 799/600 (差 1) 和 800/599 (差 1)
        for (w, h) in [(400, 400), (799, 600), (800, 599), (100, 100)] {
            let gray = image::GrayImage::new(w, h);
            assert!(
                detect(&gray, None).is_none(),
                "expected None for {}x{} (老板 8/27 02:07+: 不要 fallback, 直接报错)",
                w,
                h
            );
        }
    }

    #[test]
    fn accepts_min_window_size() {
        // 800x600 边界应该 OK (>= MIN_WINDOW_WIDTH/HEIGHT)
        let gray = image::GrayImage::new(800, 600);
        let roi = detect(&gray, None).expect("800x600 >= MIN");
        assert_eq!(roi.left, 311);
        assert_eq!(roi.right, 798);  // 800 - 2
        assert_eq!(roi.input_box_bottom_y, 595);  // 600 - 5
        assert_eq!(roi.bottom, 457);  // 595 - 138
    }
}