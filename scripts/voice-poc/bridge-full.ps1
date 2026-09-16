param(
    [string]$Wav = "D:\build_tmp\poc_tts.wav",
    [string]$Out = "D:\build_tmp\bridge_full.wav",
    [string]$PlayDev = "VB-Audio",
    [string]$RecDev = "CABLE Output",
    [string]$Lib = "D:\build_tmp\naudio_lib\NAudio1.dll"
)
# 完整桥链自测: 定向播放 TTS 到 CABLE Input, 同时从 CABLE Output 录回。
# 全程不碰系统默认播放/录音设备。
$ErrorActionPreference = "Stop"
Add-Type -Path $Lib

$cs = @"
using System;
using System.Threading;
using NAudio.Wave;
public class Full {
    public static int FindPlay(string m) {
        for (int i = 0; i < WaveOut.DeviceCount; i++)
            if (WaveOut.GetCapabilities(i).ProductName.Contains(m)) return i;
        return -1;
    }
    public static int FindRec(string m) {
        for (int i = 0; i < WaveIn.DeviceCount; i++)
            if (WaveIn.GetCapabilities(i).ProductName.Contains(m)) return i;
        return -1;
    }
    public static string Run(string wav, string outPath, string pm, string rm) {
        int pb = FindPlay(pm), rc = FindRec(rm);
        if (pb < 0) return "ERR no play " + pm;
        if (rc < 0) return "ERR no rec " + rm;
        var fmt = new WaveFormat(16000, 16, 1);
        var wi = new WaveInEvent();
        wi.DeviceNumber = rc; wi.WaveFormat = fmt; wi.BufferMilliseconds = 100;
        var wr = new WaveFileWriter(outPath, fmt);
        var stopped = new ManualResetEventSlim(false);
        wi.DataAvailable += (s, a) => { lock (wr) wr.Write(a.Buffer, 0, a.BytesRecorded); };
        wi.RecordingStopped += (s, a) => stopped.Set();
        wi.StartRecording();
        Thread.Sleep(500);
        double dur = 0;
        using (var reader = new WaveFileReader(wav)) {
            dur = reader.TotalTime.TotalSeconds;
            var dev = new WaveOutEvent();
            dev.DeviceNumber = pb;
            dev.Init(reader);
            dev.Play();
            while (dev.PlaybackState == PlaybackState.Playing) Thread.Sleep(50);
            dev.Dispose();
        }
        Thread.Sleep(700);
        wi.StopRecording();
        stopped.Wait(3000);
        lock (wr) wr.Dispose();
        wi.Dispose();
        return "OK play=[" + pb + "]" + WaveOut.GetCapabilities(pb).ProductName
             + " rec=[" + rc + "]" + WaveIn.GetCapabilities(rc).ProductName
             + " srcDur=" + dur.ToString("F2") + "s";
    }
}
"@
Add-Type -TypeDefinition $cs -ReferencedAssemblies @($Lib, "System.dll")

Write-Output ([Full]::Run($Wav, $Out, $PlayDev, $RecDev))
