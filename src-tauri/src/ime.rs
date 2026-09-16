// P12-C (老板 8/30 18:59 拍板 A+B+C): TSF 输入法注入 native 模块
//   借鉴 WePulse 的 WePulseTextService 设计思路 (named pipe + UTF-16 text)
//   但老板当前用 mouse_event/SendInput + 剪贴板注入, 改造为通过 WechatAIBot.IME.dll 注入
//   注意: 这是简化版, 完整 TSF COM 实现需要 OPENLESS 框架 (3000+ 行 C++)
//        老板如需深度反检测, 后续可替换
//
// 使用方式:
//   1. Tauri 启动时 LoadLibrary("WechatAIBot.IME.dll")
//   2. GetProcAddress("InjectTextW")
//   3. 直接调用 InjectTextW(text_ptr, char_count)
//   (named pipe 路径留给后续调试或跨进程调用)
use std::sync::OnceLock;

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
type InjectTextFn = unsafe extern "C" fn(*const u16, u32) -> i32;
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
type GetVersionFn = unsafe extern "C" fn() -> *const i8;

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
struct ImeHandle {
    _module: libloading::Library,
    inject: InjectTextFn,
    _get_version: GetVersionFn,
}

#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
static IME: OnceLock<Result<ImeHandle, String>> = OnceLock::new();

/// 加载 WechatAIBot.IME.dll (exe 同目录优先, 其次 ime/ 子目录)
/// 失败时返回错误 (不影响主流程 — 老板 SendInput 是 fallback)
/// v5.8.2: 旧版只按裸文件名 LoadLibrary → 资源铺在 ime/ 子目录时永远找不到;
///   改为**绝对路径**按候选顺序找 (exe 同目录 → exe\ime\), 与 ime_register 的搜索顺序一致。
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
fn load_ime() -> Result<&'static ImeHandle, &'static str> {
    let result = IME.get_or_init(|| {
        unsafe {
            let mut cands: Vec<std::path::PathBuf> = Vec::new();
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    cands.push(dir.join("WechatAIBot.IME.dll"));
                    cands.push(dir.join("ime").join("WechatAIBot.IME.dll"));
                }
            }
            cands.push(std::path::PathBuf::from("WechatAIBot.IME.dll"));
            let mut last_err = String::from("未找到 WechatAIBot.IME.dll");
            for p in cands {
                match libloading::Library::new(&p) {
                    Ok(lib) => {
                        let inject: InjectTextFn = *lib.get(b"InjectTextW\0")
                            .map_err(|e| format!("GetProcAddress InjectTextW 失败: {}", e))?;
                        let get_ver: GetVersionFn = *lib.get(b"IME_GetVersion\0")
                            .map_err(|e| format!("GetProcAddress IME_GetVersion 失败: {}", e))?;
                        let v = get_ver();
                        let v_str = std::ffi::CStr::from_ptr(v as *const i8).to_string_lossy();
                        crate::runtime_log::warn(&format!(
                            "[ime] DLL 加载成功 ({}): {}", p.display(), v_str
                        ));
                        return Ok(ImeHandle {
                            _module: lib,
                            inject,
                            _get_version: get_ver,
                        });
                    }
                    Err(e) => last_err = format!("{}: {}", p.display(), e),
                }
            }
            Err(last_err)
        }
    });
    result.as_ref().map_err(|e| e.as_str())
}

/// 通过 IME DLL 注入文本到焦点窗口
/// 成功: true; 失败: false (调用方应 fallback 到 mouse_event + 剪贴板)
#[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
pub fn inject_text_via_ime(text: &str) -> bool {
    let handle = match load_ime() {
        Ok(h) => h,
        Err(e) => {
            crate::runtime_log::warn(&format!("[ime] DLL 加载失败, 用 fallback (SendInput+剪贴板): {}", e));
            return false;
        }
    };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0); // null 终止 (DLL 用 wcs* 系列 API)
    let char_count = wide.len() as u32;  // 含 null
    unsafe {
        let result = (handle.inject)(wide.as_ptr(), char_count);
        if result == 0 {
            crate::runtime_log::info(&format!("[ime] 注入成功 ({} 字符)", text.chars().count()));
            true
        } else {
            crate::runtime_log::warn(&format!("[ime] 注入失败 code={}", result));
            false
        }
    }
}