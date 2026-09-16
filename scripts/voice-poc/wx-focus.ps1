param([string]$HwndHex = "0x204EC")
# 把微信窗口提到前台 (只用 SetForegroundWindow 风格, 不注入按键)
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class FG {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr p);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
  public static string Go(IntPtr h) {
    if (IsIconic(h)) ShowWindow(h, 9);
    IntPtr fg = GetForegroundWindow();
    uint t1 = GetWindowThreadProcessId(fg, IntPtr.Zero);
    uint t2 = GetCurrentThreadId();
    AttachThreadInput(t2, t1, true);
    bool ok = SetForegroundWindow(h);
    BringWindowToTop(h);
    AttachThreadInput(t2, t1, false);
    System.Threading.Thread.Sleep(300);
    return "SetForegroundWindow=" + ok + " newFG=0x" + GetForegroundWindow().ToString("X");
  }
}
'@
$hwnd = [IntPtr]([Convert]::ToInt64($HwndHex, 16))
if ($hwnd -eq [IntPtr]::Zero) { $hwnd = (Get-Process Weixin | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1).MainWindowHandle }
Write-Output ([FG]::Go($hwnd))
