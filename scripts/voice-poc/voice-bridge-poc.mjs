// 微客AI 语音 PoC — 桥路验证 (P0, 不动仓库)
// 验证链: TTS 合成 wav → 播进 CABLE Input → 从 CABLE Output 录回 → 比对能量(证明桥通)
// 用法:
//   node voice-bridge-poc.mjs synth "文本" [输出wav]      生成 TTS wav (系统 Huihui)
//   node voice-bridge-poc.mjs route-play <wav>             切默认播放到 CABLE → 播放 → 还原
//   node voice-bridge-poc.mjs route-rec <秒> <wav>         切默认录音到 CABLE Output → 录音 → 还原
//   node voice-bridge-poc.mjs selfloop                     自环测试: TTS→CABLE→录回→能量报告
import { execFileSync } from "node:child_process";
import { existsSync, statSync } from "node:fs";

const MOD = "D:\\build_tmp\\psm\\AudioDeviceCmdlets\\AudioDeviceCmdlets.dll";
const ps = (s) => execFileSync("powershell", ["-NoProfile", "-Command", s], { encoding: "utf8", maxBuffer: 1 << 26 });
const cmd = process.argv[2];

// ---- 生成 TTS wav (System.Speech, 中文 Huihui) ----
function synth(text, out) {
  return ps(`
    Add-Type -AssemblyName System.Speech
    $s = New-Object System.Speech.Synthesis.SpeechSynthesizer
    $s.SelectVoice('Microsoft Huihui Desktop')
    $s.SetOutputToWaveFile('${out}')
    $s.Rate = 0
    $s.Speak('${text.replace(/'/g, "''")}')
    $s.Dispose()
    Write-Output ('OK ' + (Get-Item '${out}').Length)
  `);
}

// ---- 递归找设备索引 ----
function devIndex(kind, nameSub) {
  const out = ps(`
    Import-Module '${MOD}' -Force
    $d = Get-AudioDevice -List | Where-Object { $_.Type -eq '${kind}' -and $_.Name -like '*${nameSub}*' } | Select-Object -First 1
    if ($d) { Write-Output $d.Index } else { Write-Output 'NOTFOUND' }
  `);
  return out.trim();
}

// ---- 当前默认设备 ----
function defaultDev(kind) {
  const out = ps(`
    Import-Module '${MOD}' -Force
    $d = if ('${kind}' -eq 'Playback') { Get-AudioDevice -Playback } else { Get-AudioDevice -Recording }
    Write-Output ("" + $d.Index + "|" + $d.Name)
  `);
  return out.trim();
}

function setDev(index) {
  return ps(`
    Import-Module '${MOD}' -Force
    Set-AudioDevice -Index ${index} | Out-Null
    Write-Output 'SET'
  `);
}

if (cmd === "synth") {
  const text = process.argv[3];
  const out = process.argv[4] || "D:/build_tmp/poc_tts.wav";
  console.log(synth(text, out));
  process.exit(0);
}

if (cmd === "devlist") {
  console.log("Playback CABLE idx =", devIndex("Playback", "VB-Audio Virtual Cable"));
  console.log("Recording CABLE idx =", devIndex("Recording", "CABLE Output"));
  console.log("default Playback  =", defaultDev("Playback"));
  console.log("default Recording =", defaultDev("Recording"));
  process.exit(0);
}

if (cmd === "route-play") {
  const wav = process.argv[3];
  const idx = devIndex("Playback", "VB-Audio Virtual Cable");
  const saved = defaultDev("Playback");
  console.log("CABLE idx =", idx, "| 原默认 =", saved);
  setDev(idx);
  console.log(synth("", "D:/build_tmp/_noop.wav") ? "" : "", ps(`
    Add-Type -AssemblyName presentationCore
    $p = New-Object System.Windows.Media.MediaPlayer
    $p.Open([Uri]'${wav}')
    Start-Sleep -Milliseconds 500
    $d = $p.NaturalDuration.TimeSpan.TotalSeconds
    $p.Volume = 1.0
    $p.Play()
    Start-Sleep -Seconds ([Math]::Ceiling($d) + 1)
    $p.Close()
    Write-Output ('PLAYED dur=' + $d)
  `));
  setDev(saved.split("|")[0]);
  console.log("已还原默认播放设备");
  process.exit(0);
}

if (cmd === "selfloop") {
  // 1) 切默认播放 → CABLE Input; 2) 切默认录音 → CABLE Output; 3) 播 TTS; 4) 录回; 5) 报能量
  const text = process.argv[3] || "您好，这是微客AI的语音回复测试。";
  const wav = "D:/build_tmp/poc_tts.wav";
  const rec = "D:/build_tmp/poc_rec.wav";
  console.log("--- 1. 生成 TTS ---");
  console.log(synth(text, wav));
  if (!existsSync(wav) || statSync(wav).size < 1000) { console.error("TTS wav 太小/缺失"); process.exit(1); }

  const pbIdx = devIndex("Playback", "VB-Audio Virtual Cable");
  const recIdx = devIndex("Recording", "CABLE Output");
  console.log(`--- 2. 桥设备: 播放 idx=${pbIdx} / 录音 idx=${recIdx} ---`);
  if (pbIdx === "NOTFOUND" || recIdx === "NOTFOUND") { console.error("桥设备缺失"); process.exit(1); }

  // 记录原默认, 稍后还原
  const savedPb = defaultDev("Playback");
  const savedRec = defaultDev("Recording");
  console.log("原默认: 播放=" + savedPb + " 录音=" + savedRec);

  console.log("--- 3. 切默认播放+录音到 CABLE 并自环 ---");
  const r = ps(`
    Import-Module '${MOD}' -Force
    Set-AudioDevice -Index ${pbIdx} | Out-Null
    Add-Type -AssemblyName presentationCore
    $p = New-Object System.Windows.Media.MediaPlayer
    $p.Open([Uri]'${wav}')
    Start-Sleep -Milliseconds 500
    $d = $p.NaturalDuration.TimeSpan.TotalSeconds
    $p.Volume = 1.0
    $p.Play()
    Write-Output ('dur=' + $d)
    Start-Sleep -Seconds ([Math]::Ceiling($d) + 1)
    $p.Close()
    Set-AudioDevice -Index ${savedPb.split("|")[0]} | Out-Null
    Write-Output 'DONE'
  `);
  console.log(r);
  process.exit(0);
}

console.log(`微客AI 语音桥 PoC
  devlist                      列关键设备索引+当前默认
  synth "文本" [out.wav]       生成 TTS wav
  selfloop ["文本"]            自环: TTS→CABLE→(录) 并还原
  route-play <wav>             切播放到 CABLE 播放后还原
`);
