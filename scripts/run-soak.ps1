# run-soak.ps1 - P0-3 测试挂机驱动 (老板目标模式 9/7)
# 用法: powershell -File scripts\run-soak.ps1 -Hours 8 [-IntervalMs 30000] [-Smoke]
# 产出: D:\soak_run\soak_metrics.jsonl (app 内写)
#       D:\soak_run\memory_samples.csv (本脚本 60s 采样)
#       tests\soak\soak-report-<时间戳>.md (结束报告)
#       tests\soak\soak-verdict.json (结论 marker)
param(
  [double]$Hours = 8,
  [int]$IntervalMs = 30000,
  [switch]$Smoke
)
$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$run = "D:\soak_run"
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"

# ===== 1) 准备独立运行目录 (不碰 D:\WechatAIBot-Rust 装机位) =====
New-Item -ItemType Directory -Force -Path "$run\data\packs" | Out-Null
Copy-Item "$repo\src-tauri\target\release\wechat-ai-bot.exe" "$run\wechat-ai-bot.exe" -Force
Copy-Item "$repo\src-tauri\target\release\WebView2Loader.dll" "$run\WebView2Loader.dll" -Force -ErrorAction SilentlyContinue
Copy-Item "$repo\data\packs\*.json" "$run\data\packs\" -Force
Copy-Item "$repo\data\persona.json" "$run\data\persona.json" -Force
Copy-Item "$repo\data\templates" "$run\data\templates" -Recurse -Force -ErrorAction SilentlyContinue
# 独立 config.json: 端点全部指向本进程内 mock 服务器 (零云端/零微信/零成本)
# 注意: 必须 UTF-8 无 BOM — serde_json 拒绝 BOM (PS5 Out-File utf8 带 BOM, 实测踩坑)
$configJson = @"
{
  "ai": {
    "endpoint": "http://127.0.0.1:44610",
    "auth_url": "http://127.0.0.1:44610",
    "phone": "13800000000",
    "password": "soak-only-plaintext"
  },
  "close_behavior": "exit"
}
"@
[System.IO.File]::WriteAllText("$run\data\config.json", $configJson, (New-Object System.Text.UTF8Encoding($false)))
Remove-Item "$run\data\soak_metrics.jsonl" -Force -ErrorAction SilentlyContinue
Remove-Item "$run\memory_samples.csv" -Force -ErrorAction SilentlyContinue

# ===== 2) 启动 (独立环境变量, 只影响本进程) =====
$env:WEIKEAI_SOAK = "1"
$env:WEIKEAI_SOAK_INTERVAL_MS = "$IntervalMs"
if ($Smoke) { $env:WEIKEAI_SOAK_LLM_DELAY_MS = "200" }
$proc = Start-Process -FilePath "$run\wechat-ai-bot.exe" -WorkingDirectory $run -PassThru
"$(Get-Date -Format o) START pid=$($proc.Id) hours=$Hours interval=$IntervalMs" | Out-File "$run\soak_driver.log" -Append
Write-Host "SOAK START pid=$($proc.Id)"

# ===== 3) 内存采样循环 =====
$csv = "$run\memory_samples.csv"
"ts,ws_mb,pm_mb" | Out-File $csv -Encoding utf8
$deadline = (Get-Date).AddHours($Hours)
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Seconds 60
  $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
  if (-not $p) { "$(Get-Date -Format o) PROCESS_EXITED_EARLY" | Out-File "$run\soak_driver.log" -Append; Write-Host "PROCESS_EXITED_EARLY"; break }
  "$(Get-Date -Format o),$([math]::Round($p.WorkingSet64/1MB,1)),$([math]::Round($p.PrivateMemorySize64/1MB,1))" |
    Out-File $csv -Encoding utf8 -Append
}

# ===== 4) 收尾: 优雅关闭 (WM_CLOSE), 15s 后仍在则强杀 =====
$p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
if ($p) {
  $null = $p.CloseMainWindow()
  Start-Sleep -Seconds 15
  $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
  if ($p) { Stop-Process -Id $proc.Id -Force; "$(Get-Date -Format o) FORCED_KILL" | Out-File "$run\soak_driver.log" -Append }
  else { "$(Get-Date -Format o) GRACEFUL_EXIT" | Out-File "$run\soak_driver.log" -Append }
}
"$(Get-Date -Format o) END" | Out-File "$run\soak_driver.log" -Append

# ===== 5) 报告 =====
& powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\soak-report.ps1" -RunDir $run -Repo $repo -Stamp $stamp -Pid0 $proc.Id
