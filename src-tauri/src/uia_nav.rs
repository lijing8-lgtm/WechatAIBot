// uia_nav.rs — UIA 通用导航 (零注入改造 2026-12-01, 老板拍板 A: 全套零鼠标注入)
//
// 复用 uia_send.rs 的隔离线程 + 硬超时模式 (目标窗口挂死永不拖死调用方), 提供三类能力:
//   1) select_chat_item: 会话列表项 UIA SelectionItemPattern (替代真实鼠标双击/单击切会话)
//   2) focus_edit:       输入框 UIA SetFocus (键盘焦点在目标进程内部自设, 不抢前台)
//   3) scan_texts:       窗口子树文本扫描 (熔断内容级检测 — 内嵌验证页标题不变, 标题词表漏检,
//                        12-01 风控实测教训)
//
// 探测不到元素一律 Ok(false) → 调用方走 PostMessage 坐标兜底 (zero_inject.rs),
// 绝不 Err 打断主流程 —— UIA 在微信系 Qt 应用上的暴露程度端上差异大, 机会主义升级。

use std::time::Duration;

use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
    IUIAutomationSelectionItemPattern, TreeScope_Descendants,
    UIA_InvokePatternId, UIA_SelectionItemPatternId,
};

/// UIA 探测硬上限 (毫秒) — 会话选择/聚焦是短链路, 同 uia_send 口径
const UIA_HARD_TIMEOUT_MS: u64 = 3000;
/// 全树文本扫描上限 (毫秒) — 子树大 (千级元素), 放宽但必须封顶
const UIA_SCAN_TIMEOUT_MS: u64 = 4500;
/// 文本扫描元素数上限 (防失控子树; 超出截断, 熔断词在验证页通常前几百个元素内)
const UIA_SCAN_MAX_ELEMENTS: usize = 1200;

/// HWND 非 Send — 以裸指针 isize 过线程边界 (窗口句柄本质是内核对象地址, 跨线程使用合法)
struct SendHwnd(isize);
unsafe impl Send for SendHwnd {}

/// 在 root_hwnd 子树里找 Name 含 name_hint 的会话项 (ListItem/TreeItem/TabItem) 并选中。
/// 优先 SelectionItemPattern.Select, 失败降级 InvokePattern。
/// Ok(true)=已选中; Ok(false)=树可达但没命中项; Err=异常 (含超时)。
pub fn select_chat_item(root_hwnd: HWND, name_hint: &str) -> Result<bool, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<bool, String>>();
    let hwnd_raw = SendHwnd(root_hwnd.0 as isize);
    let hint = name_hint.to_string();
    let spawned = std::thread::Builder::new()
        .name("uia-nav-sel".into())
        .spawn(move || {
            let _ = tx.send(select_chat_item_isolated(HWND(hwnd_raw.0 as _), &hint));
        });
    if spawned.is_err() {
        return Err("UIA 隔离线程创建失败".into());
    }
    match rx.recv_timeout(Duration::from_millis(UIA_HARD_TIMEOUT_MS)) {
        Ok(r) => r,
        Err(_) => Err(format!("UIA 会话项探测硬超时 ({}ms)", UIA_HARD_TIMEOUT_MS)),
    }
}

/// 给输入框 (Edit/Document) 设键盘焦点。目标进程内部自设焦点 (屏幕读障软件同款通道)。
/// Ok(true)=已 SetFocus; Ok(false)=树可达但没有可聚焦输入框; Err=异常 (含超时)。
pub fn focus_edit(root_hwnd: HWND) -> Result<bool, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<bool, String>>();
    let hwnd_raw = SendHwnd(root_hwnd.0 as isize);
    let spawned = std::thread::Builder::new()
        .name("uia-nav-focus".into())
        .spawn(move || {
            let _ = tx.send(focus_edit_isolated(HWND(hwnd_raw.0 as _)));
        });
    if spawned.is_err() {
        return Err("UIA 隔离线程创建失败".into());
    }
    match rx.recv_timeout(Duration::from_millis(UIA_HARD_TIMEOUT_MS)) {
        Ok(r) => r,
        Err(_) => Err(format!("UIA 输入框探测硬超时 ({}ms)", UIA_HARD_TIMEOUT_MS)),
    }
}

/// 扫描 root_hwnd 子树全部元素 Name (上限 UIA_SCAN_MAX_ELEMENTS), 原样返回供上层做词表匹配。
/// Err=异常 (含超时); 空串元素已过滤。
pub fn scan_texts(root_hwnd: HWND) -> Result<Vec<String>, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<Vec<String>, String>>();
    let hwnd_raw = SendHwnd(root_hwnd.0 as isize);
    let spawned = std::thread::Builder::new()
        .name("uia-nav-scan".into())
        .spawn(move || {
            let _ = tx.send(scan_texts_isolated(HWND(hwnd_raw.0 as _)));
        });
    if spawned.is_err() {
        return Err("UIA 隔离线程创建失败".into());
    }
    match rx.recv_timeout(Duration::from_millis(UIA_SCAN_TIMEOUT_MS)) {
        Ok(r) => r,
        Err(_) => Err(format!("UIA 文本扫描硬超时 ({}ms)", UIA_SCAN_TIMEOUT_MS)),
    }
}

// ===== 隔离线程内部实现 (自行初始化 COM STA, 同 uia_send 模式) =====

fn com_init() -> Result<bool, String> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_err() && hr.0 != -2147417850i32 {
        return Err(format!("CoInitializeEx err={:?}", hr));
    }
    Ok(hr.is_ok()) // true = 本线程持有 COM, 调用方负责 CoUninitialize
}

fn automation_from(hwnd: HWND) -> Result<(IUIAutomation, IUIAutomationElement), String> {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance UIA: {:?}", e))?;
        let root = automation
            .ElementFromHandle(hwnd)
            .map_err(|e| format!("ElementFromHandle: {:?}", e))?;
        Ok((automation, root))
    }
}

fn select_chat_item_isolated(root_hwnd: HWND, hint: &str) -> Result<bool, String> {
    let owned_com = com_init()?;
    let r = select_chat_item_com(root_hwnd, hint);
    if owned_com {
        unsafe { CoUninitialize() };
    }
    r
}

fn select_chat_item_com(root_hwnd: HWND, hint: &str) -> Result<bool, String> {
    let (automation, root) = automation_from(root_hwnd)?;
    unsafe {
        let true_cond = automation
            .CreateTrueCondition()
            .map_err(|e| format!("CreateTrueCondition: {:?}", e))?;
        let all = root
            .FindAll(TreeScope_Descendants, &true_cond)
            .map_err(|e| format!("FindAll: {:?}", e))?;
        let count = all.Length().unwrap_or(0);
        // 会话列表项候选类型: ListItem=50007, TreeItem=50008, TabItem=50018
        let candidate_types = [50007u32, 50008, 50018];
        for i in 0..count {
            let el = match all.GetElement(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let ct = el.CurrentControlType().map(|t| t.0 as u32).unwrap_or(0);
            if !candidate_types.contains(&ct) {
                continue;
            }
            let name = el.CurrentName().unwrap_or_default().to_string();
            if !name.contains(hint) {
                continue;
            }
            // 优先 SelectionItemPattern (语义正确: 列表选中态), 失败降级 Invoke (按下)
            if let Ok(unk) = el.GetCurrentPattern(UIA_SelectionItemPatternId) {
                if let Ok(sel) = unk.cast::<IUIAutomationSelectionItemPattern>() {
                    match sel.Select() {
                        Ok(()) => {
                            crate::runtime_log::info(&format!("[uia] 会话项 '{}' Selection OK", name));
                            return Ok(true);
                        }
                        Err(e) => crate::runtime_log::warn(&format!("[uia] '{}' Select 失败: {:?}", name, e)),
                    }
                }
            }
            if let Ok(unk) = el.GetCurrentPattern(UIA_InvokePatternId) {
                if let Ok(inv) = unk.cast::<IUIAutomationInvokePattern>() {
                    match inv.Invoke() {
                        Ok(()) => {
                            crate::runtime_log::info(&format!("[uia] 会话项 '{}' Invoke OK", name));
                            return Ok(true);
                        }
                        Err(e) => crate::runtime_log::warn(&format!("[uia] '{}' Invoke 失败: {:?}", name, e)),
                    }
                }
            }
        }
        crate::runtime_log::warn(&format!(
            "[uia] 未命中 Name 含 '{}' 的会话项 (全元素 {} 个) → 上层走 PostMessage 兜底",
            hint, count
        ));
    }
    Ok(false)
}

fn focus_edit_isolated(root_hwnd: HWND) -> Result<bool, String> {
    let owned_com = com_init()?;
    let r = focus_edit_com(root_hwnd);
    if owned_com {
        unsafe { CoUninitialize() };
    }
    r
}

fn focus_edit_com(root_hwnd: HWND) -> Result<bool, String> {
    let (automation, root) = automation_from(root_hwnd)?;
    unsafe {
        // 找 Edit (输入框) 或 Document (富文本区, Qt 控件常挂 Document 类型)
        let true_cond = automation.CreateTrueCondition().map_err(|e| format!("CreateTrueCondition: {:?}", e))?;
        let all = root
            .FindAll(TreeScope_Descendants, &true_cond)
            .map_err(|e| format!("FindAll: {:?}", e))?;
        let count = all.Length().unwrap_or(0);
        for i in 0..count {
            let el = match all.GetElement(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let ct = el.CurrentControlType().map(|t| t.0 as u32).unwrap_or(0);
            // UIA_EditControlTypeId=50004, UIA_DocumentControlTypeId=50030
            if ct != 50004 && ct != 50030 {
                continue;
            }
            if el.SetFocus().is_ok() {
                return Ok(true);
            }
        }
        crate::runtime_log::warn(&format!("[uia] 未找到可聚焦输入框 (全元素 {} 个)", count));
    }
    Ok(false)
}

fn scan_texts_isolated(root_hwnd: HWND) -> Result<Vec<String>, String> {
    let owned_com = com_init()?;
    let r = scan_texts_com(root_hwnd);
    if owned_com {
        unsafe { CoUninitialize() };
    }
    r
}

fn scan_texts_com(root_hwnd: HWND) -> Result<Vec<String>, String> {
    let (automation, root) = automation_from(root_hwnd)?;
    unsafe {
        let true_cond = automation.CreateTrueCondition().map_err(|e| format!("CreateTrueCondition: {:?}", e))?;
        let all = root
            .FindAll(TreeScope_Descendants, &true_cond)
            .map_err(|e| format!("FindAll: {:?}", e))?;
        let count = all
            .Length()
            .unwrap_or(UIA_SCAN_MAX_ELEMENTS as i32)
            .min(UIA_SCAN_MAX_ELEMENTS as i32);
        let mut out = Vec::with_capacity(64);
        for i in 0..count {
            let el = match all.GetElement(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            let name = el.CurrentName().unwrap_or_default().to_string();
            let name = name.trim();
            if !name.is_empty() {
                out.push(name.to_string());
            }
        }
        Ok(out)
    }
}

// ===== 纯逻辑 (可测): 词表匹配 =====

/// 文本集合 × 词表 → 第一个命中的 "文本⟶词"。
/// 纯函数: target.rs 熔断与单测共用, 不碰任何 Win32。
pub fn text_needle_hit(texts: &[String], needles: &[&str]) -> Option<(String, String)> {
    for t in texts {
        for kw in needles {
            if t.contains(kw) {
                return Some((t.clone(), kw.to_string()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_needle_hit_matches_first() {
        let texts = vec![
            "企业微信".to_string(),
            "设备环境异常, 请扫码验证".to_string(),
            "普通会话".to_string(),
        ];
        let hit = text_needle_hit(&texts, &["扫码验证", "环境异常"]).unwrap();
        assert_eq!(hit, ("设备环境异常, 请扫码验证".to_string(), "扫码验证".to_string()));
    }

    #[test]
    fn text_needle_hit_none_when_clean() {
        let texts = vec!["企业微信".to_string(), "张三".to_string()];
        assert!(text_needle_hit(&texts, &["扫码验证", "安全验证"]).is_none());
        assert!(text_needle_hit(&[], &["扫码验证"]).is_none());
        assert!(text_needle_hit(&texts, &[]).is_none());
    }
}
