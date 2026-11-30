//! taskbar_uia.rs — 任务栏 UIA 只读定位器（MERGE-20261130 阶段1d，从企微仓搬入）
//!
//! 来源：企微仓 v0.2.0（老板 10/28 夜拍板）排障实证的纯像素路线两个洞:
//! ① 模板 find 0.9993 命中的可能是 explorer 没重绘的**幽灵残影**，点上去落空
//!    （前台变 Shell_TrayWnd，目标窗口纹丝不动）；
//! ② 黑白主题切换/未读角标变化导致模板分低 → 像素路线找不到按钮。
//! 本模块用 UIA（真实控件树）补这两洞：按按钮 Name 定位任务栏真按钮坐标。
//!
//! ⚠ 合并版**不搬** B 仓的 restore_from_tray / tap_win_b（Win+B 聚焦托盘是风控特征，
//! 老板红线；B 仓该路径 10/28 后也已停用为 dead_code）。只保留只读定位。
//!
//! per-target 化：B 仓硬编码 NAME_NEEDLE=「企业微信」，合并版走
//! [Target::taskbar_name_matches]（个微 needle「微信」是「企业微信」子串，
//! 必须带「不含企业」排除，防 v0.2.2 类串扰——来消息弹出错误窗口）。
//!
//! 红线：绝不用 SW_RESTORE/SwitchToThisWindow（v5.4.4 铁令，实证会挂死微信渲染线程）。
//! COM 模式抄 uia_send.rs：隔离线程 + STA + 硬超时（UIA 卡死不拖垮 watcher 主线程）。

use crate::runtime_log;
use crate::target::Target;
use windows::core::VARIANT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, TreeScope_Children,
    TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId,
};

/// UIA 硬超时 (ms): 悬浮窗按钮异步加载 8×400ms 实测过, 5s 足够单次操作
const UIA_TIMEOUT_MS: u64 = 5000;

/// UIA 单次操作结果: 命中按钮中心 (屏幕物理坐标) 与控件名
/// 阶段2 taskbar_actuator 接线幽灵复核/兜底后才读字段 → 暂 allow。
#[allow(dead_code)]
pub struct TaskbarHit {
    pub cx: i32,
    pub cy: i32,
    pub name: String,
}

/// 任务栏真按钮中心坐标（per-target）。按钮不在（托盘/隐藏）→ Ok(None); UIA 故障 → Err。
/// 阶段2 接线 taskbar_actuator 幽灵复核/兜底前暂无调用点 → allow(dead_code)。
#[allow(dead_code)]
pub fn find_taskbar_button(target: Target) -> Result<Option<TaskbarHit>, String> {
    run_uia(target)
}

// ---------------------------------------------------------------- internal

fn run_uia(target: Target) -> Result<Option<TaskbarHit>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("taskbar-uia".into())
        .spawn(move || {
            let _ = tx.send(uia_worker(target));
        })
        .map_err(|e| format!("UIA 线程启动失败: {e}"))?;

    match rx.recv_timeout(std::time::Duration::from_millis(UIA_TIMEOUT_MS)) {
        Ok(res) => res,
        Err(_) => {
            // 超时: 线程 detach (COM 卡内核时杀线程不安全); 隔离设计保证主流程无阻
            runtime_log::warn("[taskbar-uia] UIA 操作超时, 本次放弃 (线程已隔离)");
            Err("UIA 操作超时".into())
        }
    }
}

fn uia_worker(target: Target) -> Result<Option<TaskbarHit>, String> {
    unsafe {
        // STA: 每线程一次; S_FALSE(1) = 线程已初始化, 同样可用
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if hr.is_err() {
            return Err(format!("CoInitializeEx hr=0x{:08X}", hr.0));
        }

        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance UIA: {:?}", e))?;
        let root = automation
            .GetRootElement()
            .map_err(|e| format!("GetRootElement: {:?}", e))?;

        // 任务栏本体 (Shell_TrayWnd) 里找目标线按钮
        let cls_var = VARIANT::from("Shell_TrayWnd");
        let cond = automation
            .CreatePropertyCondition(UIA_ClassNamePropertyId, &cls_var)
            .map_err(|e| format!("CreatePropertyCondition(class): {:?}", e))?;
        let tray = root
            .FindFirst(TreeScope_Children, &cond)
            .map_err(|e| format!("FindFirst(Shell_TrayWnd): {:?}", e))?;
        walk_for_target(&automation, &tray, target)
    }
}

/// 容器内枚举全部 Button, 命中第一个 name 归属本线的, 返回中心物理坐标
fn walk_for_target(
    automation: &IUIAutomation,
    container: &IUIAutomationElement,
    target: Target,
) -> Result<Option<TaskbarHit>, String> {
    unsafe {
        let btn_var = VARIANT::from(UIA_ButtonControlTypeId.0);
        let cond = automation
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &btn_var)
            .map_err(|e| format!("CreatePropertyCondition(button): {:?}", e))?;
        let buttons = container
            .FindAll(TreeScope_Descendants, &cond)
            .map_err(|e| format!("FindAll(buttons): {:?}", e))?;
        let count = buttons.Length().unwrap_or(0);
        for i in 0..count {
            let Ok(el) = buttons.GetElement(i) else { continue };
            let name = el.CurrentName().unwrap_or_default().to_string();
            if target.taskbar_name_matches(&name) {
                let r = el
                    .CurrentBoundingRectangle()
                    .map_err(|e| format!("CurrentBoundingRectangle: {:?}", e))?;
                return Ok(Some(TaskbarHit {
                    cx: (r.left + r.right) / 2,
                    cy: (r.top + r.bottom) / 2,
                    name,
                }));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_name_matches_no_cross_match() {
        // 合并版同机两个任务栏按钮并存: 「微信」⊂「企业微信」, 个微判据必须排除企微,
        // 否则 v0.2.2 类串扰重演 (来消息弹出错误窗口)。
        assert!(Target::WeCom.taskbar_name_matches("企业微信 - 1 个运行窗口"));
        assert!(!Target::WeCom.taskbar_name_matches("微信 - 2 个运行窗口"));
        assert!(Target::Weixin.taskbar_name_matches("微信"));
        assert!(Target::Weixin.taskbar_name_matches("微信 - 2 个运行窗口"));
        assert!(!Target::Weixin.taskbar_name_matches("企业微信 - 1 个运行窗口"));
        assert!(!Target::Weixin.taskbar_name_matches("企业微信:  李工"));
        for junk in ["", "文件资源管理器", "ZCode"] {
            assert!(!Target::Weixin.taskbar_name_matches(junk));
            assert!(!Target::WeCom.taskbar_name_matches(junk));
        }
    }

    #[test]
    fn needles_are_distinct() {
        assert_eq!(Target::Weixin.taskbar_uia_needle(), "微信");
        assert_eq!(Target::WeCom.taskbar_uia_needle(), "企业微信");
    }
}
