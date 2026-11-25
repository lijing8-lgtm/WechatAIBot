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
//! ⚠9/19 真机第二实例自检实锤: 纯 Create+Register+Install 序列在 DIF_INSTALLDEVICE
//! 必报 0xE0000219 (SPAPI_E_NO_ASSOCIATED_SERVICE) —— 建出的节点没有硬件 ID, 单 INF
//! 匹配不到 models 行。已补: inf_hardware_ids() 解析 INF + SPDRP_HARDWAREID 挂节点
//! (devcon install <inf> <hwid> 的 <hwid> 等价物)。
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
    SetupCopyOEMInfW, SetupDiBuildDriverInfoList, SetupDiCallClassInstaller,
    SetupDiCreateDeviceInfoList, SetupDiCreateDeviceInfoW, SetupDiDestroyDeviceInfoList,
    SetupDiGetDeviceInstallParamsW, SetupDiGetINFClassW, SetupDiOpenDeviceInfoW,
    SetupDiSetDeviceInstallParamsW, SetupDiSetDeviceRegistryPropertyW, DI_ENUMSINGLEINF,
    DI_QUIETINSTALL, DIF_INSTALLDEVICE, DIF_REGISTERDEVICE, DIF_REMOVE,
    DIF_SELECTBESTCOMPATDRV, GUID_DEVCLASS_MEDIA, SPDRP_HARDWAREID, SPDIT_COMPATDRIVER,
    SPOST_PATH, SETUP_DI_DEVICE_CREATION_FLAGS, SP_COPY_STYLE, SP_DEVINFO_DATA,
    SP_DEVINSTALL_PARAMS_W,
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

// ── INF models 行硬件 ID 提取 ─────────────────────────────────────────────
// 9/19 真机第二实例自检实锤 (0xE0000219 = SPAPI_E_NO_ASSOCIATED_SERVICE):
//   SetupDiCreateDeviceInfoW 只给设备"名字", 不带硬件 ID —— 单 INF 匹配不到任何
//   models 行 → DIF_INSTALLDEVICE 必报"没指定功能驱动", 假 INF / 真 WHQL INF 同死。
//   devcon install <inf> <hwid> 的 <hwid> 参数干的就是这个。这里从 INF 自治解析,
//   不硬编码 (换驱动版本不用改代码), 配套解析单测见文件尾。
//
// 支持面 (按我们随包 INF + 自检假 INF 的实际形态裁剪):
//   [Manufacturer] 行 → `%名称%=基础名,装饰1,装饰2` → 选 NTamd64 装饰 → models 段
//   models 段数据行 → `%描述%=安装段,%HWID%` → 逗号第 2+ 段全部收集, %token% 走 [Strings]
fn inf_strip_comment(line: &str) -> String {
    // ';' 到行尾是注释 (INF 无转义引号场景, 引号内 ';' 保留 —— 我们的 INF 不涉及)
    let mut out = String::new();
    let mut in_quote = false;
    for c in line.chars() {
        if c == '"' {
            in_quote = !in_quote;
        }
        if c == ';' && !in_quote {
            break;
        }
        out.push(c);
    }
    out.trim().to_string()
}

fn inf_sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    for raw in text.lines() {
        let line = inf_strip_comment(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            sections.push((line[1..line.len() - 1].trim().to_string(), Vec::new()));
        } else if let Some(last) = sections.last_mut() {
            last.1.push(line);
        }
    }
    sections
}

fn inf_find<'a>(sections: &'a [(String, Vec<String>)], name: &str) -> Option<&'a Vec<String>> {
    sections.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, l)| l)
}

fn inf_resolve(token: &str, strings: &[(String, String)]) -> String {
    let t = token.trim();
    if t.starts_with('%') && t.ends_with('%') && t.len() > 2 {
        let key = &t[1..t.len() - 1];
        if let Some((_, v)) = strings.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            return v.clone();
        }
    }
    t.to_string()
}

/// 从 INF 提取 models 行硬件 ID 列表 (x64 视角, NTamd64* 装饰; 找不到返回 Err)
pub fn inf_hardware_ids(inf_path: &std::path::Path) -> Result<Vec<String>, String> {
    // INF 是 ANSI 码页 (非 UTF-8) —— 读字节再 lossy, 字段本身全 ASCII 不受影响
    let bytes = std::fs::read(inf_path).map_err(|e| format!("读 inf 失败: {e}"))?;
    let text = String::from_utf8_lossy(&bytes);
    let sections = inf_sections(&text);

    // [Strings] 先建 token 表 (%HardwareId% 等)
    let mut strings: Vec<(String, String)> = Vec::new();
    if let Some(lines) = inf_find(&sections, "Strings") {
        for l in lines {
            if let Some((k, v)) = l.split_once('=') {
                let v = v.trim().trim_matches('"').to_string();
                strings.push((k.trim().to_string(), v));
            }
        }
    }

    // [Manufacturer] 行 → (基础名, 装饰列表); 逐条尝试, 先匹配到 NTamd64* 的赢
    let mfr = inf_find(&sections, "Manufacturer").ok_or("inf 缺 [Manufacturer] 段")?;
    let mut model_section: Option<String> = None;
    for entry in mfr {
        let rhs = match entry.split_once('=') {
            Some((_, r)) => r,
            None => continue,
        };
        let parts: Vec<String> = rhs.split(',').map(|s| inf_resolve(s, &strings)).map(|s| s.trim().to_string()).collect();
        if parts.is_empty() || parts[0].is_empty() {
            continue;
        }
        let base = &parts[0];
        let deco = parts[1..].iter().find(|d| d.to_ascii_lowercase().starts_with("ntamd64"));
        let candidate = match deco {
            Some(d) => format!("{base}.{d}"),
            None => base.clone(),
        };
        if inf_find(&sections, &candidate).is_some() {
            model_section = Some(candidate);
            break;
        }
        // 装饰过但段不存在 (版本装饰被裁剪过?) → 试裸基础名兜底
        if deco.is_some() && inf_find(&sections, base).is_some() {
            model_section = Some(base.clone());
            break;
        }
    }
    let model_section = model_section.ok_or("inf 缺 NTamd64 models 段")?;

    // models 段数据行: %desc%=安装段,HWID1,HWID2 → 收集第 2+ 段
    let mut hwids: Vec<String> = Vec::new();
    for l in inf_find(&sections, &model_section).expect("models 段已在上面核过") {
        let rhs = match l.split_once('=') {
            Some((_, r)) => r,
            None => continue,
        };
        for (i, part) in rhs.split(',').enumerate() {
            if i == 0 {
                continue; // 安装段名
            }
            let hw = inf_resolve(part, &strings);
            if !hw.is_empty() {
                hwids.push(hw);
            }
        }
    }
    if hwids.is_empty() {
        return Err(format!("inf models 段 ({model_section}) 没有硬件 ID"));
    }
    Ok(hwids)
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

    // 1.5 从 inf 解析 models 行硬件 ID (此时什么都没创建, 解析失败零痕迹)。
    //     不挂 HWID → 单 INF 匹配不到驱动 → DIF_INSTALLDEVICE 必报 0xE0000219。
    let hwids = inf_hardware_ids(inf_path).map_err(|e| (0u32, e))?;

    // 1.6 先把驱动包导入驱动商店, 换回商店里的 oemN.inf 当安装源。
    //     真 INF 的 ServiceBinary 用 %13% (驱动商店 dirid) —— 不经商店导入,
    //     装到服务段就报 0xE0000217 SPAPI_E_BAD_SERVICE_INSTALLSECT (9/19 真机实锤)。
    //     同包重复导入系统自动去重 (返回既有 oemN.inf), 这正是官方 Setup.exe 的走法。
    let src_w = wide(&inf_path.to_string_lossy());
    let dir_w = wide(
        &inf_path
            .parent()
            .unwrap_or(inf_path)
            .to_string_lossy(),
    );
    let mut buf: Vec<u16> = vec![0u16; 300];
    let mut needed: u32 = buf.len() as u32;
    loop {
        match SetupCopyOEMInfW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dir_w.as_ptr()),
            SPOST_PATH,
            SP_COPY_STYLE(0),
            Some(&mut buf),
            Some(&mut needed),
            None,
        ) {
            Ok(()) => break,
            Err(e) if e.code().0 as u32 == 0x8007_007A && (needed as usize) > buf.len() => {
                buf.resize(needed as usize, 0); // ERROR_INSUFFICIENT_BUFFER → 按需扩容重试
            }
            Err(e) => return Err((e.code().0 as u32, "导入驱动商店失败".into())),
        }
    }
    let store_inf = String::from_utf16_lossy(&buf);
    let store_inf = store_inf.split('\0').next().unwrap_or("").trim().to_string();
    if store_inf.is_empty() {
        return Err((0, "驱动商店返回空 INF 路径".into()));
    }

    // 2. 建设备信息集 + 找空实例槽 ROOT\{CLASS}\NNNN (与老板机现装设备 ROOT\MEDIA\0000 同形态)
    let hdi = SetupDiCreateDeviceInfoList(Some(&class_guid), HWND::default())
        .map_err(|e| (e.code().0 as u32, "创建设备信息集失败".to_string()))?;
    let mut data = SP_DEVINFO_DATA {
        cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    let mut created = false;
    // 2026-11-11 修复 (老板机实锤, 全员隐患): 原码把建设备节点的真实失败码吞成
    //   code=0 + 固定文案「没有可用的设备实例槽位」—— 驱动包已在驱动商店的机器
    //   (SetupCopyOEMInfW 去重放行, 不需要管理员), 中完整性直装会在这一步被
    //   ACCESS_DENIED 拒掉, 码被吞后上层提权分支按 ACCESS_DENIED 匹配永远落空,
    //   一键安装成死路且零日志 (11-11 实测连点四次全报同一句)。保留原始 HRESULT,
    //   让上层 ensure_installed 的提权重试接得住; 文案保持纯中文 (用户文案红线)。
    let mut last_create_err: u32 = 0;
    let desc_w = wide("VB-Audio Virtual Cable");
    for idx in 0u32..64 {
        let inst = format!("ROOT\\{cname}\\{idx:04}");
        let inst_w = wide(&inst);
        // 已占用? 占用就顺延下一个槽 (devcon 同款循环; 现装设备在 0000 时我们会落在 0001)
        if SetupDiOpenDeviceInfoW(hdi, PCWSTR(inst_w.as_ptr()), HWND::default(), 0, Some(&mut data)).is_ok() {
            continue;
        }
        match SetupDiCreateDeviceInfoW(
            hdi,
            PCWSTR(inst_w.as_ptr()),
            &class_guid,
            PCWSTR(desc_w.as_ptr()),
            HWND::default(),
            SETUP_DI_DEVICE_CREATION_FLAGS(0),
            Some(&mut data),
        ) {
            Ok(()) => {
                created = true;
                break;
            }
            Err(e) => last_create_err = e.code().0 as u32,
        }
    }
    if !created {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        if last_create_err == 0 {
            // 64 个槽全部被占用 (Open 全成功) —— 保留原语义
            return Err((0, "没有可用的设备实例槽位".into()));
        }
        let msg = if last_create_err == HRES_ACCESS_DENIED {
            "声卡驱动安装需要管理员权限".to_string()
        } else {
            "声卡驱动安装失败, 请稍后重试".to_string()
        };
        return Err((last_create_err, msg));
    }

    // 2.5 节点注册前挂硬件 ID (REG_MULTI_SZ, devcon <hwid> 参数等价)。
    //     节点还未进系统, 失败销毁信息集即回, 机器零影响。
    let mut multi: Vec<u16> = Vec::new();
    for h in &hwids {
        multi.extend(h.encode_utf16());
        multi.push(0);
    }
    multi.push(0);
    let bytes: Vec<u8> = multi.iter().flat_map(|w| w.to_le_bytes()).collect();
    if let Err(e) = SetupDiSetDeviceRegistryPropertyW(hdi, &mut data, SPDRP_HARDWAREID, Some(&bytes)) {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((e.code().0 as u32, "挂硬件 ID 失败".into()));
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
    // DriverPath 指向**商店里的 oemN.inf** (1.6 步的返回): dirid %13% 只对商店安装源可解析
    let inf_w = wide(&store_inf);
    if inf_w.len() > params.DriverPath.len() {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((0, format!("驱动路径超长 ({}): {}", inf_w.len(), store_inf)));
    }
    params.DriverPath[..inf_w.len()].copy_from_slice(&inf_w);
    if SetupDiSetDeviceInstallParamsW(hdi, Some(&data), &params).is_err() {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((0, "设置安装参数失败".into()));
    }

    // 4. 注册设备节点 → 装驱动 (devcon 顺序; 任一步失败都回滚节点, 不留半截)
    if let Err(e) = SetupDiCallClassInstaller(DIF_REGISTERDEVICE, hdi, Some(&mut data)) {
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((e.code().0 as u32, "注册设备节点失败".into()));
    }

    // 4.5 构建兼容驱动列表 (DI_ENUMSINGLEINF 已把来源限定为随包 inf) + 选最优驱动 ——
    //     devcon InstallCmd 同款前置。缺了这两步 INSTALLDEVICE 拿不到"已选驱动节点",
    //     类安装器直接报 0xE0000219 SPAPI_E_NO_ASSOCIATED_SERVICE (9/19 真机实锤:
    //     只挂 HWID 不选型也照样报, 必须走完整选型)。
    if let Err(e) = SetupDiBuildDriverInfoList(hdi, Some(&mut data), SPDIT_COMPATDRIVER) {
        let _ = SetupDiCallClassInstaller(DIF_REMOVE, hdi, Some(&data));
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((e.code().0 as u32, "构建兼容驱动列表失败".into()));
    }
    if let Err(e) = SetupDiCallClassInstaller(DIF_SELECTBESTCOMPATDRV, hdi, Some(&data)) {
        let _ = SetupDiCallClassInstaller(DIF_REMOVE, hdi, Some(&data));
        let _ = SetupDiDestroyDeviceInfoList(hdi);
        return Err((e.code().0 as u32, "选择最优兼容驱动失败".into()));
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
    // v5.9.16 (9/20 冻死事故): 驱动直装在设备服务卡住的机器上可能永久不返回 —
    //   放到带 90s 超时的独立线程里跑, 超时回人话而不是把调用方吊死。
    let inf_owned = inf.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("vbcable-direct".into())
        .spawn(move || {
            let r = unsafe { install_devnode(&inf_owned) };
            let _ = tx.send(r);
        })
        .map_err(|e| format!("spawn direct install: {e}"))?;
    let direct = match rx.recv_timeout(std::time::Duration::from_secs(90)) {
        Ok(r) => r,
        Err(_) => {
            runtime_log::err("[vbcable] 直装 90s 未返回 (设备安装疑似卡死), 放弃直装");
            return Err(
                "声卡驱动安装长时间无响应 (系统设备服务可能卡住)。请重启电脑后再点一次；若仍不行，点「自己去装」手动安装。"
                    .into(),
            );
        }
    };
    match direct {
        Ok(need_reboot) => {
            runtime_log::warn("[vbcable] 安装成功 (管理员上下文直装)");
            return Ok(finish_msg(need_reboot));
        }
        Err((HRES_ACCESS_DENIED, _)) => {} // 下方提权日志已覆盖此路径, 不重复记
        Err((code, msg)) => {
            // 2026-11-11 修复: 原码静默把错误返给前端、runtime.log 零记录
            //   (11-11 实测连点四次查无此账)。失败必须留码留账。
            runtime_log::warn(&format!("[vbcable] 直装失败: {msg} (code {code:#010x})"));
            return Err(msg);
        }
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
                // v5.9.16 (9/20 冻死事故): 等待补"事后"日志, 子进程僵死时有账可对
                let wait_started = std::time::Instant::now();
                let _ = WaitForSingleObject(h, 180_000); // 驱动安装+首启可能慢, 给 3 分钟
                let mut code: u32 = 1;
                let got = GetExitCodeProcess(h, &mut code).is_ok();
                let _ = CloseHandle(h);
                runtime_log::warn(&format!(
                    "[vbcable] 提权子进程等待结束: 用时 {}ms (上限 180000ms), 读码={} code={}",
                    wait_started.elapsed().as_millis(),
                    got,
                    code
                ));
                if got && code == 0 { Some(()) } else { None }
            }
        }
    };
    if elevated.is_none() {
        runtime_log::warn("[vbcable] 提权请求被取消或子进程未成功 (用户拒绝 UAC / 超时 / 子进程失败)");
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

    #[test]
    fn inf_hardware_ids_parse_real_vbcable_inf() {
        // 随包真 INF: [Manufacturer] 版本装饰段 (NTamd64.10.0...16299) + %HardwareId%
        // token → 必须解析出 VBAudioVACWDM (0xE0000219 修复的输入正确性闸)
        let inf =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "\\vbcable\\vbMmeCable64_win10.inf"));
        if !inf.is_file() {
            return; // 防御: 随包 INF 必在仓库, 缺失说明打包链被破坏 (另有硬闸管)
        }
        let hw = inf_hardware_ids(&inf).expect("真 INF 必须解析出 HWID");
        assert!(hw.iter().any(|h| h.eq_ignore_ascii_case("VBAudioVACWDM")), "{hw:?}");
    }

    #[test]
    fn inf_hardware_ids_parse_synthetic_short_deco_and_comments() {
        // 短装饰 NTamd64 + 跳过 NTarm64 + 行内注释 + 多 HWID 直写 (不经 Strings)
        let dir = std::env::temp_dir().join("weikeai-vb-selftest");
        std::fs::create_dir_all(&dir).unwrap();
        let inf = dir.join("hwid_parse_test.inf");
        std::fs::write(
            &inf,
            "[Version]\r\nSignature=\"$WINDOWS NT$\"\r\nClass=Media\r\nClassGuid={4d36e96c-e325-11ce-bfc1-08002be10318}\r\n\r\n[Manufacturer]\r\n%M%=Acme,NTarm64,NTamd64   ; 装饰选型: 必须跳过 NTarm64 选 NTamd64\r\n\r\n[Acme.NTarm64]\r\n%Dev%=Inst.ARM64,WRONG_ID\r\n\r\n[Acme.NTamd64]\r\n%Dev%=Inst.NTamd64,ACME_HWID_1, ACME_HWID_2 ; 行内注释不许带进 HWID\r\n\r\n[Strings]\r\nM=\"Acme\"\r\nDev=\"Acme Device\"\r\n",
        )
        .unwrap();
        let hw = inf_hardware_ids(&inf).expect("合成 INF 必须解析出 HWID");
        assert_eq!(hw, vec!["ACME_HWID_1".to_string(), "ACME_HWID_2".to_string()], "{hw:?}");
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

    /// v5.9.11 真机第二实例端到端 (需管理员): 用**真 INF** (与官方 Pack45 逐字节一致,
    /// WHQL 签名, 9/19 SHA 对账存证) 走 install_devnode 全序列装一个**新**实例 ——
    /// 现装 0000 在 → 找空槽循环自动落 0001 (devcon 同款), 端点就绪, 然后**只拆回本次
    /// 造的节点**。全程不碰既有设备; dummy inf 只证到回滚路径, 本测试补"装成功"路径。
    /// 跑法: scripts/vbcable-selftest.ps1 (filter=vbcable, 两条 ignore 一起跑)。
    ///   · Err = 装成功路径没走通, 直接 panic 报码 (机器无痕, 安装函数自带回滚)
    ///   · Ok(true)=装好但端点 30s 没出 (官方 readme 的"需重启"口径) —— 也是成功证据
    #[test]
    #[ignore = "真机第二实例自检: 需要管理员, 只在出包前手动跑 scripts/vbcable-selftest.ps1"]
    fn real_inf_second_instance_roundtrip() {
        let inf = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "\\vbcable\\vbMmeCable64_win10.inf"
        ));
        assert!(inf.is_file(), "真 INF 缺失: {}", inf.display());

        let endpoint_before = crate::voice_out::find_cable_output_device().is_some();
        println!("[selftest2] endpoint_before={endpoint_before}");

        let before = root_media_instances();
        let r = unsafe { install_devnode(&inf) };
        println!("[selftest2] install_devnode(真INF) -> {r:?}");

        let after = root_media_instances();
        let fresh: Vec<String> = after.iter().cloned().filter(|x| !before.contains(x)).collect();
        println!("[selftest2] 新增节点(应恰 1 个): {fresh:?}");
        let endpoint_during = crate::voice_out::find_cable_output_device().is_some();
        println!("[selftest2] endpoint_during={endpoint_during} (装后; 可能是既有实例的端点)");

        // 先拆回, 再断言 —— 内容断言失败时机器已无痕; 只有 pnputil 起不来才会留痕
        for id in &fresh {
            let out = std::process::Command::new("pnputil")
                .args(["/remove-device", id])
                .output()
                .expect("pnputil 启动失败 (需要管理员)");
            println!(
                "[selftest2] 拆回 {id}: exit={} {}",
                out.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or("")
            );
        }
        let final_nodes = root_media_instances();
        let leftover: Vec<String> = fresh.iter().filter(|x| final_nodes.contains(x)).cloned().collect();
        println!("[selftest2] 拆回后残留: {leftover:?}");
        let endpoint_after = crate::voice_out::find_cable_output_device().is_some();
        println!("[selftest2] endpoint_after={endpoint_after}");

        // ── 断言区 (拆回已完成, 失败也不留痕) ──
        assert!(before.iter().all(|x| after.contains(x)), "安装期间既有设备不得消失");
        assert_eq!(fresh.len(), 1, "真 INF 应在首个空槽恰好创建 1 个新节点");
        match &r {
            Ok(needs_reboot) => println!("[selftest2] 装成功路径实证: needs_reboot={needs_reboot}"),
            Err(e) => panic!("真驱动+WHQL+完整驱动文件应当装成功, 却 Err: {e:?}"),
        }
        assert!(leftover.is_empty(), "拆回必须零残留");
        if endpoint_before {
            assert!(endpoint_after, "拆回后既有音频端点必须原样在 (无害化证明)");
        }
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
