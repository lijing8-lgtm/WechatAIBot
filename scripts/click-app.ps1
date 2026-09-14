# Click inside the WeikeAI window -- with a VERIFIED foreground raise before the click.
# Why the verification: PrintWindow renders our window even when another app covers it, so a
# capture that "looks fine" says nothing about whether a screen-coordinate click will land on us.
# Earlier attempt reported fg=False and every click silently went to whatever window was on top.
# Raise sequence: tap a modifier (releases the OS foreground lock) -> AttachThreadInput so
# SetForegroundWindow is honoured -> retry until GetForegroundWindow() == our hwnd -> click.
# ASCII-only comments on purpose (PS5 reads no-BOM UTF-8 .ps1 as GBK).
# Usage: powershell -File scripts\click-app.ps1 -X 700 -Y 136
param([int]$X = 0, [int]$Y = 0, [switch]$NoMove)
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
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr SetFocus(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
"@

$prod = ([char]0x5FAE + [char]0x5BA2 + "AI" + [char]0x52A9 + [char]0x624B)
$found = [IntPtr]::Zero
$cb = [C+EnumProc]{
  param($h, $l)
  $len = [C]::GetWindowTextLengthW($h)
  if ($len -lt 3) { return $true }
  $sb = New-Object System.Text.StringBuilder ($len + 2)
  [void][C]::GetWindowTextW($h, $sb, $sb.Capacity)
  if ($sb.ToString() -eq $prod) { $script:found = $h; return $false }
  return $true
}
[void][C]::EnumWindows($cb, [IntPtr]::Zero)
if ($found -eq [IntPtr]::Zero) { Write-Host "NO_MAIN"; exit 1 }

$raised = $false
for ($i = 1; $i -le 5; $i++) {
  if ([C]::IsIconic($found)) { [void][C]::ShowWindow($found, 9) }
  [C]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
  [C]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
  $fg = [C]::GetForegroundWindow()
  $fpid = 0
  $fgth = [C]::GetWindowThreadProcessId($fg, [ref]$fpid)
  $myth = [C]::GetCurrentThreadId()
  [void][C]::AttachThreadInput($myth, $fgth, $true)
  [void][C]::BringWindowToTop($found)
  [void][C]::SetForegroundWindow($found)
  [void][C]::SetFocus($found)
  [void][C]::AttachThreadInput($myth, $fgth, $false)
  [void][C]::SetWindowPos($found, [IntPtr]::Zero, 60, 40, 0, 0, 0x0001 -bor 0x0004)
  Start-Sleep -Milliseconds 400
  if ([C]::GetForegroundWindow() -eq $found) { $raised = $true; break }
}
if (-not $raised) { Write-Host "RAISE_FAILED (click not attempted)"; exit 2 }

$r = New-Object C+RECT
[void][C]::GetWindowRect($found, [ref]$r)
$old = New-Object C+POINT
[void][C]::GetCursorPos([ref]$old)
[void][C]::SetCursorPos($X, $Y)
Start-Sleep -Milliseconds 250
[C]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 70
[C]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 300
if (-not $NoMove) { [void][C]::SetCursorPos($old.X, $old.Y) }
Write-Host ("CLICK " + $X + "," + $Y + " win=" + $r.L + "," + $r.T + " " + ($r.R-$r.L) + "x" + ($r.B-$r.T) + " fg_ok=" + $raised)
