' 微客AI助手 崩溃自愈第三轨 (终审 9/22)
' 背景: panic = "abort" / 访问冲突 (0xc0000005) 的死亡不走任何进程内钩子;
'   看门狗 (main_loop) 只治"卡死"不治"消失"。本脚本由计划任务 WeikeAI-KeepAlive
'   每 5 分钟跑一次, 只在同时满足下面两条时把软件拉回来:
'     ① 进程不存在 (WMI 查询, 全程无窗口无黑框)
'     ② 上轮非正常退出 (data/run-state.txt clean=0 — 正常退出会写 clean=1)
'   用户自己点退出 (clean=1) 绝不打扰; 单实例插件兜住一切并发边角。
Option Explicit
Dim sh, fso, base, exe, state
Set sh = CreateObject("WScript.Shell")
Set fso = CreateObject("Scripting.FileSystemObject")
base = fso.GetParentFolderName(WScript.ScriptFullName)
exe = base & "\wechat-ai-bot.exe"
state = base & "\data\run-state.txt"
If Not fso.FileExists(exe) Then WScript.Quit

' ① 进程还在 → 什么都不做
Dim wmi, procs
On Error Resume Next
Set wmi = GetObject("winmgmts:\\.\root\cimv2")
If Err.Number <> 0 Then WScript.Quit
Set procs = wmi.ExecQuery("SELECT ProcessId FROM Win32_Process WHERE Name='wechat-ai-bot.exe'")
If Err.Number <> 0 Then WScript.Quit
If procs.Count > 0 Then WScript.Quit
On Error GoTo 0

' ② 上轮正常退出 (用户自己关的) → 不打扰
If Not fso.FileExists(state) Then WScript.Quit
Dim f, txt, line
txt = ""
Set f = fso.OpenTextFile(state, 1)
Do While Not f.AtEndOfStream
  line = f.ReadLine
  If InStr(line, "clean=0") > 0 Then txt = "dirty"
Loop
f.Close
If txt <> "dirty" Then WScript.Quit

' 拉回 (窗口正常显示, 客户能看见"上轮非正常退出"的提示条)
sh.Run """" & exe & """", 1, False
