// v5.5.5 验收期诊断日志 (TSF 注入 E_FAIL 排查; 固定路径, 只在提交链路打点, 量小)
#pragma once

#include <cstdio>
#include <windows.h>

inline void ImeDiagLog(const char* where, const char* msg, long hr) {
  FILE* f = nullptr;
  // C:\Users\Public: medium-IL 进程可写 (C:\Windows\Temp 需要 admin token,
  // UAC 过滤令牌下 Administrators 是 deny-only → 打不开)
  if (_wfopen_s(&f, L"C:\\Users\\Public\\weike_ime_dll.log", L"a") != 0 || !f) {
    return;
  }
  SYSTEMTIME st;
  GetLocalTime(&st);
  fprintf(f, "[%02d:%02d:%02d.%03d] [%s] %s hr=0x%08lX tid=%lu\n",
          st.wHour, st.wMinute, st.wSecond, st.wMilliseconds, where, msg, hr,
          static_cast<unsigned long>(GetCurrentThreadId()));
  fclose(f);
}
