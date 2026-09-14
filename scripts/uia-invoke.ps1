# Invoke a control by (partial) accessible name inside the WeikeAI window using UI Automation.
# Why UIA instead of clicking pixels: the UI is WebView2, which publishes the DOM as an
# accessibility tree -- finding the element by name and calling InvokePattern is deterministic,
# while coordinate clicks depend on DPI/scroll/geometry guesses (missed twice on 9/14).
# ASCII-only comments on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\uia-invoke.ps1 -Name "标准版"
param([Parameter(Mandatory=$true)][string]$Name, [switch]$Dump)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$prod = ([char]0x5FAE + [char]0x5BA2 + "AI" + [char]0x52A9 + [char]0x624B)
$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty, $prod)
$win = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
if (-not $win) { Write-Host "NO_WINDOW"; exit 1 }
Write-Host ("window: " + $win.Current.Name + " class=" + $win.Current.ClassName)

$all = $win.FindAll([System.Windows.Automation.TreeScope]::Descendants,
    [System.Windows.Automation.Condition]::TrueCondition)
Write-Host ("descendants: " + $all.Count)

$hits = @()
foreach ($e in $all) {
    $n = $e.Current.Name
    if ($n -and $n.Contains($Name)) { $hits += $e }
}
Write-Host ("matches for '" + $Name + "': " + $hits.Count)

if ($Dump) {
    foreach ($e in $all) {
        $n = $e.Current.Name
        if ($n) {
            Write-Host ("  [" + $e.Current.ControlType.ProgrammaticName + "] " + $n.Substring(0, [Math]::Min(60, $n.Length)))
        }
    }
    exit 0
}

if ($hits.Count -eq 0) { Write-Host "NO_MATCH"; exit 1 }
$target = $hits[0]
Write-Host ("target: [" + $target.Current.ControlType.ProgrammaticName + "] " + $target.Current.Name)

$pat = $null
if ($target.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) {
    $pat.Invoke()
    Write-Host "INVOKED"
    exit 0
}
if ($target.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) {
    $pat.Select()
    Write-Host "SELECTED"
    exit 0
}
Write-Host "NO_PATTERN (element found but not invokable)"
exit 2
