# VB-CABLE 驱动包来源与合规留档 (v5.9.11)

**为什么有这四个文件**: 语音回复链路要"喂给微信一个假麦克风"(TTS 播进 CABLE Input,
微信从 CABLE Output 录, 见 voice_out.rs)。能向全系统暴露录音设备的只有内核音频驱动,
VB-CABLE 就是干这个的免费驱动 (微软 WHQL 签名, .cat 签名者
"Microsoft Windows Hardware Compatibility Publisher", Win10 16299+ x64/ARM64 全覆盖)。

**来源 (未改动的官方原件)**:
- 页面: https://vb-audio.com/Cable/
- 包: https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip (2024-10-08 发布)
- 整包 SHA256: `b950e39f01af1d04ea623c8f6d8eb9b6ea5c477c637295fabf20631c85116bfb` (2026-09-18 本机下载核验)

**入包文件** (Pack45 原件逐字节未改, 只挑了 Win10/11 需要的四个):
| 文件 | SHA256 |
|---|---|
| vbMmeCable64_win10.inf | `61c857be74831cc299d9be62f8d49d137f14063454fc54f859d5bc9b4b813daf` |
| vbaudio_cable64_win10.cat | `0a921ebadbe39cf3fa7c14ff37d1ca22565a9651244bd3ac177dc810bc99072e` |
| vbaudio_cable64_win10.sys | `f01344602472f1b527de5ee98f18987c03db48fea444e457d061e937f1d531d5` |
| vbaudio_cable64arm_win10.sys | `2dc35db3dfad0f25771a3e59af38e8b1268878ebe127476ea75fee109f2927dd` |

**分发许可 (官方原文, https://vb-audio.com/Services/licensing.htm)**:
> "We allow to distribute VB-CABLE package ... with your Application (free or commercial)
> and possibly embed it in your installation package (VB-CABLE silent installation)
> if our donationware model is applicable"

donationware 可见条件 = "the End User can see and identify VB-CABLE as VB-Audio
application AND this End User must be in a position to donate/pay license"
→ App 设置页语音卡必须署名 "VB-CABLE 为 VB-Audio 免费捐赠软件" + 给 vb-audio.com
链接 (5.9.11 已加)。禁止捆绑的是 VB-CABLE A+B / C+D 变体 — 我们只用基础版, 合规。

**安装方式 (不跑官方 Setup.exe)**: Setup.exe 无静默参数 (二进制串核实过), 但它做的事
就是标准的 root-enumerated 设备安装 (import 表: SetupDiCreateDeviceInfo/CallClassInstaller)。
vbcable_install.rs 1:1 移植 devcon-install 算法: pnputil 灌驱动仓库 + SetupDi 建
`ROOT\MEDIA\NNNN` 设备节点 (硬件 ID `VBAudioVACWDM`, 与老板机现装设备
`ROOT\MEDIA\0000` 取证一致)。设备节点创建需管理员 → 只在用户明确点击
「一键安装」/提权子进程 `--vbcable-install` 时执行 (UAC 治理铁律不变)。
