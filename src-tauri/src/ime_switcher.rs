// v5.13 (老板 8/31 16:17+ 拍板): 100% 自动输入法切换
//
// 需求: 发送消息之前一瞬间自动切到「微客 AI 输入」, 发送完立即恢复
//       老板工作期间无感, 不影响其他工作
//
// 设计:
//   - RAII ImeGuard::enter() 进入函数入口 → 自动切 + 记 snapshot
//   - 函数退出 / panic → Drop 自动恢复 snapshot
//   - 已是「微客 AI 输入」→ 跳过切换 (避免每次发送都 200ms 延迟)
//   - HKL 传统输入法 (微软拼音) → 恢复时仅 ChangeCurrentLanguage 即可
//   - TSF 输入法 → 恢复时 ActivateLanguageProfile
//
// 来源: 抄 OPENLESS windows_ime_profile.rs (MIT, github.com/Open-Less/openless)
//       老板 8/31 16:17+ 拍板, OPENLESS 是 2026-08-31 03:14 拉的最新版
//
// API 用法:
//   let _guard = crate::ime_switcher::ImeGuard::enter(); // 切到「微客 AI 输入」
//   // ... 发送消息 (TSF 管道 / fallback 剪贴板)
//   // 函数退出 → guard 自动 drop → 恢复原 IME

use windows::core::GUID;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::TextServices::{
    ITfInputProcessorProfileMgr, ITfInputProcessorProfiles, CLSID_TF_InputProcessorProfiles,
    TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE, TF_IPPMF_ENABLEPROFILE, TF_IPPMF_FORSESSION,
    TF_PROFILETYPE_INPUTPROCESSOR,
};

// 我们注册的「微客 AI 输入」profile GUID (跟 guids.h 一致)
const OUR_CLSID: GUID = GUID::from_u128(0xa5a433da_fade_416a_a17f_9c0e_5797_5f14_u128);
const OUR_PROFILE: GUID = GUID::from_u128(0xe7cbeb67_c058_48ca_b5d9_f130_37b8_e194_u128);
const LANG_ZH_CN: u16 = 0x0804;

/// 现代激活 flag 组合 (对齐 OpenLess OPENLESS_PROFILE_ACTIVATION_FLAGS)
const ACTIVATION_FLAGS: u32 =
    TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE | TF_IPPMF_ENABLEPROFILE;

/// 当前 IME 快照 (只存 langid, 基础切换够用 — ChangeCurrentLanguage 切回语言即可)
#[derive(Debug, Clone, Copy)]
pub struct ImeSnapshot {
    pub langid: u16,
}

/// 捕获当前输入法语言 ID
/// (windows-rs 0.58 没绑定 ITfInputProcessorProfileMgr, 用基础 GetCurrentLanguage)
pub fn capture_current() -> Option<ImeSnapshot> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let p = CoCreateInstance::<_, ITfInputProcessorProfiles>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        ).ok()?;
        let langid = p.GetCurrentLanguage().ok()?;
        Some(ImeSnapshot { langid })
    }
}

/// 激活「微客 AI 输入」(必须先 Enable, 然后 ChangeCurrentLanguage, 最后 Activate)
pub fn activate_wechat_ai() -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let p = CoCreateInstance::<_, ITfInputProcessorProfiles>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .map_err(|e| format!("CoCreateInstance: {e}"))?;
        p.EnableLanguageProfile(&OUR_CLSID, LANG_ZH_CN, &OUR_PROFILE, true)
            .map_err(|e| format!("EnableLanguageProfile: {e}"))?;
        p.ChangeCurrentLanguage(LANG_ZH_CN)
            .map_err(|e| format!("ChangeCurrentLanguage: {e}"))?;
        p.ActivateLanguageProfile(&OUR_CLSID, LANG_ZH_CN, &OUR_PROFILE)
            .map_err(|e| format!("ActivateLanguageProfile: {e}"))?;
        // v5.5.5 根因修复: 只调上面 legacy 接口只切了「调用方线程」的激活态,
        // 目标进程 (微信输入框) 的焦点线程永远收不到 → TIP 不加载 → 管道不存在
        // (真机探针: Notepad 轮询 1.2s 管道从不出现)。
        // 对齐 OpenLess activate_openless_profile(): 必须再走现代
        // ITfInputProcessorProfileMgr::ActivateProfile (FORSESSION) 做会话级切换。
        let m = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .map_err(|e| format!("CoCreateInstance ProfileMgr: {e}"))?;
        m.ActivateProfile(
            TF_PROFILETYPE_INPUTPROCESSOR,
            LANG_ZH_CN,
            &OUR_CLSID,
            &OUR_PROFILE,
            HKL::default(),
            ACTIVATION_FLAGS,
        )
        .map_err(|e| format!("ActivateProfile(mgr): {e}"))?;
        Ok(())
    }
}

/// 恢复: ChangeCurrentLanguage(原 langid) — 系统会用该语言上次激活的 profile
/// (HKL 微软拼音 / 任何 TSF 输入法都适用, 不需要精确 profile GUID)
pub fn restore(snap: &ImeSnapshot) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let p = CoCreateInstance::<_, ITfInputProcessorProfiles>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .map_err(|e| format!("CoCreateInstance: {e}"))?;
        p.ChangeCurrentLanguage(snap.langid)
            .map_err(|e| format!("ChangeCurrentLanguage: {e}"))?;
        Ok(())
    }
}

/// RAII Guard — 进入函数自动切, 退出/panic 自动恢复
pub struct ImeGuard {
    snapshot: Option<ImeSnapshot>,
}

impl ImeGuard {
    /// 进入「微客 AI 输入」发送模式
    pub fn enter() -> Self {
        let snapshot = capture_current();

        // 优化: 不论当前是不是「微客 AI 输入」, 都切 (基础接口拿不到精确 profile,
        // 安全起见每次都切换, 200ms 延迟可接受)

        match activate_wechat_ai() {
            Ok(_) => crate::runtime_log::info(&format!(
                "[ime_switch] ✓ 切到「微客 AI 输入」(原 lang=0x{:04x}, 发送中...)",
                snapshot.as_ref().map(|s| s.langid).unwrap_or(0)
            )),
            Err(e) => crate::runtime_log::warn(&format!(
                "[ime_switch] 切到「微客 AI 输入」失败: {} → 走 fallback (剪贴板)",
                e
            )),
        }
        Self { snapshot }
    }
}

impl Drop for ImeGuard {
    fn drop(&mut self) {
        let Some(snap) = self.snapshot.take() else {
            return;
        };
        // 无论当前是不是「微客 AI 输入」, 切回原 langid 都无害 (系统会选该语言上次激活的 profile)
        match restore(&snap) {
            Ok(_) => crate::runtime_log::info(&format!(
                "[ime_switch] ✓ 恢复原 IME (lang=0x{:04x}, 老板无感)",
                snap.langid
            )),
            Err(e) => crate::runtime_log::warn(&format!(
                "[ime_switch] 恢复原 IME 失败: {} (老板可能需要手动切回)",
                e
            )),
        }
    }
}
