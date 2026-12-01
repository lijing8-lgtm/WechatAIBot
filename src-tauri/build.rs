fn main() {
    // A9-3(老板 9/2 13:07 "任务栏图标白边"): tauri-build 不声明 icons 目录的 rerun-if-changed,
    //   换图标文件不会触发 build script 重跑 → 复用旧 OUT_DIR/resource.lib (旧图标嵌入)。
    //   根治: 显式声明 icons/ 与 tauri.conf.json 变更时重跑, 保证图标永远新鲜嵌入。
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    // 12-01 安全审计 (P1): IME DLL 白名单 —— 编译期把随包 DLL 的 sha256 钉进二进制,
    //   运行期加载/注册前核对文件哈希。安装目录在 %LOCALAPPDATA% = 同用户可写,
    //   没有哈希钉死时, 任何本机进程替换 DLL 就能让主程序/TSF 加载任意代码。
    // 12-02 复核审计: 32 位 WechatAIBot.IME.dll 之外, 64 位 WechatAIBotIme64.dll
    //   也要钉死 (它才是写进 COM InprocServer32、由 TSF 装载的那一个)。
    emit_dll_hash("ime/WechatAIBot.IME.dll", "IME_DLL_SHA256");
    emit_dll_hash("ime/WechatAIBotIme64.dll", "IME64_DLL_SHA256");
    tauri_build::build();
    // v5.6.1 P0-2 (目标模式 9/7): cargo test 测试二进制启动即 STATUS_ENTRYPOINT_NOT_FOUND
    //   (0xc0000139) 根治。根因: tao/tray-icon 导入 comctl32!TaskDialogIndirect (只在 v6);
    //   主程序由 tauri-build 内嵌 manifest 走 v6, 测试二进制无 manifest → 解析到 5.82 老版
    //   → 加载即死。修法: 跑测试时设 WEIKEAI_TEST_MANIFEST=1, 给本包所有链接单元内嵌
    //   带 Common-Controls v6 的 manifest (cargo 没有 lib-test 专用 link-arg 指令, 只能全量;
    //   环境变量门保证普通出包链接不受影响, rerun-if-env-changed 保证切换时正确重链)。
    println!("cargo:rerun-if-env-changed=WEIKEAI_TEST_MANIFEST");
    if std::env::var("WEIKEAI_TEST_MANIFEST").is_ok() {
        // 正斜杠路径 (反斜杠转义链路的坑: 源码 "\t" 会变 TAB, LNK1327 实测)
        let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/tests.manifest").replace('\\', "/");
        println!("cargo:rerun-if-changed=tests.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest);
    }
    // v5.8.23 (老板 9/16 铁律"1万台电脑零环境假设"): onnxruntime 的 DML EP 静态导入
    //   directml.dll/dxcore.dll/d3d12.dll, 其中前两者仅 Win10 1903+ 内置 —— 老系统
    //   (LTSC 2019=1809) 上 exe 加载即死。改为延迟加载: 进程启动不再解析, 首次调用
    //   (即 OCR 初始化, ocr.rs 已加系统版本闸拦截) 才解析。d3d12.dll 全系 Win10 自带,
    //   一并延迟无害。delayimp.lib 提供 __delayLoadHelper2。
    println!("cargo:rustc-link-arg=/DELAYLOAD:directml.dll");
    println!("cargo:rustc-link-arg=/DELAYLOAD:dxcore.dll");
    println!("cargo:rustc-link-arg=/DELAYLOAD:d3d12.dll");
    println!("cargo:rustc-link-arg=delayimp.lib");
}

/// 计算随包 IME DLL 的 sha256, 以 `cargo:rustc-env=<var>=<hex>` 钉进二进制。
/// 文件缺失 (某些 CI 只编 lib / 源码树未带 DLL) → 变量留空, 运行期跳过校验但记 WARN,
/// 不让构建本身失败。
fn emit_dll_hash(rel: &str, var: &str) {
    use sha2::{Digest, Sha256};
    let dll = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    println!("cargo:rerun-if-changed={}", rel);
    match std::fs::read(&dll) {
        Ok(bytes) => {
            let mut h = Sha256::new();
            h.update(&bytes);
            let hex: String = h.finalize().iter().map(|b| format!("{:02x}", b)).collect();
            println!("cargo:rustc-env={}={}", var, hex);
        }
        Err(_) => {
            println!("cargo:rustc-env={}=", var);
        }
    }
}
