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
    RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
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
/// v5.8.2 (老板 9/12「TSF 必须加入并且使用」): 旧版只认 exe 同目录 → 资源铺在 ime/ 子目录时
///   永远找不到 → 注册失败 → 全量降级剪贴板 (历史铁证 "安装目录缺少 WechatAIBotIme64.dll")。
///   现在按 exe 同目录 → exe\ime\ 顺序找, 找到子目录版本就**顺手复制到 exe 旁**
///   (TSF 的 COM InprocServer32 要求路径稳定, 且升级换目录后老路径会失效)。
pub fn bundled_dll_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let direct = dir.join(DLL_NAME);
    if direct.is_file() {
        return Some(direct);
    }
    let sub = dir.join("ime").join(DLL_NAME);
    if sub.is_file() {
        match std::fs::copy(&sub, &direct) {
            Ok(_) => {
                crate::runtime_log::warn(&format!(
                    "[ime-reg] 已把 ime\\{} 复制到 exe 同目录 ({} 字节)",
                    DLL_NAME,
                    std::fs::metadata(&direct).map(|m| m.len()).unwrap_or(0)
                ));
                return Some(direct);
            }
            Err(e) => {
                crate::runtime_log::warn(&format!("[ime-reg] 复制 DLL 到 exe 目录失败: {e} (仍用子目录版)"));
                return Some(sub);
            }
        }
    }
    None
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

/// v5.6.0 审计 E-1 (老板 9/6): 直接把 HKCU InprocServer32 默认值改指本目录 DLL。
/// COM 指向本身只是 HKCU 一个注册表值 (免提权必成); 旧自愈依赖完整 DllRegisterServer,
/// 非提权进程 E_FAIL → 漂移 (如生产机曾指向 C:\build_tmp 废弃目录) 永久滞留。
/// HKLM CTF TIP 部分装机器已有 (安装器注册过), 缺失场景仍走提权自愈链路。
fn set_registered_dll_path(dll: &PathBuf) -> Result<(), String> {
    unsafe {
        let sub = wide(INPROC_KEY);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        ) != ERROR_SUCCESS
        {
            return Err("RegCreateKeyExW(HKCU InprocServer32) 失败".into());
        }
        let mut val = wide(&dll.to_string_lossy());
        let bytes = std::slice::from_raw_parts(val.as_ptr() as *const u8, val.len() * 2);
        let r = RegSetValueExW(hkey, PCWSTR::null(), 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
        if r != ERROR_SUCCESS {
            return Err(format!("RegSetValueExW: {r:?}"));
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

/// 确保本目录的 TSF DLL 已按 per-user 注册 (幂等, 启动路径绝不弹窗)
/// v5.6.0: 漂移修复改为「直写 HKCU 值」(必成) + 尽力进程内补全; 不再依赖完整 DllRegisterServer
pub fn ensure_registered() -> Result<RegOutcome, String> {
    let dll = bundled_dll_path().ok_or("安装目录缺少 WechatAIBotIme64.dll")?;
    let want = dll.to_string_lossy().to_string();
    match registered_dll_path() {
        Some(have) if have.eq_ignore_ascii_case(&want) => return Ok(RegOutcome::AlreadyOk),
        _ => {}
    }
    // 1) 尽力跑完整 DllRegisterServer (新机器补 CTF TIP 用)。
    //    注意顺序: 非提权下它会在 profile 失败后执行 DeleteComServerRegistration() 删 HKCU COM 键 —
    //    所以直写值必须放在它之后 (实测 9/6: 先写后跑 → 键被删净 → 反变未注册)。
    let _ = call_dll_register_server(&dll);
    // 2) 直写 COM 指向 (免提权, 必成) — 兜底任何删除/漂移 (审计 E-1)
    set_registered_dll_path(&dll)?;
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
        // v5.8.2 P0: ⚠ call_dll_register_server 非提权失败时会**自己把 HKCU COM 键删净**
        //   (DLL 侧 DeleteComServerRegistration, 代码注释 9/6 实测记过)。旧逻辑这条路上
        //   若 UAC 被取消 → 直接 return Err, **注册键保持被删状态** → TSF 通道整个死掉
        //   (探针 9/12 12:16 现场: Notepad 加载不到我们的 TIP, 12 个进程的管道一度全没)。
        //   修: 任何失败出口之前, 一律把直写值补回去 (免提权必成), 保证"最差也只是没升级注册"。
        let elev = spawn_elevated_regsvr32(&dll);
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if let Some(have) = registered_dll_path() {
                if have.eq_ignore_ascii_case(&want) {
                    return Ok(RegOutcome::NewlyRegistered);
                }
            }
        }
        let _ = set_registered_dll_path(&dll);
        if let Err(e) = elev {
            return Err(format!("提权 regsvr32 失败 ({e}) → 已补回 HKCU COM 直写值"));
        }
        return Err("提权 regsvr32 后注册表仍未指向本目录 (用户取消 UAC?) → 已补回 HKCU COM 直写值".into());
    }
    // v5.8.2: 进程内注册"执行了但没生效"同样兜底补写
    let _ = set_registered_dll_path(&dll);
    match registered_dll_path() {
        Some(have) if have.eq_ignore_ascii_case(&want) => Ok(RegOutcome::NewlyRegistered),
        _ => Err("进程内注册执行了但注册表未生效 (已补写 HKCU COM 值)".into()),
    }
}

/// ShellExecuteW "runas" 拉起 regsvr32 /s (提权; 用户取消 UAC 时返回值 <=32)
///
/// v5.8.8 (9/13 P1-12 修复, 两处加固):
///   ① **regsvr32.exe 改用绝对路径**: 原实现传的是裸 `"regsvr32.exe"`, 由 PATH / 当前工作目录
///      解析。而本程序装在 `$LOCALAPPDATA\WechatAIBot-Rust` (NSIS RequestExecutionLevel=user),
///      **同用户可写** —— 目录里 (或 CWD 里) 被放一个同名 exe, 我们就会**主动提权执行它**,
///      用户只看到一次普通 UAC 弹窗。现在固定解析 `%SystemRoot%\System32\regsvr32.exe`
///      并要求它确实存在。
///   ② **提权尝试限流 (每进程 10 分钟一次)**: 这条链路在"TSF 管道不可达"时会被自愈反复触发,
///      每次都弹 UAC。反复弹窗会把用户训练成不看内容就点"是", 等于把①的收益抵消掉。
///      限流后失败出口仍走既有的"补回 HKCU COM 直写值"兜底 (那条路免提权必成),
///      所以功能上最差也只是"没升级注册", 与现状一致。
///
/// ⚠ 残余风险 (需发布流程决策, 非代码可解): 该 DLL **未做代码签名**
///   (实测 `Get-AuthenticodeSignature` = NotSigned), 又位于同用户可写目录 ——
///   本机已能写该目录的攻击者, 仍可在用户批准 UAC 后让代码以管理员身份被加载。
///   根治办法是给 DLL / 安装包做**代码签名** (需证书 + 发布流程改造); 加"本地哈希清单"没用,
///   因为清单本身也躺在同一个可写目录里, 能被一起换掉。
///   这里**不**引入"强制签名校验"的原因: 当前 DLL 未签名, 强制校验会直接打断 TSF 注册链路,
///   属于"修一个隐患引入一个更大故障"。
fn spawn_elevated_regsvr32(dll: &PathBuf) -> Result<(), String> {
    // ② 限流
    static LAST_ELEV: once_cell::sync::Lazy<std::sync::Mutex<Option<std::time::Instant>>> =
        once_cell::sync::Lazy::new(|| std::sync::Mutex::new(None));
    {
        let mut g = LAST_ELEV.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *g {
            if t.elapsed() < std::time::Duration::from_secs(600) {
                crate::runtime_log::warn(
                    "[ime] 距上次提权注册不足 10 分钟, 本轮跳过 (防 UAC 反复弹窗)",
                );
                return Err("提权注册已限流 (10 分钟一次)".into());
            }
        }
        *g = Some(std::time::Instant::now());
    }
    // ① 绝对路径, 杜绝 PATH / CWD 劫持
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let regsvr = PathBuf::from(sysroot).join("System32").join("regsvr32.exe");
    if !regsvr.is_file() {
        return Err(format!("系统 regsvr32 不存在: {}", regsvr.display()));
    }
    unsafe {
        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        let file: Vec<u16> = wide(&regsvr.to_string_lossy());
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
        .spawn(|| {
            // v5.6.0 (9/6): 延迟 30s 再注册 — 老板机装 OPENLESS 语言输入法, 注册瞬间会被其
            //   检测到新 TSF 组件广播 → 触发语音输入自动开启 (弹录音体验差).
            //   等 exe 启动后用户焦点离开安装程序 30s+ 再注册, OPENLESS 已无即时响应窗口.
            std::thread::sleep(std::time::Duration::from_secs(30));
            match ensure_registered() {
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
