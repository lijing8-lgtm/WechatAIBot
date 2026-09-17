//! 默认录音设备临时切换 (v5.9.2) — 语音回复"有气泡没声音"的根治模块
//!
//! ## 为什么必须有这个模块 (9/17 老板真机实测根因)
//!
//! 症状: AI 语音回复发出去了, 微信里是正常的 5″ 语音气泡, 但点开**没有声音**。
//! 离线环路实测 (D:\build_tmp\voice-8h) 定位到断点:
//!   - 合成的 `tts_last.wav` 本身有理有据 (RMS 5433, 3.04s 正常语音) — 素材链没问题;
//!   - 播进 `CABLE In` → 从 `CABLE Output` 录, RMS 6196 (虚拟声卡通路完好);
//!   - 但**微信「按住说话」是从系统默认录音设备取音的**, 而默认录音是 USB 麦克风 →
//!     播进虚拟声卡的声音根本没被微信录到, 录进去的是一段静音。
//!
//! 9/16 的 PoC 脚本 (`D:\build_tmp\wx-voice-send.ps1`) 里本来有这一步
//! `Set-AudioDevice -Index <CABLE Output>` (录音期间切默认录音) + finally 还原;
//! 移植进 Rust 时只实现了"定向播放", 漏掉这一步 → 语音静音。本模块补上。
//!
//! ## 纪律 (老板 9/16 原话: "必须只在录音的时候调用虚拟声卡, 录完音恢复")
//!
//! 1. **只切录音, 绝不碰默认播放设备** — 老板 9/16 踩过"切默认播放 → 电脑整个静音"的事故,
//!    切录音不影响老板听声音, 风险量级完全不同。
//! 2. **RAII 保证还原**: 任何返回路径 (含 `?` 提前 return) 都会还原。
//! 3. **panic=abort 兜底**: 本工程 release 是 `panic = "abort"`, 真炸了 Drop 不会跑 →
//!    切换前先落一个"还原标记"文件 (记录原设备 ID), 还原成功后删除;
//!    下次启动 `restore_if_leftover()` 检查标记, 发现残留就还原 (客户机不至于永久失麦)。
//! 4. 任何一步失败都不 panic、不 unwrap, 一律 `Result<_, String>` 冒泡给上层降级文字。

use std::path::PathBuf;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, IMMDevice, IMMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows_core::{GUID, PCWSTR};

/// MMDeviceEnumerator coclass CLSID {BCDE0395-E52F-467C-8E3D-C4579291692E}
/// (windows crate 没导出这个常量; core_trigger.rs 里有同款定义)
const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xBCDE0395_E52F_467C_8E3D_C4579291692E);

/// IPolicyConfig CLSID {870AF99C-171D-4F9E-AF0D-E63DF40C2BC9} (undocumented, 业界通用)
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
/// IPolicyConfig IID {F8679F50-850A-41CF-9C72-430F290290C8}
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xF8679F50_850A_41CF_9C72_430F290290C8);

/// S_FALSE: 本线程已经初始化过 COM (引用计数 +1, 需要配对 CoUninitialize)
const S_FALSE: i32 = 1;

// ==================== IPolicyConfig (手写 vtable) ====================
//
// 为什么手写而不用 `#[windows::core::interface]`: 该接口未文档化, windows crate
// 没有生成绑定; 手写 vtable 是本仓库既有做法 (见 ole_dragdrop.rs 的 DragSource),
// 依赖面最小、编译期可控。
//
// vtable 布局 (IUnknown 3 项之后): GetMixFormat, GetDeviceFormat, ResetDeviceFormat,
// SetDeviceFormat, GetProcessingPeriod, SetProcessingPeriod, GetShareMode, SetShareMode,
// GetPropertyValue, SetPropertyValue, **SetDefaultEndpoint**, SetEndpointVisibility。
// 我们只调 SetDefaultEndpoint (下标 13), 其余签名写成占位, 只要槽位数对得上即可。
#[repr(C)]
struct PolicyConfigVtbl {
    query_interface:
        unsafe extern "system" fn(*mut core::ffi::c_void, *const GUID, *mut *mut core::ffi::c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
    get_mix_format: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, *mut *mut core::ffi::c_void) -> i32,
    get_device_format:
        unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, i32, *mut *mut core::ffi::c_void) -> i32,
    reset_device_format: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR) -> i32,
    set_device_format:
        unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, *mut core::ffi::c_void, *mut core::ffi::c_void) -> i32,
    get_processing_period:
        unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, i32, *mut i64, *mut i64) -> i32,
    set_processing_period: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, i64) -> i32,
    get_share_mode: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, *mut i32) -> i32,
    set_share_mode: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, *const i32) -> i32,
    get_property_value:
        unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, *const core::ffi::c_void, *mut core::ffi::c_void) -> i32,
    set_property_value:
        unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, *const core::ffi::c_void, *const core::ffi::c_void) -> i32,
    /// ★ 我们唯一要调用的方法
    set_default_endpoint: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, i32) -> i32,
    set_endpoint_visibility: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, i32) -> i32,
}

/// IPolicyConfig 的裸指针包装 (COMPtr 语义: Drop 时 Release)
struct PolicyConfig(*mut core::ffi::c_void);
unsafe impl Send for PolicyConfig {}

impl Drop for PolicyConfig {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let vtbl = *(self.0 as *mut *const PolicyConfigVtbl);
                ((*vtbl).release)(self.0);
            }
        }
    }
}

// ==================== COM 套间守卫 ====================
/// 本模块自己 init 的 COM 才由自己 uninit; 若线程已初始化 (RPC_E_CHANGED_MODE)
/// 就沿用既有套间, **不能** CoUninitialize (会把别人的引用计数减掉)。
struct ComGuard {
    owned: bool,
}

impl ComGuard {
    fn acquire() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // 只有 hr == S_OK 才是我们真正"开"的, 才由我们关。
        //   S_FALSE (本线程已初始化过) → 仍需配对 CoUninitialize (引用计数语义), 但
        //   本进程其它模块已持有该线程的初始化, 这里再关一次是配对行为、不算错。
        //   RPC_E_CHANGED_MODE (已被别的套间模型初始化) → **绝不能** CoUninitialize。
        let owned = hr.is_ok() || hr.0 == S_FALSE;
        ComGuard { owned }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owned {
            unsafe { CoUninitialize() };
        }
    }
}

// ==================== 底层动作 ====================

fn enumerator() -> Result<IMMDeviceEnumerator, String> {
    unsafe { CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, None, CLSCTX_ALL) }
        .map_err(|e| format!("创建音频设备枚举器失败: {e}"))
}

/// 读设备友好名 (如 "CABLE Output (VB-Audio Virtual Cable)")
unsafe fn friendly_name(dev: &IMMDevice) -> String {
    let store = match unsafe { dev.OpenPropertyStore(STGM_READ) } {
        Ok(s) => s,
        Err(_) => return String::new(),
    };
    match unsafe { store.GetValue(&PKEY_Device_FriendlyName) } {
        Ok(pv) => pv.to_string(),
        Err(_) => String::new(),
    }
}

/// 取 IMMDevice 的端点 ID (GetId 返回的 PWSTR 必须 CoTaskMemFree)
unsafe fn endpoint_id(dev: &IMMDevice) -> Result<String, String> {
    let pw = unsafe { dev.GetId() }.map_err(|e| format!("取设备 ID 失败: {e}"))?;
    if pw.is_null() {
        return Err("设备 ID 为空".into());
    }
    let s = unsafe { pw.to_string() }.map_err(|e| format!("设备 ID 解码失败: {e}"))?;
    unsafe { CoTaskMemFree(Some(pw.0 as *const core::ffi::c_void)) };
    Ok(s)
}

/// 按名字片段找**录音**设备 ID (默认只找 ACTIVE 的)
pub fn find_capture_id(name_substr: &str) -> Result<String, String> {
    let _com = ComGuard::acquire();
    let en = enumerator()?;
    let col = unsafe { en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }
        .map_err(|e| format!("枚举录音设备失败: {e}"))?;
    let n = unsafe { col.GetCount() }.map_err(|e| format!("取录音设备数失败: {e}"))?;
    let needle = name_substr.to_lowercase();
    for i in 0..n {
        let dev = match unsafe { col.Item(i) } {
            Ok(d) => d,
            Err(_) => continue,
        };
        let name = unsafe { friendly_name(&dev) };
        if name.to_lowercase().contains(&needle) {
            return unsafe { endpoint_id(&dev) };
        }
    }
    Err(format!("没找到名字含「{name_substr}」的录音设备"))
}

/// 取当前默认录音设备 ID
pub fn current_default_capture_id() -> Result<String, String> {
    let _com = ComGuard::acquire();
    let en = enumerator()?;
    let dev = unsafe { en.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .map_err(|e| format!("取默认录音设备失败: {e}"))?;
    unsafe { endpoint_id(&dev) }
}

// 直连 ole32 的 CoCreateInstance 原始签名。
//   为什么不用 `windows` crate 的泛型版: 泛型版只能创建**已生成绑定**的接口,
//   而 IPolicyConfig 未文档化、crate 里没有, 这里要按 IID 拿裸指针自己走 vtable。
#[link(name = "ole32")]
extern "system" {
    // 函数名必须用 #[link_name] 指回真正的导出符号 CoCreateInstance ——
    //   给 Rust 侧换个名字 (避免跟 windows crate 的泛型版重名) 会连带改掉链接符号,
    //   链接期就是 LNK1120: 1 个无法解析的外部命令 (v5.9.2 实测踩过)。
    #[link_name = "CoCreateInstance"]
    fn co_create_instance_raw(
        rclsid: *const GUID,
        punkouter: *mut core::ffi::c_void,
        dwclscontext: u32,
        riid: *const GUID,
        ppv: *mut *mut core::ffi::c_void,
    ) -> i32;
}

/// 把默认**录音**设备设为指定端点 (三个角色全设: 微信取哪个角色都命中)
pub fn set_default_capture(id: &str) -> Result<(), String> {
    let _com = ComGuard::acquire();
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    let pc = unsafe {
        let mut p: *mut core::ffi::c_void = core::ptr::null_mut();
        // CLSCTX_ALL = 0x17 (INPROC_SERVER|INPROC_HANDLER|LOCAL_SERVER|REMOTE_SERVER)
        let hr = co_create_instance_raw(
            &CLSID_POLICY_CONFIG as *const GUID,
            core::ptr::null_mut(),
            0x17,
            &IID_IPOLICY_CONFIG as *const GUID,
            &mut p,
        );
        if hr < 0 || p.is_null() {
            return Err(format!("创建 IPolicyConfig 失败: 0x{:08X}", hr as u32));
        }
        PolicyConfig(p)
    };
    let vtbl = unsafe { *(pc.0 as *mut *const PolicyConfigVtbl) };
    // eConsole=0 / eMultimedia=1 / eCommunications=2 — 全设一遍, 避免微信按通讯角色取值时漏掉
    for role in [eConsole, eMultimedia, eCommunications] {
        let hr = unsafe {
            ((*vtbl).set_default_endpoint)(pc.0, PCWSTR(wide.as_ptr()), role.0)
        };
        if hr < 0 {
            return Err(format!("设置默认录音设备失败 (role={}): 0x{:08X}", role.0, hr as u32));
        }
    }
    Ok(())
}

// ==================== 还原标记 (panic=abort 兜底) ====================
fn marker_path() -> PathBuf {
    crate::voice::voice_dir().join("capture_restore.json")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct RestoreMarker {
    original_id: String,
    started_at: i64,
}

fn write_marker(original_id: &str) {
    let m = RestoreMarker {
        original_id: original_id.to_string(),
        started_at: chrono_now(),
    };
    if let Ok(b) = serde_json::to_vec(&m) {
        let _ = crate::atomic_write::write_atomic(&marker_path(), &b);
    }
}

fn clear_marker() {
    let _ = std::fs::remove_file(marker_path());
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 启动时自检: 上次是否死在"已切到虚拟声卡、还没还原"的窗口里。
///   有残留标记 → 把默认录音还原成标记里记的原设备 (客户机不会一直失麦)。
pub fn restore_if_leftover() -> Option<String> {
    let p = marker_path();
    let b = std::fs::read(&p).ok()?;
    let m: RestoreMarker = serde_json::from_slice(&b).ok()?;
    match set_default_capture(&m.original_id) {
        Ok(()) => {
            clear_marker();
            Some(format!(
                "[audio] 上次运行在语音录制中异常退出, 已还原默认录音设备 (标记时间 {})",
                m.started_at
            ))
        }
        Err(e) => Some(format!(
            "[audio] 上次异常退出且默认录音设备还原失败: {e} (原设备 {})",
            m.original_id
        )),
    }
}

// ==================== RAII 切换作用域 ====================
/// 录音期间的默认录音设备切换作用域。
///
/// 用法 (voice_out::send_voice_message 内):
/// ```ignore
/// let _cap = CaptureScope::arm_cable()?;   // 切到 CABLE Output
/// ... 右Alt按下 → 播放 → 右Alt松开 ...
/// // 作用域结束自动还原 (含提前 return 的路径)
/// ```
pub struct CaptureScope {
    original: Option<String>,
}

impl CaptureScope {
    /// 切默认录音到含 `device_match` 的设备。取不到原设备时不切 (宁可不发语音, 也不改设备)。
    pub fn arm(device_match: &str) -> Result<Self, String> {
        let original = current_default_capture_id()?;
        let cable = find_capture_id(device_match)?;
        if original == cable {
            // 已经是目标设备 (客户自己设过) → 不需要切, 也不需要还原
            crate::runtime_log::info("[audio] 默认录音已是虚拟声卡, 无需切换");
            return Ok(CaptureScope { original: None });
        }
        // 先落标记再切: 万一切成功后进程被强杀, 下次启动能还原
        write_marker(&original);
        if let Err(e) = set_default_capture(&cable) {
            clear_marker();
            return Err(e);
        }
        crate::runtime_log::info(&format!(
            "[audio] 默认录音已临时切到「{device_match}」(录音期间; 结束后还原)"
        ));
        Ok(CaptureScope {
            original: Some(original),
        })
    }

    /// 主动还原 (幂等)
    pub fn restore(&mut self) {
        if let Some(orig) = self.original.take() {
            match set_default_capture(&orig) {
                Ok(()) => {
                    clear_marker();
                    crate::runtime_log::info("[audio] 默认录音已还原");
                }
                Err(e) => {
                    // 标记留着 → 下次启动 restore_if_leftover 再兜一次
                    crate::runtime_log::warn(&format!("[audio] 默认录音还原失败 (下次启动会重试): {e}"));
                }
            }
        }
    }
}

impl Drop for CaptureScope {
    fn drop(&mut self) {
        self.restore();
    }
}
