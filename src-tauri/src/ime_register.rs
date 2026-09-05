// v5.5.5 客户机「微客 AI 输入」TSF 输入法自注册 (老板 9/5: 安装包必须带输入法)
//
// 根因 (两处, 缺一不可 — TSF 通道历史上 0 次成功):
//   1. 安装包只拷 WechatAIBotIme64.dll 从不注册 — 只有老板手动 regsvr32 过的机器
//      才有输入法; 客户机永远 "管道不可达 → fallback 剪贴板"
//   2. tsf_client 连裸管道名, DLL 端实际是 WechatAIBotImeSubmit-<PID>-<TID>
//      (tsf_client.rs 同步修)
//
// 注册机制 (tsf-ime/src/registry.cpp): DllRegisterServer 全写 HKCU
//   (Software\Classes\CLSID\{A5A433DA-...} + CTF 语言 profile + 键盘 category),
//   per-user 免提权。regsvr32 本质 = LoadLibraryW + 调 DllRegisterServer,
//   我们在进程内直接做, 不拉外部进程。
//
// 策略:
//   1. 启动后台线程 ensure_registered(): 注册表 InprocServer32 已指向本目录 DLL → 跳过;
//      否则注册 (幂等; 路径漂移=升级/搬目录 自动重注册)
//   2. 发送遇 "未注册/未加载" → selfheal 节流重试 (10s)
//   3. NSIS 安装段 regsvr32 /s 双保险 (单用户机器装完即生效)

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, FreeLibrary, HWND};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// CLSID (tsf-ime/src/guids.h CLSID_WechatAIBotTextService) — InprocServer32 注册点
const INPROC_KEY: &str =
    r"Software\Classes\CLSID\{A5A433DA-FADE-416A-A17F-9C0E57975F14}\InprocServer32";
const DLL_NAME: &str = "WechatAIBotIme64.dll";

/// 发送失败自愈节流 (秒) — 提权注册可能弹 UAC, 60s 内绝不反复折腾
static LAST_SELFHEAL: AtomicI64 = AtomicI64::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 本安装目录下的 TSF DLL
fn bundled_dll_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join(DLL_NAME);
    p.is_file().then_some(p)
}

/// 注册表里烘焙的 DLL 绝对路径 (DllRegisterServer 写入); 未注册 → None
fn registered_dll_path() -> Option<String> {
    unsafe {
        let sub = wide(INPROC_KEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey)
            != ERROR_SUCCESS
        {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut cb = (buf.len() * 2) as u32;
        let r = RegQueryValueExW(
            hkey,
            PCWSTR::null(), // 默认值
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut cb),
        );
        let _ = RegCloseKey(hkey);
        if r != ERROR_SUCCESS || cb < 2 {
            return None;
        }
        let len = ((cb as usize) / 2).min(buf.len());
        let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

/// 进程内调用 DLL 的 DllRegisterServer (regsvr32 等价, per-user HKCU 免提权)
fn call_dll_register_server(dll: &PathBuf) -> Result<(), String> {
    let path_w = wide(&dll.to_string_lossy());
    unsafe {
        let module = LoadLibraryW(PCWSTR(path_w.as_ptr()))
            .map_err(|e| format!("LoadLibraryW({}): {e}", dll.display()))?;
        let proc = GetProcAddress(module, PCSTR(b"DllRegisterServer\0".as_ptr()));
        let hr = match proc {
            Some(f) => {
                let f: unsafe extern "system" fn() -> i32 = std::mem::transmute(f);
                f()
            }
            None => {
                let _ = FreeLibrary(module);
                return Err("DLL 缺少 DllRegisterServer 导出".into());
            }
        };
        let _ = FreeLibrary(module);
        if hr != 0 {
            return Err(format!("DllRegisterServer hr=0x{hr:08X}"));
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum RegOutcome {
    /// 注册表已指向本目录 DLL, 无动作
    AlreadyOk,
    /// 本次新注册 (之前未注册或路径漂移已纠正)
    NewlyRegistered,
}

/// 确保本目录的 TSF DLL 已按 per-user 注册 (幂等, 只做进程内注册, 不提权)
pub fn ensure_registered() -> Result<RegOutcome, String> {
    let dll = bundled_dll_path().ok_or("安装目录缺少 WechatAIBotIme64.dll")?;
    let want = dll.to_string_lossy().to_string();
    if let Some(have) = registered_dll_path() {
        if have.eq_ignore_ascii_case(&want) {
            return Ok(RegOutcome::AlreadyOk);
        }
    }
    call_dll_register_server(&dll)?;
    match registered_dll_path() {
        Some(have) if have.eq_ignore_ascii_case(&want) => Ok(RegOutcome::NewlyRegistered),
        other => Err(format!("注册后 InprocServer32 异常: {other:?}")),
    }
}

/// 提权版自注册: in-process 失败 → ShellExecuteW runas 拉起 regsvr32 (可能弹一次 UAC)
/// 仅用于发送链路自愈; 启动路径用 ensure_registered (绝不弹窗)
pub fn ensure_registered_elevated() -> Result<RegOutcome, String> {
    let dll = bundled_dll_path().ok_or("安装目录缺少 WechatAIBotIme64.dll")?;
    let want = dll.to_string_lossy().to_string();
    if let Some(have) = registered_dll_path() {
        if have.eq_ignore_ascii_case(&want) {
            return Ok(RegOutcome::AlreadyOk);
        }
    }
    // 先试进程内 (管理员身份运行时本来就能成, 不弹窗)
    let inproc_err = call_dll_register_server(&dll).is_err();
    if let Some(have) = registered_dll_path() {
        if have.eq_ignore_ascii_case(&want) {
            return Ok(RegOutcome::NewlyRegistered);
        }
    }
    if inproc_err {
        // 非提权进程实测 E_FAIL (0x80004005) — 需要管理员令牌
        spawn_elevated_regsvr32(&dll)?;
        // 等 regsvr32 跑完 (UAC 同意后 1-3s), 轮询注册表
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if let Some(have) = registered_dll_path() {
                if have.eq_ignore_ascii_case(&want) {
                    return Ok(RegOutcome::NewlyRegistered);
                }
            }
        }
        return Err("提权 regsvr32 后注册表仍未指向本目录 (用户取消 UAC 或失败)".into());
    }
    Err("进程内注册执行了但注册表未生效".into())
}

/// ShellExecuteW "runas" 拉起 regsvr32 /s (提权; 用户取消 UAC 时返回值 <=32)
fn spawn_elevated_regsvr32(dll: &PathBuf) -> Result<(), String> {
    unsafe {
        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        let file: Vec<u16> = "regsvr32.exe\0".encode_utf16().collect();
        let params: Vec<u16> = format!("/s \"{}\"\0", dll.display())
            .encode_utf16()
            .collect();
        let hr = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        );
        if (hr.0 as usize) <= 32 {
            return Err(format!("ShellExecuteW runas 失败 (code={:#x})", hr.0 as usize));
        }
    }
    Ok(())
}

/// 启动后台注册 (不阻塞启动; 新注册/失败 WARN 落日志供验收)
pub fn boot_register() {
    let _ = std::thread::Builder::new()
        .name("ime-register".into())
        .spawn(|| match ensure_registered() {
            Ok(RegOutcome::AlreadyOk) => {}
            Ok(RegOutcome::NewlyRegistered) => {
                crate::runtime_log::warn(
                    "[ime-reg] 「微客 AI 输入」输入法已注册 (per-user) — TSF 键盘通道可用",
                );
            }
            Err(e) => {
                crate::runtime_log::warn(&format!(
                    "[ime-reg] 输入法注册失败: {e} → 发送走剪贴板兜底"
                ));
            }
        });
}

/// 发送遇 "管道不可达" 后的自愈: 只对未注册类错误尝试注册, 且真注册成功才值得重试
/// 用提权版 (in-process DllRegisterServer 实测非提权进程 E_FAIL — TSF TIP/category
/// 注册需要管理员令牌; 安装器已注册的客户机走不到这里)
pub fn selfheal_after_transport_error(err: &str) -> bool {
    if !(err.contains("未注册") || err.contains("未加载")) {
        return false;
    }
    let now = now_unix();
    if now - LAST_SELFHEAL.load(Ordering::Relaxed) < 60 {
        return false;
    }
    LAST_SELFHEAL.store(now, Ordering::Relaxed);
    match ensure_registered_elevated() {
        Ok(RegOutcome::NewlyRegistered) => {
            crate::runtime_log::warn("[ime-reg] 发送时发现输入法未注册 → 已自注册 (提权), 重试 TSF 通道");
            true
        }
        Ok(RegOutcome::AlreadyOk) => false,
        Err(e) => {
            crate::runtime_log::warn(&format!("[ime-reg] 自愈注册失败: {e} → 本条走剪贴板兜底"));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inproc_key_matches_guids_h() {
        assert!(INPROC_KEY.contains("{A5A433DA-FADE-416A-A17F-9C0E57975F14}"));
        assert!(INPROC_KEY.starts_with("Software\\Classes\\CLSID\\"));
    }
}
