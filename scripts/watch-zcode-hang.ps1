# 微客AI 卡死取证器 (老板 9/12 "聊天会导致 zcode 卡死" 取证)
# 用法: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\watch-zcode-hang.ps1
# 原理: 每 5s 用 SendMessageTimeout(SMTO_ABORTIFHUNG, 800ms) 探 ZCode 主窗是否响应;
#   一旦"有响应 → 无响应"翻转, 立刻落盘: ZCode 线程 wait reason/CPU + bot 状态 + CPU 前 8 进程
#   + bot runtime.log 末几行 → %TEMP%\zcode-hang-evidence.log
# 代价: 空闲时每 5s 一次 0ms 级探活, 无感知; 只读不写业务数据。
param([int]$Minutes = 480)
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class HangProbe {
  [DllImport("user32.dll", SetLastError=true)]
  public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam, uint fuFlags, uint uTimeout, out IntPtr lpdwResult);
}
"@
$out = Join-Path $env:TEMP 'zcode-hang-evidence.log'
function Write-Ev($m) {
  $line = "[{0}] {1}" -f (Get-Date -Format 'HH:mm:ss.fff'), $m
  Add-Content -Path $out -Value $line -Encoding UTF8
}
Write-Ev "watch start (${Minutes}min) → $out"
$deadline = (Get-Date).AddMinutes($Minutes)
$unresponsive = $false
while ((Get-Date) -lt $deadline) {
  $z = Get-Process -Name 'ZCode' -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
  if ($z) {
    $r = [IntPtr]::Zero
    # SMTO_ABORTIFHUNG = 0x0002 → 目标挂起时立即返回 0 (不阻塞我们)
    $ok = [HangProbe]::SendMessageTimeout($z.MainWindowHandle, 0, [IntPtr]::Zero, [IntPtr]::Zero, 2, 800, [ref]$r)
    if ($ok -eq [IntPtr]::Zero) {
      if (-not $unresponsive) {
        $unresponsive = $true
        Write-Ev "===== ZCode 无响应 (pid=$($z.Id)) — 抓现场 ====="
        Write-Ev ("ZCode CPU={0:N1}s 线程数={1} 内存={2:N0}MB" -f $z.CPU, $z.Threads.Count, ($z.WorkingSet64 / 1MB))
        $z.Threads | Sort-Object TotalProcessorTime -Descending | Select-Object -First 8 | ForEach-Object {
          Write-Ev ("  ZCode tid={0} state={1} wait={2} cpu={3:N2}s" -f $_.Id, $_.ThreadState, $_.WaitReason, $_.TotalProcessorTime.TotalSeconds)
        }
        $bot = Get-Process -Name 'wechat-ai-bot' -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($bot) {
          Write-Ev ("  bot pid={0} CPU={1:N1}s 线程={2} 句柄={3}" -f $bot.Id, $bot.CPU, $bot.Threads.Count, $bot.HandleCount)
        } else {
          Write-Ev "  bot 未运行"
        }
        Write-Ev "  --- CPU 前 8 ---"
        Get-Process | Sort-Object CPU -Descending | Select-Object -First 8 | ForEach-Object {
          Write-Ev ("    {0} pid={1} cpu={2:N1}s mem={3:N0}MB" -f $_.ProcessName, $_.Id, $_.CPU, ($_.WorkingSet64 / 1MB))
        }
        $rl = Join-Path $env:LOCALAPPDATA '微客AI助手\data\runtime.log'
        if (Test-Path $rl) {
          Write-Ev "  --- bot runtime.log 末 6 行 ---"
          Get-Content $rl -Encoding UTF8 -Tail 6 | ForEach-Object { Write-Ev ("    " + $_) }
        }
      }
    } elseif ($unresponsive) {
      Write-Ev "ZCode 恢复响应"
      $unresponsive = $false
    }
  }
  Start-Sleep -Seconds 5
}
Write-Ev "watch end"
