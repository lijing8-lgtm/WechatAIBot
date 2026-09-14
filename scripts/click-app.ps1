# Click at absolute screen coordinates inside the WeikeAI window.
# Why the Alt trick: Windows blocks SetForegroundWindow from a background process; tapping
# VK_MENU first releases the foreground lock so the window can be raised, then a real
# mouse_event LEFT DOWN/UP lands as user input (WebView2 ignores injected-posted messages).
# ASCII-only on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK; Chinese literals would corrupt).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\click-app.ps1 -X 640 -Y 120
param([int]$X = 0, [int]$Y = 0)
$ErrorActionPreference = "Stop"

Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class C {
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowTextLengthW(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
}
"@

# 1) bring our window to front (Alt tap first, otherwise the OS refuses the raise)
$found = [IntPtr]::Zero
$cb = [C+EnumProc]{
  param($h, $l)
  if (-not [C]::IsWindowVisible($h)) { return $true }
  $len = [C]::GetWindowTextLengthW($h)
  if ($len -lt 3) { return $true }
  $sb = New-Object System.Text.StringBuilder ($len + 2)
  [void][C]::GetWindowTextW($h, $sb, $sb.Capacity)
  if ($sb.ToString() -eq ([char]0x5FAE + [char]0x5BA2 + "AI" + [char]0x52A9 + [char]0x624B)) {
    $script:found = $h; return $false
  }
  return $true
}
[void][C]::EnumWindows($cb, [IntPtr]::Zero)
if ($found -eq [IntPtr]::Zero) { Write-Host "NO_MAIN"; exit 1 }

if ([C]::IsIconic($found)) { [void][C]::ShowWindow($found, 9) }
[C]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)   # VK_MENU down
[C]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)   # VK_MENU up
[void][C]::SetForegroundWindow($found)
[void][C]::SetWindowPos($found, [IntPtr]::Zero, 60, 40, 0, 0, 0x0001 -bor 0x0004)
Start-Sleep -Milliseconds 600

# 2) save cursor, move, click, restore (don't leave the boss's pointer somewhere odd)
$old = New-Object C+POINT
[void][C]::GetCursorPos([ref]$old)
[void][C]::SetCursorPos($X, $Y)
Start-Sleep -Milliseconds 200
[C]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)   # LEFTDOWN
Start-Sleep -Milliseconds 60
[C]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)   # LEFTUP
Start-Sleep -Milliseconds 400
[void][C]::SetCursorPos($old.X, $old.Y)
Write-Host ("CLICK " + $X + "," + $Y + " ok")
