# Scroll the WeikeAI window content (WebView2) so off-screen header rows come into view.
# Why wheel events: the content area is a web page inside WebView2; there is no child HWND to
# address, and keyboard focus may sit on some inner element -- a real wheel event always scrolls.
# ASCII-only comments on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK).
# Usage: powershell -File scripts\scroll-app.ps1 -X 400 -Y 300 -Notches -6   (negative = up)
param([int]$X = 400, [int]$Y = 300, [int]$Notches = -6, [switch]$Keys)
$ErrorActionPreference = "Stop"
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class S {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
}
"@
if ($Keys) {
  # keyboard scroll: independent of where the pointer is (the page is a web document inside
  # WebView2; wheel events only scroll if the pointer happens to be over the scroll container)
  foreach ($vk in @(0x24, 0x21, 0x21)) {   # VK_HOME, VK_PRIOR (PageUp) x2
    [S]::keybd_event([byte]$vk, 0, 0, [UIntPtr]::Zero)
    [S]::keybd_event([byte]$vk, 0, 2, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 250
  }
  Write-Host "SCROLL keys HOME+PageUp x2"
  exit 0
}
$old = New-Object S+POINT
[void][S]::GetCursorPos([ref]$old)
[void][S]::SetCursorPos($X, $Y)
Start-Sleep -Milliseconds 150
# WHEEL = 0x0800; delta in high word of mouseData (signed): +120 = one notch down, -120 = up
$delta = if ($Notches -ge 0) { 120 } else { -120 }
for ($i = 0; $i -lt [Math]::Abs($Notches); $i++) {
  [void][S]::mouse_event(0x0800, 0, 0, [uint32]([int64]$delta -band 0xFFFFFFFF), [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 60
}
Start-Sleep -Milliseconds 400
[void][S]::SetCursorPos($old.X, $old.Y)
Write-Host ("SCROLL " + $Notches + " notches at " + $X + "," + $Y)
