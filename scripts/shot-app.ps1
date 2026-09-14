# Capture the WeikeAI main window to PNG (real pixels, no eyeballing of process state).
# Why PrintWindow(flag=2): WebView2 content is not captured by BitBlt screen copy when the
# window is occluded; PrintWindow with PW_RENDERFULLCONTENT asks the app to render itself.
# The app also starts MINIMIZED (Tauri Window iconic=True, rect -32000) -> SW_RESTORE first,
# otherwise the capture returns NO_MAIN.
# ASCII-only on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK; Chinese literals would corrupt).
# Usage: powershell -NoProfile -ExecutionPolicy Bypass -File scripts\shot-app.ps1 -Out <png>
param([string]$Out = "shot.png")
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class W {
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowTextLengthW(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
"@

# 1) locate the main window by TITLE (regardless of visibility: after a silent update the app
#    starts hidden to tray -- vis=False -- while the Tauri window still exists and renders)
$found = [IntPtr]::Zero
$titleFound = ""
$cb = [W+EnumProc]{
  param($h, $l)
  $len = [W]::GetWindowTextLengthW($h)
  if ($len -lt 3) { return $true }
  $sb = New-Object System.Text.StringBuilder ($len + 2)
  [void][W]::GetWindowTextW($h, $sb, $sb.Capacity)
  $t = $sb.ToString()
  if ($t -eq ([char]0x5FAE + [char]0x5BA2 + "AI" + [char]0x52A9 + [char]0x624B)) {
    $script:found = $h; $script:titleFound = $t; return $false
  }
  return $true
}
[void][W]::EnumWindows($cb, [IntPtr]::Zero)
if ($found -eq [IntPtr]::Zero) { Write-Host "NO_MAIN"; exit 1 }

# 2) show + un-minimize + place on screen (restore alone leaves it at the taskbar position)
[void][W]::ShowWindow($found, 5)   # SW_SHOW
if ([W]::IsIconic($found)) { [void][W]::ShowWindow($found, 9) }  # SW_RESTORE
Start-Sleep -Milliseconds 400
[void][W]::SetWindowPos($found, [IntPtr]::Zero, 60, 40, 0, 0, 0x0001 -bor 0x0004) # NOSIZE|NOZORDER
Start-Sleep -Milliseconds 300
[void][W]::SetForegroundWindow($found)
Start-Sleep -Milliseconds 700

# 3) capture with PW_RENDERFULLCONTENT (flag=2)
$r = New-Object W+RECT
[void][W]::GetWindowRect($found, [ref]$r)
$w = $r.R - $r.L; $h = $r.B - $r.T
if ($w -le 0 -or $h -le 0) { Write-Host "BAD_RECT $w x $h"; exit 1 }
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
$ok = [W]::PrintWindow($found, $hdc, 2)
$g.ReleaseHdc($hdc); $g.Dispose()
$abs = [System.IO.Path]::GetFullPath($Out)
$bmp.Save($abs, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Host ("SHOT ok=" + $ok + " rect=" + $r.L + "," + $r.T + " " + $w + "x" + $h + " fg=" + ([W]::GetForegroundWindow() -eq $found) + " -> " + $abs)
