# Force the WeikeAI window to the foreground and VERIFY it (report the check, don't assume).
# Windows only lets a background process raise a window after a user-input event; tapping a
# modifier key first releases that restriction (same trick as click-app.ps1). Retries a few
# times because the foreground can be stolen back immediately.
# ASCII-only comments on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK).
# Usage: powershell -File scripts\focus-app.ps1
$ErrorActionPreference = "Stop"
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class F {
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowTextLengthW(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern IntPtr SetFocus(IntPtr h);
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
}
"@
$prod = ([char]0x5FAE + [char]0x5BA2 + "AI" + [char]0x52A9 + [char]0x624B)
$found = [IntPtr]::Zero
$cb = [F+EnumProc]{
  param($h, $l)
  $len = [F]::GetWindowTextLengthW($h)
  if ($len -lt 3) { return $true }
  $sb = New-Object System.Text.StringBuilder ($len + 2)
  [void][F]::GetWindowTextW($h, $sb, $sb.Capacity)
  if ($sb.ToString() -eq $prod) { $script:found = $h; return $false }
  return $true
}
[void][F]::EnumWindows($cb, [IntPtr]::Zero)
if ($found -eq [IntPtr]::Zero) { Write-Host "NO_MAIN"; exit 1 }

for ($i = 1; $i -le 4; $i++) {
  if ([F]::IsIconic($found)) { [void][F]::ShowWindow($found, 9) }
  [F]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)   # VK_MENU down
  [F]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)   # VK_MENU up
  $fg = [F]::GetForegroundWindow()
  $fpid = 0; $tpid = 0
  [void][F]::GetWindowThreadProcessId($fg, [ref]$fpid)
  $myth = [F]::GetCurrentThreadId()
  $fgth = [F]::GetWindowThreadProcessId($fg, [ref]$fpid)
  # attach input queues so SetForegroundWindow is honoured
  [void][F]::AttachThreadInput($myth, $fgth, $true)
  [void][F]::BringWindowToTop($found)
  [void][F]::SetForegroundWindow($found)
  [void][F]::SetFocus($found)
  [void][F]::AttachThreadInput($myth, $fgth, $false)
  Start-Sleep -Milliseconds 350
  if ([F]::GetForegroundWindow() -eq $found) { Write-Host ("FOCUSED after try " + $i); exit 0 }
}
Write-Host ("FOCUS_FAILED fg=" + [F]::GetForegroundWindow() + " want=" + $found)
exit 2
