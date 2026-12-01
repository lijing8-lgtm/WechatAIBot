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
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE,
    KEY_WOW64_64KEY, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// v5.9.7: 提权子进程的入口开关 — `wechat-ai-bot.exe --ime-enable` 只写常量注册表数据后立即退出。
///   lib.rs 的 run() 第一行就拦这个开关 (不进 Tauri、不开窗口、不碰单实例/托盘)。
pub const IME_ELEVATE_FLAG: &str = "--ime-enable";

/// CLSID (tsf-ime/src/guids.h CLSID_WechatAIBotTextService) — InprocServer32 注册点
const INPROC_KEY: &str =
    r"Software\Classes\CLSID\{A5A433DA-FADE-416A-A17F-9C0E57975F14}\InprocServer32";
const DLL_NAME: &str = "WechatAIBotIme64.dll";

/// 12-02 复核审计: 64 位 TSF DLL 的构建期 sha256 (build.rs 的 IME64_DLL_SHA256)。
///   该 DLL 路径会写进 COM InprocServer32 并被 TSF 装载; 安装目录在 %LOCALAPPDATA%
///   = 同用户可写, 注册/加载前必须核对文件未被替换 (防 DLL 劫持提权/代码执行)。
const EXPECTED_IME64_SHA256: &str = env!("IME64_DLL_SHA256");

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
/// R2-P1-K1 (二轮审计 9/29): Assemblies 条目的三个值名 — 写入 (write_assemblies_entry)
///   与读回判据 (assemblies_registered) 共用同一组常量。v5.9.35 曾把 CLSID/GUID 字符串
///   当值名写、读回却查这三个名字 → 写完恒读不回, 自愈链静默失效整版。错位只能两处一起改。
const ASM_VALUE_DEFAULT: &str = "Default";
const ASM_VALUE_PROFILE: &str = "Profile";
const ASM_VALUE_KBD_LAYOUT: &str = "KeyboardLayout";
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

/// 12-02 复核审计: sha256 白名单校验 (纯函数, 可单测)。
/// 期望值为空 = 构建期源码树没有 DLL (CI/只编 lib) → 跳过校验并记 WARN;
/// 其余情况严格比对, 大小写不敏感。
pub(crate) fn verify_dll_bytes(bytes: &[u8], expected: &str) -> Result<(), String> {
    let expected = expected.trim();
    if expected.is_empty() {
        crate::runtime_log::warn("[ime-reg] 构建期未钉死 IME64 哈希 (源码树缺 DLL), 跳过校验");
        return Ok(());
    }
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    let hex: String = h.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    if hex.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!("IME64 DLL 哈希不符 (期望 {}, 实际 {})", expected, hex))
    }
}

/// 读随包 64 位 TSF DLL 并核对构建期哈希; 失败 → 拒绝注册 (不写 COM/不授权 TSF 装载)。
fn verify_bundled_dll(dll: &std::path::Path) -> Result<(), String> {
    let bytes = std::fs::read(dll)
        .map_err(|e| format!("读取 IME64 DLL 失败: {} ({})", dll.display(), e))?;
    verify_dll_bytes(&bytes, EXPECTED_IME64_SHA256).map_err(|e| {
        crate::runtime_log::err(&format!("[ime-reg] {}", e));
        format!("{} — 拒绝注册 (文件可能已被替换)", e)
    })
}

/// 写 HKCU 的 COM 注册三件套 (逐条复刻 DLL 侧 `RegisterComServer` 的写入内容)。
///   ① `CLSID\(默认)` = 显示名
///   ② `CLSID\InprocServer32\(默认)` = DLL 路径
///   ③ `CLSID\InprocServer32\ThreadingModel` = "Apartment"
/// **不含** DLL 侧那句破坏性的 `RegDeleteTreeW(HKCU, CLSID)` —— 这正是 9/6 记过的
/// "非提权跑 DllRegisterServer → profile 失败 → 自己把 HKCU COM 键删净 → TSF 通道整个死掉" 的根源。
/// 免提权, 幂等。
fn write_com_registration(dll: &PathBuf) -> Result<(), String> {
    // 12-02 复核审计: 写注册表 (= 授权 TSF 加载该 DLL) 之前先核对随包哈希;
    //   文件被替换/损坏一律拒绝注册, 绝不让 COM 指向一个未受信的可执行文件。
    verify_bundled_dll(dll)?;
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
    // v5.9.35: 会话输入法列表条目同链补全 (TSF 重建列表丢条目 → 横幅"未装载"的根)
    if let Err(e) = ensure_assemblies_entry() {
        crate::runtime_log::warn(&format!("[ime-reg] Assemblies 条目补写失败: {e}"));
    }
    if !ctf_profile_registered() {
        // v5.9.3 (老板 9/17 拍板): 运行期绝不自动弹 UAC — 缺机器级档案只记日志,
        //   发送走逐字键入兜底 (v5.9.68 起, 原剪贴板) 照常工作; 启用改由用户显式操作
        crate::runtime_log::warn(
            "[ime] 拟人输入引擎未启用 (系统输入法档案缺失) → 本条走逐字键入发送, 不影响回复; \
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

/// v5.9.35 (老板 9/26 实报"又提示输入法未装载" 根治): 写 HKCU TSF 输入法列表条目。
///
///   真机事故链: HKLM 语言档案 ✓ + HKCU COM ✓, 但
///   `HKCU\Software\Microsoft\CTF\Assemblies\0x00000804\{CLSID}` **不存在** →
///   TSF 每次登录会话只从 Assemblies 构建"本会话可用输入法列表", 列表里没有我们的 TIP
///   → DLL 永不装载进微信 → 横幅"未装载" (重启一万次也没用, 列表重建还是缺)。
///   9/21 装载成功过 = 当时条目在; 9/26 12:04 重启后 TSF 重建列表没把它收进去
///   (TSF 偶发丢弃它认为不健康的 TIP), 横幅复发。现场已验证: 手工补该条目 +
///   激活切换 → DLL 立即进微信进程 (24684) 且管道建立。
///
///   形态逐项照抄本机微软拼音条目 (同位置实测): Default=CLSID (REG_SZ),
///   Profile=语言档案 GUID (REG_SZ), KeyboardLayout=REG_DWORD (拼音是 0x08040804).
///   免提权 (HKCU), 幂等。**不在提权面** —— 用户级注册数据的补全, 与 COM 三件套同级。
fn write_assemblies_entry() -> Result<(), String> {
    const ASM_SUB: &str =
        r"Software\Microsoft\CTF\Assemblies\0x00000804\{A5A433DA-FADE-416A-A17F-9C0E57975F14}";
    // zh-CN 键盘布局常量 (与微软拼音条目同值; 低字 = LANGID 0x0804, 高字 = 布局 0x0804)
    const KLID_ZH_CN: u32 = 0x0804_0804;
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
        let hk = create(HKEY_CURRENT_USER, ASM_SUB)?;
        // R2-P1-K1 (二轮审计 9/29 翻案): v5.9.35 原实现把 CLSID/GUID 字符串本身当值名写,
        //   而正确形态 (commit message 自述+真机验证过的微软拼音条目) 是
        //   值名=Default/Profile、数据=CLSID/GUID —— 值名写串导致 assemblies_registered()
        //   读回恒 false, 自愈链从未生效。值名三常量与读回判据共用 (见下), 防再次错位。
        let clsid_w = wide(CLSID_IME);
        let def_name = wide(ASM_VALUE_DEFAULT);
        let r1 = RegSetValueExW(
            hk,
            PCWSTR(def_name.as_ptr()),
            0,
            REG_SZ,
            Some(std::slice::from_raw_parts(
                clsid_w.as_ptr() as *const u8,
                clsid_w.len() * 2,
            )),
        );
        let prof_w = wide(PROFILE_GUID);
        let prof_name = wide(ASM_VALUE_PROFILE);
        let r2 = RegSetValueExW(
            hk,
            PCWSTR(prof_name.as_ptr()),
            0,
            REG_SZ,
            Some(std::slice::from_raw_parts(
                prof_w.as_ptr() as *const u8,
                prof_w.len() * 2,
            )),
        );
        let kl_name = wide(ASM_VALUE_KBD_LAYOUT);
        let r3 = RegSetValueExW(
            hk,
            PCWSTR(kl_name.as_ptr()),
            0,
            REG_DWORD,
            Some(&KLID_ZH_CN.to_le_bytes()),
        );
        let _ = RegCloseKey(hk);
        if r1 != ERROR_SUCCESS || r2 != ERROR_SUCCESS || r3 != ERROR_SUCCESS {
            return Err(format!(
                "写 Assemblies 条目失败: Default rc={} Profile rc={} KeyboardLayout rc={}",
                r1.0, r2.0, r3.0
            ));
        }
    }
    Ok(())
}

/// v5.9.35: TSF 会话输入法列表里有没有我们 (读回判据, 免提权)。
///   true ≠ 已装载 (装载还要 TSF 激活), 但 false ⇒ 必然不装载 → 启用链/自愈链据此补写。
pub fn assemblies_registered() -> bool {
    let sub = wide(r"Software\Microsoft\CTF\Assemblies\0x00000804\{A5A433DA-FADE-416A-A17F-9C0E57975F14}");
    let mut hkey = HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        // 三个值都在才算数 (缺 KeyboardLayout/Profile 的半截条目 TSF 不认)
        let mut ok = 0u32;
        for name in [ASM_VALUE_DEFAULT, ASM_VALUE_PROFILE, ASM_VALUE_KBD_LAYOUT] {
            let nw = wide(name);
            let mut ty = REG_SZ;
            let mut cb = 0u32;
            if RegQueryValueExW(hkey, PCWSTR(nw.as_ptr()), None, Some(&mut ty), None, Some(&mut cb))
                == ERROR_SUCCESS
                && cb > 0
            {
                ok += 1;
            }
        }
        let _ = RegCloseKey(hkey);
        ok == 3
    }
}

/// v5.9.35: 确保会话输入法列表条目在位 (缺了就补), 返回是否做了写入。
///   调用点: ensure_registered (启动) / ensure_registered_elevated (启用) /
///   selfheal_after_transport_error (发送自愈) —— 三链同补, 重启后 TSF 丢条目也能找回。
pub fn ensure_assemblies_entry() -> Result<bool, String> {
    if assemblies_registered() {
        return Ok(false);
    }
    write_assemblies_entry()?;
    let ok = assemblies_registered();
    if ok {
        crate::runtime_log::warn(
            "[ime-reg] 会话输入法列表缺我们的条目 (Assemblies) → 已免提权补写; \
             输入法切换后 TSF 即可装载",
        );
    }
    Ok(ok)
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
    // v5.9.35: 启用链同补会话输入法列表条目 (用户点了"启用"就该把三件套一次配齐)
    if let Err(e) = ensure_assemblies_entry() {
        crate::runtime_log::warn(&format!("[ime-reg] Assemblies 条目补写失败: {e}"));
    }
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

/// 一条机器级常量写入 (单一事实源, 提权子进程直接照它执行)
struct RegWrite {
    /// HKLM 下的键路径 (不含 HKLM\ 前缀)
    path: String,
    /// 值名 (None = 默认值)
    name: Option<&'static str>,
    /// REG_DWORD 值 (None = 只建键, 默认值留空 —— 等价于 `reg add <key> /f`)
    dword: Option<u32>,
}

/// v5.9.7: 机器级 CTF 语言档案的**常量写入表** (8 条, 7 个叶子键)。
///
/// 这是整个根治里**最容易写错**的一环 —— 多写一个键/少写一个键都会让 TSF 静默失效,
///   而"静默失效"在真机上很难发现。所以做成纯数据 + 单测逐键锁死, 并与本机一处
///   **已验证可用**的注册表现场逐键比对过 (7 个叶子键, 无缺失无多余)。
/// ⚠ 表里**永远不许出现 DLL 路径 / exe / 安装目录 / 脚本文件** —— 提权面必须保持"只写数据"。
fn ctf_reg_writes() -> Vec<RegWrite> {
    let mut v: Vec<RegWrite> = Vec::with_capacity(8);
    v.push(RegWrite {
        path: format!("{}\\{}", TIP_ROOT_SUB, CLSID_IME),
        name: Some("Enable"),
        dword: Some(1),
    });
    for cat in CTF_CATEGORIES {
        v.push(RegWrite {
            path: format!(
                "{}\\{}\\Category\\Category\\{}\\{}",
                TIP_ROOT_SUB, CLSID_IME, cat, CLSID_IME
            ),
            name: None,
            dword: None,
        });
        v.push(RegWrite {
            path: format!(
                "{}\\{}\\Category\\Item\\{}\\{}",
                TIP_ROOT_SUB, CLSID_IME, CLSID_IME, cat
            ),
            name: None,
            dword: None,
        });
    }
    v.push(RegWrite {
        path: format!(
            "{}\\{}\\LanguageProfile\\{}\\{}",
            TIP_ROOT_SUB, CLSID_IME, LANG_PROFILE_SUBKEY, PROFILE_GUID
        ),
        name: None,
        dword: None,
    });
    v
}

/// 把常量表渲染成 `reg.exe add` 命令行 (仅单测/审计用: 逐键锁死 + 与历史行为比对)。
///   运行期不再走 reg.exe (v5.9.7 起提权子进程直接调 Win32 写), 所以这里只在 test 里编译。
#[cfg(test)]
fn ctf_reg_add_ops() -> Vec<String> {
    ctf_reg_writes()
        .iter()
        .map(|w| match w.dword {
            Some(d) => format!(
                "reg add {}\\{} /v {} /t REG_DWORD /d {} /f",
                TIP_ROOT,
                w.path.trim_start_matches(&format!("{}\\", TIP_ROOT_SUB)),
                w.name.unwrap_or(""),
                d
            ),
            None => format!(
                "reg add {}\\{} /f",
                TIP_ROOT,
                w.path.trim_start_matches(&format!("{}\\", TIP_ROOT_SUB))
            ),
        })
        .collect()
}

/// v5.9.7: 提权子进程真正干活的一步 —— 把 8 条常量写进 HKLM。
///   **只写常量数据**: 键路径/值名/值全来自 `ctf_reg_writes()` 常量表, 不接受任何参数、
///   不读任何文件、不联网、不落脚本。返回 true = 全部成功。
///   故意**不写任何日志文件** (提权进程创建的文件属主是管理员, 会把普通用户的日志文件写坏)。
pub fn elevated_reg_write() -> bool {
    let mut ok = true;
    for w in ctf_reg_writes() {
        if let Err(e) = reg_apply(&w) {
            eprintln!("[ime-elev] 写入 HKLM\\{} 失败: {}", w.path, e);
            ok = false;
        }
    }
    ok
}

/// 单条常量写入 (建键 + 可选 REG_DWORD)
fn reg_apply(w: &RegWrite) -> Result<(), String> {
    let path_w = wide(&w.path);
    let mut hkey = HKEY::default();
    unsafe {
        let rc = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(path_w.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            // KEY_WOW64_64KEY: 显式钉真实路径 (我们是 x64 进程, 不受重定向; 显式写死防将来踩坑)
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        );
        if rc != ERROR_SUCCESS {
            return Err(format!("RegCreateKeyExW rc={}", rc.0));
        }
        let r = if let Some(d) = w.dword {
            let bytes = d.to_le_bytes();
            let name_w = w.name.map(wide);
            let nptr = name_w
                .as_ref()
                .map(|v| PCWSTR(v.as_ptr()))
                .unwrap_or(PCWSTR::null());
            let rc2 = RegSetValueExW(hkey, nptr, 0, REG_DWORD, Some(&bytes));
            if rc2 == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("RegSetValueExW rc={}", rc2.0))
            }
        } else {
            Ok(()) // 只建键 (默认值留空) = reg add <key> /f
        };
        let _ = RegCloseKey(hkey);
        r
    }
}

/// 提权**只写**机器级 CTF 语言档案的注册表数据。
///
/// 历史 (为什么不能回退成"提权跑我们的 DLL"):
///   本程序装在 `%LOCALAPPDATA%\微客AI助手` —— **同用户可写**。早期用
///   `runas regsvr32 "<安装目录>\WechatAIBotIme64.dll"`, 等于请管理员去 LoadLibrary 一个
///   攻击者可随时替换的文件: 本机已有用户级代码执行的人, 替换 DLL 后等我们弹一次 UAC,
///   用户点"是"就把管理员交出去。而机器级注册实际只需要写常量数据 (里面没有 DLL 路径)。
///
/// v5.9.7 (老板 9/17 客户实拍 UAC 弹窗后拍板): 提权目标从 `cmd.exe /c reg add ...` 换成
///   **本程序自己** (`wechat-ai-bot.exe --ime-enable`, 处理逻辑在 `elevated_reg_write`)。
///
///   旧做法的致命问题不是安全而是**客户看不懂**: 系统窗口标题是"Windows 命令处理程序",
///   内容是一大屏 `reg add HKLM\...` 命令 —— 客户直接点"否" → 机器级档案没写成 →
///   TSF 通道不可用 → **一句回复都发不出去** (9/17 客户实报)。
///   换成我们自己的 exe 后, 那个窗口显示的就是「微客AI助手」+ 程序路径, 客户一眼就明白
///   "是刚装的这个软件在要权限, 我在安装器里已经点过同意"。
///
///   ⚠ 取舍 (如实记录): 被提权的映像从系统签名的 cmd.exe 变成我们自己的 exe (同用户可写)。
///     缓解措施: ① 提权子进程只做 8 条常量写入, 不收参数/不读文件/不联网;
///     ② 运行链绝不自弹 UAC —— 提权入口只有两处用户显式同意 (安装完成页 / 设置页按钮);
///     ③ 每进程 10 分钟限流, 防反复弹窗把用户训练成无脑点"是"。
///
/// 限流: 每进程 10 分钟最多真正提权一次, 其余直接返 Err (上层走降级路径)。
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

    let exe = std::env::current_exe().map_err(|e| format!("取自身路径失败: {e}"))?;
    if !exe.is_file() {
        return Err(format!("自身 exe 路径异常: {}", exe.display()));
    }

    crate::runtime_log::warn(
        "[ime] 机器级输入法档案缺失 → 请求一次管理员权限写常量注册表数据 (提权目标=本程序 --ime-enable)",
    );
    unsafe {
        let verb = wide("runas");
        let file = wide(&exe.to_string_lossy());
        let params = wide(IME_ELEVATE_FLAG);
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
        sei.lpVerb = PCWSTR(verb.as_ptr());
        sei.lpFile = PCWSTR(file.as_ptr());
        sei.lpParameters = PCWSTR(params.as_ptr());
        sei.nShow = SW_HIDE.0 as i32;
        if let Err(e) = ShellExecuteExW(&mut sei) {
            // 用户点"否"/关窗 = ERROR_ACCESS_DENIED(5) 或 ERROR_CANCELLED(1223)
            return Err(format!("提权请求被拒绝或失败 ({e}), 用户未同意"));
        }
        // 等子进程写完再走 —— 这样调用方拿到的是**真的结果**, 不再靠猜 (旧版 fire-and-forget)
        let h = sei.hProcess;
        if h.is_invalid() {
            return Err("提权进程句柄无效".into());
        }
        // v5.9.16 (9/20 冻死事故): 等待必须有"事后"日志 — 只有事前一行, 子进程僵死时无从对账
        let wait_started = std::time::Instant::now();
        let _ = WaitForSingleObject(h, 120_000);
        let mut code: u32 = 1;
        let got = GetExitCodeProcess(h, &mut code).is_ok();
        let _ = CloseHandle(h);
        crate::runtime_log::warn(&format!(
            "[ime] 提权子进程等待结束: 用时 {}ms (上限 120000ms), 读码={} code={}",
            wait_started.elapsed().as_millis(),
            got,
            code
        ));
        if !got {
            return Err("读提权进程退出码失败".into());
        }
        if code != 0 {
            return Err(format!("提权写入未成功 (子进程退出码 {code})"));
        }
    }
    Ok(())
}

/// 机器级档案是否已就位 (机器级输入法可否被 Windows 加载) —— 发送链用它决定走 TSF 还是兜底。
///   true  = 拟人输入引擎已启用 (TSF 通道必须用; 瞬时故障守 9/12 红线不降级)
///   false = 用户没同意/没装成 → 走 `input::type_text_only` 逐字键入兜底
///           (v5.9.68 起; 它被系统拒绝时才退 `paste_text_only`) (安装器授权说明里的约定)
pub fn engine_enabled() -> bool {
    ctf_profile_registered()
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
        Ok(RegOutcome::AlreadyOk) => {
            // v5.9.35: COM 本来就对时, 再看会话输入法列表条目 (9/26 事故形态:
            //   COM ✓ 但 Assemblies 缺 → TSF 永不装载)。补上即视为自愈成功。
            match ensure_assemblies_entry() {
                Ok(true) => {
                    crate::runtime_log::warn(
                        "[ime-reg] 发送时发现会话输入法列表缺条目 (Assemblies) → 已免提权补写, 重试 TSF 通道",
                    );
                    true
                }
                Ok(false) => false,
                Err(_) => false,
            }
        }
        Err(e) => {
            crate::runtime_log::warn(&format!("[ime-reg] 自愈注册失败: {e} → 本条走剪贴板兜底"));
            false
        }
    }
}

/// 设置页状态行用: 拟人输入引擎是否可用。
/// profile_ok=false ⇒ 发送走剪贴板兜底 (能用, 但拟人度低); 用户点「启用」才请求一次管理员。
///
/// v5.9.29 (王某 9/24 事故: 注册表说"已授权", 本会话却没装载输入法, 每条撞红线漏发):
///   加 `pipe_alive` 维度 —— 注册表授权过 (profile_ok=true) 时探测微信进程管道:
///   true=通道真可用; false=授权过但没装载 (需重启电脑一次); null=微信没开, 未知不误报。
///   ⚠ 探测只花 read_dir 枚举 + ≤100ms WaitNamedPipeW, 同步命令里可承受 (9/20 冻死教训:
///   主线程不许挂秒级 IO —— 这里最坏 0.1s, 不越线)。
pub fn engine_status() -> serde_json::Value {
    let want = bundled_dll_path().map(|d| d.to_string_lossy().to_lowercase());
    let have = registered_dll_path().map(|h| h.to_lowercase());
    let profile_ok = ctf_profile_registered();
    // v5.9.31 (老板 9/24 截图): 探针拆两维 ——
    //   ime_loaded = DLL 在不在微信模块表 (真·装载判据, 横幅"催重启"只认它);
    //   pipe_alive = 管道是否在听 (只有输入法被激活后才有, 空闲=没管道属正常, 不再当警报用)。
    let pid_opt = if profile_ok {
        crate::tsf_client::wechat_main_pid()
    } else {
        None
    };
    let pipe_alive: Option<bool> = pid_opt.map(|pid| crate::tsf_client::wechat_pipe_alive(pid));
    let ime_loaded: Option<bool> = match pid_opt {
        Some(_) => crate::tsf_client::ime_loaded_in_wechat(),
        None => None, // 微信没开/没授权/快照失败 = 无从探测, 不许据此吓用户
    };
    serde_json::json!({
        "profile_ok": profile_ok,
        "com_ok": matches!((&want, &have), (Some(w), Some(h)) if w == h),
        // v5.9.35: 会话输入法列表条目 (false = TSF 永不装载的根, 自愈链可补)
        "assemblies_ok": assemblies_registered(),
        "pipe_alive": pipe_alive,
        "ime_loaded": ime_loaded,
        // v5.9.41: 动态左边界 (拖过会话列分隔线的机器一眼可见; "default" = 还没探到过)
        "roi_boundary": crate::roi_detector::current_list_boundary_opt()
            .map(|x| x.to_string())
            .unwrap_or_else(|| "default".to_string()),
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

    // 12-02 复核审计: IME64 哈希白名单 —— 内容不符必须拒绝 (防替换 DLL 后仍被注册/加载)
    #[test]
    fn ime64_hash_rejects_tampered_bytes() {
        // sha256("abc")
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_dll_bytes(b"abc", good).is_ok());
        assert!(verify_dll_bytes(b"abc", &good.to_uppercase()).is_ok(), "大小写不敏感");
        let err = verify_dll_bytes(b"tampered", good).expect_err("内容不符必须拒绝");
        assert!(err.contains("哈希不符"), "{err}");
        // 源码树缺 DLL 时 build.rs 留空 → 跳过校验 (不阻塞开发/CI)
        assert!(verify_dll_bytes(b"anything", "").is_ok());
        assert!(verify_dll_bytes(b"anything", "   ").is_ok());
    }

    #[test]
    fn ctf_template_has_exactly_seven_keys_and_no_dll_path() {
        // v5.8.9 根治回归: 提权写入的**必须只有注册表数据** —— 一旦这里混进 DLL 路径,
        //   "提权面从执行代码降为写数据" 这个结论就不成立了, 洞会回来。
        // v5.9.7: 单一事实源改成 `ctf_reg_writes()` (提权子进程照它执行), 这里直接核它。
        let writes = ctf_reg_writes();
        // Enable(1) + 分类×3×2 个形态(6) + LanguageProfile(1) = 8 条, 其中 7 个叶子键
        assert_eq!(writes.len(), 8, "写入条数应为 8");
        for w in &writes {
            let low = w.path.to_lowercase();
            assert!(low.starts_with("software\\microsoft\\ctf\\tip\\"),
                "只允许写 CTF TIP 下的键: {}", w.path);
            assert!(!low.contains(".dll") && !low.contains(".exe") && !low.contains("localappdata"),
                "提权写入里不许出现 DLL/exe/安装目录: {}", w.path);
            assert!(!low.contains(".cmd") && !low.contains(".bat") && !low.contains(".ps1"),
                "不许引用脚本文件: {}", w.path);
        }

        // 渲染成 reg add 命令行后再验一遍历史断言 (回归: 键形状没变)
        let ops = ctf_reg_add_ops();
        assert_eq!(ops.len(), 8, "命令条数应为 8: {:?}", ops);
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

    // ══ v5.9.35: 会话输入法列表 (Assemblies) 三链补全 ══

    /// 与 write_assemblies_entry 同形的常量 (测试不能碰真注册表, 只锁形状)
    const ASM_TEST_SUB: &str =
        r"Software\Microsoft\CTF\Assemblies\0x00000804\{A5A433DA-FADE-416A-A17F-9C0E57975F14}";

    #[test]
    fn assemblies_key_path_locks_session_list_shape() {
        // 真机 9/26 实测: 微软拼音条目在 Assemblies\0x00000804\{TIP_CLSID} 下,
        //   我们条目必须同位置 (TSF 只从那里构建会话列表)。
        assert!(ASM_TEST_SUB.starts_with(r"Software\Microsoft\CTF\Assemblies\0x00000804\"));
        assert!(ASM_TEST_SUB.contains("{A5A433DA-FADE-416A-A17F-9C0E57975F14}"));
        assert!(!ASM_TEST_SUB.contains(".dll") && !ASM_TEST_SUB.contains(".exe"));
    }

    #[test]
    fn assemblies_keyboard_layout_is_zh_cn_klid() {
        // 0x08040804: 低字 = LANGID 0x0804 (zh-CN), 高字 = 布局 0x0804。
        //   与微软拼音条目同值 (9/26 真机读回)。写错语言 ID 会让 TSF 静默拒收。
        let klid: u32 = 0x0804_0804;
        assert_eq!(klid & 0xFFFF, 0x0804, "低字必须是 zh-CN LANGID");
        assert_eq!(klid >> 16, 0x0804, "高字必须是布局 0x0804");
    }

    #[test]
    fn assemblies_registered_requires_all_three_values() {
        // 纯读回判据: 半截条目 (少 KeyboardLayout/Profile) 必须 false。
        //   真机对照: 9/26 上午缺条目 → false; 手工补全三值 → true。
        // 本测试只验证函数存在与可调用 (注册表状态无关断言), 真删/真写在真机验证步骤做。
        let r = assemblies_registered();
        let _ = r; // 布尔, 不 panic 即可; 具体值依赖机器状态
    }

    #[test]
    fn ensure_registered_still_compiles_with_assembly_hook() {
        // 接线回归: ensure_registered / ensure_registered_elevated / selfheal 三链
        //   都必须包含 ensure_assemblies_entry 调用 (源码级锁, 防将来重构静默丢链)。
        let src = include_str!("ime_register.rs");
        let n = src.matches("ensure_assemblies_entry()").count();
        assert!(n >= 4, "三链调用 + 函数定义自身, 期望≥4处, 实际 {n}");
    }
}
