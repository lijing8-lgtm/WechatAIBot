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
    TF_INPUTPROCESSORPROFILE, TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE, TF_IPPMF_ENABLEPROFILE,
    TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR, GUID_TFCAT_TIP_KEYBOARD,
};

// 我们注册的「微客 AI 输入」profile GUID (跟 guids.h 一致)
const OUR_CLSID: GUID = GUID::from_u128(0xa5a433da_fade_416a_a17f_9c0e_5797_5f14_u128);
const OUR_PROFILE: GUID = GUID::from_u128(0xe7cbeb67_c058_48ca_b5d9_f130_37b8_e194_u128);
const LANG_ZH_CN: u16 = 0x0804;

/// 现代激活 flag 组合 (对齐 OpenLess OPENLESS_PROFILE_ACTIVATION_FLAGS)
const ACTIVATION_FLAGS: u32 =
    TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE | TF_IPPMF_ENABLEPROFILE;

/// 当前 IME 快照
/// 老板 9/5 23:20+ 真机反馈「输入法用完没立即切回」根因修复:
///   切换走了会话级 ActivateProfile(FORSESSION), 恢复却只 ChangeCurrentLanguage —
///   微客AI输入 仍是会话默认 profile, 老板一切输入框系统又把微客AI端上来。
///   恢复必须镜像切换 → 快照要记下原 profile (clsid + guidProfile), 全零 = 拿不到 (退回只切语言)
#[derive(Debug, Clone, Copy)]
pub struct ImeSnapshot {
    pub langid: u16,
    pub clsid: GUID,
    pub guid_profile: GUID,
}

/// 捕获当前输入法 (语言 + 会话级激活的 profile)
pub fn capture_current() -> Option<ImeSnapshot> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let p = CoCreateInstance::<_, ITfInputProcessorProfiles>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        ).ok()?;
        let langid = p.GetCurrentLanguage().ok()?;
        let m = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
            &CLSID_TF_InputProcessorProfiles,
            None,
            CLSCTX_INPROC_SERVER,
        ).ok();
        let (mut clsid, mut guid_profile) = (GUID::zeroed(), GUID::zeroed());
        if let Some(m) = m {
            // catid 固定键盘类 TIP; out 参数风格 (0.58)
            let mut tip = TF_INPUTPROCESSORPROFILE::default();
            if m.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut tip).is_ok() {
                clsid = tip.clsid;
                guid_profile = tip.guidProfile;
            }
        }
        Some(ImeSnapshot { langid, clsid, guid_profile })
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

/// 恢复: 镜像切换 — legacy ChangeCurrentLanguage + 会话级 ActivateProfile 回原 profile
/// (只切语言不够: FORSESSION 的会话默认 profile 仍是微客AI, 老板下次聚焦输入框又被切走)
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
        // 快照有精确 profile (非全零) → 会话级激活回去; 全零 (捕获时拿不到, 如纯 HKL 键盘) → 只切语言
        let has_profile = snap.clsid != GUID::zeroed() && snap.guid_profile != GUID::zeroed();
        if has_profile {
            let m = CoCreateInstance::<_, ITfInputProcessorProfileMgr>(
                &CLSID_TF_InputProcessorProfiles,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .map_err(|e| format!("CoCreateInstance ProfileMgr: {e}"))?;
            m.ActivateProfile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                snap.langid,
                &snap.clsid,
                &snap.guid_profile,
                HKL::default(),
                ACTIVATION_FLAGS,
            )
            .map_err(|e| format!("ActivateProfile(mgr) restore: {e}"))?;
        }
        Ok(())
    }
}

/// RAII Guard — 进入函数自动切, 退出/panic 自动恢复
pub struct ImeGuard {
    snapshot: Option<ImeSnapshot>,
}

impl ImeGuard {
    /// 空 guard —— 什么都不做 (切也不切, 恢复也不恢复)。
    /// MERGE-20261130 回归修复: 32 位目标 (企微 WXWork.exe) 不能做会话级
    /// ActivateProfile(FORSESSION) 切换, 否则企微会重载输入子系统 → 异常下线。
    pub fn noop() -> Self {
        Self { snapshot: None }
    }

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

    /// v5.8.2 (老板 9/12 P0「卡死其他软件必须 100% 解决」): 只有**前台确实是微信**时才切输入法。
    ///
    /// 根因 (真机 + WER + 源码三证):
    ///   本函数走的是 `ActivateProfile(FORSESSION)` = **会话级**切换 —— 切的是"当前前台那个程序"
    ///   的输入法。旧代码在发送函数入口无条件切换: 只要发送瞬间前台不是微信 (老板正点着 ZCode/
    ///   浏览器/IDE), **就把老板正在用的那个程序的输入法切到「微客 AI 输入」** →
    ///   该程序的界面线程立刻进我们 TIP 的 `ActivateEx` → `StartIpcServer` → 旧 DLL 里
    ///   `WaitForSingleObject(2000ms)` 把它的界面线程**阻塞最长 2 秒** (TSF 反复激活 = 反复卡),
    ///   现象就是"聊天时其他软件卡死"(WER AppHang 记录)。
    ///   修: 前台 PID ≠ 微信 PID → 直接不切 (返回空 guard, 不切也不恢复), 老板的程序我们一根手指都不碰。
    ///   (DLL 侧也已同步改为绝不等待, 双保险。)
    pub fn enter_for_wechat(wechat_pid: u32) -> Self {
        let fg_pid = unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
            let h = GetForegroundWindow();
            if h.0.is_null() {
                0
            } else {
                let mut p = 0u32;
                GetWindowThreadProcessId(h, Some(&mut p));
                p
            }
        };
        if fg_pid == 0 || (wechat_pid != 0 && fg_pid != wechat_pid) {
            crate::runtime_log::warn(&format!(
                "[ime_switch] 前台 pid={} ≠ 微信 pid={} → 不切输入法 (防卡死老板正在用的程序, 老板 9/12 P0)",
                fg_pid, wechat_pid
            ));
            return Self { snapshot: None }; // 空 guard: Drop 时不恢复 (因为我们没切)
        }
        Self::enter()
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
                "[ime_switch] ✓ 恢复原 IME (lang=0x{:04x}, {})",
                snap.langid,
                if snap.clsid != GUID::zeroed() { "会话级 profile 已还原" } else { "仅切语言 (快照无 profile)" }
            )),
            Err(e) => crate::runtime_log::warn(&format!(
                "[ime_switch] 恢复原 IME 失败: {} (老板可能需要手动切回)",
                e
            )),
        }
    }
}
