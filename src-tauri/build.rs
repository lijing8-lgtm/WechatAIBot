fn main() {
    // A9-3(老板 9/2 13:07 "任务栏图标白边"): tauri-build 不声明 icons 目录的 rerun-if-changed,
    //   换图标文件不会触发 build script 重跑 → 复用旧 OUT_DIR/resource.lib (旧图标嵌入)。
    //   根治: 显式声明 icons/ 与 tauri.conf.json 变更时重跑, 保证图标永远新鲜嵌入。
    println!("cargo:rerun-if-changed=icons");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    tauri_build::build();
}
