# soak-report.ps1 - P0-3 挂机报告生成 (由 run-soak.ps1 收尾调用) — PS5 保守语法
param(
  [string]$RunDir = "D:\soak_run",
  [string]$Repo = "D:\minimax_backup\workspace\WechatAIBot-Rust",
  [string]$Stamp = "na",
  [int]$Pid0 = 0
)
$ErrorActionPreference = "Continue"
$outDir = Join-Path $Repo "tests\soak"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

# --- 延迟指标 ---
$lat = @()
$mfile = Join-Path $RunDir "data\soak_metrics.jsonl"
if (Test-Path $mfile) {
  $lat = Get-Content $mfile | ForEach-Object {
    try { ($_ | ConvertFrom-Json).latency_ms } catch { }
  }
}
$sorted = @($lat | Sort-Object)
function Get-Pct {
  param($arr, [double]$p)
  if ($arr.Count -eq 0) { return -1 }
  $idx = [math]::Floor($arr.Count * $p)
  if ($idx -ge $arr.Count) { $idx = $arr.Count - 1 }
  return $arr[$idx]
}
$p50 = Get-Pct $sorted 0.50
$p95 = Get-Pct $sorted 0.95
$p99 = Get-Pct $sorted 0.99
$mx = -1
if ($sorted.Count -gt 0) { $mx = $sorted[$sorted.Count - 1] }

# --- 回复率 ---
$total = 0
$replied = 0
if (Test-Path $mfile) {
  Get-Content $mfile | ForEach-Object {
    try {
      $j = $_ | ConvertFrom-Json
      $script:total = $script:total + 1
      if ($j.replied) { $script:replied = $script:replied + 1 }
    } catch { }
  }
}

# --- 内存增长 (取 30 分钟暖机后首样本 vs 末样本, 阈值 100MB) ---
$memGrow = -1
$memFirst = -1
$memLast = -1
$csv = Join-Path $RunDir "memory_samples.csv"
if (Test-Path $csv) {
  $rows = @(Import-Csv $csv)
  if ($rows.Count -ge 2) {
    $idxFirst = 30
    if ($idxFirst -ge $rows.Count) { $idxFirst = $rows.Count - 1 }
    $memFirst = [double]$rows[$idxFirst].ws_mb
    $memLast = [double]$rows[$rows.Count - 1].ws_mb
    $memGrow = [math]::Round($memLast - $memFirst, 1)
  }
}

# --- 卡死/看门狗 (runtime.log 关键词计数) ---
$hangCount = 0
$wdCount = 0
$errCount = 0
$log = Join-Path $RunDir "data\runtime.log"
if (Test-Path $log) {
  $content = Get-Content $log -Raw -ErrorAction SilentlyContinue
  $hangCount = ([regex]::Matches($content, "180s 接管|主循环接管")).Count
  $wdCount = ([regex]::Matches($content, "看门狗|watchdog")).Count
  $errCount = ([regex]::Matches($content, "\[ERROR\]")).Count
}

$latPass = $false
if ($p95 -ge 0 -and $p95 -lt 8000) { $latPass = $true }
$memPass = $false
if ($memGrow -ge 0 -and $memGrow -lt 100) { $memPass = $true }
$verdict = "PASS"
if ($hangCount -gt 0 -or $wdCount -gt 0) { $verdict = "FAIL" }
if (-not ($latPass -and $memPass)) { $verdict = "WARN" }
if ($total -eq 0) { $verdict = "FAIL" }

$rate = 0
if ($total -gt 0) { $rate = [math]::Round(100.0 * $replied / $total, 1) }

$rep = @'
# P0-3 挂机指标报告 (__STAMP__)

- 运行目录: __RUNDIR__ (独立数据目录, 与装机位隔离)
- 进程: wechat-ai-bot.exe (WEIKEAI_SOAK=1, headless 真实进程: quota tick / runtime_log / stats / ReplyPipeline 全链)
- 消息注入: 合成客户消息按间隔走真实 ReplyPipeline (白名单→KB→RAG→LLM HTTP→回复)
- 登录链路: 真实 auth 客户端 (ensure_token→login→JWT) 指向进程内 mock (127.0.0.1:44610), 零云端

## 验收指标

| 指标 | 阈值 | 实测 | 结论 |
|---|---|---|---|
| 卡死 (主循环 180s 接管) | 0 | __HANG__ | __HANGPASS__ |
| 看门狗拉起 | 0 | __WD__ | __WDPASS__ |
| 内存增长 (暖机30分钟后 WS) | <100MB | __MEMGROW__ MB (__MEMF__ → __MEML__) | __MEMPASS__ |
| P95 回复延迟 | <8000ms | __P95__ ms | __LATPASS__ |

## 明细

- 注入消息总数: __TOTAL__, 产出回复: __REPLIED__ (回复率 __RATE__%)
- 延迟: P50=__P50__ ms, P95=__P95__ ms, P99=__P99__ ms, MAX=__MAX__ ms (mock LLM 模拟延迟计入)
- runtime.log [ERROR] 行数: __ERR__
- 采样明细: __RUNDIR__\memory_samples.csv ; 逐条延迟: __RUNDIR__\data\soak_metrics.jsonl
- 运行日志: __RUNDIR__\data\runtime.log

**总评: __VERDICT__**
'@
$hp = "FAIL"; if ($hangCount -eq 0) { $hp = "PASS" }
$wp = "FAIL"; if ($wdCount -eq 0) { $wp = "PASS" }
$mp = "FAIL"; if ($memPass) { $mp = "PASS" }
$lp = "FAIL"; if ($latPass) { $lp = "PASS" }

$rep = $rep.Replace("__STAMP__", $Stamp).Replace("__RUNDIR__", $RunDir)
$rep = $rep.Replace("__HANG__", "$hangCount").Replace("__HANGPASS__", $hp)
$rep = $rep.Replace("__WD__", "$wdCount").Replace("__WDPASS__", $wp)
$rep = $rep.Replace("__MEMGROW__", "$memGrow").Replace("__MEMF__", "$memFirst").Replace("__MEML__", "$memLast").Replace("__MEMPASS__", $mp)
$rep = $rep.Replace("__P95__", "$p95").Replace("__P50__", "$p50").Replace("__P99__", "$p99").Replace("__MAX__", "$mx").Replace("__LATPASS__", $lp)
$rep = $rep.Replace("__TOTAL__", "$total").Replace("__REPLIED__", "$replied").Replace("__RATE__", "$rate")
$rep = $rep.Replace("__ERR__", "$errCount").Replace("__VERDICT__", $verdict)

$repPath = Join-Path $outDir ("soak-report-" + $Stamp + ".md")
[System.IO.File]::WriteAllText($repPath, $rep, (New-Object System.Text.UTF8Encoding($false)))

$obj = New-Object PSObject -Property @{ verdict = $verdict; total = $total; replied = $replied; p95_ms = $p95; mem_grow_mb = $memGrow; hangs = $hangCount; watchdogs = $wdCount; report = $repPath }
$obj | ConvertTo-Json | Out-File (Join-Path $outDir "soak-verdict.json") -Encoding utf8
Write-Host ("REPORT=" + $repPath)
Write-Host ("VERDICT=" + $verdict)
