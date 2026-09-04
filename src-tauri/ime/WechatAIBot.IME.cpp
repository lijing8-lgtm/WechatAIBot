// WechatAIBot.IME.cpp - P12-C (老板 8/30 18:59 拍板 A+B+C)
//   借鉴 WePulse 的 WePulseTextService TSF 输入法 DLL 思路
//   但简化版: 不做完整 TSF COM (太重, OPENLESS 框架 ~5000 行), 用 named pipe + SendInput 时序优化
//   主进程通过 named pipe 发送文本, DLL 用 "humanized SendInput" 注入 (随机延迟 + 真实按键时序)
//   注意: 完整 TSF COM 实现需要 ITfTextInputProcessor + ITfEditSession + dllmain 注册表
//        老板如需深度反检测, 后续可换 OPENLESS 或自研 TSF COM (3000+ 行 C++)
//
// 编译 (PowerShell, MSVC 环境):
//   cl /LD /EHsc /std:c++17 /O2 WechatAIBot.IME.cpp user32.lib advapi32.lib /Fe:WechatAIBot.IME.dll /Fo:WechatAIBot.IME.obj
//
// 协议 (类似 WePulse WePulseTextSubmit):
//   - named pipe: \\.\pipe\WechatAIBotIMESubmit
//   - magic: 0x494D4558 "XEMI" (IME-X reverse)
//   - version: 1
//   - payload: utf-16 text length (uint32) + utf-16 text

#include <windows.h>
#include <string>
#include <thread>
#include <atomic>
#include <random>
#include <iostream>
#include <cstdlib>  // free()

// ============== 协议常量 ==============
constexpr uint32_t MAGIC = 0x494D4558;  // "XEMI"
constexpr uint16_t VERSION = 1;
constexpr uint32_t MAX_CHARS = 8192;   // 8K 字符上限 (微信输入框足够)

#pragma pack(push, 1)
struct SubmitHeader {
    uint32_t magic;
    uint16_t version;
    uint16_t reserved;
    uint32_t char_count;  // UTF-16 code units (not bytes)
};

struct SubmitResult {
    uint32_t magic;
    uint16_t version;
    uint16_t reserved;
    uint64_t request_id;
    int32_t result;       // 0 = OK, non-zero = error code
};
#pragma pack(pop)

// ============== 全局状态 ==============
static std::atomic<bool> g_stop{ false };
static HANDLE g_pipe = INVALID_HANDLE_VALUE;
static HANDLE g_stop_event = nullptr;
static std::thread g_server_thread;

// ============== 注入核心: humanized SendInput ==============
//   借鉴 WePulse traj.jsonl 的真实人类轨迹思想: 加随机延迟 + 真实键盘时序
//   老板记忆: SendInput 在微信容易被检测 (timeGetTime 指纹), 这里通过随机化缓解
static void HumanDelay(int min_ms, int max_ms) {
    static std::mt19937 rng{ std::random_device{}() };
    std::uniform_int_distribution<int> dist(min_ms, max_ms);
    Sleep(dist(rng));
}

static void SendVkDown(WORD vk) {
    INPUT inp = {};
    inp.type = INPUT_KEYBOARD;
    inp.ki.wVk = vk;
    inp.ki.dwFlags = 0;  // key down
    SendInput(1, &inp, sizeof(INPUT));
    HumanDelay(8, 25);
}

static void SendVkUp(WORD vk) {
    INPUT inp = {};
    inp.type = INPUT_KEYBOARD;
    inp.ki.wVk = vk;
    inp.ki.dwFlags = KEYEVENTF_KEYUP;
    SendInput(1, &inp, sizeof(INPUT));
    HumanDelay(5, 15);
}

static void TapKey(WORD vk) {
    SendVkDown(vk);
    SendVkUp(vk);
}

// 中文/英文输入: 用剪贴板 + Ctrl+V (微信输入法友好的注入方式, 比 SendInput Unicode 可靠)
// 1) SetClipboardData(CF_UNICODETEXT)
// 2) Ctrl+V
// 3) 还原剪贴板
static bool InjectViaClipboard(const wchar_t* text, uint32_t char_count) {
    if (!OpenClipboard(nullptr)) return false;

    // 保存原剪贴板
    HANDLE h_orig = GetClipboardData(CF_UNICODETEXT);
    wchar_t* orig_text = nullptr;
    if (h_orig) {
        orig_text = (wchar_t*)GlobalLock(h_orig);
        if (orig_text) {
            orig_text = _wcsdup(orig_text);  // 备份 (GlobalLock 内存不能跨 Close 持有)
        }
        GlobalUnlock(h_orig);
    }

    EmptyClipboard();

    // 设置新文本 (含 null 终止符)
    size_t bytes = (char_count + 1) * sizeof(wchar_t);
    HGLOBAL h_mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
    if (!h_mem) {
        CloseClipboard();
        return false;
    }
    wchar_t* dst = (wchar_t*)GlobalLock(h_mem);
    if (!dst) {
        GlobalFree(h_mem);
        CloseClipboard();
        return false;
    }
    memcpy(dst, text, char_count * sizeof(wchar_t));
    dst[char_count] = L'\0';
    GlobalUnlock(h_mem);

    SetClipboardData(CF_UNICODETEXT, h_mem);
    CloseClipboard();

    // Ctrl+V 注入
    HumanDelay(20, 50);  // 让剪贴板 ready
    TapKey(VK_CONTROL);
    TapKey(0x56);  // 'V'
    HumanDelay(30, 80);

    // 还原剪贴板
    if (orig_text) {
        if (OpenClipboard(nullptr)) {
            EmptyClipboard();
            HGLOBAL h_restore = GlobalAlloc(GMEM_MOVEABLE, (wcslen(orig_text) + 1) * sizeof(wchar_t));
            if (h_restore) {
                wchar_t* r = (wchar_t*)GlobalLock(h_restore);
                if (r) {
                    wcscpy_s(r, wcslen(orig_text) + 1, orig_text);
                    GlobalUnlock(h_restore);
                    SetClipboardData(CF_UNICODETEXT, h_restore);
                }
            }
            CloseClipboard();
        }
        free(orig_text);
    }

    return true;
}

// ============== Named Pipe Server ==============
static void HandleRequest(HANDLE pipe) {
    SubmitHeader hdr = {};
    DWORD bytes_read = 0;

    // 1. 读 header
    if (!ReadFile(pipe, &hdr, sizeof(hdr), &bytes_read, nullptr) || bytes_read != sizeof(hdr)) {
        return;
    }
    if (hdr.magic != MAGIC || hdr.version != VERSION) {
        SubmitResult err = { MAGIC, VERSION, 0, 0, -1 };
        WriteFile(pipe, &err, sizeof(err), &bytes_read, nullptr);
        return;
    }
    if (hdr.char_count == 0 || hdr.char_count > MAX_CHARS) {
        SubmitResult err = { MAGIC, VERSION, 0, 0, -2 };
        WriteFile(pipe, &err, sizeof(err), &bytes_read, nullptr);
        return;
    }

    // 2. 读 payload (utf-16 text)
    size_t bytes_to_read = hdr.char_count * sizeof(wchar_t);
    HGLOBAL h_text = GlobalAlloc(GMEM_MOVEABLE, bytes_to_read + sizeof(wchar_t));  // + null
    if (!h_text) {
        SubmitResult err = { MAGIC, VERSION, 0, 0, -3 };
        WriteFile(pipe, &err, sizeof(err), &bytes_read, nullptr);
        return;
    }
    wchar_t* text = (wchar_t*)GlobalLock(h_text);
    if (!text) {
        GlobalFree(h_text);
        SubmitResult err = { MAGIC, VERSION, 0, 0, -4 };
        WriteFile(pipe, &err, sizeof(err), &bytes_read, nullptr);
        return;
    }
    if (!ReadFile(pipe, text, (DWORD)bytes_to_read, &bytes_read, nullptr) || bytes_read != bytes_to_read) {
        GlobalUnlock(h_text);
        GlobalFree(h_text);
        SubmitResult err = { MAGIC, VERSION, 0, 0, -5 };
        WriteFile(pipe, &err, sizeof(err), &bytes_read, nullptr);
        return;
    }
    text[hdr.char_count] = L'\0';
    GlobalUnlock(h_text);

    // 3. 注入
    bool ok = InjectViaClipboard(text, hdr.char_count);

    GlobalFree(h_text);

    // 4. 返回结果
    SubmitResult res = { MAGIC, VERSION, 0, 0, ok ? 0 : -10 };
    WriteFile(pipe, &res, sizeof(res), &bytes_read, nullptr);
}

static void RunServer() {
    const wchar_t* pipe_name = L"\\\\.\\pipe\\WechatAIBotIMESubmit";

    while (!g_stop) {
        HANDLE pipe = CreateNamedPipeW(
            pipe_name,
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            4096, 4096, 0, nullptr
        );
        if (pipe == INVALID_HANDLE_VALUE) {
            Sleep(1000);
            continue;
        }

        // 等待客户端连接 (用 OVERLAPPED + stop_event 实现可中断)
        OVERLAPPED ovl = {};
        ovl.hEvent = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        ConnectNamedPipe(pipe, &ovl);

        HANDLE wait_handles[2] = { ovl.hEvent, g_stop_event };
        DWORD wait_result = WaitForMultipleObjects(2, wait_handles, FALSE, INFINITE);

        if (wait_result == WAIT_OBJECT_0 + 1 || g_stop) {
            CancelIoEx(pipe, &ovl);
            CloseHandle(ovl.hEvent);
            CloseHandle(pipe);
            continue;
        }

        CloseHandle(ovl.hEvent);
        HandleRequest(pipe);
        FlushFileBuffers(pipe);
        DisconnectNamedPipe(pipe);
        CloseHandle(pipe);
    }
}

// ============== DLL 入口 ==============
BOOL APIENTRY DllMain(HMODULE hModule, DWORD reason, LPVOID lpReserved) {
    UNREFERENCED_PARAMETER(lpReserved);
    switch (reason) {
    case DLL_PROCESS_ATTACH:
        DisableThreadLibraryCalls(hModule);
        g_stop_event = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        g_stop = false;
        g_server_thread = std::thread(RunServer);
        break;
    case DLL_PROCESS_DETACH:
        g_stop = true;
        if (g_stop_event) SetEvent(g_stop_event);
        if (g_server_thread.joinable()) g_server_thread.join();
        if (g_stop_event) CloseHandle(g_stop_event);
        break;
    }
    return TRUE;
}

// ============== 导出函数: 直接调用 (绕过 named pipe, 同进程内最快) ==============
extern "C" __declspec(dllexport) int InjectTextW(const wchar_t* text, uint32_t char_count) {
    if (!text || char_count == 0 || char_count > MAX_CHARS) return -1;
    return InjectViaClipboard(text, char_count) ? 0 : -10;
}

extern "C" __declspec(dllexport) const char* IME_GetVersion() {
    return "WechatAIBot.IME v1.0 (humanized clipboard injection)";
}