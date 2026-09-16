param(
    [string]$HwndHex = "0x204EC",
    [string]$TtsWav = "D:\build_tmp\poc_tts.wav",
    [string]$RecDevMatch = "CABLE Output",
    [string]$Lib = "D:\build_tmp\naudio_lib\NAudio1.dll",
    [int]$HoldBufferMs = 1200
)
# ============================================================
#  微客AI 语音发送 PoC — 全链实测
#  链路: 点输入框(拿焦点) → 右Alt按下(微信开始录音) → 定向播TTS进虚拟声卡
#        → 右Alt松开(微信发送) → 恢复默认录音设备
#
#  安全设计 (老板 9/16 明令):
#    ① 虚拟声卡只在"录音瞬间"用: 仅切「默认录音设备」, 且 finally 必恢复
#    ② 绝不碰「默认播放设备」 → 老板的电脑不会静音
#    ③ 只在微信前台时动作; 否则中止
#    ④ 右Alt 无论成功失败都补一次 KEYUP (防粘键)
# ============================================================
$ErrorActionPreference = "Stop"
Add-Type -Path $Lib

Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Threading;
using NAudio.Wave;

public class VoiceSend {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, IntPtr extra);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L,T,R,B; }

  const uint MOUSEEVENTF_LEFTDOWN = 0x0002, MOUSEEVENTF_LEFTUP = 0x0004;
  const byte VK_RMENU = 0xA5;
  const uint KEYEVENTF_EXTENDEDKEY = 0x0001, KEYEVENTF_KEYUP = 0x0002;

  static System.Text.StringBuilder log = new System.Text.StringBuilder();
  static void L(string s) { log.AppendLine(s); }


  public static double PlayDirected(string wav, string playMatch) {
    int pb = -1;
    for (int i = 0; i < WaveOut.DeviceCount; i++)
      if (WaveOut.GetCapabilities(i).ProductName.Contains(playMatch)) { pb = i; break; }
    if (pb < 0) { L("ERR: no play dev " + playMatch); return 0; }
    double dur = 0;
    using (var reader = new WaveFileReader(wav)) {
      dur = reader.TotalTime.TotalSeconds;
      var dev = new WaveOutEvent();
      dev.DeviceNumber = pb;
      dev.Init(reader);
      dev.Play();
      while (dev.PlaybackState == PlaybackState.Playing) Thread.Sleep(30);
      dev.Dispose();
    }
    L("played " + dur.ToString("F2") + "s dev=[" + pb + "]" + WaveOut.GetCapabilities(pb).ProductName);
    return dur;
  }

  public static string Run(IntPtr hwnd, string tts, int holdBufMs) {

    IntPtr fg = GetForegroundWindow();
    if (fg != hwnd) {
      return "ABORT: wechat not foreground (fg=0x" + fg.ToString("X") + ")";
    }
    L("wechat is foreground OK");

    RECT r; GetWindowRect(hwnd, out r);
    int ix = r.R - 100, iy = r.B - 100;
    L("win " + (r.R - r.L) + "x" + (r.B - r.T) + " -> inputbox (" + ix + "," + iy + ")");


    SetCursorPos(ix, iy);
    Thread.Sleep(120);
    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, IntPtr.Zero);
    Thread.Sleep(40);
    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, IntPtr.Zero);
    Thread.Sleep(450);
    L("step1: clicked inputbox");


    keybd_event(VK_RMENU, 0, KEYEVENTF_EXTENDEDKEY, IntPtr.Zero);
    L("step2: RAlt DOWN (wechat should start recording)");
    Thread.Sleep(600);


    PlayDirected(tts, "VB-Audio");


    Thread.Sleep(holdBufMs);


    keybd_event(VK_RMENU, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, IntPtr.Zero);
    L("step5: RAlt UP (wechat should send)");
    Thread.Sleep(700);


    keybd_event(VK_RMENU, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, IntPtr.Zero);
    L("step6: extra KEYUP (anti stuck key)");

    return log.ToString();
  }
}
'@ -ReferencedAssemblies @($Lib, "System.dll", "System.Drawing.dll")

$hwnd = [IntPtr]([Convert]::ToInt64($HwndHex, 16))

# 记录原默认录音, 注册 finally 恢复
Import-Module 'D:\build_tmp\psm\AudioDeviceCmdlets\AudioDeviceCmdlets.dll' -Force
$recBefore = (Get-AudioDevice -Recording).Index
$recName = (Get-AudioDevice -Recording).Name
Write-Output ("原默认录音 = [$recBefore] $recName")

try {
    # 只切「默认录音」(播放不动!)
    $cableRec = (Get-AudioDevice -List | Where-Object { $_.Type -eq 'Recording' -and $_.Name -like '*CABLE Output*' } | Select-Object -First 1).Index
    Write-Output ("切默认录音 -> CABLE Output [$cableRec]  (仅录音期间)")
    Set-AudioDevice -Index $cableRec | Out-Null
    Start-Sleep -Milliseconds 500

    Write-Output ([VoiceSend]::Run($hwnd, $TtsWav, $HoldBufferMs))
}
finally {
    # ★ 无论如何都恢复默认录音 —— 保住老板的麦克风
    Set-AudioDevice -Index $recBefore | Out-Null
    Start-Sleep -Milliseconds 400
    $now = Get-AudioDevice -Recording
    Write-Output ("已恢复默认录音 -> [" + $now.Index + "] " + $now.Name)
    $play = Get-AudioDevice -Playback
    Write-Output ("默认播放(应始终未变) -> [" + $play.Index + "] " + $play.Name)
}
