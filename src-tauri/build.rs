fn main() {
    // A9-3(老板 9/2 13:07 "任务栏图标白边"): tauri-build 不声明 icons 目录的 rerun-if-changed,
    //   换图标文件不会触发 build script 重跑 → 复用旧 OUT_DIR/resource.lib (旧图标嵌入)。
    //   根治: 显式声明 icons/ 与 tauri.conf.json 变更时重跑, 保证图标永远新鲜嵌入。
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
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
}
