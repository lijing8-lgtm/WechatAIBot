; installer.nsi - WechatAIBot-Rust custom installer
; 老板 8/24 20:12+ P0 拍 B: 手写 NSIS, 强制打包 data\ 整树
; 不走 Tauri 默认 NSIS (资源路径坑), 走 Tauri 自带 makensis.exe

Unicode True
; 注意: 只 include MUI2, 不要再 include 老版 "MUI.nsh" (v1)。
;   两者同存时 MUI_PAGE_FINISH 展开即报 "_If requires 4 parameter(s), passed 2"
;   (9/10 打包实测, 最小复现: 双 include 必炸, 只留 MUI2 正常)。
;   LogicLib 由 MUI2.nsh 第 27 行自带, 也不需要手写 !include —— ${If} 直接用即可。
!include "MUI2.nsh"
!include "x64.nsh"

; ==== 配置 ====
!define APP_NAME "微客AI助手"
!define APP_VERSION "5.9.90"
!define APP_PUBLISHER "Mavis"
!define APP_EXE "wechat-ai-bot.exe"

; staging 相对 .nsi 目录: tools/installer.nsi -> ../build_installer/staging
!define STAGING_DIR "..\build_installer\staging"

; 输出到: tools/installer.nsi -> ../src-tauri/target/release/bundle/nsis/
!define OUTPUT_DIR "..\target\release\bundle\nsis"
!define OUTPUT_EXE "${OUTPUT_DIR}\${APP_NAME}_${APP_VERSION}_x64-setup.exe"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUTPUT_EXE}"
; v5.8.23: 内嵌 WebView2 离线包 (~200MB) 后 zlib 几乎压不动 (89.8%), 切固实 LZMA
;   (编译慢几分钟换 ~40% 体积; 解压侧由 NSIS 自理, 客户无感)
SetCompressor /SOLID lzma
; v5.6.0 (9/6): InstallDir 改 LOCALAPPDATA (HKCU 写不需 admin, 客户机无管理员也能装)
;   配套 RequestExecutionLevel=user, HKLM 注册表键全部改 HKCU
; v5.8.10 (9/13 出包前发现): 默认目录原来写的是 LOCALAPPDATA\WechatAIBot-Rust, 那是**旧安装位**;
;   而 5.7.x 起客户机实际装在 LOCALAPPDATA\微客AI助手。安装时先读下面的 InstallDirRegKey,
;   取不到值才用默认 —— 一旦老键被清理过(本机就是), 就会把新版装进旧位,
;   真正的装机位纹丝不动, 表现为"装完还是老版本", 还凭空多出第二个安装目录。
InstallDir "$LOCALAPPDATA\微客AI助手"
InstallDirRegKey HKCU "Software\微客AI助手" "InstallDir"
RequestExecutionLevel user
ShowInstDetails show
ShowUninstDetails show

; ==== v5.9.3 / v5.9.7 (老板 9/17 拍板): 拟人输入组件授权前移到"安装完成页" ====
; 根治客户投诉"正用着突然弹 UAC 吓一跳": 运行期链路绝不自动提权 (ime_register.rs),
;   启用只剩两个**用户显式同意**的入口 — 本安装完成说明窗 + 设置页「启用拟人输入」按钮。
;
; v5.9.7 (老板 9/17 客户实拍系统窗口后拍板): 旧版提权跑 `cmd.exe /c reg add ...` ——
;   系统窗口标题是"Windows 命令处理程序", 内容是一大屏注册表命令, 客户看不懂 → 直接点"否"
;   → 输入引擎没启用 → **一条回复都发不出去** (客户实报"用户安装了, TSF输入法有问题")。
;   现在改成提权跑**本程序自己** ($INSTDIR\wechat-ai-bot.exe --ime-enable):
;   同一个系统窗口上显示的就是「微客AI助手」+ 程序路径, 客户一眼明白"是刚装的软件在要权限"。
;   子进程只写 8 条常量注册表数据后立即退出 (src-tauri/src/ime_register.rs::elevated_reg_write,
;   常量表有单测逐键锁死: 不许出现 DLL 路径/脚本/安装目录)。写完全部在 Rust 侧, 本文件不复制键。
; 本文件只留这一个常量: 读回校验用的 Enable 键。
!define IME_CLSID "{A5A433DA-FADE-416A-A17F-9C0E57975F14}"

; ==== 现代 UI ====
!define MUI_ABORTWARNING
!define MUI_ICON "..\icons\icon.ico"
!define MUI_UNICON "..\icons\icon.ico"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "${APP_NAME} 安装完成"
; v5.8.10 (老板 9/13 客户反馈"安装后软件没有自动打开登录页面"):
;   旧做法是在安装 Section 里就 ExecShell 起应用 → 应用窗口先出来, 紧接着本完成页盖上去并抢走前台
;   (Windows 不允许后台进程抢前台) → 用户只看到"安装完成", 以为软件没打开, 还得自己回桌面点图标。
;   旧文案里那句"如未弹出, 双击桌面图标"就是在给这个现象打补丁。
;   现在改成: 完成页给一个"立即启动"勾选项(默认勾选), **点掉完成页之后**才拉起应用 → 窗口自然在最前面。
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "立即启动 ${APP_NAME}"
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchAppAfterFinish
!define MUI_FINISHPAGE_TEXT "已安装到 $INSTDIR$\r$\n点完成按钮后将自动启动 ${APP_NAME}$\r$\n如需卸载, 控制面板 → 程序与功能 → ${APP_NAME}"
; v5.9.3: 点"完成"离页时做拟人输入组件的一次性授权说明 (见 ImeConsentOnFinish)
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE ImeConsentOnFinish
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function ImeConsentOnFinish
  ; 系统输入法档案已在 (老客户升级 / 之前授权过) → 零打扰
  ; ⚠ 32 位 NSIS 读 HKLM\SOFTWARE 会被重定向到 WOW6432Node, 必须 SetRegView 64
  ;   (写入侧的 System32 cmd.exe 是 64 位, 天然写真实路径, 不受影响)
  SetRegView 64
  ReadRegDWORD $0 HKLM "SOFTWARE\Microsoft\CTF\TIP\${IME_CLSID}" "Enable"
  ${If} $0 == 1
    SetRegView lastused
    Return
  ${EndIf}
  SetRegView lastused
  ; 静默安装 (热更 setup.exe /S) 没有页面, 也不该在后台弹 UAC → 跳过, 设置页按钮兜底
  ${If} ${Silent}
    Return
  ${EndIf}
  ; 说明窗: "是" → 顺序执行下一行点击; "否"/关闭 → 相对跳 +2 越过点击行。
  ; (NSIS 不允许 Function 内放标签; 且相对跳转**按物理行数**算 —— MessageBox 与
  ;   ExecShell 之间不得插任何行 (含注释), 否则跳偏。/SD IDNO = 默认不弹提权)
  ; 点击行语义: 请求一次管理员写系统输入法档案 (异步; 用户取消 UAC = 等同点"否", 无副作用)
  MessageBox MB_YESNO|MB_ICONINFORMATION `安装完成! 最后一步确认: 启用"拟人输入"组件$\r$\n$\r$\n${APP_NAME} 用 Windows 输入法同款系统通道 (TSF) 逐字打字, 和真人一模一样 — 这是让微信把软件当真人的必要条件, 回复最稳、最自然。$\r$\n$\r$\n按 Windows 安全规定, 任何输入法装进系统都要管理员确认一次 (微软自家输入法也一样)。点"是"后系统会弹出一个确认窗口, 那个窗口上显示的就是我们的软件名「${APP_NAME}」— 请点"是"允许。我们只往系统登记几项固定的输入法配置, 不执行任何额外程序、不读取您的任何资料、不联网。确认一次, 永久生效, 之后不再打扰。$\r$\n$\r$\n点"否"也能用: 打字改用系统"粘贴"方式 (软件会在主界面上提示您随时补启用)。但粘贴方式更容易被微信判定为机器操作, 可能限制功能 —— 建议点"是"。` /SD IDNO IDNO +2
  ExecShell "runas" "$INSTDIR\${APP_EXE}" "--ime-enable"
  ; ── 读回校验 (v5.9.7): 写没写成不再靠猜 —— 最多等 10 秒 (用户在系统窗口上要读要选),
  ;    验到就明确告诉用户"已启用"；没验到也不吓人 (可能只是用户还在看那个窗口/点了否)。
  StrCpy $1 0
  ${While} $1 < 20
    Sleep 500
    SetRegView 64
    ReadRegDWORD $0 HKLM "SOFTWARE\Microsoft\CTF\TIP\${IME_CLSID}" "Enable"
    SetRegView lastused
    ${If} $0 == 1
      ; ⚠ 文案里含中文引号/书名号, 一律用反引号定界 (双引号会被 NSIS 当字符串结束)
      MessageBox MB_OK|MB_ICONINFORMATION `「拟人输入」已启用 ✓$\r$\n$\r$\n以后打字会像真人一样一个字一个字敲进微信, 不用再做任何设置。`
      Return
    ${EndIf}
    IntOp $1 $1 + 1
  ${EndWhile}
  MessageBox MB_OK|MB_ICONINFORMATION `还没检测到启用 (可能刚才的系统窗口点了取消, 或还在等待确认)。$\r$\n$\r$\n不影响使用: 软件会用「粘贴方式」正常回复, 并在主界面上提示您一键补启用 —— 也可以随时到「设置 → 拟人输入引擎」里点「启用」。`
FunctionEnd

Function LaunchAppAfterFinish
  ; v5.8.10: 由完成页调用 (用户点"完成"之后执行) → 这时安装器窗口已关闭,
  ;   应用启动即可正常拿到前台, 不会再被"安装完成"页盖住。
  ExecShell "" "$INSTDIR\${APP_EXE}" "--update"
FunctionEnd

; ==== v5.8.23 (老板 9/16 铁律"1万台电脑零环境假设") 安装前硬检查 ====
;   ① 只支持 Windows 10+ : WebView2/CRT/OCR 生态在 Win7/8.1 无自兜底, 与其让客户
;      装完撞玄学错误, 不如安装器第一秒明确拒绝;
;   ② 只发 x64 : 主 exe 是 x64 机器码, 32 位系统装了也必然起不来, 明确拒绝。
Function .onInit
  ReadRegStr $R0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
  ${If} $R0 != ""
  ${AndIf} $R0 < 10240
    MessageBox MB_ICONSTOP|MB_OK "${APP_NAME} 需要 Windows 10 或更高版本的 64 位系统。$\n当前系统版本过旧, 无法安装。"
    Abort
  ${EndIf}
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP|MB_OK "${APP_NAME} 需要 64 位 Windows 系统 (本安装包不含 32 位版本)。"
    Abort
  ${EndIf}
FunctionEnd

; ==== v5.8.24 WebView2 运行时检测 ====
;   返回: $R0 = 已装版本 (空串=机器级+用户级都没装)
;   机器级注册在 HKLM WOW6432Node (EdgeUpdate 习惯写入处), 用户级在 HKCU;
;   pv 为空/0.0.0.0 都视作未装 (微软安装器用 0.0.0.0 表示占位)。
Function DetectWebView2
  SetRegView 64
  ClearErrors
  ReadRegStr $R0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} ${Errors}
    StrCpy $R0 ""
  ${EndIf}
  ${If} $R0 == "0.0.0.0"
    StrCpy $R0 ""
  ${EndIf}
  ${If} $R0 == ""
    ClearErrors
    ReadRegStr $R0 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
    ${If} ${Errors}
      StrCpy $R0 ""
    ${EndIf}
    ${If} $R0 == "0.0.0.0"
      StrCpy $R0 ""
    ${EndIf}
  ${EndIf}
  SetRegView lastused
FunctionEnd

; ==== 安装 Section ====
Section "${APP_NAME} (必须)" SecMain
  SectionIn RO

  ; === v5.9.5 (老板 9/17 晚 · 客户反馈"更新一直停在正在校验"根因第二道闸) ===
  ;   静默升级时旧客户端可能仍在运行 → exe 被锁 → NSIS 覆盖失败 → **隐藏的"重试/取消"框死等**
  ;   (隔离实验实证: 装 45s+ 不退出、安装段未跑完、文件未替换)。客户端侧已改为装前优雅退出,
  ;   这里是兜底: 段首对仍在运行的官方进程名 taskkill。
  ;   顺序即安全: 先查存在才 Sleep (正常路径客户端的优雅退出已先完成, 这里 0 秒通过,
  ;   不会把"正常退出"拖成"被强杀", run-state 仍是 clean=1); 只有真残留时才等 2.5s 再杀。
  ;   进程名钉死 wechat-ai-bot.exe (产品进程), 不碰任何其他程序。
  nsExec::ExecToStack 'tasklist /FI "IMAGENAME eq wechat-ai-bot.exe" /NH'
  Pop $0
  Pop $1
  ${If} $1 != ""
  ${AndIf} $1 != "INFO: No tasks are running which match the specified criteria."
    DetailPrint "[install] 检测到旧版仍在运行 → 等待其退出 (最多 2.5s)"
    Sleep 2500
    nsExec::ExecToLog 'taskkill /IM wechat-ai-bot.exe /F'
    Pop $0
    Sleep 800
  ${EndIf}

  ; 写安装日志 (调试用)
  SetOutPath "$INSTDIR"

  ; === 主 EXE + DLLs ===
  ; v5.4.5 上线审计 P0-1: Trigger Cpp DLL 剔除 (导出名+符号暴露核心机制; 主路径已是 Rust 原生 core_trigger)
  ; v5.5.1: onnxruntime*.dll 剔除 — paddle-ocr-rs 静态链接 ONNX
  ; v5.5.2 (9/5): 输入辅助 DLL 加回 — 老板指令"防检测风险", clipboard 兜底改键盘通道; 用户看不见的零文档零菜单
  File "${STAGING_DIR}\${APP_EXE}"
  ; 终审 9/22: 崩溃自愈第三轨 — keepalive.vbs + 计划任务 WeikeAI-KeepAlive (见下方自启登记段)
  File "${STAGING_DIR}\keepalive.vbs"
  ; v5.8.21 (9/15 客户实测): VC++ 运行库 app-local —— 客户机没装 VC++ 2015-2022 运行库时
  ;   exe 起不来 (弹"找不到 MSVCP140_1.dll"; 主 exe 静态导入这 4 个 DLL, onnxruntime 静态链接带入)。
  ;   微软官方允许运行库 DLL 随应用转发, 放 exe 旁边即可。必须存在 — staging 侧已是硬校验,
  ;   缺文件打包直接失败 (不能 /nonfatal, 缺了=客户机废包)。
  File "${STAGING_DIR}\msvcp140.dll"
  File "${STAGING_DIR}\msvcp140_1.dll"
  File "${STAGING_DIR}\vcruntime140.dll"
  File "${STAGING_DIR}\vcruntime140_1.dll"
  ; v5.8.10: 用 /nonfatal —— Tauri v2 静态链接 WebView2, 这个文件现在可能不存在,
  ;   缺了就跳过 (当前装机位本来也没有它, 应用照常运行), 不能因此让打包失败。
  File /nonfatal "${STAGING_DIR}\WebView2Loader.dll"
  ; === v5.38.8 (老板 9/10 装机实测): IME DLL 被 TSF 加载进一堆进程, 装包必被占用 ===
  ;   实测占用者: explorer / chrome / msedgewebview2(ZCode 的 WebView) / QQBrowser / Weixin
  ;   / WeChatAppEx / Widgets —— 只要机器在用, 这个 DLL 就锁着, NSIS 默认会弹
  ;   "无法打开要写入的文件" 拦停安装 (老板真机撞到, 只能点"忽略"才继续)。
  ;   处置: 先试探写权 (Append 模式打开); 打不开 = 被占用 → SetOverwrite off 静默跳过。
  ;   ⚠ 跳过等于保留旧 DLL: IME DLL 内容未变时零损失 (实测装机位与包内同为 FFDFF62955C5);
  ;     真改了 IME DLL 时必须重启机器后再装一次, 否则新旧不匹配。
  ;   ⚠⚠ v5.8.22 (9/15 公网包端到端装机实测抓到): 原探针对**不存在的文件**也走"占用→跳过"
  ;     分支 → 全新安装落下 **0 字节 IME DLL** (本机 /D 测试安装实证: 两 DLL 均 0 字节,
  ;     mtime=安装时刻而非包内源 mtime) → TSF 通道装好即死, 客户一条都发不出去
  ;     (v5.8.2 红线: TSF 唯一发送通道, 不降级剪贴板)。修法: 探针只对**已存在**的文件做
  ;     (FileExists 闸); 全新安装不探针, 直接整文件写入。
  ${If} ${FileExists} "$INSTDIR\WechatAIBotIme64.dll"
    ClearErrors
    FileOpen $1 "$INSTDIR\WechatAIBotIme64.dll" a
    ${If} ${Errors}
      DetailPrint "[install] WechatAIBotIme64.dll 被其他进程占用 (TSF 已加载) → 静默跳过该文件"
      SetOverwrite off
    ${Else}
      FileClose $1
    ${EndIf}
  ${EndIf}
  File "${STAGING_DIR}\WechatAIBotIme64.dll"
  SetOverwrite on
  ${If} ${FileExists} "$INSTDIR\WechatAIBot.IME.dll"
    ClearErrors
    FileOpen $2 "$INSTDIR\WechatAIBot.IME.dll" a
    ${If} ${Errors}
      DetailPrint "[install] WechatAIBot.IME.dll 被其他进程占用 (TSF 已加载) → 静默跳过该文件"
      SetOverwrite off
    ${Else}
      FileClose $2
    ${EndIf}
  ${EndIf}
  File "${STAGING_DIR}\WechatAIBot.IME.dll"
  SetOverwrite on
  ; v5.6.0 (9/6): 不在安装期间 regsvr32 注册 TSF — 老板机装 OPENLESS 语言输入法, 注册瞬间被 OPENLESS
  ;   检测到新 TSF 组件, 触发其语音输入自动开启 (弹录音), 影响体验. 改为 exe 首次启动后由 ime_register::boot_register
  ;   后台线程静默注册 (不影响功能, 客户首次需要打字时已生效)

  ; === data\ 整树 (强制包含 OCR 模组 + config + persona + whitelist + kb_seed + 模板) ===
  ; 老板 9/6 上市审计必修2: 升级保留客户自有数据 — config (登录会话/auth_jwt/remember) +
  ;   whitelist (客户自己的名单) + persona (客户人设) 先挪走, 拷完模板再还原;
  ;   首次安装 (文件不存在) 照常落模板; models/templates/kb_seed/packs 属产品文件照常刷新
  ; v5.6.0 (9/6 老板反馈 "重装后学习资料丢失"): 名单补 kb_general/kb_auto/kb_pending/stats/rules
  ;   — 这五个是客户日积月累学习到的 (资料库+统计+规则), 模板覆盖 = 学过的资料全没
  ; v5.6.0 (9/6 老板反馈 "房产中介话术包没有移除"): 升级时清掉老 industry_realestate.json +
  ;   .bak_*/.kwbak 历史残留 (这些不在 staging 备份名单, NSIS File /r 不会自动删老文件)
  IfFileExists "$INSTDIR\data\config.json" 0 +2
    Rename "$INSTDIR\data\config.json" "$INSTDIR\data\config.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\whitelist.json" 0 +2
    Rename "$INSTDIR\data\whitelist.json" "$INSTDIR\data\whitelist.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\persona.json" 0 +2
    Rename "$INSTDIR\data\persona.json" "$INSTDIR\data\persona.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\kb_general.json" 0 +2
    Rename "$INSTDIR\data\kb_general.json" "$INSTDIR\data\kb_general.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\kb_auto.json" 0 +2
    Rename "$INSTDIR\data\kb_auto.json" "$INSTDIR\data\kb_auto.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\kb_pending.json" 0 +2
    Rename "$INSTDIR\data\kb_pending.json" "$INSTDIR\data\kb_pending.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\stats.json" 0 +2
    Rename "$INSTDIR\data\stats.json" "$INSTDIR\data\stats.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\rules.json" 0 +2
    Rename "$INSTDIR\data\rules.json" "$INSTDIR\data\rules.json.bak_upgrade"

  ; === Bug-3 升级清理老房产中介套包 + 历史残留 .bak_*/.kwbak ===
  ;   装包时只 File /r 进新模板, 老的 industry_realestate.json + 各种 .bak_a26/.kwbak 不会自动消失.
  ;   客户机的 data/packs/ 持续累积脏文件, 后端枚举自动排除, 但 UI 上"房产中介话术包没移除"是误导.
  Delete "$INSTDIR\data\packs\industry_realestate.json"
  Delete "$INSTDIR\data\packs\industry_realestate.json.bak_a26"
  Delete "$INSTDIR\data\packs\industry_realestate.json.kwbak"

  ; === Bug-7 v5.6.5 (老板 9/7 反馈"人设和套包内容还是老的"):
  ;   v5.6.2 commit 81091ad 删了 industry_custom.json (高端定制), 但 NSIS 装包只 File /r 进新模板,
  ;   老 industry_custom.json 不会被自动删除, 客户机 data/packs/ 持续残留 → 后端枚举仍能读到"高端定制"套包
  ;   → UI "5 套包" 中包含已删的高端定制, 老板看着"还是老的".
  ;   升级时主动 Delete 老文件 + .bak 残留 (跟 industry_realestate 同样处理).
  Delete "$INSTDIR\data\packs\industry_custom.json"
  Delete "$INSTDIR\data\packs\industry_custom.json.bak_a26"
  Delete "$INSTDIR\data\packs\industry_custom.json.kwbak"

  SetOutPath "$INSTDIR\data"
  ; 2026-12-03: industry_weikeai 已下线 —— 不再随包分发, 升级时把老机器上的明文/密文/备份一并清掉
  Delete "$INSTDIR\data\packs\industry_weikeai.json"
  Delete "$INSTDIR\data\packs\industry_weikeai.json.dpapi"
  Delete "$INSTDIR\data\packs\industry_weikeai.json.bak_a26"
  Delete "$INSTDIR\data\packs\industry_weikeai.json.kwbak"
  File /r "${STAGING_DIR}\data\*.*"
  ; 还原客户文件 (注意: Rename 目标存在会静默失败, 必须先 Delete 模板)
  IfFileExists "$INSTDIR\data\config.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\config.json"
    Rename "$INSTDIR\data\config.json.bak_upgrade" "$INSTDIR\data\config.json"
  IfFileExists "$INSTDIR\data\whitelist.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\whitelist.json"
    Rename "$INSTDIR\data\whitelist.json.bak_upgrade" "$INSTDIR\data\whitelist.json"
  IfFileExists "$INSTDIR\data\persona.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\persona.json"
    Rename "$INSTDIR\data\persona.json.bak_upgrade" "$INSTDIR\data\persona.json"
  IfFileExists "$INSTDIR\data\kb_general.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\kb_general.json"
    Rename "$INSTDIR\data\kb_general.json.bak_upgrade" "$INSTDIR\data\kb_general.json"
  IfFileExists "$INSTDIR\data\kb_auto.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\kb_auto.json"
    Rename "$INSTDIR\data\kb_auto.json.bak_upgrade" "$INSTDIR\data\kb_auto.json"
  IfFileExists "$INSTDIR\data\kb_pending.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\kb_pending.json"
    Rename "$INSTDIR\data\kb_pending.json.bak_upgrade" "$INSTDIR\data\kb_pending.json"
  IfFileExists "$INSTDIR\data\stats.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\stats.json"
    Rename "$INSTDIR\data\stats.json.bak_upgrade" "$INSTDIR\data\stats.json"
  IfFileExists "$INSTDIR\data\rules.json.bak_upgrade" 0 +3
    Delete "$INSTDIR\data\rules.json"
    Rename "$INSTDIR\data\rules.json.bak_upgrade" "$INSTDIR\data\rules.json"

  ; === v5.9.11 (老板 9/18 拍板 A+B): VB-CABLE 驱动包随装 ===
  ;   语音"一键安装"的材料 (SHA 硬闸在 build_installer.ps1, 合规原文 vbcable\PROVENANCE.md)。
  ;   这里只放文件, **不在安装过程里装驱动** —— 装驱动需管理员, 而本安装器是
  ;   RequestExecutionLevel user (v5.5.1 提权治理铁律); 真正的安装由用户点「一键安装」触发,
  ;   走 vbcable_install.rs (直试 → 被拒才 runas 一次)。卸载删目录但不删已装驱动:
  ;   内核驱动可能被别的软件共用, 且删设备同样要管理员 —— 留系统干净不如留客户不被反咬。
  SetOutPath "$INSTDIR\vbcable"
  File "${STAGING_DIR}\vbcable\*.*"
  SetOutPath "$INSTDIR"

  ; === v5.8.23→24 (老板 9/16 铁律"1万台电脑零环境假设"): WebView2 运行时自兜底 ===
  ;   Tauri 的界面依赖系统 WebView2 运行时; LTSC/精简版 Win10/11 常缺失 (表现=启动白屏)。
  ;   v5.8.23 曾内嵌完整离线包 → 251MB 太大 (老板令瘦身) → v5.8.24 三级兜底:
  ;   ① 从自有 ECS 下载完整离线包 (客户能拿到本安装器就必然能访问 dingdang.asia, 国内快)
  ;   ② 包内嵌微软官方 1.8MB 引导器 (走微软 CDN)
  ;   ③ 两路都失败只提示不阻断主安装流程。
  DetailPrint "[install] 检查 WebView2 运行时..."
  Call DetectWebView2
  ${If} $R0 == ""
    DetailPrint "[install] WebView2 运行时缺失 -> 从官方更新源下载完整包 (约 200MB, 仅缺失的电脑需要)..."
    InitPluginsDir
    NSISdl::download /TIMEOUT=30000 "https://dingdang.asia/microai/downloads/WebView2RuntimeX64.exe" "$PLUGINSDIR\wv2full.exe"
    Pop $R2
    ${If} $R2 == "success"
      DetailPrint "[install] 下载完成 -> 静默安装..."
      ExecWait '"$PLUGINSDIR\wv2full.exe" /silent /install' $R2
      DetailPrint "[install] WebView2 完整包安装退出码=$R2"
    ${Else}
      DetailPrint "[install] 完整包下载失败 ($R2)"
    ${EndIf}
    Delete "$PLUGINSDIR\wv2full.exe"
    Call DetectWebView2
    ${If} $R0 == ""
      DetailPrint "[install] 回退内置引导器 (微软 CDN)..."
      File "/oname=$PLUGINSDIR\wv2boot.exe" "${STAGING_DIR}\MicrosoftEdgeWebview2Setup.exe"
      ExecWait '"$PLUGINSDIR\wv2boot.exe" /silent /install' $R2
      DetailPrint "[install] 引导器安装退出码=$R2"
      Call DetectWebView2
    ${EndIf}
    ${If} $R0 == ""
      DetailPrint "[install] WebView2 运行时自动安装未成功; 不阻断安装"
      MessageBox MB_ICONEXCLAMATION|MB_OK "WebView2 系统组件自动安装未成功。$\n若启动 ${APP_NAME} 后界面空白, 请到微软官网下载安装 WebView2 Runtime 后重试。$\n(安装的其余部分已完成, 不受影响。)"
    ${Else}
      DetailPrint "[install] WebView2 运行时就绪 ($R0)"
    ${EndIf}
  ${Else}
    DetailPrint "[install] WebView2 运行时已存在 ($R0) -> 跳过"
  ${EndIf}

  ; === 写注册表 (卸载用; v5.6.0 HKCU 写不需 admin) ===
  WriteRegStr HKCU "Software\${APP_NAME}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\${APP_NAME}" "Version" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "Publisher" "${APP_PUBLISHER}"

  ; === 生成 Uninstall.exe ===
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; === 桌面 + 开始菜单快捷方式 (老板 8/24 21:13+ 反馈"桌面没有快捷方式" P0) ===
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\卸载 ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0 SW_SHOWNORMAL

  ; === v5.6.0 (9/6): 装完自动启动 (HKCU 模式不需 UAC, ExecShell 即可) ===
  ;   老板 9/6 反馈"装完就不见了"根因: 没装完启动逻辑, 桌面 lnk 路径还可能指空
  ; v5.7.0 (9/7 老板拍板): 带 --update 标志启动, 让新进程检测到"刚被升级过", 清掉 pending_update.json
  ;   区分普通启动 vs 升级回调: 普通 = 用户双击图标, 升级 = NSIS 装完后自动拉起
  ;   ⚠ ExecShell 起的进程是本安装器子进程, 安装器退出后仍在 (session 级), 但为 α″ 支柱① 一致性,
  ;   改为直接登记 Run 键 + 由计划任务/Run 负责登录自启。
  ; v5.8.10: 交互安装改由"完成页点掉之后再启动"(见 MUI_FINISHPAGE_RUN_FUNCTION);
  ;   这里只保留**静默安装**(热更链路 setup.exe /S)的立即拉起 —— 静默装没有完成页,
  ;   不在这里拉起的话, 客户点完"立即更新"软件就再也不会自己回来了。
  ;   注: updater.rs 传的 /R 与 /ARGS 本 nsi 并不解析 (NSIS 无 /R 语义), 真正生效的是这段。
  ${If} ${Silent}
    ExecShell "" "$INSTDIR\${APP_EXE}" "--update"
  ${EndIf}

  ; === α″ 支柱① (9/10 老板拍板): 登录自启登记 ===
  ;   bot 绝不能是任何终端的子进程 (ZCode 重启杀 bot 根因)。
  ;   HKCU Run: 用户态零提权, 覆盖"登录自启"主诉求;
  ;   计划任务 WeikeAI-Bot (AtLogOn): 提权安装时升级此轨,
  ;   非提升环境 schtasks 被拒则静默保留 Run 键 (双轨由 install-autostart.ps1 同逻辑维护)。
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "WeikeAI-Bot" "$\"$INSTDIR\${APP_EXE}$\""
  ;   计划任务轨: NSIS RequestExecutionLevel=user 时可能拒绝, 静默失败不影响 Run 键兜底
  nsExec::ExecToLog 'schtasks /Create /TN WeikeAI-Bot /TR "\"$INSTDIR\${APP_EXE}\"" /SC ONLOGON /RL LIMITED /F'
  Pop $0
  ${If} $0 == 0
    ; 计划任务成功 → 删 Run 键, 避免登录双轨同起 (single-instance 兜底之外再消冗余)
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "WeikeAI-Bot"
  ${EndIf}

  ; === 终审 9/22: 崩溃自愈第三轨 (进程消失类死亡无人拉起) ===
  ;   keepalive.vbs 每 5 分钟查一次: 进程不存在 且 run-state clean=0 (非正常退出) 才拉回;
  ;   用户正常退出 (clean=1) 绝不打扰。panic=abort/访问冲突不走进程内钩子, 只能靠外部监督。
  ;   静默失败 (权限/旧系统) 不影响其余轨道, 无副作用。
  nsExec::ExecToLog 'schtasks /Create /TN WeikeAI-KeepAlive /TR "wscript.exe \"$INSTDIR\keepalive.vbs\"" /SC MINUTE /MO 5 /RL LIMITED /F'
  Pop $0

  ; === v5.6.0 (9/6): 老 v5.6.0 路径自动清理 (HKLM HKCU 双清) ===
  ;   老板机器上可能残留 C:\Program Files\WechatAIBot-Rust (UAC 静默拒绝时建到一半)
  ;   + HKLM 旧键 (NSIS 在 admin 提权被拒时也可能部分写入)
  ;   一次过的迁移, 客户无感知
  IfFileExists "$PROGRAMFILES\WechatAIBot-Rust\${APP_EXE}" 0 +3
    RMDir /r "$PROGRAMFILES\WechatAIBot-Rust"
    DeleteRegKey HKLM "Software\微客AI助手"
    DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\微客AI助手"
SectionEnd

; ==== 卸载 Section ====
Section "Uninstall"
  ; v5.9.30 P0 (客户实报"重新安装后白名单丢失"): 不再删 data\ 整树!
  ;   data\ 里的 whitelist/blacklist/config/persona/kb_*/stats/rules/history.db/context
  ;   是客户自己攒的经营数据 —— 卸载重装 (很多用户理解的"升级") 原本=清零, 事故级。
  ;   只清产品资产 (模型/模板/种子) 与日志, 客户数据原地留存, 重装即回血。
  RMDir /r "$INSTDIR\data\models"
  RMDir /r "$INSTDIR\data\templates"
  RMDir /r "$INSTDIR\data\kb_seed"
  Delete "$INSTDIR\data\runtime.log"
  Delete "$INSTDIR\data\runtime.prev.log"
  Delete "$INSTDIR\data\*.bak_upgrade"
  ; 删主目录所有文件 (EXE + DLLs + Uninstall.exe)
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\WechatAIBot.Trigger.Cpp.dll"
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\onnxruntime_providers_shared.dll"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\WechatAIBot.IME.dll"
  ; 兼容清理旧版遗留的第三方工具 (现不随包)
  Delete "$INSTDIR\chatlog.exe"
  ; v5.5.5: 先注销输入法再删 DLL (顺序不可换)
  ; 12-06 老板令 (千牛版同机共存): 拟人输入组件 (TSF, CLSID 固定) 与千牛版**共用同一个注册点** ——
  ;   注册表里若指向的不是本安装目录 (同机千牛版在用), 绝不能 regsvr32 /u,
  ;   否则会把千牛版的输入法注册一并注销 (对方退化成粘贴打字)。只在"注册点属于本目录"时注销。
  ReadRegStr $0 HKCU "Software\Classes\CLSID\${IME_CLSID}\InprocServer32" ""
  ${If} $0 == ""
    ReadRegStr $0 HKLM "Software\Classes\CLSID\${IME_CLSID}\InprocServer32" ""
  ${EndIf}
  ${If} $0 == "$INSTDIR\WechatAIBotIme64.dll"
  ${OrIf} $0 == "$\"$INSTDIR\WechatAIBotIme64.dll$\""
    ExecWait '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\WechatAIBotIme64.dll"'
  ${Else}
    DetailPrint "[uninstall] 拟人输入注册点不属于本安装目录 ($0), 跳过注销 (不碰同机其他产品)"
  ${EndIf}
  Delete "$INSTDIR\WechatAIBotIme64.dll"
  ; v5.9.11: 删随包 VB-CABLE 驱动文件目录 (只删我们放进去的文件, 不动已注册的内核驱动)
  RMDir /r "$INSTDIR\vbcable"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  ; 删注册表 (v5.6.0 HKCU 主路径 + HKLM 老路径双清)
  DeleteRegKey HKCU "Software\${APP_NAME}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"
  ; 旧版(<=v5.4.5)英文名清理 (老板 9/1 21:45 拍板: 产品名 微客AI助手)
  DeleteRegKey HKLM "Software\WechatAIBot-Rust"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\WechatAIBot-Rust"
  ; v5.6.0 之前可能有 HKLM HKCU 双注册表键残留 (admin 提权装过又 user 装过), 都清
  DeleteRegKey HKLM "Software\微客AI助手"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\微客AI助手"
  ; α″ 支柱①: 清登录自启双轨 (Run 键 + 计划任务)
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "WeikeAI-Bot"
  nsExec::ExecToLog 'schtasks /Delete /TN WeikeAI-Bot /F'
  ; 终审 9/22: 清崩溃自愈计划任务
  nsExec::ExecToLog 'schtasks /Delete /TN WeikeAI-KeepAlive /F'
  ; 删快捷方式
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$DESKTOP\WechatAIBot-Rust.lnk"
  RMDir /r "$SMPROGRAMS\${APP_NAME}"
  RMDir /r "$SMPROGRAMS\WechatAIBot-Rust"
SectionEnd
