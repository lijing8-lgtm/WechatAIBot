// uia_send.rs — α″ 支柱③ (老板 9/10 拍板: "点发送按钮", 媒体路径消灭全局 Enter)
//
// 微信窗口 Drop 素材后, 输入区出现待发送预览, 传统自动化用全局 Enter 提交 —
//   Enter 是全局按键, 焦点竞争窗口内会替老板在 ZCode/别的应用里提交输入 (9/9~9/10 卡死根因)。
//   UIA InvokePattern 直接按微信进程里的「发送」按钮: 零按键、零全局焦点假设。
//
// 探测路径 (两级):
//   1) 精确: ControlType=Button && Name="发送"
//   2) 宽松: 枚举全部 Button, 名字含"发送" (Qt 按钮常带助记符, 如 "发送(S)")
//
// 线程安全: UIA 调用可能因目标窗口挂死 → 隔离线程 + 硬超时 (A45 同款模式, 调用方永不拖死)。

use std::time::Duration;

use windows::core::{Interface, VARIANT};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern, TreeScope_Descendants,
    UIA_ButtonControlTypeId, UIA_ControlTypePropertyId, UIA_InvokePatternId, UIA_NamePropertyId,
};

/// UIA 探测硬上限 (毫秒) — 超时视为按钮不可达, 上层走降级回报 (不盲发)
const UIA_HARD_TIMEOUT_MS: u64 = 3000;

/// HWND 非 Send — 以裸指针 isize 过线程边界 (窗口句柄本质是内核对象地址, 跨线程使用合法)
struct SendHwnd(isize);
unsafe impl Send for SendHwnd {}

/// 在 root_hwnd 子树里找「发送」按钮并 Invoke。
/// Ok(true)=已 Invoke; Ok(false)=树可达但没有启用的发送按钮; Err=异常 (含超时)。
pub fn invoke_send_button(root_hwnd: HWND) -> Result<bool, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<bool, String>>();
    let hwnd_raw = SendHwnd(root_hwnd.0 as isize);
    let spawned = std::thread::Builder::new()
        .name("uia-send".into())
        .spawn(move || {
            let _ = tx.send(invoke_send_button_isolated(HWND(hwnd_raw.0 as _)));
        });
    if spawned.is_err() {
        return Err("UIA 隔离线程创建失败".into());
    }
    match rx.recv_timeout(Duration::from_millis(UIA_HARD_TIMEOUT_MS)) {
        Ok(r) => r,
        Err(_) => Err(format!(
            "UIA 发送按钮探测硬超时 ({}ms) — 微信窗口无响应",
            UIA_HARD_TIMEOUT_MS
        )),
    }
}

fn invoke_send_button_isolated(root_hwnd: HWND) -> Result<bool, String> {
    // 隔离线程自行初始化 COM (STA: UIA 客户端要求套间线程)
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_err() && hr.0 != -2147417850i32 {
        // RPC_E_CHANGED_MODE (-2147417850): 本线程已按其他模型初始化, 继续用
        return Err(format!("CoInitializeEx err={:?}", hr));
    }
    let owned_com = hr.is_ok();
    let r = invoke_send_button_com(root_hwnd);
    if owned_com {
        unsafe { CoUninitialize() };
    }
    r
}

fn invoke_send_button_com(root_hwnd: HWND) -> Result<bool, String> {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance UIA: {:?}", e))?;
        let root = automation
            .ElementFromHandle(root_hwnd)
            .map_err(|e| format!("ElementFromHandle({:?}): {:?}", root_hwnd.0, e))?;

        let btn_var = VARIANT::from(UIA_ButtonControlTypeId.0);
        let btn_cond = automation
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &btn_var)
            .map_err(|e| format!("CreatePropertyCondition(controltype): {:?}", e))?;

        // 一级: Name 精确 = "发送"
        let name_var = VARIANT::from("发送");
        let name_cond = automation
            .CreatePropertyCondition(UIA_NamePropertyId, &name_var)
            .map_err(|e| format!("CreatePropertyCondition(name): {:?}", e))?;
        let and_cond = automation
            .CreateAndCondition(&name_cond, &btn_cond)
            .map_err(|e| format!("CreateAndCondition: {:?}", e))?;
        if let Ok(button) = root.FindFirst(TreeScope_Descendants, &and_cond) {
            match invoke_pattern(&button) {
                Ok(()) => return Ok(true),
                Err(e) => crate::runtime_log::warn(&format!(
                    "[uia] 「发送」按钮 Invoke 失败, 走宽松枚举: {}", e
                )),
            }
        }

        // 二级: 枚举全部 Button, 名字含 "发送" (助记符/变体)
        match root.FindAll(TreeScope_Descendants, &btn_cond) {
            Ok(all) => {
                let count = all.Length().unwrap_or(0);
                for i in 0..count {
                    let el = match all.GetElement(i) {
                        Ok(e) => e,
                        Err(_) => continue,
                    };
                    let name = el.CurrentName().unwrap_or_default().to_string();
                    if name.contains("发送") {
                        match invoke_pattern(&el) {
                            Ok(()) => {
                                crate::runtime_log::info(&format!(
                                    "[uia] 宽松命中按钮 Name='{}' → Invoke OK", name
                                ));
                                return Ok(true);
                            }
                            Err(e) => crate::runtime_log::warn(&format!(
                                "[uia] 按钮 Name='{}' Invoke 失败: {}", name, e
                            )),
                        }
                    }
                }
                crate::runtime_log::warn(&format!(
                    "[uia] 未找到「发送」按钮 (Button 总数 {})", count
                ));
            }
            Err(e) => crate::runtime_log::warn(&format!("[uia] FindAll(Button) 失败: {:?}", e)),
        }
        Ok(false)
    }
}

/// 取元素的 InvokePattern 并按下
fn invoke_pattern(el: &IUIAutomationElement) -> Result<(), String> {
    unsafe {
        let unk = el
            .GetCurrentPattern(UIA_InvokePatternId)
            .map_err(|e| format!("GetCurrentPattern(Invoke): {:?}", e))?;
        let invoke: IUIAutomationInvokePattern = unk
            .cast()
            .map_err(|e| format!("cast InvokePattern: {:?}", e))?;
        invoke.Invoke().map_err(|e| format!("Invoke: {:?}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 纯逻辑可测部分: 非法 hwnd 必须返回 Err (不能 panic, 不能挂死调用线程)
    #[test]
    fn invoke_send_button_invalid_hwnd_is_err_not_hang() {
        let t0 = std::time::Instant::now();
        let r = invoke_send_button(HWND(std::ptr::null_mut()));
        let ms = t0.elapsed().as_millis() as u64;
        assert!(r.is_err(), "null hwnd 必须 Err, got {:?}", r);
        assert!(ms < UIA_HARD_TIMEOUT_MS + 2000, "必须在硬超时内返回, 实测 {}ms", ms);
    }
}
