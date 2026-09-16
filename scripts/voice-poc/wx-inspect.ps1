Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class Win {
  public delegate bool EnumProc(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }
}
'@

$fg = [Win]::GetForegroundWindow()
Write-Output ("FOREGROUND hwnd=0x" + $fg.ToString("X"))
Write-Output "---- visible top-level windows ----"
$rows = New-Object System.Collections.ArrayList
$cb = [Win+EnumProc]{
  param($h, $p)
  if ([Win]::IsWindowVisible($h)) {
    $sb = New-Object System.Text.StringBuilder 512
    [Win]::GetWindowText($h, $sb, 512) | Out-Null
    $title = $sb.ToString()
    $cb2 = New-Object System.Text.StringBuilder 256
    [Win]::GetClassName($h, $cb2, 256) | Out-Null
    $cls = $cb2.ToString()
    $r = New-Object Win+RECT
    [Win]::GetWindowRect($h, [ref]$r) | Out-Null
    $w = $r.R - $r.L; $ht = $r.B - $r.T
    $wpid = 0
    [Win]::GetWindowThreadProcessId($h, [ref]$wpid) | Out-Null
    if ($w -gt 100 -and $ht -gt 100) {
      $mark = if ($h -eq $fg) { "*" } else { " " }
      [void]$rows.Add([pscustomobject]@{
        hwnd = ("0x" + $h.ToString("X"))
        PID = $wpid
        Class = $cls
        Size = "$w x $ht"
        At = "$($r.L),$($r.T)"
        FG = $mark
        Title = $title
      })
    }
  }
  return $true
}
[Win]::EnumWindows($cb, [IntPtr]::Zero) | Out-Null
$rows | Sort-Object PID | Format-Table -AutoSize | Out-String -Width 250
