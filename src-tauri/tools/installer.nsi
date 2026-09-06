; installer.nsi - WechatAIBot-Rust custom installer
; 老板 8/24 20:12+ P0 拍 B: 手写 NSIS, 强制打包 data\ 整树
; 不走 Tauri 默认 NSIS (资源路径坑), 走 Tauri 自带 makensis.exe

Unicode True
!include "MUI.nsh"
!include "MUI2.nsh"

; ==== 配置 ====
!define APP_NAME "微客AI助手"
!define APP_VERSION "5.6.0"
!define APP_PUBLISHER "Mavis"
!define APP_EXE "wechat-ai-bot.exe"

; staging 相对 .nsi 目录: tools/installer.nsi -> ../build_installer/staging
!define STAGING_DIR "..\build_installer\staging"

; 输出到: tools/installer.nsi -> ../src-tauri/target/release/bundle/nsis/
!define OUTPUT_DIR "..\target\release\bundle\nsis"
!define OUTPUT_EXE "${OUTPUT_DIR}\${APP_NAME}_${APP_VERSION}_x64-setup.exe"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUTPUT_EXE}"
InstallDir "$PROGRAMFILES\WechatAIBot-Rust"
InstallDirRegKey HKLM "Software\WechatAIBot-Rust" "InstallDir"
RequestExecutionLevel admin
ShowInstDetails show
ShowUninstDetails show

; ==== 现代 UI ====
!define MUI_ABORTWARNING
!define MUI_ICON "..\icons\icon.ico"
!define MUI_UNICON "..\icons\icon.ico"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "${APP_NAME} 安装完成"
!define MUI_FINISHPAGE_TEXT "已安装到 $INSTDIR$\r$\n如需卸载, 控制面板 → 程序与功能 → WechatAIBot-Rust"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

; ==== 安装 Section ====
Section "${APP_NAME} (必须)" SecMain
  SectionIn RO

  ; 写安装日志 (调试用)
  SetOutPath "$INSTDIR"

  ; === 主 EXE + DLLs ===
  ; v5.4.5 上线审计 P0-1: Trigger Cpp DLL 剔除 (导出名+符号暴露核心机制; 主路径已是 Rust 原生 core_trigger)
  ; v5.5.1: onnxruntime*.dll 剔除 — paddle-ocr-rs 静态链接 ONNX
  ; v5.5.2 (9/5): 输入辅助 DLL 加回 — 老板指令"防检测风险", clipboard 兜底改键盘通道; 用户看不见的零文档零菜单
  File "${STAGING_DIR}\${APP_EXE}"
  File "${STAGING_DIR}\WebView2Loader.dll"
  File "${STAGING_DIR}\WechatAIBot.IME.dll"
  File "${STAGING_DIR}\WechatAIBotIme64.dll"
  ; v5.5.5: 注册「微客 AI 输入」TSF 输入法 (per-user HKCU; 应用首启 ime_register 自愈注册双保险)
  ExecWait '"$SYSDIR\regsvr32.exe" /s "$INSTDIR\WechatAIBotIme64.dll"'

  ; === data\ 整树 (强制包含 OCR 模组 + config + persona + whitelist + kb_seed + 模板) ===
  ; 老板 9/6 上市审计必修2: 升级保留客户自有数据 — config (登录会话/auth_jwt/remember) +
  ;   whitelist (客户自己的名单) + persona (客户人设) 先挪走, 拷完模板再还原;
  ;   首次安装 (文件不存在) 照常落模板; models/templates/kb_seed/packs 属产品文件照常刷新
  IfFileExists "$INSTDIR\data\config.json" 0 +2
    Rename "$INSTDIR\data\config.json" "$INSTDIR\data\config.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\whitelist.json" 0 +2
    Rename "$INSTDIR\data\whitelist.json" "$INSTDIR\data\whitelist.json.bak_upgrade"
  IfFileExists "$INSTDIR\data\persona.json" 0 +2
    Rename "$INSTDIR\data\persona.json" "$INSTDIR\data\persona.json.bak_upgrade"
  SetOutPath "$INSTDIR\data"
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

  ; === 写注册表 (卸载用) ===
  WriteRegStr HKLM "Software\${APP_NAME}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "Software\${APP_NAME}" "Version" "${APP_VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}" "Publisher" "${APP_PUBLISHER}"

  ; === 生成 Uninstall.exe ===
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; === 桌面 + 开始菜单快捷方式 (老板 8/24 21:13+ 反馈"桌面没有快捷方式" P0) ===
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\卸载 ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0 SW_SHOWNORMAL
SectionEnd

; ==== 卸载 Section ====
Section "Uninstall"
  ; 删 data\ 整树 (含 models det/rec + chars.txt + config + persona + whitelist + kb_seed + templates + context)
  RMDir /r "$INSTDIR\data"
  ; 删主目录所有文件 (EXE + DLLs + Uninstall.exe)
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\WechatAIBot.Trigger.Cpp.dll"
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\onnxruntime_providers_shared.dll"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\WechatAIBot.IME.dll"
  ; v5.5.5: 先注销输入法再删 DLL (顺序不可换)
  ExecWait '"$SYSDIR\regsvr32.exe" /u /s "$INSTDIR\WechatAIBotIme64.dll"'
  Delete "$INSTDIR\WechatAIBotIme64.dll"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  ; 删注册表
  DeleteRegKey HKLM "Software\${APP_NAME}"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"
  ; 旧版(<=v5.4.5)英文名清理 (老板 9/1 21:45 拍板: 产品名 微客AI助手)
  DeleteRegKey HKLM "Software\WechatAIBot-Rust"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\WechatAIBot-Rust"
  ; 删快捷方式
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$DESKTOP\WechatAIBot-Rust.lnk"
  RMDir /r "$SMPROGRAMS\${APP_NAME}"
  RMDir /r "$SMPROGRAMS\WechatAIBot-Rust"
SectionEnd
