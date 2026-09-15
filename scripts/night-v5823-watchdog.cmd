@echo off
rem v5.8.22 链看门狗: 链被杀(会话恢复连坐)就自动重跑, 直到 CHAIN ALL PASS
rem cargo 增量编译, 重跑只补未完成部分; 日志按轮次追加
setlocal
set REPO=D:\minimax_backup\workspace\WechatAIBot-Rust
set LOG=%REPO%\tests\last-run\chain-5823-build1.log
set MAX=12
set /a N=0

:loop
set /a N+=1
echo ===== WATCHDOG ROUND %N%/%MAX% [%DATE% %TIME%] ===== >> "%LOG%"
powershell -NoProfile -ExecutionPolicy Bypass -File "%REPO%\scripts\night-v5823-chain.ps1" >> "%LOG%" 2>&1
findstr /C:"CHAIN ALL PASS" "%LOG%" >nul
if %errorlevel%==0 goto done
if %N% geq %MAX% goto exhausted
timeout /t 10 /nobreak >nul
goto loop

:done
echo WATCHDOG_SUCCESS rounds=%N% >> "%LOG%"
exit /b 0

:exhausted
echo WATCHDOG_EXHAUSTED rounds=%N% >> "%LOG%"
exit /b 1
