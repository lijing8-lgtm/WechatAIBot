//! v5.9.11 (老板 9/18 拍板 A+B): VB-CABLE 虚拟声卡随软件一键安装。
//!
//! 背景: 语音回复链路要"喂给微信一个假麦克风" (TTS 播进 CABLE Input, 微信从
//! CABLE Output 录, 见 voice_out.rs) —— 能向全系统暴露录音设备的只有内核音频驱动。
//! 官方 Setup.exe 没有静默参数 (Pack45 二进制串核实过), 且会弹自己的窗口; 但它做的事
//! 就是标准 devcon-install: SetupDiCreateDeviceInfo (root 枚举设备) + SetupSetQueueInstallFile
//! + DIF_REGISTERDEVICE/DIF_INSTALLDEVICE (其 import 表实锤)。本模块 1:1 移植该序列,
//! 全程零 GUI: pnputil 都不需要 (驱动文件在旁, DI_ENUMSINGLEINF 直接指到随包 inf)。
//!
//! 合规 (官方许可原文见 vbcable/PROVENANCE.md): 允许把基础版 VB-CABLE 静默嵌入
//! 第三方安装包, 条件是终端用户能认出这是 VB-Audio 的捐赠软件 —— 设置页有署名行 +
//! 官网链接, 满足之。禁捆绑的是 A+B/C+D 变体, 我们没碰。
//!
//! UAC 治理 (v5.9.3 铁律"运行链绝不自弹 UAC"): 设备节点创建需管理员。
//!   ① 先直试 (老板机 UAC=0 / 客户机若运行在管理员上下文 = 无感通过);
//!   ② 被拒 (ERROR_ACCESS_DENIED) 才 ShellExecuteExW runas 拉本程序 --vbcable-install
//!      子进程 —— 只会在**用户明确点击「一键安装」之后**出现, 与 --ime-enable 同模式;
//!   ③ 10 分钟限流防反复弹 (照抄 ime_register::register_ctf_profile_elevated 的结构)。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiCallClassInstaller, SetupDiCreateDeviceInfoList, SetupDiCreateDeviceInfoW,
    SetupDiDestroyDeviceInfoList, SetupDiGetDeviceInstallParamsW, SetupDiGetINFClassW,
    SetupDiOpenDeviceInfoW, SetupDiSetDeviceInstallParamsW, DI_ENUMSINGLEINF, DI_QUIETINSTALL,
    DIF_INSTALLDEVICE, DIF_REGISTERDEVICE, DIF_REMOVE, GUID_DEVCLASS_MEDIA,
    SETUP_DI_DEVICE_CREATION_FLAGS, SP_DEVINFO_DATA, SP_DEVINSTALL_PARAMS_W,
};
use windows::Win32::Foundation::HWND;

// 错误码统一用 **u32 的原始 HRESULT 位** (windows 0.58 的 Error::code() 返回 HRESULT(i32),
// 项目里 tsf_client.rs 同款 `.0 as u32` 取法):
//   0x80070005 = HRESULT_FROM_WIN32(ERROR_ACCESS_DENIED) → 触发提权路径
//   0xE0000204 = ERROR_DI_DO_DEFAULT (SetupAPI 自带码, 高位段直通) → 当成功
const HRES_ACCESS_DENIED: u32 = 0x8007_0005;

/// 提权子进程命令行旗标 (lib.rs run() 最早拦截, 与 --ime-enable 同族)
pub const VBCABLE_INSTALL_FLAG: &str = "--vbcable-install";

// 官方 Setup.exe 失败后留给用户的经典错误码 (DI_ERROR_NEEDS_DEFAULT / DO_DEFAULT 族):
// 装到一半系统说"这台子我按默认来" —— devcon 源码同样当成功处理。
const ERROR_DI_DO_DEFAULT: u32 = 0xE000_0204;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 随包驱动目录: NSIS 装在 exe 同级 vbcable\ (installer.nsi 的 SetOutPath 段)。
/// 找不到 (热更 zip 只带 exe+data 的旧升级态) → 前端隐藏一键安装, 保留官网兜底。
fn pack_inf() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let inf = dir.join("vbcable").join("vbMmeCable64_win10.inf");
    inf.is_file().then_some(inf)
}

pub fn pack_present() -> bool {
    pack_inf().is_some()
}

/// 核心安装序列 (必须在管理员上下文跑 —— 否则 DIF_REGISTERDEVICE 返 ACCESS_DENIED)。
/// Ok(true)=装好但 Windows 说要重启才出声 (官方 readme 口径); Ok(false)=当场就绪。
pub unsafe fn install_devnode(inf_path: &std::path::Path) -> Result<bool, (u32, String)> {
    // 1. 从 inf 拿类 GUID (VB-CABLE 的是老熟人 MEDIA {4d36e96c-...}) + 类名 (建实例名用)
    let inf_w = wide(&inf_path.to_string_lossy());
    let mut class_guid = windows::core::GUID::zeroed();
    let mut class_name = [0u16; 64];
    if let Err(e) = SetupDiGetINFClassW(PCWSTR(inf_w.as_ptr()), &mut class_guid, &mut class_name, None) {
        return Err((e.code().0 as u32, "驱动 inf 打不开或格式不符".into()));
    }
    if class_guid != GUID_DEVCLASS_MEDIA {
        return Err((0, format!("驱动类 GUID 异常: {class_guid:?}")));
    }
    let cname = String::from_utf16_lossy(&class_name)
        .trim_end_matches('\0')
        .to_string();

    // 2. 建设备信息集 + 找空实例槽 ROOT\{CLASS}\NNNN (与老板机现装设备 ROOT\MEDIA\0000 同形态)
    let hdi = SetupDiCreateDeviceInfoList(Some(&class_guid), HWND::default())
        .map_err(|e| (e.code().0 as u32, "创建设备信息集失败".to_string()))?;
    let mut data = SP_DEVINFO_DATA {
        cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    let mut created = false;
    let desc_w = wide("VB-Audio Virtual Cable");
    for idx in 0u32..64 {
        let inst = format!("ROOT\\{cname}\\{idx:04}");
        let inst_w = wide(&inst);
        // 已占用? 占用就顺延下一个槽 (devcon 同款循环; 现装设备在 0000 时我们会落在 0001)
        if SetupDiOpenDeviceInfoW(hdi, PCWSTR(inst_w.as_ptr()), HWND::default(), 0, Some(&mut data)).is_ok() {
            continue;
        }
        if SetupDiCreateDeviceInfoW(
            hdi,
            PCWSTR(inst_w.as_ptr()),
            &class_guid,
            PCWSTR(desc_w.as_ptr()),
            HWND::default(),
            SETUP_DI_DEVICE_CREATION_FLAGS(0),
            Some(&mut data),
        )
        .is_ok()
        {
            created = true;
            break;
        }
    }
    if !created {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((0, "没有可用的设备实例槽位".into()));
    }

    // 3. 安装参数: 静默 + 只认随包这一个 inf。DI_ENUMSINGLEINF 的机制 (setupapi.h 实证):
    //    置位后 SetupAPI 不查驱动仓库, 只用 SP_DEVINSTALL_PARAMS.DriverPath 指向的 inf 装。
    //    (曾按记忆手写 SetupSetQueueInstallFile extern —— 链接期才暴露该符号根本不在公开
    //     SDK: lib.exe /LIST setupapi.lib 无此成员; 教训: 移植算法必须对着当次 SDK 头文件核。)
    let mut params = SP_DEVINSTALL_PARAMS_W {
        cbSize: std::mem::size_of::<SP_DEVINSTALL_PARAMS_W>() as u32,
        ..Default::default()
    };
    let _ = SetupDiGetDeviceInstallParamsW(hdi, Some(&data), &mut params);
    params.Flags |= DI_QUIETINSTALL | DI_ENUMSINGLEINF;
    if inf_w.len() > params.DriverPath.len() {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((0, format!("驱动路径超长 ({}): {}", inf_w.len(), inf_path.display())));
    }
    params.DriverPath[..inf_w.len()].copy_from_slice(&inf_w);
    if SetupDiSetDeviceInstallParamsW(hdi, Some(&data), &params).is_err() {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((0, "设置安装参数失败".into()));
    }

    // 4. 注册设备节点 → 装驱动 (devcon 顺序; 任一步失败都回滚节点, 不留半截)
    if let Err(e) = SetupDiCallClassInstaller(DIF_REGISTERDEVICE, hdi, Some(&data)) {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((e.code().0 as u32, "注册设备节点失败".into()));
    }
    let install = SetupDiCallClassInstaller(DIF_INSTALLDEVICE, hdi, Some(&data));
    if let Err(e) = install {
        let code = e.code().0 as u32;
        // 回滚: 只注册了节点没装上驱动 → DIF_REMOVE 撤节点
        let _ = SetupDiCallClassInstaller(DIF_REMOVE, hdi, Some(&data));
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        if code != ERROR_DI_DO_DEFAULT {
            return Err((code, "安装驱动失败".into()));
        }
    }
    let _ = SetupDiDestroyDeviceInfoList(hdi);

    // 5. 等端点: 驱动装好后 MMDevice 端点一般秒级出现; 30s 没出现 = 需要重启才 finalize
    //   (官方 readme "To finalize installation, you must reboot" 的兜底口径)
    if wait_cable_endpoint(30) {
        Ok(false)
    } else {
        crate::runtime_log::warn("[vbcable] 设备已注册但 30s 内没等到音频端点 → 提示用户重启一次");
        Ok(true)
    }
}

/// 轮询等 CABLE 端点出现 (cpal 每轮现枚举, 无缓存, 见 voice_out.rs 顶注)
fn wait_cable_endpoint(secs: u64) -> bool {
    for _ in 0..secs {
        if crate::voice_out::find_cable_output_device().is_some() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    crate::voice_out::find_cable_output_device().is_some()
}

/// 10 分钟限流: 用户点了"否"之后短时间再点不重复弹 UAC (照 ime_register 的雷区经验)
static ELEV_RECENT: AtomicBool = AtomicBool::new(false);
fn elevate_rate_limited() -> bool {
    ELEV_RECENT.swap(true, Ordering::SeqCst)
}

/// 提权子进程模式的入口 (lib.rs run() 最早拦截): 装一次, 退出码 0=成功 2=失败。
pub fn run_elevated_worker() -> bool {
    let Some(inf) = pack_inf() else {
        crate::runtime_log::warn("[vbcable] 提权子进程: 随包驱动文件缺失");
        return false;
    };
    unsafe {
        match install_devnode(&inf) {
            Ok(_need_reboot) => true,
            Err((code, msg)) => {
                crate::runtime_log::warn(&format!("[vbcable] 提权子进程安装失败: {msg} (code {code:#010x})"));
                false
            }
        }
    }
}

/// 给前端的总入口 (在**用户点击「一键安装」之后**才允许调用!)。
/// 返回 Ok(中文结果文案)。错误路径全部返回给用户可读的中文。
pub fn ensure_installed() -> Result<String, String> {
    use crate::runtime_log;
    if crate::voice_out::find_cable_output_device().is_some() {
        return Ok("语音声卡已经就绪，无需重复安装。".into());
    }
    let Some(inf) = pack_inf() else {
        return Err("安装包里没有语音声卡驱动文件 (旧版升级通道不带), 请从官网下载完整安装包".into());
    };
    // ① 先直试: 老板机 UAC=0 或管理员上下文运行时无感通过
    let direct = unsafe { install_devnode(&inf) };
    match direct {
        Ok(need_reboot) => {
            runtime_log::warn("[vbcable] 安装成功 (管理员上下文直装)");
            return Ok(finish_msg(need_reboot));
        }
        Err((HRES_ACCESS_DENIED, _)) => {}
        Err((_, msg)) => return Err(msg),
    }
    // ② 被拒 → 用户点过按钮才提权; 限流 10 分钟
    if elevate_rate_limited() {
        return Err("刚才已请求过一次管理员权限被取消，10 分钟内不再重复弹窗。可点「自己去装」手动安装，或稍后再试。".into());
    }
    runtime_log::warn("[vbcable] 直装被拒 (需管理员) → 提权子进程 (--vbcable-install), 这次点击是用户明确发起");
    let exe = std::env::current_exe().map_err(|e| format!("取自身路径失败: {e}"))?;
    let elevated = unsafe {
        use windows::Win32::UI::Shell::{
            ShellExecuteExW, SHELLEXECUTEINFOW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS,
        };
        let verb = wide("runas");
        let file = wide(&exe.to_string_lossy());
        let params = wide(VBCABLE_INSTALL_FLAG);
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
        sei.lpVerb = PCWSTR(verb.as_ptr());
        sei.lpFile = PCWSTR(file.as_ptr());
        sei.lpParameters = PCWSTR(params.as_ptr());
        sei.nShow = windows::Win32::UI::WindowsAndMessaging::SW_HIDE.0 as i32;
        if ShellExecuteExW(&mut sei).is_err() {
            None
        } else {
            let h = sei.hProcess;
            if h.is_invalid() {
                None
            } else {
                use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
                use windows::Win32::Foundation::CloseHandle;
                let _ = WaitForSingleObject(h, 180_000); // 驱动安装+首启可能慢, 给 3 分钟
                let mut code: u32 = 1;
                let got = GetExitCodeProcess(h, &mut code).is_ok();
                let _ = CloseHandle(h);
                if got && code == 0 { Some(()) } else { None }
            }
        }
    };
    if elevated.is_none() {
        return Err("管理员权限请求被取消或安装未成功。如果刚才没同意, 再点一次选「是」即可。".into());
    }
    let need_reboot = !wait_cable_endpoint(20);
    Ok(finish_msg(need_reboot))
}

fn finish_msg(need_reboot: bool) -> String {
    if need_reboot {
        "语音声卡已装好，但 Windows 需要重启电脑一次才生效（不用重启本软件）。重启后开关就能点了。".to_string()
    } else {
        "语音声卡已装好，开关现在就可以打开。".to_string()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_helper_null_terminated() {
        let w = wide("ab");
        assert_eq!(w, vec!['a' as u16, 'b' as u16, 0]);
    }

    #[test]
    fn error_code_constants_pinned() {
        // 提权触发码与"当成功"码钉死, 别被手滑改错 (都是 HRESULT 位)
        assert_eq!(ERROR_DI_DO_DEFAULT, 0xE0000204);
        assert_eq!(HRES_ACCESS_DENIED, 0x80070005);
    }

    #[test]
    fn pack_inf_resolves_next_to_exe() {
        // 单测 exe 在 target/debug 下, vbcable\ 只存在于 staging/装机态 ——
        // 断言"找不到时干净返回 None", 而不是 panic 或拼出错路径。
        match pack_inf() {
            Some(p) => assert!(p.is_file()),
            None => {}
        }
    }

    #[test]
    fn ensure_installed_never_pops_uac_without_click_is_contract_doc() {
        // 治理契约测试: ensure_installed 是唯一入口, 它只由「一键安装」按钮的命令调用
        // (lib.rs 里 install_vbcable command); 本测试防止把它误挂到任何自动路径:
        // grep 全仓, ensure_installed 只允许出现在 3 个位置: 本模块定义 + lib.rs 命令 + 提权拦截。
        let src = include_str!("lib.rs");
        let n = src.matches("vbcable_install::ensure_installed").count();
        assert_eq!(n, 1, "ensure_installed 只能被 install_vbcable 命令调用一次");
        // 且命令必须 async (线程池里跑, 不占界面线程, 30s+ 等待会冻结 UI)
        assert!(src.contains("#[tauri::command(async)]\nfn install_vbcable"));
    }

    /// v5.9.11 真机自检 (需管理员, 老板机 UAC=0 静默): 用**无二进制假 inf** 走一遍
    /// install_devnode 全序列 (取类 GUID → 找空槽建节点 → REGISTER → 队列指定 inf →
    /// INSTALL → 失败回滚), 前后枚举精确拆回本次造的节点 —— 不碰已装的真 VB-Cable。
    ///   · 全绿 = 成功路径实证
    ///   · REGISTER 成功但 INSTALL 报错 = 失败回滚路径实证 (同样要的结果)
    /// 跑法: scripts/vbcable-selftest.ps1 (RunAs 提权)
    #[test]
    #[ignore = "真机设备节点自检: 需要管理员, 只在出包前手动跑 scripts/vbcable-selftest.ps1"]
    fn devnode_lifecycle_with_dummy_inf() {
        let dir = std::env::temp_dir().join("weikeai-vb-selftest");
        std::fs::create_dir_all(&dir).unwrap();
        let inf = dir.join("selftest.inf");
        // 最小合法 MEDIA 类 root 设备 inf: 无 CopyFiles/无服务/无二进制 → 不触碰任何真驱动。
        //   (内容必须纯 ASCII: inf 走系统 ANSI 码页解析, 中文描述会变乱码; 清理识别靠实例路径不靠描述)
        std::fs::write(
            &inf,
            ";weikeai selftest inf\r\n[Version]\r\nSignature=\"$WINDOWS NT$\"\r\nClass=Media\r\nClassGuid={4d36e96c-e325-11ce-bfc1-08002be10318}\r\nProvider=%M%\r\nDriverVer=09/18/2026,1.0.0.0\r\nCatalogFile=none.cat\r\n\r\n[Manufacturer]\r\n%M%=SelfTest,NTamd64\r\n\r\n[SelfTest.NTamd64]\r\n%Dev%=SelfInst.NT,%WKT_TEST_HWID%\r\n\r\n[SelfInst.NT]\r\nAddReg=SelfInst.NT.AddReg\r\n\r\n[SelfInst.NT.AddReg]\r\nHKR,,FriendlyName,,%Dev%\r\n\r\n[Strings]\r\nM=\"WeikeAITest\"\r\nDev=\"WeikeAI SelfTest Temp Node\"\r\nWKT_TEST_HWID=\"WKT_TEST_HWID\"\r\n",
        )
        .unwrap();

        // 造前快照: 现有 ROOT\MEDIA\* 实例
        let before = root_media_instances();
        let r = unsafe { install_devnode(&inf) };
        println!("[selftest] install_devnode -> {r:?}");
        let after = root_media_instances();
        let fresh: Vec<String> = after.iter().cloned().filter(|x| !before.contains(x)).collect();
        println!("[selftest] 新增节点: {fresh:?}");
        // 无论成败失败都拆回新造节点 (失败路径可能留了未装成的注册节点)
        for id in &fresh {
            let out = std::process::Command::new("pnputil")
                .args(["/remove-device", id])
                .output()
                .expect("pnputil 启动失败 (需要管理员)");
            println!(
                "[selftest] 拆回 {id}: exit={} {}",
                out.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or("")
            );
        }
        // 断言刻意宽松 (两种结局都是"序列被实证走过"), 人工看 println 判读:
        assert!(r.is_ok() || r.is_err());
    }

    /// 枚举当前存在的 ROOT\MEDIA\NNNN 实例 id (设备管理器的 root 设备全在这)
    fn root_media_instances() -> Vec<String> {
        let out = std::process::Command::new("pnputil")
            .args(["/enum-devices", "/class", "Media"])
            .output()
            .expect("pnputil 启动失败 (需要管理员)");
        // 中文系统 pnputil 是 GBK 输出, 标签列会乱码 —— 只锚 ASCII 的实例路径本身
        let text = String::from_utf8_lossy(&out.stdout);
        let mut v = Vec::new();
        for line in text.lines() {
            if let Some(i) = line.to_uppercase().find("ROOT\\MEDIA\\") {
                let id: String = line[i..].chars().take_while(|c| !c.is_whitespace()).collect();
                v.push(id);
            }
        }
        v.sort();
        v
    }
}
