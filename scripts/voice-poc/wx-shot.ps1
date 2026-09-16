param(
    [string]$HwndHex = "0x204EC",
    [string]$Out = "D:\build_tmp\wx_shot.png"
)
# 截微信窗口 (PrintWindow + PW_RENDERFULLCONTENT, 与客户端同款抓法)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

Add-Type @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
public class Cap {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr GetWindowDC(IntPtr h);
  [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("gdi32.dll")] public static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] public static extern IntPtr CreateCompatibleBitmap(IntPtr dc, int w, int h);
  [DllImport("gdi32.dll")] public static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
  [DllImport("gdi32.dll")] public static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr o);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }

  public static string Shot(IntPtr hwnd, string path) {
    RECT r; GetWindowRect(hwnd, out r);
    int w = r.R - r.L, h = r.B - r.T;
    IntPtr hdc = GetWindowDC(hwnd);
    IntPtr mem = CreateCompatibleDC(hdc);
    IntPtr bmp = CreateCompatibleBitmap(hdc, w, h);
    IntPtr old = SelectObject(mem, bmp);
    bool ok = PrintWindow(hwnd, mem, 2 /*PW_RENDERFULLCONTENT*/);
    var b = System.Drawing.Image.FromHbitmap(bmp);
    b.Save(path, System.Drawing.Imaging.ImageFormat.Png);
    SelectObject(mem, old); DeleteObject(bmp); DeleteDC(mem); ReleaseDC(hwnd, hdc);
    b.Dispose();
    return "PrintWindow=" + ok + " size=" + w + "x" + h + " -> " + path;
  }
}
'@ -ReferencedAssemblies System.Drawing

$hwnd = [IntPtr]([Convert]::ToInt64($HwndHex, 16))
Write-Output ([Cap]::Shot($hwnd, $Out))
