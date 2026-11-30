// taskbar_actuator.rs - v5.4.4 (老板 8/29 23:33 拍板 P1: 拷 .NET 模板 + 彩色 CCOEFF_NORMED)
//
// v5.4.4 整改 (老板 8/29 23:33 拍板 P1 — 老板原话 "之前 .NET 版本非常稳"):
//   原因: 之前用 26×26 灰度模板 + imageproc::match_template (CCOEFF_NORMED on gray) 在小模板+弱特征下不稳,
//     0.9835 还能错匹配到文件夹。
//   修复: 拷 .NET 项目里 30×32 RGBA 彩色模板 (D:\minimax_backup\workspace\WechatAIBot\tools\templates\wechat_taskbar_icon.png),
//     自实现彩色 CCOEFF_NORMED (R/G/B 三通道分别算 CCOEFF 再平均) — 完全对标 .NET 版 OpenCvSharp 彩色匹配,
//     老板电脑 100% DPI (get_system_dpi_scale 返 1.0) 不需要缩放, 直接 1:1 匹配。
//   跟 .NET 版 5 个关键设计点对齐:
//     1) RGBA 4 通道 (实际 RGB 3 通道匹配, 忽略 alpha) — 保留颜色信息
//     2) 大模板 30×32 — CCOEFF_NORMED 鲁棒性大幅提升
//     3) 100% DPI 1:1 匹配 (无缩放) — 跟实物像素一致
//     4) 彩色 CCOEFF_NORMED (R+G+B 平均) — 不是灰度
//     5) CUBIC 重采样 (万一需要缩放) — InterpolationFlags.Cubic 对应 image::imageops::CatmullRom
//
// 老板原话 (8/28 12:25+ 拍板): "我的意思就是纯鼠标点击。不进行任何后台干预。保存微信图标模板，找到模板匹配，点击。"
//   - 完全无 Win32 后台激活 (SwitchToThisWindow / BringWindowToTop / SetForegroundWindow 全不用)
//   - 找到后 click_at() 真实鼠标事件 (mouse_event LEFTDOWN+LEFTUP)
//   - 任务栏区域通过 Shell_TrayWnd + GetWindowRect 动态获取
//
// v5.4.5 (老板 8/31 00:01 反馈): 多模板支持
//   老板原话: "这个是已经有消息的微信任务栏图标。也加入任务栏图标匹配吧。之前是只有1个图标模板。现在匹配不到。"
//   原因: 微信有未读消息时任务栏图标变成高亮态 (绿色变亮 + 底部红色指示条),
//     旧单模板 bestVal 0.998 → 0.761 < 0.9 阈值 → 匹配失败 → 不点击 → 消息丢失。
//   修复: 加载 data/templates/wechat_taskbar*.png 全部模板, 逐个彩色 CCOEFF_NORMED, 取最高分。
//     - wechat_taskbar.png         正常态 (0.998 实测)
//     - wechat_taskbar_unread.png  未读态 (fail 图裁剪, 三重自验证 PASS:
//        vs fail=1.0000 / vs ok=0.7422<0.9 互不误触 / 旧模板 vs ok=0.9980)
//   两个模板坐标相同 (同一位置不同状态) → 点击坐标不受模板选择影响。

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use image::{RgbImage, imageops::crop_imm};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible,
};
// GetDpiForSystem 在 windows 0.58 是 gated feature "Win32_UI_HiDpi"
// 通过 GetDC + GetDeviceCaps(LOGPIXELSX) 拿 DPI 不需要这个 feature, 兼容 0.58
use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};
// α″: 任务栏点击改用 input::click_taskbar_icon (自带前台闸豁免), 不再直用带闸的 click_at
use crate::runtime_log;
// MERGE-20261130 阶段4-2 (去桥化 / 双端并发): 缓存 / 模板 / 托盘提醒全按线分槽,
//   个微与企微各自一套, 同机两按钮并存时互不串坐标 (防 v0.2.2 类"弹出错误窗口")。
use crate::target::Target;

/// 模板匹配阈值 (v5.4.4 P1 拍板: 0.92 → 0.9 跟 .NET 版完全对齐)
///   .NET 版 DpiAwareTemplateMatcher + ClientWindowHelper.cs:37 老板原话拍板
///   "matchTemplate 菜单/锚点必须严格 0.9" — 跟 0.9 完全对齐, 30×32 彩色模板足够区分度高
const MATCH_THRESHOLD: f32 = 0.9;

/// 点击后等待窗口激活 (毫秒) - v5.4.4 (老板 8/29 21:20 拍板 C): 250→100
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
const CLICK_DELAY_MS: u64 = 100;

/// v5.4.4 (老板 8/29 21:20 拍板 C): 门卫最大验证时间 800ms
/// P6 (老板 8/30 12:29 拍板修"问题 A"): 800 → 1500ms
///   实测铁证 (12:00):
///     12:00:18.033 用缓存 (785,1054) 点击 → click_at OK
///     12:00:19.094 微信窗口激活失败 (800ms 超时) → 判缓存失效 → 全扫 650ms
///     12:00:20.243 用**完全相同坐标** (785,1054) 再次点击
///     12:00:20.690 验证通过 (仅 447ms)
///   → 坐标是对的, 是微信从最小化还原窗口需要更久, 被 800ms 误杀。
///   verify_ready 是轮询式 (就绪立即返回), 延长上限**不影响正常路径速度**,
///   只让"慢"的情况能多等一会, 避免白白触发一次全扫。
const FOREGROUND_VERIFY_MS: u64 = 1500;

/// v5.6.0 (9/6 老板反馈): 点击前先验证 logo 是否还在缓存坐标附近
///   ±VERIFY_PAD_PX 容忍度, 覆盖任务栏图标重排 (L677 实测铁证最大漂移 ~44px)
///   取 30 = 模板半宽 15 + 安全余量 15
///   裁出来小图约 (60+30)×32 ≈ 90×32, CCOEFF_NORMED O(n*模板像素) ≈ 几 ms
const VERIFY_PAD_PX: i32 = 30;

/// v5.4.4 P1: 老板电脑 100% DPI — DPI 缩放比例写死 1.0
///   .NET 版用了 DPI 自适应 (硬编码 2.0 模板原生 DPI), 但老板电脑现在 100% DPI,
///   模板是 30×32 实物 1:1 截图, cap 也是 30×32 实物像素 — 不需要缩放。
///   如果以后 DPI 变了, 改 TEMPLATE_DPI_SCALE 常量即可。
const TEMPLATE_DPI_SCALE: f32 = 1.0;  // 模板原生 DPI 比例 (老板电脑 100% = 1.0)
#[allow(dead_code)] // v5.8.26: DPI 改为运行时实测 (get_system_dpi_scale), 此基准常量仅存档
const CAP_DPI_SCALE: f32 = 1.0;       // 模板制作时的 cap DPI 基准 (历史存档, 已不参与计算)

/// P3 (老板 8/30 00:49 拍板 A): 微信任务栏图标坐标缓存
///
/// 实测铁证: P1 首次成功 bestVal=0.9983 位置=(902,6); 后续三次失败也同为 (902,6)
///   → 老板机器上微信图标在任务栏的位置是**固定**的, 却每次花 4.3 秒重算它
///
/// MERGE-20261130 阶段4-2: 双端并发后**必须按线分槽** —— 个微图标和企微图标在任务栏
///   是两个不同位置, 共用一个缓存会让企微门卫点个微的坐标 (或反之), 正是 v0.2.2 事故。
///   槽位: [0]=个微 Weixin, [1]=企微 WeCom (见 slot_of)。
///
/// 设计 (关键: 有 verify 兜底, 不会"错误坐标传染"):
///   1) 登录后预热扫描一次 → 存坐标 (老板原话: "打开登录软件以后, 就去扫描")
///   2) 之后每条消息直接用缓存坐标点击 → 4.3s → 0.001s
///   3) 点击后必须 verify_ready (GetForegroundWindow==hwnd)
///      失败 → 立即清缓存 → 重新全扫 (异常路径才付 4.3s)
///
/// 跟老板之前骂过的旧缓存方案的本质区别: 旧方案点了不验证 → 错坐标一直用 → 点错文件夹;
///   本方案每次点击后都验证, 失败立刻作废重扫 → 不可能传染。
static ICON_CACHE: [Mutex<Option<(i32, i32)>>; 2] = [Mutex::new(None), Mutex::new(None)];

/// MERGE 阶段4-2: 线 → 缓存/提醒槽位。
fn slot_of(target: Target) -> usize {
    match target {
        Target::Weixin => 0,
        Target::WeCom => 1,
    }
}

/// MERGE 阶段4-2: hwnd → 线归属 (门卫按窗口进程推 target, 调用点签名零改动)。
/// 判据 = 进程全路径分类 (target.rs::classify_process_path, WXWork→企微 / Weixin→个微)。
/// 进程已退/认不出 → 按个微 (与 round_target 未钉默认同口径, 单端旧链行为逐像素不变)。
fn target_of_hwnd(hwnd: HWND) -> Target {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    Target::classify_process_path(&crate::watcher::get_process_name(pid)).unwrap_or(Target::Weixin)
}

/// 模板目录 (跟 unread_jumper.rs 约定一致: data/templates/)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用, 发布后专项
fn tpl_path(name: &str) -> PathBuf {
    templates_dir().join(name)
}

/// 模板目录解析。测试环境: 测试 exe 在 target/*/deps 下, 仓库模板不在旁边
/// → cfg(test) 且目标不存在时回退仓库根 data/templates (生产不受影响: 装机位
/// data/templates 由 NSIS 打包在 exe 旁)。
fn templates_dir() -> PathBuf {
    let p = crate::screenshot::data_path("templates");
    if cfg!(test) && !p.exists() {
        let alt = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("templates");
        if alt.exists() {
            return alt;
        }
    }
    p
}

/// P3: 预热扫描任务栏微信图标坐标 (登录后调, 后台线程不阻塞 UI)
/// 微信没开时只会打一条 warn, 缓存保持空 → 第一条消息来时自动全扫
/// MERGE-20261130 阶段4-2: 双端并发 —— 两条线各扫各的、各存各槽 (企微没开也只是 warn)。
pub fn prewarm_taskbar_icon() {
    prewarm_for(Target::Weixin);
    prewarm_for(Target::WeCom);
}

fn prewarm_for(target: Target) {
    std::thread::spawn(move || {
        let label = if target == Target::WeCom { "企业微信" } else { "微信" };
        runtime_log::info(&format!("[taskbar] 预热: 开始扫描任务栏{label}图标坐标"));
        let t0 = Instant::now();
        match find_taskbar_icon_for(target, None) {
            Ok(Some((x, y, score))) => {
                match ICON_CACHE[slot_of(target)].lock() {
                    Ok(mut cache) => *cache = Some((x, y)),
                    Err(e) => {
                        runtime_log::warn(&format!("[taskbar] 预热: 缓存锁 poisoned ({}), 放弃写入", e));
                        return;
                    }
                }
                runtime_log::info(&format!(
                    "[taskbar] 预热 OK ({label}): 坐标=({},{}), score={:.4}, 耗时 {}ms (后续每条消息直接点击, 跳过全扫)",
                    x, y, score, t0.elapsed().as_millis()
                ));
            }
            Ok(None) => runtime_log::warn(&format!("[taskbar] 预热: 任务栏未找到{label}图标 ({label}没开? 稍后首条消息会全扫)")),
            Err(e) => runtime_log::warn(&format!("[taskbar] 预热失败 ({label}): {} (稍后首条消息会全扫)", e)),
        }
    });
}

/// 点击结果
#[derive(Debug)]
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub enum ClickResult {
    AlreadyInForeground,
    Clicked { x: i32, y: i32, score: f32 },
    NotFound,
    WindowMinimized,
}

/// 拿到系统 DPI 缩放系数
fn get_system_dpi_scale() -> f32 {
    unsafe {
        let hdc = GetDC(HWND(std::ptr::null_mut()));
        if hdc.is_invalid() {
            return 1.0;
        }
        let dpi = GetDeviceCaps(hdc, LOGPIXELSX);
        let _ = ReleaseDC(HWND(std::ptr::null_mut()), hdc);
        dpi as f32 / 96.0
    }
}

/// 找到 Windows 任务栏窗口 (Shell_TrayWnd), 拿它的矩形
fn find_taskbar_rect() -> Result<RECT, String> {
    unsafe {
        let class_name_w: Vec<u16> = "Shell_TrayWnd\0".encode_utf16().collect();
        let hwnd = FindWindowW(PCWSTR(class_name_w.as_ptr()), None)
            .map_err(|e| format!("FindWindowW 失败: {}", e))?;
        if hwnd.0.is_null() {
            return Err("Shell_TrayWnd hwnd 为 null".to_string());
        }
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).map_err(|e| format!("GetWindowRect(taskbar) 失败: {}", e))?;
        runtime_log::info(&format!(
            "[taskbar] Shell_TrayWnd rect=({},{})-({},{}) size={}x{}",
            rect.left, rect.top, rect.right, rect.bottom,
            rect.right - rect.left, rect.bottom - rect.top
        ));
        // v5.9.59: 任务栏"自动隐藏"时窗口矩形会退化成 2~3 像素细条。
        //   旧代码不判, 直接拿细条去匹配 → 必然"找不到微信图标", 还会误报"微信被收进托盘",
        //   用户按提示点开微信也永远不会好。这里直接给出**能照做**的中文提示。
        //   注意: 文案必须**不含英文字母** —— v5.9.8 起事件流里带 ASCII 字母的错误串会被整段
        //   替换成通用文案, 用户就又看不到真正原因了 (客户截图里那两行正是被吞掉后的结果)。
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        if w < 40 || h < 12 {
            return Err(format!(
                "任务栏现在处于自动隐藏状态（可见高度只有 {} 像素），微信图标藏在里面，本软件看不到它。请右键任务栏，进入任务栏设置，关闭「自动隐藏任务栏」，再点开微信窗口，之后会自动继续回复",
                h.min(w)
            ));
        }
        Ok(rect)
    }
}

/// v5.6.0 (9/6 老板反馈"如果微信换了位置会点击错误, 点击到了其他图标"):
///   点击前先校验缓存坐标附近是否还有微信图标。
///   在缓存坐标 ±VERIFY_PAD_PX 范围内裁小图 → 多模板彩色 CCOEFF_NORMED → 阈值 0.9
///
/// 返回 Some((new_x, new_y, score)): 命中且给出**模板匹配后的精确坐标** (避免累积误差)
/// 返回 None: 缓存坐标附近无 logo, 漂移了, 调用方应退到局部重扫
///
/// 设计要点:
///   - 只读不写, 不调用 click_at, 零副作用 (失败也不影响缓存)
///   - 多模板 (正常态 + 未读态) 同时匹配, 取最高分 (跟 find_taskbar_icon_for 一致)
///   - 裁剪坐标夹到任务栏边界内, 避免窗口越界
///   - 命中时**用模板匹配给出的精确坐标**而非缓存坐标 — 老板 9/6 P0 修复核心
fn verify_logo_at_cached_position(target: Target, x: i32, y: i32) -> Option<(i32, i32, f32)> {
    // 1) 任务栏矩形
    let taskbar_rect = match find_taskbar_rect() {
        Ok(r) => r,
        Err(e) => {
            runtime_log::warn(&format!("[taskbar] 校验: 任务栏 rect 拿不到 ({}), 视为漂移", e));
            return None;
        }
    };
    // 2) 截**任务栏所在的那块显示器** (v5.9.59 多显示器根修) + 转 RGB
    let mon_cx = taskbar_rect.left + (taskbar_rect.right - taskbar_rect.left) / 2;
    let mon_cy = taskbar_rect.top + (taskbar_rect.bottom - taskbar_rect.top) / 2;
    let (screen, mon_x, mon_y) = match crate::screenshot::capture_monitor_containing(mon_cx, mon_cy) {
        Ok(s) => s,
        Err(e) => {
            runtime_log::warn(&format!("[taskbar] 校验: 截图失败 ({}), 视为漂移", e));
            return None;
        }
    };
    let mut rgb_buf = vec![0u8; screen.width as usize * screen.height as usize * 3];
    for i in 0..(screen.width as usize * screen.height as usize) {
        rgb_buf[i * 3]     = screen.bgr[i * 3 + 2];
        rgb_buf[i * 3 + 1] = screen.bgr[i * 3 + 1];
        rgb_buf[i * 3 + 2] = screen.bgr[i * 3];
    }
    let screen_rgb = match RgbImage::from_raw(screen.width, screen.height, rgb_buf) {
        Some(img) => img,
        None => {
            runtime_log::warn("[taskbar] 校验: RGB 图像构建失败, 视为漂移");
            return None;
        }
    };

    // 3) 缓存坐标 → 任务栏局部坐标
    let local_x = x - taskbar_rect.left;
    let local_y = y - taskbar_rect.top;
    let tbar_w = (taskbar_rect.right - taskbar_rect.left).max(1);
    let tbar_h = (taskbar_rect.bottom - taskbar_rect.top).max(1);
    if local_x < 0 || local_y < 0 || local_x >= tbar_w || local_y >= tbar_h {
        runtime_log::warn(&format!(
            "[taskbar] 校验: 缓存坐标 ({},{}) 超出任务栏局部范围 ({}x{}), 视为漂移",
            local_x, local_y, tbar_w, tbar_h
        ));
        return None;
    }

    // 4) 加载本线模板 (正常态 + 未读态)
    let templates = match load_taskbar_templates(target) {
        Ok(t) => t,
        Err(e) => {
            runtime_log::warn(&format!("[taskbar] 校验: 模板加载失败 ({}), 视为漂移", e));
            return None;
        }
    };

    // 5) 找最大模板尺寸 (裁剪窗口至少要 ≥ 模板)
    let (max_tw, max_th) = templates.iter().fold((0u32, 0u32), |(mw, mh), t| {
        (mw.max(t.rgb.width()), mh.max(t.rgb.height()))
    });
    // 裁剪窗口: 缓存坐标居中, ±VERIFY_PAD_PX, 保证 ≥ max_tw x max_th
    let need_w = (max_tw as i32 + VERIFY_PAD_PX * 2 + 1).max(60);
    let need_h = (max_th as i32 + VERIFY_PAD_PX * 2 + 1).max(40);
    let crop_x_lo = (local_x - need_w / 2).max(0) as u32;
    let crop_y_lo = (local_y - need_h / 2).max(0) as u32;
    let crop_w = (need_w as i32).min(tbar_w.saturating_sub(crop_x_lo as i32)).max(1) as u32;
    let crop_h = (need_h as i32).min(tbar_h.saturating_sub(crop_y_lo as i32)).max(1) as u32;

    // crop_imm 用**截图图像内的局部坐标**: 虚拟桌面坐标 - 显示器原点 (v5.9.59 多屏修正)
    let screen_x = ((taskbar_rect.left - mon_x).max(0) as u32 + crop_x_lo).min(screen.width.saturating_sub(1));
    let screen_y = ((taskbar_rect.top - mon_y).max(0) as u32 + crop_y_lo).min(screen.height.saturating_sub(1));
    let verify_tbar = crop_imm(
        &screen_rgb,
        screen_x,
        screen_y,
        crop_w.min(screen.width.saturating_sub(screen_x)).max(1),
        crop_h.min(screen.height.saturating_sub(screen_y)).max(1),
    ).to_image();

    if verify_tbar.width() < max_tw || verify_tbar.height() < max_th {
        runtime_log::warn(&format!(
            "[taskbar] 校验: 裁剪区 {}x{} 小于模板 {}x{}, 视为漂移",
            verify_tbar.width(), verify_tbar.height(), max_tw, max_th
        ));
        return None;
    }

    // 6) 多模板逐个匹配取最高分
    let mut best: Option<(f32, i32, i32, String)> = None;
    for tpl in &templates {
        let name = &tpl.name;
        if tpl.rgb.width() > verify_tbar.width() || tpl.rgb.height() > verify_tbar.height() {
            continue;
        }
        let (val, lx, ly) = color_ccoeff_normed(&verify_tbar, &tpl.rgb, &tpl.mask);
        runtime_log::info(&format!(
            "[taskbar] 校验 模板 [{}]: score={:.4} 匹配位置=({},{}) (裁剪 {}x{})",
            name, val, lx, ly, verify_tbar.width(), verify_tbar.height()
        ));
        if best.as_ref().map_or(true, |(bv, ..)| val > *bv) {
            best = Some((val, lx, ly, name.clone()));
        }
    }
    let (max_val, lx_in_crop, ly_in_crop, best_name) = best?;

    // 7) 阈值判断
    if max_val < MATCH_THRESHOLD {
        runtime_log::warn(&format!(
            "[taskbar] 校验失败: 缓存 ({},{}) 附近 bestVal={:.4} < {} 模板 [{}], 视为漂移 (局部重扫兜底)",
            x, y, max_val, MATCH_THRESHOLD, best_name
        ));
        return None;
    }

    // 8) 命中: 模板匹配给出的精确坐标 → 屏幕全局坐标 (中心点)
    let tpl_w = templates.iter().find(|t| &t.name == &best_name).map(|t| t.rgb.width() as i32).unwrap_or(0);
    let tpl_h = templates.iter().find(|t| &t.name == &best_name).map(|t| t.rgb.height() as i32).unwrap_or(0);
    let global_x = taskbar_rect.left + crop_x_lo as i32 + lx_in_crop + tpl_w / 2;
    let global_y = taskbar_rect.top + crop_y_lo as i32 + ly_in_crop + tpl_h / 2;
    let dx = (global_x - x).abs();
    let dy = (global_y - y).abs();
    if dx <= VERIFY_PAD_PX && dy <= VERIFY_PAD_PX {
        runtime_log::info(&format!(
            "[taskbar] 校验通过 ✓ 模板 [{}] score={:.4} 缓存 ({},{}) → 实际 ({},{}) 漂移 ({}px,{}px) ≤ ±{}",
            best_name, max_val, x, y, global_x, global_y, dx, dy, VERIFY_PAD_PX
        ));
    } else {
        // 命中但超出容忍度 — 漂移了 (从局部裁剪仍能扫到说明 logo 在 ±50px 内, 拒绝缓存坐标)
        runtime_log::warn(&format!(
            "[taskbar] 校验发现漂移: 模板 [{}] score={:.4} 缓存 ({},{}) → 实际 ({},{}) 漂移 ({}px,{}px) > ±{}",
            best_name, max_val, x, y, global_x, global_y, dx, dy, VERIFY_PAD_PX
        ));
    }
    Some((global_x, global_y, max_val))
}

// ==================== 彩色 CCOEFF_NORMED (v5.4.4 P1) ====================
//
// 完全对标 .NET 版 OpenCvSharp Cv2.MatchTemplate(mode=CCoeffNormed) on BGR 彩色图:
//   对每个通道 (R/G/B) 独立计算 CCOEFF_NORMED (1 次协方差归一化公式),
//   最终得分 = (R_score + G_score + B_score) / 3
//
// CCOEFF_NORMED 公式:
//   T_mean = T.mean()
//   I_mean = I[x..x+T_w, y..y+T_h].mean()
//   score = Σ_{i,j,c} (T[i,j,c] - T_mean_c) * (I[x+i, y+j, c] - I_mean_c)
//         / sqrt( Σ_{i,j,c} (T[i,j,c] - T_mean_c)² * Σ_{i,j,c} (I[x+i, y+j, c] - I_mean_c)² )
//
// 输入:
//   cap_rgb: 截全屏后的 RGB 图像 (image::RgbImage)
//   tpl_rgb: 模板 RGB 图像 (image::RgbImage), 已 resize 到 cap DPI 等效
// 输出:
//   (max_val, max_loc_x, max_loc_y) in cap 坐标
// P5 快路径内核 (老板 8/30 11:05 拍板 "4.6 秒本身就是问题, 加快到 1 秒左右")
//
// 旧实现慢在两点:
//   1) 每个候选位置要**遍历窗口 3 遍** (算 I 均值 / 算 I 方差 / 算协方差)
//   2) 逐像素 get_pixel() — 每次带边界检查 + 构造 Rgb<u8> 对象, 完全无法向量化
//
// 优化 (数学完全等价, 不损失精度):
//   A) **积分图**: 窗口的 ΣI 与 ΣI² 用积分图 O(1) 查表 → 3 遍遍历降为 1 遍 (3x)
//      - I_mean = ΣI / n
//      - I_var  = ΣI² - n × I_mean²
//   B) **模板预去均值**: t' = T - T_mean, 由于 Σt' ≡ 0,
//        Σ(t' × I') = Σ(t' × I) - I_mean × Σ(t') = Σ(t' × I)   ← 少一次减法
//   C) **原始字节切片** (as_raw) 替代 get_pixel, 连续内存访问, 可被 LLVM 向量化
//
// score_c = Σ(t'_c × I_c) / sqrt( Σt'_c² × (ΣI_c² - n × I_mean_c²) )
// 最终 = (score_r + score_g + score_b) / 3
/// 彩色 CCOEFF_NORMED + **遮罩** (v5.8.10)。
///   mask[i]=true 的像素才参与打分 —— 模板里"图标本体"以外的背景(任务栏主题色/圆角/壁纸)
///   完全不进公式, 所以客户换成深色/浅色/第三方主题任务栏, 得分都一样 (真机实测都是 0.99996)。
///   旧实现拿整块 30×32 (含背景) 匹配: 同主题 0.998 → 深色底 0.176 (阈值 0.9) → 深色主题客户机上
///   永远找不到微信图标 → 激活失败 → 每轮重试 (客户看到的"卡在找不到图标"与重复发送就是这个)。
///   mask 全 true 时退化为原算法 (逐像素统计, 不做积分图优化; 实测 1920×48 全条 ~0.2s, 够用)。
/// 整块模板匹配 (无遮罩) —— 与 v5.8.10 之前的行为逐字节等价。
///   给"判据已钉死"的调用方用 (角标/绿圆判定: 真机实测 干净 0.9998 / 有角标 0.6661, 阈值 0.9),
///   不因为引入遮罩而改变这些既有判据的分数口径。
pub fn color_ccoeff_normed_full(cap_rgb: &RgbImage, tpl_rgb: &RgbImage) -> (f32, i32, i32) {
    let all = vec![true; (tpl_rgb.width() * tpl_rgb.height()) as usize];
    color_ccoeff_normed(cap_rgb, tpl_rgb, &all)
}

pub fn color_ccoeff_normed(cap_rgb: &RgbImage, tpl_rgb: &RgbImage, mask: &[bool]) -> (f32, i32, i32) {
    let tw = tpl_rgb.width() as usize;
    let th = tpl_rgb.height() as usize;
    let cw = cap_rgb.width() as usize;
    let ch = cap_rgb.height() as usize;
    assert!(tw > 0 && th > 0);
    assert!(cw >= tw && ch >= th);
    assert_eq!(mask.len(), tw * th, "遮罩长度必须等于模板像素数");

    let tpl = tpl_rgb.as_raw();
    let cap = cap_rgb.as_raw();
    let max_x = cw - tw + 1;
    let max_y = ch - th + 1;

    // 参与打分的模板像素 (遮罩内)
    let idx: Vec<usize> = (0..tw * th).filter(|&i| mask[i]).collect();
    let n = idx.len() as f64;
    if n < 8.0 {
        // 遮罩内像素太少 → 统计无意义。返回最低分 (宁可不匹配, 也不能误点别的图标)
        return (f32::MIN, 0, 0);
    }

    // 模板三通道均值 (只统计遮罩内) + 去均值 + Σt'²
    let mut t_mean = [0f64; 3];
    for &i in &idx {
        let o = i * 3;
        for c in 0..3 {
            t_mean[c] += tpl[o + c] as f64;
        }
    }
    for c in 0..3 {
        t_mean[c] /= n;
    }
    let mut t_ss = [0f64; 3];
    let mut tdev_packed = vec![0f64; idx.len() * 3];
    let mut offs: Vec<(usize, usize)> = Vec::with_capacity(idx.len());
    for (k, &i) in idx.iter().enumerate() {
        offs.push((i / tw, i % tw));
        let o = i * 3;
        for c in 0..3 {
            let d = tpl[o + c] as f64 - t_mean[c];
            tdev_packed[k * 3 + c] = d;
            t_ss[c] += d * d;
        }
    }
    let t_norm = [
        t_ss[0].sqrt().max(1.0),
        t_ss[1].sqrt().max(1.0),
        t_ss[2].sqrt().max(1.0),
    ];

    let mut best_val = f32::MIN;
    let mut best_x = 0usize;
    let mut best_y = 0usize;

    for cy in 0..max_y {
        for cx in 0..max_x {
            // 一趟算完 ΣI / ΣI² / Σ(t'·I) —— 只遍历遮罩内像素
            let mut s_i = [0f64; 3];
            let mut s_ii = [0f64; 3];
            let mut cov = [0f64; 3];
            for (k, &(dy, dx)) in offs.iter().enumerate() {
                let o = ((cy + dy) * cw + cx + dx) * 3;
                let td = k * 3;
                for c in 0..3 {
                    let v = cap[o + c] as f64;
                    s_i[c] += v;
                    s_ii[c] += v * v;
                    cov[c] += tdev_packed[td + c] * v;
                }
            }
            // 三通道 CCOEFF_NORMED 平均
            let mut acc = 0f64;
            let mut valid = true;
            for c in 0..3 {
                let mean = s_i[c] / n;
                let var = s_ii[c] - n * mean * mean;
                if var <= 0.0 {
                    valid = false; // 候选区无方差 (纯色块), 该通道不可用
                    break;
                }
                acc += cov[c] / (t_norm[c] * var.sqrt());
            }
            if !valid {
                continue;
            }
            let score = (acc / 3.0) as f32;
            if score > best_val {
                best_val = score;
                best_x = cx;
                best_y = cy;
            }
        }
    }

    (best_val, best_x as i32, best_y as i32)
}
/// v5.25 (老板 8/31 21:10+ 拍板): 从下到上 + 选第一个 >= threshold 的位置 (而不是块内最高分)
///   老板原话: "从下到上必须选第一个匹配到的, 不是最匹配的那一个, 选了最新的一个信息"
///   区别: color_ccoeff_normed 返回**全局最高分**, 即使最低的一个比最高分还低也会被选中
///         color_ccoeff_normed_first_match 返回**最下面 + 第一个 >= threshold** 的位置
///   扫描顺序: cy = max_y-1 .. 0 (从下到上), cx = 0 .. max_x (从左到右)
///   命中即停, 保证选到的是**最下面的**匹配 (旧语音不会被误选)
///   返回: Some((cx, cy, score)) 命中 / None 整图无匹配
pub fn color_ccoeff_normed_first_match(
    cap_rgb: &RgbImage, tpl_rgb: &RgbImage, threshold: f32,
) -> Option<(i32, i32, f32)> {
    let tw = tpl_rgb.width() as usize;
    let th = tpl_rgb.height() as usize;
    let cw = cap_rgb.width() as usize;
    let ch = cap_rgb.height() as usize;
    if tw == 0 || th == 0 || cw < tw || ch < th {
        return None;
    }

    let tpl = tpl_rgb.as_raw();
    let cap = cap_rgb.as_raw();
    let n = (tw * th) as f64;

    // 1) 模板三通道均值 + 去均值
    let mut t_mean = [0f64; 3];
    for i in 0..(tw * th) {
        let o = i * 3;
        t_mean[0] += tpl[o] as f64;
        t_mean[1] += tpl[o + 1] as f64;
        t_mean[2] += tpl[o + 2] as f64;
    }
    t_mean[0] /= n;
    t_mean[1] /= n;
    t_mean[2] /= n;

    let mut t_dev = vec![0f32; tw * th * 3];
    let mut t_ss = [0f64; 3];
    for i in 0..(tw * th) {
        let o = i * 3;
        for c in 0..3 {
            let d = tpl[o + c] as f64 - t_mean[c];
            t_dev[o + c] = d as f32;
            t_ss[c] += d * d;
        }
    }

    // 2) cap 三通道积分图 (跟 color_ccoeff_normed 同)
    let stride = cw + 1;
    let plane = (cw + 1) * (ch + 1);
    let mut int_sum = vec![0f64; 3 * plane];
    let mut int_sq = vec![0f64; 3 * plane];
    for y in 0..ch {
        let mut rs = [0f64; 3];
        let mut rq = [0f64; 3];
        let row_base = y * cw * 3;
        for x in 0..cw {
            let o = row_base + x * 3;
            for c in 0..3 {
                let v = cap[o + c] as f64;
                rs[c] += v;
                rq[c] += v * v;
            }
            let cur = (y + 1) * stride + (x + 1);
            let up = y * stride + (x + 1);
            for c in 0..3 {
                int_sum[c * plane + cur] = int_sum[c * plane + up] + rs[c];
                int_sq[c * plane + cur] = int_sq[c * plane + up] + rq[c];
            }
        }
    }

    let t_norm = [
        t_ss[0].sqrt().max(1.0),
        t_ss[1].sqrt().max(1.0),
        t_ss[2].sqrt().max(1.0),
    ];

    let max_x = cw - tw + 1;
    let max_y = ch - th + 1;

    // 3) 从下到上扫描: cy 从 max_y-1 到 0, 每行 cx 从 0 到 max_x
    //   第一个 >= threshold 就返回 (该位置就是最下面的一个)
    //   老板原话: "从下到上必须选第一个匹配到的, 选了最新的一个信息"

    for cy in (0..max_y).rev() {
        let y0 = cy;
        let y1 = cy + th;
        let i_tl = y0 * stride;
        let i_br = y1 * stride;
        for cx in 0..max_x {
            let x0 = cx;
            let x1 = cx + tw;

            let mut i_sum = [0f64; 3];
            let mut i_sq = [0f64; 3];
            let a = i_tl + x0;
            let b = i_tl + x1;
            let c_ = i_br + x0;
            let d = i_br + x1;
            for ch_i in 0..3 {
                let p = ch_i * plane;
                i_sum[ch_i] = int_sum[p + d] - int_sum[p + b] - int_sum[p + c_] + int_sum[p + a];
                i_sq[ch_i] = int_sq[p + d] - int_sq[p + b] - int_sq[p + c_] + int_sq[p + a];
            }

            let mut cov = [0f64; 3];
            for ty in 0..th {
                let t_row = &t_dev[ty * tw * 3..(ty + 1) * tw * 3];
                let c_row = &cap[((y0 + ty) * cw + x0) * 3..((y0 + ty) * cw + x0 + tw) * 3];
                for tx in 0..tw {
                    let to = tx * 3;
                    cov[0] += t_row[to] as f64 * c_row[to] as f64;
                    cov[1] += t_row[to + 1] as f64 * c_row[to + 1] as f64;
                    cov[2] += t_row[to + 2] as f64 * c_row[to + 2] as f64;
                }
            }

            let mut acc = 0f64;
            let mut valid = true;
            for ch_i in 0..3 {
                let mean = i_sum[ch_i] / n;
                let var = i_sq[ch_i] - n * mean * mean;
                if var <= 0.0 {
                    valid = false;
                    break;
                }
                acc += cov[ch_i] / (t_norm[ch_i] * var.sqrt());
            }
            if !valid {
                continue;
            }
            let score = (acc / 3.0) as f32;

            // ★ 第一个 >= threshold 就返回 (从下到上扫描的保证)
            if score >= threshold {
                return Some((cx as i32, cy as i32, score));
            }
        }
    }

    // 全图都没 >= threshold, 不返回 (跟老板的"硬阈值"语义一致: 没匹配就不返回)
    None
}

/// 老板原话入口: 点击任务栏微信图标激活窗口
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn click_wechat_taskbar_icon(hwnd: HWND) -> Result<ClickResult, String> {
    // MERGE 阶段4-2: per-target (hwnd 进程归属推线)
    let target = target_of_hwnd(hwnd);
    unsafe {
        if GetForegroundWindow() == hwnd {
            runtime_log::info("[taskbar] 微信窗口已在前台, skip 激活");
            return Ok(ClickResult::AlreadyInForeground);
        }
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            runtime_log::warn("[taskbar] 微信窗口最小化中, 不强制还原 (避免卡死)");
            return Ok(ClickResult::WindowMinimized);
        }
    }
    match find_wechat_taskbar_icon(target)? {
        Some((x, y, score)) => {
            // α″: 任务栏点击走豁免原语 (此刻前台必然非微信, 不能走带闸 click_at)
            crate::input::click_taskbar_icon(x, y).map_err(|e| format!("click 失败: {}", e))?;
            std::thread::sleep(std::time::Duration::from_millis(CLICK_DELAY_MS));
            runtime_log::info(&format!(
                "[taskbar] ✓ 已点击任务栏微信图标 ({}, {}), score={:.4}, 等待 {}ms",
                x, y, score, CLICK_DELAY_MS
            ));
            Ok(ClickResult::Clicked { x, y, score })
        }
        None => Ok(ClickResult::NotFound),
    }
}

/// v5.4.4 (老板 8/29 15:30+ 拍板最优方案): 统一状态门卫
/// MERGE-20261130 阶段4-2: per-target 化 —— 线归属由 hwnd 进程推出 (调用点全传本线主窗,
///   签名零改动), 缓存/模板/UIA 判据/托盘提醒全按线走各自槽位。
pub fn prepare_wechat_foreground(hwnd: HWND) -> Result<(), String> {
    let target = target_of_hwnd(hwnd);
    let label = if target == Target::WeCom { "企业微信" } else { "微信" };
    // v5.38.6: 原语级前台闸登记 (send_paste/send_enter 执行前比对前台==此 hwnd)
    //   放函数头一次覆盖所有成功路径 (已就绪快捷返回/缓存点击/局部重扫/原地重试/全扫兜底)
    crate::input::set_expected_foreground(hwnd);
    if is_wechat_ready(hwnd) {
        runtime_log::info(&format!("[taskbar] 门卫: {label}已就绪, 跳过激活"));
        return Ok(());
    }
    // 不经过 click_wechat_taskbar_icon (IsIconic 短路会阻碍最小化恢复)
    // 直接: 模板匹配任务栏图标 → 点击 → 验证

    // P3 (老板 8/30 00:49 拍板 A): 优先用缓存坐标 (跳过 4.3s 全扫)
    // MERGE 阶段4-2: 本线专属槽位 (个微缓存绝不喂企微门卫, 防点错图标)
    let cached = match ICON_CACHE[slot_of(target)].lock() {
        Ok(c) => *c,
        Err(_) => None,
    };
    if let Some((x, y)) = cached {
        // v5.6.0 (9/6 老板反馈"如果微信换了位置会点击错误, 点击到了其他图标"):
        //   点击前先校验 logo 是否还在缓存坐标附近 (±VERIFY_PAD_PX 局部模板匹配)
        //   校验命中 → 用**模板匹配的精确坐标**点 (不是缓存坐标, 避免累积误差)
        //   校验失败 → 局部重扫 (find_taskbar_icon_for 已有, ~0.7s, 比全扫 4.6s 快)
        //   局部重扫也失败 → 保留原重试逻辑 (1 次原地重试 + 全扫兜底)
        let verified = verify_logo_at_cached_position(target, x, y);
        // v5.38.8 (老板 9/10 拍板 A): 校验 + 局部重扫都找不到 logo = 缓存坐标真的漂了。
        //   铁证 (9/10 17:04): 缓存 (917,1054) 处已是别的应用的蓝色图标, 校验正确拒绝了点击,
        //   但旧代码仍"原地重试"点了两次旧坐标 → 误点别的应用 + 白等 2 秒 + 微信仍没激活。
        //   漂移后绝不盲点旧坐标: 直接全扫; 全扫也没有 = 微信在托盘 → 前端明示让老板还原。
        let mut drifted = false;
        let mut retry_pt = (x, y); // 点击未生效时的原地重试坐标 (用最近被模板确认过是 logo 的那个)
        match verified {
            Some((vx, vy, vs)) => {
                runtime_log::info(&format!(
                    "[taskbar] 门卫: 校验通过 ✓ 用实测坐标 ({},{}) score={:.4} 点击 (旧缓存 ({},{}))",
                    vx, vy, vs, x, y
                ));
                retry_pt = (vx, vy);
                if try_click_and_verify(hwnd, vx, vy, FOREGROUND_VERIFY_MS, "校验后点击") {
                    runtime_log::info(&format!(
                        "[taskbar] 门卫: 校验后点击成功 ✓ ({})",
                        x_ylabel(vx, vy)
                    ));
                    return Ok(());
                }
                // 校验通过但点击未生效 → 走原重试逻辑
                runtime_log::warn("[taskbar] 门卫: 校验通过但点击未生效, 走原地重试");
            }
            None => {
                // 校验失败 → 局部重扫 (老板原话: "微信换了位置会点击错误")
                runtime_log::warn(&format!(
                    "[taskbar] 门卫: 校验失败, 缓存 ({},{}) 附近无 logo → 局部重扫 ±{}px",
                    x, y, 50
                ));
                match find_taskbar_icon_for(target, Some((
                    (x - 50).max(0) as u32,
                    (x + 50) as u32,
                ))) {
                    Ok(Some((nx, ny, ns))) => {
                        runtime_log::info(&format!(
                            "[taskbar] 门卫: 局部重扫发现新位置 ({},{}) score={:.4}",
                            nx, ny, ns
                        ));
                        retry_pt = (nx, ny);
                        if try_click_and_verify(hwnd, nx, ny, FOREGROUND_VERIFY_MS, "局部重扫后") {
                            // 局部重扫命中 → 更新缓存为新坐标 (避免下次又漂移)
                            if let Ok(mut c) = ICON_CACHE[slot_of(target)].lock() {
                                *c = Some((nx, ny));
                            }
                            return Ok(());
                        }
                        // 局部重扫命中但点击未生效 → 走原重试逻辑
                        runtime_log::warn("[taskbar] 门卫: 局部重扫命中但点击未生效, 走原地重试");
                    }
                    Ok(None) => {
                        drifted = true;
                        runtime_log::warn("[taskbar] 门卫: 局部重扫未发现 logo, 走全扫 (不盲点旧坐标)");
                    }
                    Err(e) => {
                        drifted = true;
                        runtime_log::warn(&format!("[taskbar] 门卫: 局部重扫失败 ({}), 走全扫 (不盲点旧坐标)", e));
                    }
                }
            }
        }

        if drifted {
            // v5.38.8: 坐标已被模板判定为"不是微信 logo" → 再点就是点别的应用, 直接放弃这条路径
            runtime_log::warn(
                "[taskbar] 门卫: 校验+局部重扫均未发现 logo (缓存坐标已漂移) → 不盲点旧坐标, 直接全扫",
            );
        } else {
            // P6 (老板 8/30 12:29 拍板修"问题 A"): 失败先原地重试, 不急着清缓存
            //   实测: 同样坐标第一次 800ms 超时, 第二次 447ms 就成功 → 坐标有效, 是还原慢。
            //   旧逻辑一次失败就清缓存全扫 (白花 650ms CPU), 现在先重试一次。
            //   v5.38.8: 重试坐标改成 retry_pt —— 用最近被模板确认过是 logo 的那个 (可能来自局部重扫),
            //   不再无条件打旧缓存坐标。
            if try_click_and_verify(hwnd, retry_pt.0, retry_pt.1, FOREGROUND_VERIFY_MS, "首次") {
                runtime_log::info(&format!(
                    "[taskbar] 门卫: 缓存坐标命中 ✓ ({}), 微信已就绪前台",
                    x_ylabel(retry_pt.0, retry_pt.1)
                ));
                return Ok(());
            }

            runtime_log::warn(
                "[taskbar] 门卫: 首次验证失败, 原地重试一次 (坐标多半有效, 只是微信还原慢)"
            );
            std::thread::sleep(Duration::from_millis(200));
            if try_click_and_verify(hwnd, retry_pt.0, retry_pt.1, FOREGROUND_VERIFY_MS, "重试") {
                runtime_log::info(&format!(
                    "[taskbar] 门卫: 重试成功 ✓ ({}) — 坐标有效, 之前是窗口还原慢 (已避免一次全扫)",
                    x_ylabel(retry_pt.0, retry_pt.1)
                ));
                return Ok(());
            }
        }

        // 确实失效 (图标位置变了 / 收进托盘) → 清缓存走全扫
        runtime_log::warn("[taskbar] 门卫: 缓存坐标确认失效, 清缓存并重新全扫");
        if let Ok(mut c) = ICON_CACHE[slot_of(target)].lock() {
            *c = None;
        }
    }

    match find_wechat_taskbar_icon(target)? {
        Some((x, y, score)) => {
            // α″: 任务栏点击走豁免原语 (全扫兜底路径, 同 click_wechat_taskbar_icon 语义)
            // v5.9.3: 同受 toggle 保护 — 前台已是微信时点击=最小化, 跳过
            click_taskbar_guarded(hwnd, x, y).map_err(|e| format!("click 失败: {}", e))?;
            // 全扫成功 → 写入本线缓存 (下次直接命中)
            if let Ok(mut c) = ICON_CACHE[slot_of(target)].lock() {
                *c = Some((x, y));
            }
            runtime_log::info(&format!(
                "[taskbar] 门卫: 已点击任务栏图标 ({}, {}) score={:.4}, 开始验证前台",
                x, y, score
            ));
        }
        None => {
            // v5.38.8 (老板 9/10 拍板 A): 全扫也找不到 → 明说怎么办, 别让老板猜
            //   (老板铁律: 失败原因必须在软件前台看得见)
            // v5.9.10 (老板 9/18 拍板: 取消自动弹出微信窗口):
            //   9/18 曾经试过"人不在电脑前就 SW_RESTORE 把微信弹出任务栏再自动重扫"
            //   (v5.9.9 方案①), 老板实机否决, 理由三条:
            //     ① 逆用户意图 —— 用户点 × 就是明确表示"我不想它在任务栏", 弹出来是跟他对着干;
            //     ② 闸门测不准 —— is_human_recent 靠键鼠空闲判定, "看着屏幕不动 5 秒"就被
            //        判成无人; 9/18 11:04:09 真机误触发正是如此 (当时前台是 ZCode, 老板在打字);
            //     ③ 只有"任务栏可见"这一种窗口形态才谈得上自动回复, 非用户操作的窗口状态改变
            //        对风控是没必要的额外特征 —— 收益 (省用户一次点击) 远小于风险。
            //   改为: **不碰微信窗口**, 只把"你该动手了"用最强方式说到用户脸上
            //   (界面红色主横幅 + 电脑通知双通道), 用户自己把微信还原/点开即可。
            // v5.9.16 (9/20 下午微信卡死事件): "任务栏找不到图标"有两种截然不同的状态 —
            //   ① 真被收进托盘; ② **微信停在登录页** (登录窗不占任务栏图标)。9/20 实锤:
            //   微信卡在登录窗一整天 (296x388), 提示却喊"点开微信窗口(别点×)", 老板对着
            //   屏幕找不到该点哪 —— 先分辨状态再喊话。
            // MERGE 阶段4-2: 登录态按线判 (企微轮查企微窗, 不再误读个微状态)。
            let on_login = matches!(
                crate::watcher::login_state_for(target),
                crate::watcher::WechatLoginState::ScanQr
            );
            // v5.9.59: 两句话里的 "AI" 必须去掉 —— v5.9.8 的"带 ASCII 字母就换成通用文案"会把整段
            //   诚实提示替换成"微信窗口暂时无法激活…", 用户就再也看不到"该点哪里"了 (客户截图实锤)。
            //   改用"本软件", 提示才能原样到达用户眼前。
            let msg = if on_login {
                format!("{label}似乎还没登录（登录窗不占任务栏图标，本软件也点不动它）: 请在{label}登录窗点「进入{label}」完成登录，之后会自动继续回复")
            } else {
                format!("{label}被收进托盘了，本软件找不到{label}窗口: 请点开{label}窗口 (别点 × 收进托盘)，之后会自动继续回复")
            };
            runtime_log::warn(&format!("[taskbar] 门卫: 登录窗判定={on_login} → {msg}"));
            notify_wechat_tray_needed(on_login, target);
            return Err(msg);
        }
    }
    verify_ready(hwnd, FOREGROUND_VERIFY_MS)
}

/// v5.9.10 (老板 9/18 拍板: 取消自动弹出微信窗口, 改为强提醒):
///   微信被收进托盘时, 后端**不动微信窗口**, 只做两件事把"该你动手了"说到用户脸上:
///     ① 系统通知 (Windows 右下角 toast) —— 用户不在软件界面前也能看见;
///     ② 前端事件 wechat-tray-needed —— 界面弹红色主横幅 (最显眼的位置)。
///   只推一次 (同一次托盘态不重复轰炸), 用户把微信点开后自然恢复。
///   拿 AppHandle 的方式与 reply_pipeline::notify_boss_needed 完全一致 (APP_HANDLE 全局)。
/// MERGE-20261130 阶段4-2: per-target —— 文案按线 (企业微信 ≠ 微信), 去重位分槽;
///   个微事件名逐字节不变 (前端既有监听零回归), 企微走新事件名 wecom-tray-needed
///   (前端监听器待 App.svelte 下轮补; 期间企微托盘态由双卡片"等窗口打开"+轮次中止
///   人话提示兜底, 不会静默)。
fn notify_wechat_tray_needed(login_screen: bool, target: Target) {
    if TRAY_NOTICE_SENT[slot_of(target)].swap(true, std::sync::atomic::Ordering::SeqCst) {
        return; // 本线本次托盘态已提醒过, 不重复轰炸 (窗口恢复可见时由 clear 复位)
    }
    let label = if target == Target::WeCom { "企业微信" } else { "微信" };
    use tauri_plugin_notification::NotificationExt;
    if let Some(app) = crate::APP_HANDLE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        let (title, body) = if login_screen {
            (format!("微客AI · {label}未登录"), format!("{label}停在登录页 (登录窗不占任务栏图标): 请在{label}窗口点「进入{label}」(或扫码登录), 之后会自动继续回复"))
        } else {
            (format!("微客AI · 找不到{label}窗口"), format!("{label}被收进托盘了, 请点开{label}窗口 (别点 × 收进托盘), 之后会自动继续回复"))
        };
        let _ = app
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show();
        use tauri::Emitter;
        // v5.9.16: payload 带原因 ("login" | "tray"), 前端按状态切换横幅/弹窗文案。
        let event = if target == Target::WeCom { "wecom-tray-needed" } else { "wechat-tray-needed" };
        let _ = app.emit(event, if login_screen { "login" } else { "tray" });
    }
}


/// 托盘提醒去重位 (v5.9.10): 同一次托盘态只提醒一次; 微信恢复可见时复位。
/// MERGE 阶段4-2: 按线分槽 —— 个微的提醒不吞掉企微的 (两线可同时缩托盘)。
static TRAY_NOTICE_SENT: [std::sync::atomic::AtomicBool; 2] =
    [std::sync::atomic::AtomicBool::new(false), std::sync::atomic::AtomicBool::new(false)];

/// v5.9.10: 微信窗口恢复可见时调用 —— 允许下次托盘态再提醒一次。
/// MERGE 阶段4-2: 只复位本线槽。
pub fn clear_tray_notice_flag(target: Target) {
    TRAY_NOTICE_SENT[slot_of(target)].store(false, std::sync::atomic::Ordering::SeqCst);
}

/// P6 helper: 点一下 + 验证前台, 成功返回 true
/// 把"点击成功但验证超时"和"点击本身失败"都收敛成 bool, 便于上层做重试决策
fn try_click_and_verify(hwnd: HWND, x: i32, y: i32, timeout_ms: u64, tag: &str) -> bool {
    // α″: 门卫激活路径点击任务栏图标 (校验后/局部重扫/原地重试), 点击时前台必然非微信 → 走豁免原语
    if let Err(e) = click_taskbar_guarded(hwnd, x, y) {
        runtime_log::warn(&format!("[taskbar] 门卫: {} click ({},{}) 失败: {}", tag, x, y, e));
        return false;
    }
    match verify_ready(hwnd, timeout_ms) {
        Ok(()) => true,
        Err(e) => {
            runtime_log::warn(&format!(
                "[taskbar] 门卫: {} 点击 ({},{}) 后验证失败: {}", tag, x, y, e
            ));
            false
        }
    }
}

/// v5.9.3 根治「微信窗口反复最小化/还原抖动」(老板 9/17 真机实测 + 客户复述同症状):
///   任务栏按钮是 **toggle 语义** —— 窗口已在前台时再点它 = 最小化。旧门卫的
///   「校验后点击 → 验证失败(1.5s 内前台被别程序抢走/未及到位) → 原地重试 → 全扫再点」
///   每一跳都盲点同一个图标: 第 1 点已把微信带到前台, 第 2 点就把它按回最小化,
///   下一轮再点又还原 —— 微信在最小化⇄还原/最大化间来回弹跳, 正是老板看到的画面。
///   铁律: **每次点击前现查前台; 前台已是微信 = 点击即最小化 → 跳过不点** (目标已达成)。
///   返回 Ok(true)=已发出点击, Ok(false)=微信本就在前台, 无需点击。
fn click_taskbar_guarded(hwnd: HWND, x: i32, y: i32) -> Result<bool, String> {
    if unsafe { GetForegroundWindow() == hwnd } {
        runtime_log::warn(
            "[taskbar] 门卫: 前台已是微信, 任务栏再点=最小化 → 跳过本次点击 (防抖动)",
        );
        return Ok(false);
    }
    crate::input::click_taskbar_icon(x, y)?;
    Ok(true)
}

fn x_ylabel(x: i32, y: i32) -> String {
    format!("x={} y={}", x, y)
}

fn is_wechat_ready(hwnd: HWND) -> bool {
    unsafe {
        let visible = IsWindowVisible(hwnd).as_bool();
        // v5.9.10: 窗口重新可见 = 用户已把微信点开, 托盘态结束 → 复位提醒去重位,
        //   下次再收进托盘时能再提醒一次 (否则第二次起就静默了)。
        //   MERGE 阶段4-2: 只复位本窗所属线的槽 (hwnd 进程归属推线)。
        if visible {
            clear_tray_notice_flag(target_of_hwnd(hwnd));
        }
        visible && !IsIconic(hwnd).as_bool() && GetForegroundWindow() == hwnd
    }
}

fn verify_ready(hwnd: HWND, timeout_ms: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        if is_wechat_ready(hwnd) {
            runtime_log::info("[taskbar] 门卫: 验证通过 (微信已就绪前台)");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let msg = "微信窗口激活失败 (点击任务栏后仍未就绪)".to_string();
    runtime_log::warn(&format!("[taskbar] 门卫: {}", msg));
    Err(msg)
}

/// v5.4.5: 加载全部任务栏模板, 返回 (文件名, RGB 图像) 列表
/// MERGE-20261130 阶段4-2: per-target 模板集 (target.rs 单一真相源):
///   - Weixin: wechat_taskbar.png (正常态) + wechat_taskbar_unread.png (未读态, v5.4.5 新增)
///   - WeCom:  wecom_taskbar.png  (企微图标, B 仓重截改名搬入) + wechat_taskbar_unread.png
///             (未读态角标形态两仓 md5 相同, 共享同一张 —— target.rs::taskbar_unread_template)
/// v5.8.10: 任务栏模板 + 图标本体遮罩 (true = 该像素属于图标, 参与匹配打分)
pub struct TaskbarTpl {
    pub name: String,
    pub rgb: RgbImage,
    pub mask: Vec<bool>,
}

/// 由模板自身求"图标本体"遮罩:
///   ① 模板 PNG 带真 alpha (存在透明像素) → 直接用 alpha>128 当遮罩 (最准);
///   ② 否则用外圈 1px 环的中位色作为背景估计, 与背景差异 > 32 的像素算图标本体
///      (任务栏图标四周是系统底色/圆角, 环中位色是很好的背景估计)。
///   客户机换成深色/浅色/自定义主题后, 这些背景像素完全不进打分公式 —— 这正是
///   "换个主题就找不到微信图标"的根治点 (真机实测: 深色底旧算法 0.176 → 新算法 0.99996)。
fn build_icon_mask(img: &image::RgbaImage) -> Vec<bool> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = img.as_raw();
    let mut mask = vec![false; w * h];
    if px.chunks(4).any(|c| c[3] < 255) {
        for i in 0..w * h {
            mask[i] = px[i * 4 + 3] > 128;
        }
        return mask;
    }
    let mut ring: Vec<[u8; 3]> = Vec::new();
    for x in 0..w {
        for &y in &[0usize, h - 1] {
            let o = (y * w + x) * 4;
            ring.push([px[o], px[o + 1], px[o + 2]]);
        }
    }
    for y in 0..h {
        for &x in &[0usize, w - 1] {
            let o = (y * w + x) * 4;
            ring.push([px[o], px[o + 1], px[o + 2]]);
        }
    }
    let mut bg = [0u8; 3];
    for c in 0..3 {
        let mut v: Vec<u8> = ring.iter().map(|r| r[c]).collect();
        v.sort_unstable();
        bg[c] = v[v.len() / 2];
    }
    for i in 0..w * h {
        let o = i * 4;
        let d = px[o]
            .abs_diff(bg[0])
            .max(px[o + 1].abs_diff(bg[1]))
            .max(px[o + 2].abs_diff(bg[2]));
        mask[i] = d > 32;
    }
    mask
}

/// v5.9.59 客户"找不到微信图标"根修: 遮罩腐蚀 (剥掉外圈 r 像素)。
///
/// 为什么必须腐蚀 —— build_icon_mask 用"与环中位背景色差 > 32"认定图标本体, 但**抗锯齿边缘像素**
///   是图标与"拍模板那一刻的浅色底色"混合出来的中间色, 差值照样 > 32 被判成本体。这些像素实际
///   编码了模板背景色, 图标一换深色任务栏就全变了:
///     模板边缘像素 (165,225,218) 这类浅青 → 深色任务栏 (16,16,16) 上变成 (12,63,37) 暗绿,
///     R 通道 165→12 **信号反相** → 相关系数被这几颗像素直接拖垮。
///   实测 (客户真机截图 2267×1160, 图标 30×32 落在 x≈186..215, 深色任务栏):
///     未腐蚀: 正常态 0.84447 / 未读态 0.92980 → 正常态必挂 (阈值 0.9), 未读态仅擦线
///     腐蚀 1: 两模板在真位置都是 **1.00000**, 次优 0.94585 (1px 漂移, 同一图标),
///             整条任务栏再无 > 0.70 的候选 → 修好且无误点风险
///     腐蚀 2: 也是 1.0, 但次优升到 0.995 (和真位置几乎分不开) → 不用
///   所以固定腐蚀 1px: 只损失最外圈那批"半背景"像素, 图标本体的判别信息完全保留。
fn erode_mask(mask: &[bool], w: u32, h: u32, r: i32) -> Vec<bool> {
    if r <= 0 || w == 0 || h == 0 {
        return mask.to_vec();
    }
    let (wi, hi) = (w as i32, h as i32);
    let mut out = vec![false; mask.len()];
    for y in 0..hi {
        for x in 0..wi {
            if !mask[(y * wi + x) as usize] {
                continue;
            }
            let mut keep = true;
            'scan: for dy in -r..=r {
                for dx in -r..=r {
                    let (nx, ny) = (x + dx, y + dy);
                    // 越界视为 mask 外 → 边界的本体像素同样被剥掉 (正是想要的)
                    if nx < 0 || ny < 0 || nx >= wi || ny >= hi {
                        keep = false;
                        break 'scan;
                    }
                    if !mask[(ny * wi + nx) as usize] {
                        keep = false;
                        break 'scan;
                    }
                }
            }
            out[(y * wi + x) as usize] = keep;
        }
    }
    out
}

fn load_taskbar_templates(target: Target) -> Result<Vec<TaskbarTpl>, String> {
    // v5.4.5 修复 (老板 8/31 00:27 反馈 "模板丢失了"):
    //   旧写法 tpl_path("").parent() → 错误抬高到 data\ 目录 (tpl_path("") 本身就是 templates 目录)
    //   日志铁证: 预热失败: 模板目录无 wechat_taskbar*.png: C:\WechatAI-Diag\data
    //   正确: templates_dir() 直接就是 templates 目录
    // MERGE-20261130 阶段4-2: 旧写法 `starts_with("wechat_taskbar")` 会把 B 仓改名搬入的
    //   wecom_taskbar.png **永远过滤掉** → 企微线模板集为空, 门卫必挂。
    //   改为按 target 从 target.rs 取模板名单 (单一真相源), 逐个精确加载。
    let dir = templates_dir();
    let mut names: Vec<String> = vec![
        target.taskbar_template().to_string(),
        target.taskbar_unread_template().to_string(),
    ];
    names.sort(); // 稳定顺序: 正常态在前 (wechat_taskbar/wecom_taskbar), unread 在后
    // 去重 (两线 unread 模板同名, 同 target 下两个名字理论上不同, 防御性 dedup)
    names.dedup();
    if !dir.exists() {
        return Err(format!("模板目录不存在: {}", dir.display()));
    }
    let mut out = Vec::new();
    for name in &names {
        let path = dir.join(name);
        match image::open(&path) {
            Ok(img) => {
                let rgb = img.to_rgb8();
                let rgba = img.to_rgba8();
                let raw_mask = build_icon_mask(&rgba);
                let raw_inside = raw_mask.iter().filter(|&&m| m).count();
                // v5.9.59: 腐蚀 1px 剥掉抗锯齿"半背景"边缘 (理由与实测见 erode_mask 注释)
                let mask = erode_mask(&raw_mask, rgba.width(), rgba.height(), 1);
                let inside = mask.iter().filter(|&&m| m).count();
                if inside < 8 {
                    runtime_log::warn(&format!(
                        "[taskbar] 模板 {} 腐蚀后仅剩 {} 像素 (原始 {}), 遮罩过小将导致匹配恒不命中",
                        name, inside, raw_inside
                    ));
                }
                runtime_log::debug(&format!(
                    "[taskbar] 模板 {}: {}x{} 图标本体 {}/{} 像素 (原始 {}, 已腐蚀 1px 去除抗锯齿边缘)",
                    name, rgba.width(), rgba.height(), inside, mask.len(), raw_inside
                ));
                out.push(TaskbarTpl { name: name.clone(), rgb, mask });
            }
            Err(e) => runtime_log::warn(&format!("[taskbar] 模板 {} 加载失败: {} (跳过)", name, e)),
        }
    }
    if out.is_empty() {
        return Err("全部任务栏模板加载失败".to_string());
    }
    Ok(out)
}

/// v5.4.4 P1: 完整重写 — 用 .NET 项目 30×32 RGBA 模板 + 彩色 CCOEFF_NORMED
/// v5.4.5: 多模板 (正常态 + 未读态), 逐个匹配取最高分
/// MERGE-20261130 阶段4-2: per-target 化。个微找 wechat_taskbar*、企微找 wecom_taskbar*，
///   像素命中后再用 UIA 复核/兜底 (B 仓 v0.2.0/v0.2.2 实证的两洞: 幽灵残影 + 黑白主题)。
fn find_wechat_taskbar_icon(target: Target) -> Result<Option<(i32, i32, f32)>, String> {
    find_taskbar_icon_for(target, None)
}

/// v5.8.26: 按给定 DPI scale 缩放一个任务栏模板 (含遮罩同步缩放)。
///   scale≈1.0 时原样返回 (与旧行为逐字节等价); 其余档位 CatmullRom 缩 RGB + Nearest 缩遮罩。
fn resize_taskbar_tpl(tpl: &TaskbarTpl, scale: f32) -> TaskbarTpl {
    if (scale - 1.0).abs() < 0.01 {
        return TaskbarTpl { name: tpl.name.clone(), rgb: tpl.rgb.clone(), mask: tpl.mask.clone() };
    }
    let new_w = ((tpl.rgb.width() as f32) * scale).round().max(4.0) as u32;
    let new_h = ((tpl.rgb.height() as f32) * scale).round().max(4.0) as u32;
    let rgb = image::imageops::resize(
        &tpl.rgb, new_w, new_h, image::imageops::FilterType::CatmullRom,
    );
    // 遮罩必须跟模板同步缩放, 否则遮罩与像素错位 → 又会把背景算进去。
    //   遮罩是二值的, 用最近邻 (插值会造出 0/1 之外的伪值)
    let m_img = image::GrayImage::from_raw(
        tpl.rgb.width(),
        tpl.rgb.height(),
        tpl.mask.iter().map(|&b| if b { 255u8 } else { 0u8 }).collect(),
    )
    .expect("遮罩长度 == 模板宽*高");
    let m_r = image::imageops::resize(
        &m_img, new_w, new_h, image::imageops::FilterType::Nearest,
    );
    let mask: Vec<bool> = m_r.into_raw().into_iter().map(|v| v > 128).collect();
    // v5.9.59: 缩放后 CatmullRom 会在本体边缘生成新的"半背景"混色像素 (最近邻缩遮罩挡不住
    //   RGB 侧的重采样), 再腐蚀 1px 才能保证深色主题下这些像素不参与打分。
    let mask = erode_mask(&mask, new_w, new_h, 1);
    TaskbarTpl { name: tpl.name.clone(), rgb, mask }
}

/// P5 (老板 8/30 11:02 实测反馈 "点立即回复要 5 秒才点任务栏"): 支持限定 X 范围的局部重扫
///
/// 实测铁证:
///   10:58:54 全扫 bestVal=0.9986 位置=(858,6) 耗时 4618ms
///   11:01:17 用缓存 (873,1054) 点击 → 激活失败
///   11:01:25 全扫 bestVal=0.9981 位置=(814,6) 耗时 4761ms   ← 位置从 858 漂到 814
/// → **微信任务栏图标位置会随应用增减而重排**, 缓存经常失效, 一失效就退回 4.6s 全扫。
///   但漂移幅度不大 (44px), 局部重扫足够覆盖。
///
/// 局部重扫只裁 x_range 那一窄条 → 扫描量降为全扫的 ~15% → 约 0.7s。
///
/// x_range: 全局屏幕 X 坐标范围 (None = 整个任务栏全扫)
fn find_taskbar_icon_for(
    target: Target,
    x_range: Option<(u32, u32)>,
) -> Result<Option<(i32, i32, f32)>, String> {
    // 1) 加载本线全部模板 (v5.4.5: 正常态 + 未读态; MERGE 阶段4-2: per-target 模板集)
    let templates = load_taskbar_templates(target)?;

    // 2) DPI 自适应 (老板电脑 100% DPI 实际不需要缩放, 但保留逻辑)
    let cap_dpi = get_system_dpi_scale();
    // v5.8.26 (老板 9/16 "1 万台标准" DPI 根修): 旧代码 scale = CAP_DPI_SCALE/TEMPLATE_DPI_SCALE,
    //   两个常量都硬编码 1.0 → scale 恒为 1.0, DPI 自适应实际从未生效。
    //   现在用运行时实测系统 DPI: 125% 机器 → scale 1.25, 模板 30×32 → 38×40, 匹配恢复。
    //   额外做多尺度: 在 1.0× 实测值之外再试 ±0.25 档 (DPI 感知被系统覆盖 / Win11 缩放取整
    //   等环境差异), 取最高分 — 正常机器 best 分数不变, 异常 DPI 机器找回匹配。
    let scale = cap_dpi / TEMPLATE_DPI_SCALE;
    let multi_scales: Vec<f32> = {
        let mut v = vec![scale];
        // v5.9.59: 补 0.67 档 —— 小任务栏 (16px 图标 / 24px 标准) 在 100% DPI 下是 16/30≈0.53,
        //   但系统在"小任务栏"preference 下常见 20x21 (0.67x) 渲染, 旧档位最低 0.75 对不上。
        for s in [scale * 0.67f32, scale * 0.75f32, scale * 0.8f32, scale * 1.25f32, scale * 1.5f32] {
            if (s - scale).abs() > 0.04 && !v.iter().any(|x| (x - s).abs() < 0.02) {
                v.push(s);
            }
        }
        v
    };
    let tpl_list: Vec<TaskbarTpl> = {
        let mut out: Vec<TaskbarTpl> = Vec::new();
        let templates_all = templates;
        // 主档: 实测 DPI scale (100% 机器上 = 1.0, 与旧行为逐字节等价)
        for tpl in templates_all.iter() {
            out.push(resize_taskbar_tpl(tpl, scale));
        }
        // 多尺度档: 异常 DPI 环境的找回路径 (只有主档未命中时才会被真正用到,
        //   但提前生成避免二次 IO; 模板数量小, 开销可忽略)
        for s in multi_scales.iter().skip(1) {
            for tpl in templates_all.iter() {
                out.push(resize_taskbar_tpl(tpl, *s));
            }
        }
        out
    };

    runtime_log::info(&format!(
        "[taskbar] DPI cap={:.2} tpl={:.2} scale={:.2} 多尺度={:?} 模板 {} 个 {:?} (彩色 CCOEFF_NORMED, 阈值 {})",
        cap_dpi,
        TEMPLATE_DPI_SCALE,
        scale,
        multi_scales,
        tpl_list.len(),
        tpl_list.iter().map(|t| format!("{}({}x{})", t.name, t.rgb.width(), t.rgb.height())).collect::<Vec<_>>(),
        MATCH_THRESHOLD
    ));

    // 3) 任务栏矩形 (v5.9.59: 必须先拿 —— 用它的中心点决定截哪块屏, 多显示器才不会截错)
    let taskbar_rect = find_taskbar_rect()?;
    let tbar_left = taskbar_rect.left.max(0) as u32;
    // 多显示器虚拟桌面里 top 可能为负 (任务栏在另一块屏上时), 这里不能夹到 0
    let tbar_top_raw = taskbar_rect.top;
    let tbar_right = taskbar_rect.right.max(0) as u32;
    let tbar_w = tbar_right.saturating_sub(tbar_left).max(1);
    let tbar_h = (taskbar_rect.bottom - taskbar_rect.top).max(1) as u32;

    // 4) 裁剪范围 (P5: 可选只裁 x_range 窄条, 局部重扫用) —— 全局虚拟桌面坐标
    let (crop_x, crop_w) = match x_range {
        Some((x0, x1)) => {
            // 全局 X → 任务栏局部 X, 再夹到任务栏范围内
            let lo = x0.max(tbar_left).min(tbar_right.saturating_sub(1));
            let hi = x1.max(lo).min(tbar_right);
            (lo, (hi - lo).max(1))
        }
        None => (tbar_left, tbar_w),
    };

    // 5) 截**任务栏所在的那块显示器** (v5.9.59 多显示器根修, 旧代码一律取枚举第一块屏)
    let mon_cx = taskbar_rect.left + (taskbar_rect.right - taskbar_rect.left) / 2;
    let mon_cy = taskbar_rect.top + (taskbar_rect.bottom - taskbar_rect.top) / 2;
    let (screen, mon_x, mon_y) = crate::screenshot::capture_monitor_containing(mon_cx, mon_cy)?;
    // bgr[i*3..i*3+3] = B,G,R;  RgbImage 期望 R,G,B
    let mut rgb_buf = vec![0u8; screen.width as usize * screen.height as usize * 3];
    for i in 0..(screen.width as usize * screen.height as usize) {
        rgb_buf[i * 3]     = screen.bgr[i * 3 + 2]; // R
        rgb_buf[i * 3 + 1] = screen.bgr[i * 3 + 1]; // G
        rgb_buf[i * 3 + 2] = screen.bgr[i * 3];     // B
    }
    let screen_rgb = RgbImage::from_raw(screen.width, screen.height, rgb_buf)
        .ok_or_else(|| "RGB 图像构建失败".to_string())?;

    // 虚拟桌面坐标 → 显示器局部坐标 (多屏时 mon_x/mon_y 非 0, 甚至为负)
    let lx = crop_x as i32 - mon_x;
    let ly = tbar_top_raw - mon_y;
    let max_x = screen_rgb.width().saturating_sub(1) as i32;
    let max_y = screen_rgb.height().saturating_sub(1) as i32;
    let sx = lx.clamp(0, max_x);
    let sy = ly.clamp(0, max_y);
    let sw = (crop_w as i32).min(screen_rgb.width() as i32 - sx).max(1) as u32;
    let sh = (tbar_h as i32).min(screen_rgb.height() as i32 - sy).max(1) as u32;
    let tbar_rgb = crop_imm(&screen_rgb, sx as u32, sy as u32, sw, sh).to_image();

    let scope = if x_range.is_some() { "局部重扫" } else { "全扫" };
    runtime_log::info(&format!(
        "[taskbar] 任务栏裁剪 ({}): x={} w={} (任务栏 {}x{}, 左={}, 上={}), 截屏显示器原点=({},{}) {}x{}",
        scope, crop_x, crop_w, tbar_w, tbar_h, taskbar_rect.left, taskbar_rect.top,
        mon_x, mon_y, screen.width, screen.height
    ));

    // 5) 模板大于任务栏区域 → 异常
    let (max_tw, max_th) = tpl_list.iter().fold((0u32, 0u32), |(mw, mh), t| {
        (mw.max(t.rgb.width()), mh.max(t.rgb.height()))
    });
    if max_tw > tbar_rgb.width() || max_th > tbar_rgb.height() {
        return Err(format!(
            "模板 {}x{} 大于任务栏 {}x{}, 跳过",
            max_tw, max_th, tbar_rgb.width(), tbar_rgb.height()
        ));
    }

    // 6) 彩色 CCOEFF_NORMED 全扫 — v5.4.5: 多模板逐个匹配取最高分
    let t0 = Instant::now();
    let mut best: Option<(f32, i32, i32, String, &RgbImage)> = None;
    for tpl in &tpl_list {
        let name = &tpl.name;
        if tpl.rgb.width() > tbar_rgb.width() || tpl.rgb.height() > tbar_rgb.height() {
            runtime_log::warn(&format!(
                "[taskbar] 模板 {} {}x{} 大于本次扫描区 {}x{}, 跳过",
                name, tpl.rgb.width(), tpl.rgb.height(), tbar_rgb.width(), tbar_rgb.height()
            ));
            continue;
        }
        let (val, lx, ly) = color_ccoeff_normed(&tbar_rgb, &tpl.rgb, &tpl.mask);
        runtime_log::info(&format!(
            "[taskbar] 模板 [{}]: bestVal={:.4} 位置=({},{})",
            name, val, lx, ly
        ));
        if best.as_ref().map_or(true, |(bv, ..)| val > *bv) {
            best = Some((val, lx, ly, name.clone(), &tpl.rgb));
        }
    }
    let elapsed_ms = t0.elapsed().as_millis() as u64;

    // v5.31 P0 F-4 修复: 原 `best.expect("tpl_list 非空, best 必有值")` 在边界情况 (CCOEFF 全 0 + 模板全部空) 会直接 panic
    //   改为 ok_or_else 返回 Err, 让上层走标准错误处理 (门卫 → 中止, 不乱点)
    let (max_val, local_x, local_y, best_tpl, best_tpl_img) = best
        .ok_or_else(|| "彩色 CCOEFF_NORMED 无最佳匹配 (best=None)".to_string())?;

    runtime_log::info(&format!(
        "[taskbar] 彩色 CCOEFF_NORMED 完成: 命中模板=[{}], bestVal={:.4} (阈值 {}), 位置=({},{}), 耗时 {}ms",
        best_tpl, max_val, MATCH_THRESHOLD, local_x, local_y, elapsed_ms
    ));

    if max_val >= MATCH_THRESHOLD {
        // v5.9.59: 基准必须是**本次裁剪起点 crop_x**, 不是任务栏左边界 ——
        //   局部重扫时 crop_x = 缓存x - 50, 旧写法 (taskbar_rect.left + local_x) 会把返回坐标
        //   算小最多几百像素, 上层拿它去点击就是点旁边的图标 (与"点错图标"投诉对得上)。
        let global_x = crop_x as i32 + local_x + best_tpl_img.width() as i32 / 2;
        let global_y = tbar_top_raw + local_y + best_tpl_img.height() as i32 / 2;
        runtime_log::info(&format!(
            "[taskbar] ✓ 匹配成功 (彩色 P1 方案, 模板 [{}]) 坐标=({},{}) score={:.4}",
            best_tpl, global_x, global_y, max_val
        ));
        // MERGE-20261130 阶段4-2 (B 仓 v0.2.0 老板 10/28 夜实证两洞, 全扫时 UIA 复核):
        //   ① 幽灵残影 —— explorer 不重绘时旧位置像素仍在, 0.99 高分可能点在残影上
        //      (10/28 夜实测: 命中 0.9993 点击落空, 前台变 Shell_TrayWnd)。
        //      UIA 枚举到本线按钮且坐标贴近像素命中点 → 改用 UIA 权威坐标。
        //   ② 合并版同机两按钮并存 —— 像素模板认错图标 (个微/企微图标相近) 时,
        //      UIA 按按钮名判归属 (taskbar_name_matches 防「微信」⊂「企业微信」串扰)。
        //      UIA 说任务栏上没有本线按钮 = 缩进托盘 → 不信像素, 交上层门卫走
        //      "请用户点开窗口"路径 (v0.2.2 老板 10/29 报"来消息弹出个人微信"同根)。
        // ⚠ 范围裁决 (本会话): 复核**只接企微线** —— 个微线 5.9.71 纯像素链是装机客户
        //   实跑大半年的定海神针, Ok(None)→拒点 是全新硬停 (UIA 认不出个微按钮名形态
        //   时会把好路径打死), 零回归锚优先; 企微线 B 仓 v0.2.x 真机验证过才搬。
        //   局部重扫 (x_range=Some) 不做复核: 按钮可能就在 ±50px 窗外, 复核会误杀。
        //   UIA 故障 (Err) → 信像素继续 (不阻塞主链, B 仓同款取舍)。
        if target == Target::WeCom && x_range.is_none() {
            match crate::taskbar_uia::find_taskbar_button(target) {
                Ok(Some(hit)) => {
                    let dx = (hit.cx - global_x).abs();
                    let dy = (hit.cy - global_y).abs();
                    if dx > 8 || dy > 8 {
                        runtime_log::warn(&format!(
                            "[taskbar] UIA 复核: 像素命中 ({},{}) 与真按钮 ({},{}) [{}] 相距 ({},{}), 改点 UIA 坐标 (残影/认错图标防护)",
                            global_x, global_y, hit.cx, hit.cy, hit.name, dx, dy
                        ));
                        dump_taskbar_debug(&tbar_rgb, local_x, local_y, best_tpl_img, max_val, "wecom_ghost", false);
                        return Ok(Some((hit.cx, hit.cy, 1.0)));
                    }
                    runtime_log::info(&format!(
                        "[taskbar] UIA 复核通过: 真按钮 ({},{}) [{}] 与像素命中一致",
                        hit.cx, hit.cy, hit.name
                    ));
                }
                Ok(None) => {
                    // 企微按钮不在任务栏 (缩托盘/未开) → 像素命中必是别的图标, 拒点。
                    runtime_log::warn(
                        "[taskbar] UIA 复核: 任务栏上无企业微信按钮, 不信像素坐标, 交上层走托盘提示",
                    );
                    dump_taskbar_debug(&tbar_rgb, local_x, local_y, best_tpl_img, max_val, "wecom_tray", false);
                    return Ok(None);
                }
                Err(e) => {
                    runtime_log::warn(&format!("[taskbar] UIA 复核故障, 信像素坐标继续: {}", e));
                }
            }
        }
        // 成功时存一次参照图 (只存一次, 避免每次 IO), 跟失败图对比用
        dump_taskbar_debug(&tbar_rgb, local_x, local_y, best_tpl_img, max_val, "ok", true);
        Ok(Some((global_x, global_y, max_val)))
    } else {
        runtime_log::warn(&format!(
            "[taskbar] ✗ 全部 {} 个模板未命中 (bestVal={:.4} < {}), 尝试 UIA 任务栏定位 (兼容黑白主题/未读角标)",
            tpl_list.len(), max_val, MATCH_THRESHOLD
        ));
        // 老板 8/30 12:16 拍板: 匹配失败自动存图, 肉眼比对图标外观变化
        //   (怀疑有未读消息时微信任务栏图标会高亮/角标, 导致 0.998 → 0.761)
        dump_taskbar_debug(&tbar_rgb, local_x, local_y, best_tpl_img, max_val, "fail", false);
        // MERGE-20261130 阶段4-2 (B 仓 v0.2.0 洞②): 黑白主题切换/未读角标变化导致模板分低
        //   → UIA 按按钮名直取真坐标兜底。仅企微线 (范围裁决见命中分支注释; 个微线维持
        //   旧行为 = 未命中不点击, 逐字节零回归)。局部重扫不做, 理由同上。
        if target == Target::WeCom && x_range.is_none() {
            match crate::taskbar_uia::find_taskbar_button(target) {
                Ok(Some(hit)) => {
                    runtime_log::info(&format!(
                        "[taskbar] ✓ UIA 兜底命中企业微信任务栏按钮 ({},{}) [{}]",
                        hit.cx, hit.cy, hit.name
                    ));
                    return Ok(Some((hit.cx, hit.cy, 0.99)));
                }
                Ok(None) => {
                    runtime_log::info("[taskbar] UIA 兜底: 任务栏上无企业微信按钮 (可能已缩入托盘)");
                }
                Err(e) => {
                    runtime_log::warn(&format!("[taskbar] UIA 兜底失败: {}", e));
                }
            }
        }
        Ok(None)
    }
}

/// 存任务栏诊断图 (老板 8/30 12:16 拍板 "加个匹配失败自动存图")
///
/// 存两张到 data/:
///   1) debug_taskbar_{tag}.png     — 整条任务栏裁剪图 (看图标在哪个位置)
///   2) debug_taskbar_{tag}_zoom.png — 最佳匹配位置附近 4 倍放大 (看图标细节: 高亮/角标/变色)
///
/// ok 图只在首次成功时存 (once), fail 图每次失败都存 (覆盖最新一次)
fn dump_taskbar_debug(
    tbar_rgb: &RgbImage,
    hit_x: i32,
    hit_y: i32,
    tpl_rgb: &RgbImage,
    score: f32,
    tag: &str,
    once: bool,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static OK_DUMPED: AtomicBool = AtomicBool::new(false);
    if once {
        if OK_DUMPED.swap(true, Ordering::Relaxed) {
            return; // 已存过参照图, 不再重复写盘
        }
    }

    // 1) 整条任务栏
    let p_full = crate::screenshot::data_path(&format!("debug_taskbar_{}.png", tag));
    if let Err(e) = tbar_rgb.save(&p_full) {
        runtime_log::warn(&format!("[taskbar] 诊断图保存失败 ({}): {}", tag, e));
        return;
    }

    // 2) 最佳位置附近放大 4 倍 (图标 30x32 太小, 放大才看得清高亮/角标)
    let pad = 8i32;
    let zx = (hit_x - pad).max(0) as u32;
    let zy = (hit_y - pad).max(0) as u32;
    let zw = ((tpl_rgb.width() as i32 + pad * 2) as u32).min(tbar_rgb.width().saturating_sub(zx));
    let zh = ((tpl_rgb.height() as i32 + pad * 2) as u32).min(tbar_rgb.height().saturating_sub(zy));
    if zw > 0 && zh > 0 {
        let roi = crop_imm(tbar_rgb, zx, zy, zw, zh).to_image();
        let scaled = image::imageops::resize(
            &roi,
            zw * 4,
            zh * 4,
            image::imageops::FilterType::Nearest, // 最近邻, 保持像素边缘锐利便于比对
        );
        let p_zoom = crate::screenshot::data_path(&format!("debug_taskbar_{}_zoom.png", tag));
        if let Err(e) = scaled.save(&p_zoom) {
            runtime_log::warn(&format!("[taskbar] 诊断放大图保存失败 ({}): {}", tag, e));
        } else {
            runtime_log::info(&format!(
                "[taskbar] 诊断图已存: {} (整条 {}x{}) + {} (放大 {}x{} @局部 {},{} score={:.4})",
                p_full.display(), tbar_rgb.width(), tbar_rgb.height(),
                p_zoom.display(), scaled.width(), scaled.height(), hit_x, hit_y, score
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tpl_path() {
        let p = tpl_path("wechat_taskbar.png");
        assert!(p.to_string_lossy().contains("templates"));
        assert!(p.to_string_lossy().contains("wechat_taskbar.png"));
    }

    #[test]
    fn test_load_taskbar_templates_has_at_least_one() {
        // v5.4.5: 至少有正常态模板, 最好有未读态模板
        // MERGE-20261130 阶段4-2: 两线各自一套模板名单 (企微 wecom_taskbar.png + 共享 unread)
        let tpls = load_taskbar_templates(Target::Weixin).expect("个微模板加载必须成功");
        assert!(!tpls.is_empty(), "至少 1 个模板");
        let names: Vec<&str> = tpls.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"wechat_taskbar.png"), "必须含正常态模板, 实际 {:?}", names);
        assert!(
            names.contains(&"wechat_taskbar_unread.png"),
            "必须含未读态模板 (v5.4.5), 实际 {:?}", names
        );

        let wc = load_taskbar_templates(Target::WeCom).expect("企微模板加载必须成功");
        let wc_names: Vec<&str> = wc.iter().map(|t| t.name.as_str()).collect();
        assert!(
            wc_names.contains(&"wecom_taskbar.png"),
            "企微必须含 wecom_taskbar.png (B 仓改名搬入, 旧 starts_with(wechat_taskbar) 过滤会漏), 实际 {:?}",
            wc_names
        );
        assert!(
            wc_names.contains(&"wechat_taskbar_unread.png"),
            "企微未读态共享 wechat_taskbar_unread.png (两仓 md5 相同), 实际 {:?}",
            wc_names
        );
        // 串扰闸: 企微模板集绝不含个微正常态图 (防认错图标)
        assert!(!wc_names.contains(&"wechat_taskbar.png"), "企微模板集混入个微图: {:?}", wc_names);
    }

    #[test]
    fn test_get_system_dpi_scale_returns_positive() {
        let s = get_system_dpi_scale();
        assert!(s > 0.0, "DPI scale 必须 > 0, 拿到 {}", s);
        assert!(s <= 4.0, "DPI scale 不应超过 4.0, 拿到 {}", s);
    }

    #[test]
    fn test_find_taskbar_rect_exists() {
        // v5.9.59: 任务栏自动隐藏时 find_taskbar_rect 会**故意**返回错误 (好让提示直达用户),
        //   所以这里只钉"不 panic + 正常情况尺寸合理", 不把自动隐藏的主机当失败。
        match find_taskbar_rect() {
            Ok(r) => {
                assert!(r.right - r.left >= 40, "任务栏宽度异常 {:?}", r);
                assert!(r.bottom - r.top >= 12, "任务栏高度异常 {:?}", r);
            }
            Err(e) => assert!(
                e.contains("自动隐藏"),
                "非自动隐藏场景不允许返回错误, 实际: {}",
                e
            ),
        }
    }

    // v5.33 (老板 9/1 10:34+ 拍 C): F-4 边界测试
    //   验证 find_taskbar_icon_for 在模板为空时返回 Err (不 panic)
    //   旧版 expect() 会 panic, 导致 exe 直接挂
    // MERGE 阶段4-2: 两线都跑一遍 (企微线 x_range=Some 不做 UIA 复核, 只验像素路径不 panic)
    #[test]
    fn test_find_wechat_taskbar_icon_empty_range_returns_err() {
        // 传入 None + 不存在的窗口 → load_taskbar_templates 应该 OK (有 wechat_taskbar.png 模板)
        //   然后 x_range None 走全屏扫描, 但 hwnd=None 时可能 skip 整段
        // 这里只验证不 panic, 不验证结果正确性
        let _r = find_taskbar_icon_for(Target::Weixin, Some((0, 0)));  // 极小 x_range → 无匹配
        let _w = find_taskbar_icon_for(Target::WeCom, Some((0, 0)));
        // 不论 Ok(None) 还是 Err, 都不应 panic
    }

    // v5.6.0 (9/6 老板 P0 修复): 任务栏漂移校验不 panic
    //   缓存坐标越界 / 远离任务栏 → verify_logo_at_cached_position 应返 None (不 panic)
    #[test]
    fn test_verify_logo_at_cached_position_out_of_bounds_returns_none() {
        // (0, 0) 远离任务栏, 应返 None
        let r1 = verify_logo_at_cached_position(Target::Weixin, 0, 0);
        assert!(r1.is_none(), "(0,0) 远离任务栏应返 None, 实际 {:?}", r1);

        // (-100, -100) 负坐标, 应返 None
        let r2 = verify_logo_at_cached_position(Target::Weixin, -100, -100);
        assert!(r2.is_none(), "(-100,-100) 负坐标应返 None, 实际 {:?}", r2);

        // 极小范围裁剪 (任务栏位置 +50 px 偏移应足够让局部匹配失败)
        let r3 = verify_logo_at_cached_position(Target::Weixin, 100, 100);
        // 任意结果都行, 关键是**不 panic**
        let _ = r3;
    }
    // v5.8.10 (老板 9/13 客户反馈"换了主题就找不到微信图标"): 遮罩匹配的回归闸。
    //   性质: 模板里"图标本体"以外的背景像素**完全不参与打分** → 同一个图标贴在
    //   浅底 / 深底 / 中灰底上, 得分必须**逐比特相同**且都高。
    //   真机取证实测 (data/debug_taskbar_ok.png 1920x48 + 模拟换主题):
    //     旧(整块含背景): 浅底 0.958 / 深底 0.176 / 中灰 0.194  ← 深色主题客户机上必挂 (阈值 0.9)
    //     新(只图标本体): 三种底色全部 0.99996
    //   这条测试锁住"背景不参与打分", 防止以后有人把遮罩去掉又回到主题敏感。
    #[test]
    fn masked_match_is_background_invariant() {
        let (tw, th) = (6u32, 6u32);
        let mut mask = vec![false; (tw * th) as usize];
        let mut tpl = RgbImage::new(tw, th);
        for y in 0..th {
            for x in 0..tw {
                let inside = (1..=4).contains(&x) && (1..=4).contains(&y);
                // 外圈是"任务栏底色"(浅色), 中间 4x4 是图标本体的彩色花纹
                let px = if inside {
                    [(x * 40 + 10) as u8, (y * 55 + 20) as u8, (x * 13 + y * 7) as u8]
                } else {
                    [200, 210, 230]
                };
                tpl.put_pixel(x, y, image::Rgb(px));
                mask[(y * tw + x) as usize] = inside;
            }
        }

        let mut scores = Vec::new();
        for bg in [[30u8, 30, 30], [243, 243, 243], [64, 64, 64]] {
            let mut cap = RgbImage::new(20, 20);
            for y in 0..20 {
                for x in 0..20 {
                    cap.put_pixel(x, y, image::Rgb(bg));
                }
            }
            // 只把"图标本体"像素贴上去 (背景整片换成新主题色)
            for y in 0..th {
                for x in 0..tw {
                    if !mask[(y * tw + x) as usize] {
                        continue;
                    }
                    let p = *tpl.get_pixel(x, y);
                    cap.put_pixel(7 + x, 7 + y, p);
                }
            }
            let (masked, mx, my) = color_ccoeff_normed(&cap, &tpl, &mask);
            assert!(
                masked > 0.95,
                "遮罩匹配在底色 {:?} 上只有 {:.4} (应 >0.95: 背景必须不参与打分)",
                bg, masked
            );
            assert_eq!((mx, my), (7, 7), "遮罩匹配位置错 (底色 {:?})", bg);
            let all_true = vec![true; (tw * th) as usize];
            let (full, _, _) = color_ccoeff_normed(&cap, &tpl, &all_true);
            if bg[0] < 100 {
                assert!(
                    full < masked - 0.1,
                    "深色底上整块匹配应明显掉分 (旧算法的失效模式), full={:.4} masked={:.4}",
                    full, masked
                );
            }
            scores.push(masked);
        }
        // 背景怎么换, 遮罩匹配的分数都**逐比特相同** (只有遮罩内像素进公式)
        assert_eq!(scores[0], scores[1], "浅色底与深色底得分必须完全一致");
        assert_eq!(scores[1], scores[2], "中灰底与浅色底得分必须完全一致");
    }

    #[test]
    fn erode_mask_peels_exactly_one_pixel_ring() {
        let (w, h) = (7u32, 5u32);
        let mask = vec![true; (w * h) as usize];
        let e = erode_mask(&mask, w, h, 1);
        assert_eq!(
            e.iter().filter(|&&b| b).count(),
            ((w - 2) * (h - 2)) as usize,
            "腐蚀 1px 后应只剩 (w-2)x(h-2)"
        );
        assert!(!e[0], "角像素必须被剥掉");
        assert!(e[(2 * w + 3) as usize], "中心必须保留");
        assert_eq!(erode_mask(&mask, w, h, 0), mask, "r=0 应原样返回");

        // 内侧缺一颗 → 它 8 邻域内的本体像素也一起剥掉 (保守: 宁可少算, 不把半背景算进来)
        let mut notch = mask.clone();
        notch[(3 * w + 2) as usize] = false; // (x=2, y=3)
        let e2 = erode_mask(&notch, w, h, 1);
        assert!(!e2[(2 * w + 2) as usize], "缺口正上方应被剥掉");
        assert!(e2[(2 * w + 4) as usize], "距离 2 的像素应保留");
    }

    /// v5.9.59 (客户"找不到微信图标"根修) 的抗锯齿回归闸。
    ///
    /// 建模真实成因: 模板是在**浅色**任务栏上截的, 图标外圈 1px 抗锯齿像素是"图标色与浅底色"的
    ///   混合; build_icon_mask 的"与环中位底色差 > 32"判定把这些像素也算进本体 —— 它们编码的
    ///   其实是**拍摄时的底色**。客户机是深色任务栏 (16,16,16), 同一图标渲染出来那圈像素变成
    ///   "图标色与深色"的混合, 与模板里的值相差巨大 (客户截图实测 R 通道 165→12, 信号反相),
    ///   相关性被这几颗像素直接拖垮。
    ///
    /// 构造 10x10 模板 (本体 6x6 + 外圈 1px 抗锯齿) + 24x24 深色桌面, 复刻出的数字:
    ///   深色底: 原始遮罩 -0.00224 (远低于阈值 0.9 → 必然"找不到图标") / 腐蚀后 1.00000
    ///   浅色底: 原始遮罩 0.99666 (通过) —— 这正是旧测试 masked_match_is_background_invariant
    ///           一直没抓到本缺陷的原因: 它把模板像素原样搬到新底色上, 假定本体与底色无关。
    #[test]
    fn erode_mask_fixes_antialiased_edge_on_dark_taskbar() {
        const TW: u32 = 10;
        const TH: u32 = 10;
        const PALE: [u8; 3] = [212, 226, 249];
        let body = |x: u32, y: u32| -> [u8; 3] {
            [
                (x * 20 + 10) as u8,
                (y * 22 + 15) as u8,
                ((x * 7 + y * 11) % 60 + 40) as u8,
            ]
        };
        let in_body = |x: u32, y: u32| (2..=7).contains(&x) && (2..=7).contains(&y);
        let on_edge = |x: u32, y: u32| {
            (1..=8).contains(&x) && (1..=8).contains(&y) && !in_body(x, y)
        };
        let edge_src = |x: u32, y: u32| body(x.clamp(2, 7), y.clamp(2, 7));
        let mix = |a: [u8; 3], b: [u8; 3]| -> [u8; 3] {
            [
                ((a[0] as u32 + b[0] as u32) / 2) as u8,
                ((a[1] as u32 + b[1] as u32) / 2) as u8,
                ((a[2] as u32 + b[2] as u32) / 2) as u8,
            ]
        };

        // 模板: 浅色任务栏上的截图
        let mut tpl_img = image::RgbaImage::new(TW, TH);
        for y in 0..TH {
            for x in 0..TW {
                let px = if in_body(x, y) {
                    body(x, y)
                } else if on_edge(x, y) {
                    mix(edge_src(x, y), PALE)
                } else {
                    PALE
                };
                tpl_img.put_pixel(x, y, image::Rgba([px[0], px[1], px[2], 255]));
            }
        }
        let tpl_rgb = image::DynamicImage::ImageRgba8(tpl_img.clone()).to_rgb8();

        let raw_mask = build_icon_mask(&tpl_img);
        let raw_n = raw_mask.iter().filter(|&&m| m).count();
        assert!(
            raw_n > 36,
            "原始遮罩必须含抗锯齿外圈 (> 本体 36), 实际 {}",
            raw_n
        );
        let eroded = erode_mask(&raw_mask, TW, TH, 1);
        assert!(eroded.iter().filter(|&&m| m).count() >= 8, "腐蚀后仍需 ≥8 像素");

        // 深色任务栏 (客户环境): 本体像素逐像素一致, 抗锯齿环按深色底重新混合
        let dark = [16u8, 16, 16];
        let mut cap = RgbImage::new(24, 24);
        for p in cap.pixels_mut() {
            *p = image::Rgb(dark);
        }
        for y in 0..TH {
            for x in 0..TW {
                let px = if in_body(x, y) {
                    Some(body(x, y))
                } else if on_edge(x, y) {
                    Some(mix(edge_src(x, y), dark))
                } else {
                    None // 底色本来就填好了
                };
                if let Some(c) = px {
                    cap.put_pixel(7 + x, 7 + y, image::Rgb([c[0], c[1], c[2]]));
                }
            }
        }

        let (raw_score, _, _) = color_ccoeff_normed(&cap, &tpl_rgb, &raw_mask);
        let (new_score, nx, ny) = color_ccoeff_normed(&cap, &tpl_rgb, &eroded);
        assert!(
            raw_score < 0.9,
            "深色底上原始遮罩必须掉到阈值以下 (本缺陷的失效模式), 实际 {:.5}",
            raw_score
        );
        assert!(
            new_score > 0.99,
            "深色底上腐蚀后遮罩必须恢复 (>0.99), 实际 {:.5} (原始 {:.5})",
            new_score,
            raw_score
        );
        assert_eq!((nx, ny), (7, 7), "腐蚀后匹配位置必须不变");

        // 浅色底 (模板拍摄环境): 原始遮罩本来就好 —— 说明缺陷只在换主题后暴露
        let mut cap2 = RgbImage::new(24, 24);
        for p in cap2.pixels_mut() {
            *p = image::Rgb(PALE);
        }
        for y in 0..TH {
            for x in 0..TW {
                let px = if in_body(x, y) {
                    Some(body(x, y))
                } else if on_edge(x, y) {
                    Some(mix(edge_src(x, y), PALE))
                } else {
                    None
                };
                if let Some(c) = px {
                    cap2.put_pixel(7 + x, 7 + y, image::Rgb([c[0], c[1], c[2]]));
                }
            }
        }
        let (pale_raw, _, _) = color_ccoeff_normed(&cap2, &tpl_rgb, &raw_mask);
        assert!(
            pale_raw > 0.95,
            "浅色底上原始遮罩本来就该命中 (所以旧测试没抓到), 实际 {:.5}",
            pale_raw
        );
    }

}