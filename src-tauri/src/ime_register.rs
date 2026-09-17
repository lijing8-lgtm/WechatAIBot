// v5.5.5 客户机「微客 AI 输入」TSF 输入法自注册 (老板 9/5: 安装包必须带输入法)
//
// 根因 (两处, 缺一不可 — TSF 通道历史上 0 次成功):
//   1. 安装包只拷 WechatAIBotIme64.dll **从不注册** (Tauri NSIS currentUser 模式,
//      生成的 installer.nsi 里没有任何 regsvr32 调用) → 客户机永远"管道不可达"
//   2. tsf_client 连裸管道名, DLL 端实际是 WechatAIBotImeSubmit-<PID>-<TID>
//      (tsf_client.rs 同步修)
//
// 注册分两半 (v5.8.9 拆清, 依据 tsf-ime/src/registry.cpp + guids.h + 实读注册表):
//   ① HKCU COM 指向  `Software\Classes\CLSID\{CLSID}\InprocServer32` = DLL 路径 + ThreadingModel
//      → **免提权**, 由 `write_com_registration` 写 (逐条复刻 DLL 侧 RegisterComServer 的写入内容,
//        但**不含**它那句破坏性的 RegDeleteTree —— 那句正是 9/6 "跑一次注册反而变未注册" 的根源)
//   ② 机器级 CTF 语言档案 `HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID}\...` (只含 CLSID/GUID, 无路径)
//      → 需管理员; 只写**常量注册表数据**, 见 `register_ctf_profile_elevated`
//
// 策略:
//   1. 启动后台线程 ensure_registered(): 写 ①; 缺 ② 时只 WARN (**启动路径绝不弹 UAC**)
//   2. 发送遇 "未注册/未加载" → selfheal 节流重试 (10s); 缺 ② 才请求一次管理员 (限流 10 分钟)
//   3. ⚠ 旧版本这里是 "runas regsvr32 本目录 DLL" —— 等于让管理员 LoadLibrary 用户可写文件,
//      是一个真提权漏洞; v5.8.9 已彻底换掉 (见 register_ctf_profile_elevated 注释)

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// CLSID (tsf-ime/src/guids.h CLSID_WechatAIBotTextService) — InprocServer32 注册点
const INPROC_KEY: &str =
    r"Software\Classes\CLSID\{A5A433DA-FADE-416A-A17F-9C0E57975F14}\InprocServer32";
const DLL_NAME: &str = "WechatAIBotIme64.dll";

// ══════════════════════════════════════════════════════════════════════════════
// v5.8.9 根治: 机器级 CTF 语言档案改为「**只写注册表数据**」, 不再提权执行我们的 DLL
//
// 事实依据 (三方一致, 逐条核对):
//   ① tsf-ime/src/registry.cpp — RegisterComServer / RegisterLanguageProfile /
//      RegisterKeyboardCategory (看它究竟写了什么)
//   ② tsf-ime/src/guids.h — CLSID / PROFILE GUID / LANGID 0x0804 / 显示名
//   ③ 本机一处**已验证可用**的注册表现场 (实读 HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID})
//
// 关键事实: 这套机器级注册**只含 CLSID 与 GUID, 不含任何 DLL 路径**。
//   DLL 路径存在 HKCU\Software\Classes\CLSID\{...}\InprocServer32 —— 免提权即可写。
//   ⇒ "提权"唯一必须做的事, 就是写下面这几组**常量数据**。
//
// 修复前的做法是 `runas regsvr32 "<安装目录>\WechatAIBotIme64.dll"`, 而安装目录在
//   `%LOCALAPPDATA%` = **同用户可写** → 等于让管理员去 LoadLibrary 一个攻击者可随时替换的
//   文件: 本机已有用户级代码执行的人, 替换该 DLL 后等我们自愈弹一次 UAC, 点"是"就拿到管理员。
//
// 修复后: 被提权执行的只有 `%SystemRoot%\System32\cmd.exe` → `System32\reg.exe`,
//   参数全是我们代码里的常量 (无 DLL 路径、无用户输入、**不落任何临时脚本文件**),
//   提权面从"执行代码"降为"写数据" —— 攻击者替换 DLL 再也拿不到提权收益。
// ══════════════════════════════════════════════════════════════════════════════
const CLSID_IME: &str = "{A5A433DA-FADE-416A-A17F-9C0E57975F14}";
const CLSID_KEY: &str = r"Software\Classes\CLSID\{A5A433DA-FADE-416A-A17F-9C0E57975F14}";
const IME_DISPLAY_NAME: &str = "微客 AI 输入";
const PROFILE_GUID: &str = "{E7CBEB67-C058-48CA-B5D9-F13037B8E194}";
/// GUID_TFCAT_TIP_KEYBOARD / GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT / GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT
const CTF_CATEGORIES: [&str; 3] = [
    "{34745C63-B2F0-4784-8B67-5E12C8701A31}",
    "{13A016DF-560B-46CD-947A-4C3AF1E0E35D}",
    "{25504FB4-7BAB-4BC1-9C69-CF81890F0EF5}",
];
const TIP_ROOT: &str = r"HKLM\SOFTWARE\Microsoft\CTF\TIP";
const TIP_ROOT_SUB: &str = r"SOFTWARE\Microsoft\CTF\TIP";
const LANG_PROFILE_SUBKEY: &str = "0x00000804"; // LANGID 0x0804 (zh-CN)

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

/// 机器级语言档案是否已就位 (只读 HKLM; 不写、不提权)。
/// 判据 = `HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID}\LanguageProfile\0x00000804\{PROFILE_GUID}` 存在
/// (即 Windows 真能把本输入法列出来给应用加载)。
fn ctf_profile_registered() -> bool {
    let sub = format!(
        "{}\\{}\\LanguageProfile\\{}\\{}",
        TIP_ROOT_SUB, CLSID_IME, LANG_PROFILE_SUBKEY, PROFILE_GUID
    );
    unsafe {
        let sub_w = wide(&sub);
        let mut hkey = HKEY::default();
        let r = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sub_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        );
        if r == ERROR_SUCCESS {
            let _ = RegCloseKey(hkey);
            true
        } else {
            false
        }
    }
}

/// 写 HKCU 的 COM 注册三件套 (逐条复刻 DLL 侧 `RegisterComServer` 的写入内容)。
///   ① `CLSID\(默认)` = 显示名
///   ② `CLSID\InprocServer32\(默认)` = DLL 路径
///   ③ `CLSID\InprocServer32\ThreadingModel` = "Apartment"
/// **不含** DLL 侧那句破坏性的 `RegDeleteTreeW(HKCU, CLSID)` —— 这正是 9/6 记过的
/// "非提权跑 DllRegisterServer → profile 失败 → 自己把 HKCU COM 键删净 → TSF 通道整个死掉" 的根源。
/// 免提权, 幂等。
fn write_com_registration(dll: &PathBuf) -> Result<(), String> {
    // 小工具: 写入 REG_SZ 值 (含 NUL 结尾)
    unsafe fn set_sz(hkey: HKEY, name: Option<&[u16]>, value: &str) -> windows::core::Result<()> {
        let v = wide(value);
        let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
        let n = name.map(|s| PCWSTR(s.as_ptr())).unwrap_or(PCWSTR::null());
        let r = RegSetValueExW(hkey, n, 0, REG_SZ, Some(bytes));
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(windows::core::Error::from_win32())
        }
    }
    unsafe fn create(hkey_root: HKEY, sub: &str) -> Result<HKEY, String> {
        let sub_w = wide(sub);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            hkey_root,
            PCWSTR(sub_w.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        ) != ERROR_SUCCESS
        {
            return Err(format!("RegCreateKeyExW 失败: {}", sub));
        }
        Ok(hkey)
    }
    unsafe {
        let hk = create(HKEY_CURRENT_USER, CLSID_KEY)?;
        let r1 = set_sz(hk, None, IME_DISPLAY_NAME);
        let _ = RegCloseKey(hk);
        r1.map_err(|e| format!("写 CLSID 显示名失败: {e}"))?;

        let hk2 = create(HKEY_CURRENT_USER, INPROC_KEY)?;
        let r2 = set_sz(hk2, None, &dll.to_string_lossy());
        let tm_name = wide("ThreadingModel");
        let r3 = set_sz(hk2, Some(&tm_name[..tm_name.len() - 1]), "Apartment");
        let _ = RegCloseKey(hk2);
        r2.map_err(|e| format!("写 InprocServer32 失败: {e}"))?;
        r3.map_err(|e| format!("写 ThreadingModel 失败: {e}"))?;
    }
    Ok(())
}

/// v5.6.0 审计 E-1 (老板 9/6): 直接把 HKCU InprocServer32 默认值改指本目录 DLL。
/// COM 指向本身只是 HKCU 一个注册表值 (免提权必成); 旧自愈依赖完整 DllRegisterServer,
/// 非提权进程 E_FAIL → 漂移 (如生产机曾指向 C:\build_tmp 废弃目录) 永久滞留。
/// v5.8.9: 本函数保留为**纯读回核对**用的旧接口 (写入口已统一到 write_com_registration)。
#[allow(dead_code)]
#[derive(Debug, PartialEq, Eq)]
pub enum RegOutcome {
    /// 注册表已指向本目录 DLL 且机器级档案就位, 无动作
    AlreadyOk,
    /// 本次新注册 (之前未注册或路径漂移已纠正)
    NewlyRegistered,
}

/// 确保本目录的 TSF DLL 已注册 (幂等)。
///
/// v5.8.9: 拆成两件互不干扰的事 ——
///   ① HKCU COM 指向 (免提权, 必成): 由 `write_com_registration` 写全三件套
///   ② 机器级 CTF 语言档案 (需管理员): **启动路径绝不提权/绝不弹窗**, 只记 WARN;
///      真正需要时由发送链路的 `ensure_registered_elevated` 请求一次 (仅首次, 全机生效)
/// 不再调用 DLL 的 DllRegisterServer: 它在非管理员下必然失败, 且**失败时会删掉 HKCU COM 键**
/// (9/6 实测: 先写后跑 → 键被删净 → 反而变成未注册), 是个净负收益的调用。
pub fn ensure_registered() -> Result<RegOutcome, String> {
    let dll = bundled_dll_path().ok_or("安装目录缺少 WechatAIBotIme64.dll")?;
    let want = dll.to_string_lossy().to_string();
    let changed = !matches!(registered_dll_path(), Some(h) if h.eq_ignore_ascii_case(&want));
    write_com_registration(&dll)?;
    if !ctf_profile_registered() {
        // v5.9.3 (老板 9/17 拍板): 运行期绝不自动弹 UAC — 缺机器级档案只记日志,
        //   发送走剪贴板兜底照常工作; 启用改由用户显式操作 (设置页按钮 / 安装器说明窗)
        crate::runtime_log::warn(
            "[ime] 拟人输入引擎未启用 (系统输入法档案缺失) → 本条走粘贴方式发送, 不影响回复; \
             想启用请打开软件设置页点「启用拟人输入」(只需确认一次, 之后永久生效)",
        );
    }
    match registered_dll_path() {
        Some(have) if have.eq_ignore_ascii_case(&want) => Ok(if changed {
            RegOutcome::NewlyRegistered
        } else {
            RegOutcome::AlreadyOk
        }),
        other => Err(format!("注册后 InprocServer32 异常: {other:?}")),
    }
}

/// 发送链路自愈用的完整注册 (可能请求一次管理员权限; 启动路径绝不用它)。
///
/// v5.8.9 根治后语义:
///   ① HKCU COM 指向 — 免提权, **任何出口之前都先写好** (保证"最差也只是没升级注册")
///   ② 机器级 CTF 语言档案 — 缺失才请求一次管理员, 且只写常量注册表数据 (见上方说明)
pub fn ensure_registered_elevated() -> Result<RegOutcome, String> {
    let dll = bundled_dll_path().ok_or("安装目录缺少 WechatAIBotIme64.dll")?;
    let want = dll.to_string_lossy().to_string();
    let profile_before = ctf_profile_registered();

    // ② 机器级档案 (只有缺失时才提权; 已就位则完全不碰 UAC)
    let mut elev_err: Option<String> = None;
    if !profile_before {
        match register_ctf_profile_elevated() {
            Ok(()) => {
                // 读回核验 (动作必须读回): 等注册表生效, 最多 3s
                for _ in 0..10 {
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    if ctf_profile_registered() {
                        break;
                    }
                }
            }
            Err(e) => elev_err = Some(e),
        }
    }

    // ① HKCU COM 指向: 免提权必成, 放在提权之后写, 避免被任何失败路径留下的残留覆盖
    write_com_registration(&dll)?;
    if !matches!(registered_dll_path(), Some(h) if h.eq_ignore_ascii_case(&want)) {
        return Err(format!(
            "COM 指向写入后仍不符: {:?}",
            registered_dll_path()
        ));
    }

    if !ctf_profile_registered() {
        return Err(match elev_err {
            Some(e) => format!("机器级输入法档案缺失且提权注册失败 ({e}); COM 指向已补回, TSF 暂不可用"),
            None => "机器级输入法档案仍未就位 (可能取消了 UAC 授权); COM 指向已补回".into(),
        });
    }
    Ok(if profile_before {
        RegOutcome::AlreadyOk
    } else {
        RegOutcome::NewlyRegistered
    })
}

/// 生成 `reg.exe add` 常量操作序列 (纯函数, 可单测)。
///
/// 抽成纯函数的原因: 这是整个根治里**最容易写错**的一环 —— 多写一个键/少写一个键都会让
/// TSF 静默失效, 而"静默失效"在真机上很难发现。单测把它逐字符锁死,
/// 并与本机一处**已验证可用**的注册表现场逐键比对过 (7 个叶子键, 无缺失无多余)。
fn ctf_reg_add_ops() -> Vec<String> {
    let mut ops: Vec<String> = Vec::with_capacity(8);
    ops.push(format!(
        "reg add {}\\{} /v Enable /t REG_DWORD /d 1 /f",
        TIP_ROOT, CLSID_IME
    ));
    for cat in CTF_CATEGORIES {
        ops.push(format!(
            "reg add {}\\{}\\Category\\Category\\{}\\{} /f",
            TIP_ROOT, CLSID_IME, cat, CLSID_IME
        ));
        ops.push(format!(
            "reg add {}\\{}\\Category\\Item\\{}\\{} /f",
            TIP_ROOT, CLSID_IME, CLSID_IME, cat
        ));
    }
    ops.push(format!(
        "reg add {}\\{}\\LanguageProfile\\{}\\{} /f",
        TIP_ROOT, CLSID_IME, LANG_PROFILE_SUBKEY, PROFILE_GUID
    ));
    ops
}

/// 提权**只写**机器级 CTF 语言档案的注册表数据 (v5.8.9 根治, 取代旧的 runas regsvr32)。
///
/// 为什么必须换掉 regsvr32: 本程序装在 `%LOCALAPPDATA%\微客AI助手` —— **同用户可写**。
///   `runas regsvr32 "<安装目录>\WechatAIBotIme64.dll"` 等于请管理员去 LoadLibrary 一个
///   攻击者可随时替换的文件: 本机已有用户级代码执行的人, 替换 DLL 后等我们自愈弹一次 UAC,
///   用户点"是"就把管理员交出去。而机器级注册实际只需要写下面这些**常量数据** (里面没有 DLL 路径)。
///
/// 现在被提权执行的只有 `%SystemRoot%\System32\cmd.exe` → `System32\reg.exe`, 参数全部来自
///   本文件的常量 —— 无用户输入、无 DLL 路径、**不落任何临时脚本文件**
///   (落脚本 = 让管理员执行一个用户可写文件 = 又把洞打开, 所以命令一律走命令行常量)。
///   ⇒ 提权面从"执行代码"降为"写数据": 攻击者替换我们的 DLL 不再获得任何提权收益。
///
/// 限流: 这条链路在"TSF 管道不可达"时会被自愈触发, 每次都弹 UAC 既烦又会把用户训练成无脑点"是";
///   每进程 10 分钟最多真正提权一次, 其余直接返 Err (上层走"COM 指向已补回"的降级路径)。
fn register_ctf_profile_elevated() -> Result<(), String> {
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

    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let cmd = PathBuf::from(&sysroot).join("System32").join("cmd.exe");
    if !cmd.is_file() {
        return Err(format!("系统 cmd.exe 不存在: {}", cmd.display()));
    }

    // 常量操作序列: 与 tsf-ime/src/registry.cpp 的 RegisterLanguageProfile /
    //   RegisterKeyboardCategory 写入内容逐条对应, 并与**本机一处已验证可用**的注册表现场
    //   (HKLM\SOFTWARE\Microsoft\CTF\TIP\{CLSID}) 逐键核对过。
    //   键路径不含空格 → 无需内层引号, 命令行长这样是安全的。
    let ops = ctf_reg_add_ops();
    let script = ops.join(" & ");
    let params = format!("/c \"{}\"", script);

    crate::runtime_log::warn(
        "[ime] 机器级输入法档案缺失 → 请求一次管理员权限写入注册表数据 (不执行本目录任何文件)",
    );
    unsafe {
        let verb = wide("runas");
        let file = wide(&cmd.to_string_lossy());
        let params_w = wide(&params);
        let hr = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params_w.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        );
        if (hr.0 as usize) <= 32 {
            return Err(format!(
                "ShellExecuteW runas 失败 (code={:#x}, 用户取消 UAC?)",
                hr.0 as usize
            ));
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

/// 发送遇 "管道不可达" 后的自愈: 只对未注册类错误尝试**免提权**注册 (HKCU COM 指向)。
/// v5.9.3 (老板 9/17 拍板, 客户投诉"弹管理员权限"根治): 这里**绝不再请求管理员** —
///   旧版走 ensure_registered_elevated → 每台新机首次回复突然弹 UAC, 客户没头没尾被吓到,
///   点"否"后每 10 分钟再弹一次, 反复骚扰。现在: 缺 HKCU 指向能免提权修好就修 (值得重试
///   TSF 通道); 缺机器级档案则记日志走剪贴板兜底, 启用交给用户显式操作
///   (设置页「启用拟人输入」按钮 / 安装完成说明窗, 两处才允许 runas)。
pub fn selfheal_after_transport_error(err: &str) -> bool {
    if !(err.contains("未注册") || err.contains("未加载")) {
        return false;
    }
    let now = now_unix();
    if now - LAST_SELFHEAL.load(Ordering::Relaxed) < 60 {
        return false;
    }
    LAST_SELFHEAL.store(now, Ordering::Relaxed);
    match ensure_registered() {
        Ok(RegOutcome::NewlyRegistered) => {
            crate::runtime_log::warn("[ime-reg] 发送时发现 COM 指向缺失 → 已免提权补注册, 重试 TSF 通道");
            true
        }
        Ok(RegOutcome::AlreadyOk) => false,
        Err(e) => {
            crate::runtime_log::warn(&format!("[ime-reg] 自愈注册失败: {e} → 本条走剪贴板兜底"));
            false
        }
    }
}

/// 设置页状态行用: 拟人输入引擎是否可用。
/// profile_ok=false ⇒ 发送走剪贴板兜底 (能用, 但拟人度低); 用户点「启用」才请求一次管理员。
pub fn engine_status() -> serde_json::Value {
    let want = bundled_dll_path().map(|d| d.to_string_lossy().to_lowercase());
    let have = registered_dll_path().map(|h| h.to_lowercase());
    serde_json::json!({
        "profile_ok": ctf_profile_registered(),
        "com_ok": matches!((&want, &have), (Some(w), Some(h)) if w == h),
    })
}

/// 用户显式点「启用拟人输入」才走到这里 (设置页按钮) — 唯一允许弹 UAC 的运行期入口。
/// 返回人话结果; Err 原样带出 (含"用户取消 UAC"类原因), 前端负责展示成不吓人的话。
pub fn enable_by_user_consent() -> Result<&'static str, String> {
    match ensure_registered_elevated()? {
        RegOutcome::NewlyRegistered => Ok("enabled"),
        RegOutcome::AlreadyOk => Ok("already"),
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

    #[test]
    fn ctf_template_has_exactly_seven_keys_and_no_dll_path() {
        // v5.8.9 根治回归: 提权写入的**必须只有注册表数据** —— 一旦这里混进 DLL 路径,
        //   "提权面从执行代码降为写数据" 这个结论就不成立了, 洞会回来。
        let ops = ctf_reg_add_ops();
        // Enable(1) + 分类×3×2 个形态(6) + LanguageProfile(1) = 8 条命令, 其中 7 个叶子键
        assert_eq!(ops.len(), 8, "命令条数应为 8: {:?}", ops);

        // 不许出现任何 DLL / exe / 安装目录 / 脚本文件字样
        for op in &ops {
            let low = op.to_lowercase();
            assert!(!low.contains(".dll"), "提权命令里不许出现 DLL: {}", op);
            assert!(!low.contains(".exe"), "提权命令里不许出现 exe: {}", op);
            assert!(!low.contains("localappdata"), "不许引用用户可写目录: {}", op);
            assert!(!low.contains(".cmd") && !low.contains(".bat") && !low.contains(".ps1"),
                "不许落/引用脚本文件 (那会被提权执行): {}", op);
            assert!(op.starts_with("reg add HKLM\\SOFTWARE\\Microsoft\\CTF\\TIP\\"),
                "只允许写 CTF TIP 下的键: {}", op);
        }

        // 逐键锁死 (与本机已验证可用的注册表现场一致)
        let script = ops.join(" & ");
        let sid = "{A5A433DA-FADE-416A-A17F-9C0E57975F14}";
        assert!(script.contains(&format!("TIP\\{} /v Enable /t REG_DWORD /d 1 /f", sid)));
        for cat in CTF_CATEGORIES {
            assert!(script.contains(&format!("Category\\Category\\{}\\{} /f", cat, sid)),
                "缺 Category\\Category\\{}\\{}", cat, sid);
            assert!(script.contains(&format!("Category\\Item\\{}\\{} /f", sid, cat)),
                "缺 Category\\Item\\{}\\{}", sid, cat);
        }
        assert!(script.contains(&format!(
            "LanguageProfile\\{}\\{} /f",
            LANG_PROFILE_SUBKEY, PROFILE_GUID
        )));
        // 语言档案的 LANGID 必须是 zh-CN (guids.h kWechatAIBotLangId = 0x0804)
        assert!(script.contains("0x00000804"));
    }
}
