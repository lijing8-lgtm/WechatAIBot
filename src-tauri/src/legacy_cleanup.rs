// legacy_cleanup.rs — v5.8.4 (老板 9/12 拍板"修复打包上传")
//
// 老板原话背景: 开始菜单里留着历史残留快捷方式, 点开启动的是旧版/诊断版/测试版
//   (实证 9/12: `开始菜单\程序\微客AI助手\微客AI助手.lnk` 指向旧安装位 5.7.3,
//    其卸载项指向旧卸载器; 另有指向 `C:\Program Files\WechatAIBotRust\`(已不存在)、
//    `C:\WechatAI-Diag\`、`C:\build_tmp\WechatAI_v532_test\` 的三条)
//   → 客户点错就启动旧版抢微信, 或看到空白图标。
//
// 另: Win11 默认把新出现的托盘图标折叠进 "^" 溢出区 (`IsPromoted` 缺席),
//   客户以为软件没启动 → 这里把它提为任务栏常显。
//
// 设计取舍:
//   * 保守删除: 必须同时满足「快捷方式名字是我们的」+「目标路径含已知历史标识」
//     +「目标不是当前 exe」三条才删 —— 绝不误删用户自己的快捷方式。
//   * 托盘只补不抢: 只在 `IsPromoted` **缺席**(=系统默认隐藏)时写 1;
//     若用户显式设成 0 (自己收起来了) 就尊重, 不动。
//   * 全部走一条 PowerShell (EncodedCommand, UTF-16LE+base64 免引号/编码坑),
//     输出逐行回灌 runtime.log 的 WARN (release 里 info 是 no-op, 必须用 warn 才留痕)。
//   * 幂等: 清过了再跑无事发生; 托盘已常显则打 TRAY_ALREADY。

use std::process::Command;

/// 已知的历史安装位置标识 (出现在快捷方式目标路径里 = 不是当前版本)
const LEGACY_MARKERS: &[&str] = &[
    "WechatAIBot-Rust",   // 旧正式位 + 旧开始菜单目录名
    "WechatAI-Diag",      // 诊断位
    "WechatAI_v532_test", // 5.6.0 测试位
    "WechatAIBotRust",    // C:\Program Files\WechatAIBotRust (已不存在)
];

/// 属于我们的快捷方式名 (只对这些动手)
const OUR_LNK_NAMES: &[&str] = &[
    "微客AI助手",
    "WechatAIBot",
    "WechatAIBot-Rust",
    "卸载 微客AI助手",
];

/// 后台维护入口 (best-effort, 任何失败只记日志不抛)
pub fn run_once() {
    let exe = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().to_string(),
        Err(e) => {
            crate::runtime_log::warn(&format!("[maint] current_exe 取不到, 跳过: {e}"));
            return;
        }
    };
    let script = build_script(&exe);
    match run_powershell(&script) {
        Ok(out) => {
            let mut touched = 0usize;
            for line in out.lines() {
                let l = line.trim();
                if l.is_empty() {
                    continue;
                }
                if l.starts_with("LNK_DELETED") || l.starts_with("DIR_DELETED") || l.starts_with("TRAY_PROMOTED") {
                    touched += 1;
                }
                crate::runtime_log::warn(&format!("[maint] {l}"));
            }
            crate::runtime_log::warn(&format!(
                "[maint] 历史残留清理完成: 本次改动 {touched} 处 (exe={exe})"
            ));
        }
        Err(e) => crate::runtime_log::warn(&format!("[maint] PowerShell 执行失败(忽略): {e}")),
    }
}

fn build_script(exe_path: &str) -> String {
    // 9/28 审计: exe 路径进 PowerShell 单引号字面量前转义 (PS 规范: 单引号写两遍)。
    //   安装目录若被换到含单引号的路径 (需本机权限, 非远程面), 不转义可注入 PS 语句。
    let exe_path = exe_path.replace("'", "''");

    let names = OUR_LNK_NAMES
        .iter()
        .map(|n| format!("'{}'", n))
        .collect::<Vec<_>>()
        .join(",");
    let marks = LEGACY_MARKERS
        .iter()
        .map(|n| format!("'{}'", n))
        .collect::<Vec<_>>()
        .join(",");

    // 注意: 这里只做"枚举 + 判断 + 删除/写注册表", 不做任何网络/交互
    format!(
        r#"$ErrorActionPreference='SilentlyContinue'
# v5.8.4: 强制 stdout 走 UTF-8 —— 否则 PowerShell 按 GBK 输出, Rust 侧按 UTF-8 读
#   中文路径会变成 U+FFFD 乱码 (实测 '微客AI助手' → '微锟斤拷AI锟斤拷锟斤拷'), 日志就没法取证了。
[Console]::OutputEncoding=[System.Text.Encoding]::UTF8
$OutputEncoding=[System.Text.Encoding]::UTF8
$cur = '{exe_path}'
function Norm([string]$s) {{ try {{ return [System.IO.Path]::GetFullPath($s).TrimEnd('\').ToLowerInvariant() }} catch {{ return ($s).TrimEnd('\').ToLowerInvariant() }} }}
$curN = Norm $cur
$ourNames = @({names})
$marks = @({marks})
$sh = New-Object -ComObject WScript.Shell
$root = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
$killed = 0
Get-ChildItem $root -Filter *.lnk -Recurse -ErrorAction SilentlyContinue | ForEach-Object {{
  $lnk = $_.FullName
  $base = [System.IO.Path]::GetFileNameWithoutExtension($lnk)
  if ($ourNames -notcontains $base) {{ return }}
  $t = ''
  try {{ $t = $sh.CreateShortcut($lnk).TargetPath }} catch {{ return }}
  if (-not $t) {{ return }}
  if ((Norm $t) -eq $curN) {{ return }}
  $hit = $false
  foreach ($m in $marks) {{ if ($t.ToLowerInvariant().Contains($m.ToLowerInvariant())) {{ $hit = $true }} }}
  if (-not $hit) {{ return }}
  Remove-Item $lnk -Force -ErrorAction SilentlyContinue
  if (-not (Test-Path $lnk)) {{ Write-Output ('LNK_DELETED  ' + $lnk + '  ->  ' + $t) }}
}}
foreach ($d in @((Join-Path $root '微客AI助手'), (Join-Path $root 'WechatAIBot-Rust'))) {{
  if (Test-Path $d) {{
    if (-not (Get-ChildItem $d -Force -ErrorAction SilentlyContinue)) {{
      Remove-Item $d -Force -Recurse -ErrorAction SilentlyContinue
      if (-not (Test-Path $d)) {{ Write-Output ('DIR_DELETED  ' + $d) }}
    }}
  }}
}}
$nk = 'HKCU:\Control Panel\NotifyIconSettings'
Get-ChildItem $nk -ErrorAction SilentlyContinue | ForEach-Object {{
  $p = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
  if (-not $p) {{ return }}
  if (-not $p.ExecutablePath) {{ return }}
  if ((Norm $p.ExecutablePath) -ne $curN) {{ return }}
  if ($null -eq $p.IsPromoted) {{
    New-ItemProperty -Path $_.PSPath -Name IsPromoted -PropertyType DWord -Value 1 -Force -ErrorAction SilentlyContinue | Out-Null
    $chk = (Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue).IsPromoted
    if ($chk -eq 1) {{ Write-Output ('TRAY_PROMOTED  ' + $_.PSChildName) }} else {{ Write-Output ('TRAY_WRITE_FAIL  ' + $_.PSChildName) }}
  }} else {{
    Write-Output ('TRAY_ALREADY  IsPromoted=' + $p.IsPromoted)
  }}
}}
Write-Output 'MAINT_DONE'
"#
    )
}

/// 跑一条 PowerShell (-EncodedCommand: UTF-16LE + base64, 免中文/引号/换行坑)
fn run_powershell(script: &str) -> Result<String, String> {
    use base64::{engine::general_purpose, Engine as _};
    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let encoded = general_purpose::STANDARD.encode(&utf16);

    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
        &encoded,
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| format!("spawn powershell: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "exit={:?} stderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 脚本里必须带上我们认领的三个约束, 防止以后有人手滑放宽成"删所有 lnk"
    #[test]
    fn script_keeps_conservative_guards() {
        let s = build_script(r"C:\Users\X\AppData\Local\微客AI助手\wechat-ai-bot.exe");
        assert!(s.contains("$ourNames -notcontains $base"), "缺少『名字必须是我们的』闸");
        assert!(s.contains("-eq $curN"), "缺少『目标不是当前 exe 才动』闸");
        assert!(s.contains("foreach ($m in $marks)"), "缺少『目标必须含历史标识』闸");
        for m in LEGACY_MARKERS {
            assert!(s.contains(m), "历史标识 {m} 未进脚本");
        }
        for n in OUR_LNK_NAMES {
            assert!(s.contains(n), "快捷方式名 {n} 未进脚本");
        }
    }

    /// 托盘只补不抢: 缺席才写 1, 已有值(含用户设的 0)一律不动
    #[test]
    fn tray_promotion_never_overrides_user() {
        let s = build_script(r"C:\x\wechat-ai-bot.exe");
        assert!(s.contains("if ($null -eq $p.IsPromoted)"), "缺少『只在缺席时写』判据");
        assert!(s.contains("TRAY_ALREADY"), "缺少尊重用户既有设置的分支");
    }
}
