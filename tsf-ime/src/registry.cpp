#include "registry.h"

#include <msctf.h>
#include <strsafe.h>

#include "guids.h"

namespace {

// CLSID 字符串必须与 guids.h 的 CLSID_WechatAIBotTextService 一致
// 我们专属: {A5A433DA-FADE-416A-A17F-9C0E57975F14}
// (原 OpenLess 的 {6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D} 已替换, 避免 COM 撞车)
constexpr wchar_t kClsidKey[] =
    L"Software\\Classes\\CLSID\\{A5A433DA-FADE-416A-A17F-9C0E57975F14}";
constexpr wchar_t kInprocServer32Key[] =
    L"Software\\Classes\\CLSID\\{A5A433DA-FADE-416A-A17F-9C0E57975F14}\\InprocServer32";
constexpr REGSAM kRegistryWriteAccess = KEY_WRITE;

// 注册根键: 用 HKCU (用户级) 而非 HKLM
// 理由: HKLM 需管理员提权 (UAC), 我们是普通用户运行的桌面应用
//       Windows 支持 per-user COM/TSF 注册 (HKCU\Software\Classes + HKCU\...\CTF\TIP)
//       效果等同, 且免提权、可逆
// 注意: HKEY 是指针类型, 不能用 constexpr (会报 C2131), 必须用宏
#define kRegRoot HKEY_CURRENT_USER

HRESULT HResultFromWin32Error(LSTATUS status) {
  return status == ERROR_SUCCESS ? S_OK : HRESULT_FROM_WIN32(status);
}

HRESULT SetStringValue(HKEY key, const wchar_t* name, const wchar_t* value) {
  const auto byte_count =
      static_cast<DWORD>((wcslen(value) + 1) * sizeof(wchar_t));
  return HResultFromWin32Error(
      RegSetValueExW(key, name, 0, REG_SZ,
                     reinterpret_cast<const BYTE*>(value), byte_count));
}

HRESULT RegisterComServer(HINSTANCE module) {
  wchar_t module_path[MAX_PATH] = {};
  const DWORD path_len =
      GetModuleFileNameW(module, module_path, ARRAYSIZE(module_path));
  if (path_len == 0) {
    return HRESULT_FROM_WIN32(GetLastError());
  }
  if (path_len == ARRAYSIZE(module_path)) {
    return HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER);
  }

  RegDeleteTreeW(HKEY_CURRENT_USER, kClsidKey);

  HKEY clsid_key = nullptr;
  LSTATUS status =
      RegCreateKeyExW(kRegRoot, kClsidKey, 0, nullptr,
                      REG_OPTION_NON_VOLATILE, kRegistryWriteAccess, nullptr,
                      &clsid_key, nullptr);
  HRESULT hr = HResultFromWin32Error(status);
  if (FAILED(hr)) {
    return hr;
  }

  hr = SetStringValue(clsid_key, nullptr, kWechatAIBotImeName);
  RegCloseKey(clsid_key);
  if (FAILED(hr)) {
    return hr;
  }

  HKEY inproc_key = nullptr;
  status = RegCreateKeyExW(kRegRoot, kInprocServer32Key, 0, nullptr,
                           REG_OPTION_NON_VOLATILE, kRegistryWriteAccess, nullptr,
                           &inproc_key, nullptr);
  hr = HResultFromWin32Error(status);
  if (FAILED(hr)) {
    return hr;
  }

  hr = SetStringValue(inproc_key, nullptr, module_path);
  if (SUCCEEDED(hr)) {
    hr = SetStringValue(inproc_key, L"ThreadingModel", L"Apartment");
  }
  RegCloseKey(inproc_key);
  return hr;
}

HRESULT DeleteComServerRegistration() {
  const LSTATUS user_status = RegDeleteTreeW(HKEY_CURRENT_USER, kClsidKey);
  if (user_status != ERROR_SUCCESS && user_status != ERROR_FILE_NOT_FOUND) {
    return HResultFromWin32Error(user_status);
  }

  const LSTATUS machine_status = RegDeleteTreeW(kRegRoot, kClsidKey);
  if (machine_status == ERROR_FILE_NOT_FOUND) {
    return S_OK;
  }
  return HResultFromWin32Error(machine_status);
}

class ScopedComInit {
 public:
  ScopedComInit() : hr_(CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED)) {}
  ScopedComInit(const ScopedComInit&) = delete;
  ScopedComInit& operator=(const ScopedComInit&) = delete;
  ~ScopedComInit() {
    if (hr_ == S_OK || hr_ == S_FALSE) {
      CoUninitialize();
    }
  }

  HRESULT hr() const {
    return hr_ == RPC_E_CHANGED_MODE ? S_OK : hr_;
  }

 private:
  HRESULT hr_;
};

HRESULT CreateProfiles(ITfInputProcessorProfiles** profiles) {
  return CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr,
                          CLSCTX_INPROC_SERVER,
                          IID_ITfInputProcessorProfiles,
                          reinterpret_cast<void**>(profiles));
}

HRESULT CreateProfileManager(ITfInputProcessorProfileMgr** manager) {
  return CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr,
                          CLSCTX_INPROC_SERVER,
                          IID_ITfInputProcessorProfileMgr,
                          reinterpret_cast<void**>(manager));
}

HRESULT CreateCategoryManager(ITfCategoryMgr** category_mgr) {
  return CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER,
                          IID_ITfCategoryMgr,
                          reinterpret_cast<void**>(category_mgr));
}

HRESULT RegisterLanguageProfile() {
  ScopedComInit com;
  HRESULT hr = com.hr();
  if (FAILED(hr)) {
    return hr;
  }

  ITfInputProcessorProfiles* profiles = nullptr;
  hr = CreateProfiles(&profiles);
  if (FAILED(hr)) {
    return hr;
  }

  profiles->Unregister(CLSID_WechatAIBotTextService);

  hr = profiles->Register(CLSID_WechatAIBotTextService);
  if (SUCCEEDED(hr)) {
    hr = profiles->AddLanguageProfile(
        CLSID_WechatAIBotTextService, kWechatAIBotLangId, GUID_WechatAIBotProfile,
        const_cast<wchar_t*>(kWechatAIBotImeName),
        static_cast<ULONG>(ARRAYSIZE(kWechatAIBotImeName) - 1), nullptr, 0, 0);
  }
  if (SUCCEEDED(hr)) {
    hr = profiles->EnableLanguageProfile(CLSID_WechatAIBotTextService,
                                         kWechatAIBotLangId, GUID_WechatAIBotProfile,
                                         TRUE);
  }

  profiles->Release();

  if (FAILED(hr)) {
    return hr;
  }

  ITfInputProcessorProfileMgr* manager = nullptr;
  hr = CreateProfileManager(&manager);
  if (FAILED(hr)) {
    return hr;
  }

  manager->UnregisterProfile(CLSID_WechatAIBotTextService, kWechatAIBotLangId,
                             GUID_WechatAIBotProfile, 0);
  hr = manager->RegisterProfile(
      CLSID_WechatAIBotTextService, kWechatAIBotLangId, GUID_WechatAIBotProfile,
      kWechatAIBotImeName, static_cast<ULONG>(ARRAYSIZE(kWechatAIBotImeName) - 1),
      nullptr, 0, 0, nullptr, 0, TRUE,
      TF_IPP_CAPS_IMMERSIVESUPPORT | TF_IPP_CAPS_SYSTRAYSUPPORT);
  manager->Release();
  return hr;
}

HRESULT RegisterKeyboardCategory() {
  ScopedComInit com;
  HRESULT hr = com.hr();
  if (FAILED(hr)) {
    return hr;
  }

  ITfCategoryMgr* category_mgr = nullptr;
  hr = CreateCategoryManager(&category_mgr);
  if (FAILED(hr)) {
    return hr;
  }

  category_mgr->UnregisterCategory(CLSID_WechatAIBotTextService,
                                   GUID_TFCAT_TIP_KEYBOARD,
                                   CLSID_WechatAIBotTextService);
  category_mgr->UnregisterCategory(CLSID_WechatAIBotTextService,
                                   GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
                                   CLSID_WechatAIBotTextService);
  category_mgr->UnregisterCategory(CLSID_WechatAIBotTextService,
                                   GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
                                   CLSID_WechatAIBotTextService);

  hr = category_mgr->RegisterCategory(CLSID_WechatAIBotTextService,
                                      GUID_TFCAT_TIP_KEYBOARD,
                                      CLSID_WechatAIBotTextService);
  if (SUCCEEDED(hr)) {
    hr = category_mgr->RegisterCategory(CLSID_WechatAIBotTextService,
                                        GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
                                        CLSID_WechatAIBotTextService);
  }
  if (SUCCEEDED(hr)) {
    hr = category_mgr->RegisterCategory(CLSID_WechatAIBotTextService,
                                        GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
                                        CLSID_WechatAIBotTextService);
  }
  category_mgr->Release();
  return hr;
}

HRESULT UnregisterLanguageProfile() {
  ScopedComInit com;
  HRESULT hr = com.hr();
  if (FAILED(hr)) {
    return hr;
  }

  ITfInputProcessorProfiles* profiles = nullptr;
  hr = CreateProfiles(&profiles);
  if (FAILED(hr)) {
    return hr;
  }

  ITfInputProcessorProfileMgr* manager = nullptr;
  hr = CreateProfileManager(&manager);
  if (SUCCEEDED(hr)) {
    manager->UnregisterProfile(CLSID_WechatAIBotTextService, kWechatAIBotLangId,
                               GUID_WechatAIBotProfile, 0);
    manager->Release();
  }

  hr = profiles->Unregister(CLSID_WechatAIBotTextService);
  profiles->Release();
  return hr;
}

HRESULT UnregisterKeyboardCategory() {
  ScopedComInit com;
  HRESULT hr = com.hr();
  if (FAILED(hr)) {
    return hr;
  }

  ITfCategoryMgr* category_mgr = nullptr;
  hr = CreateCategoryManager(&category_mgr);
  if (FAILED(hr)) {
    return hr;
  }

  hr = category_mgr->UnregisterCategory(CLSID_WechatAIBotTextService,
                                        GUID_TFCAT_TIP_KEYBOARD,
                                        CLSID_WechatAIBotTextService);
  if (SUCCEEDED(hr)) {
    hr = category_mgr->UnregisterCategory(CLSID_WechatAIBotTextService,
                                          GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
                                          CLSID_WechatAIBotTextService);
  }
  if (SUCCEEDED(hr)) {
    hr = category_mgr->UnregisterCategory(CLSID_WechatAIBotTextService,
                                          GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
                                          CLSID_WechatAIBotTextService);
  }
  category_mgr->Release();
  return hr;
}

}  // namespace

HRESULT RegisterWechatAIBotTextService(HINSTANCE module) {
  if (module == nullptr) {
    return E_INVALIDARG;
  }

  HRESULT hr = RegisterComServer(module);
  if (FAILED(hr)) {
    return hr;
  }

  hr = RegisterLanguageProfile();
  if (FAILED(hr)) {
    DeleteComServerRegistration();
    return hr;
  }

  hr = RegisterKeyboardCategory();
  if (FAILED(hr)) {
    UnregisterLanguageProfile();
    DeleteComServerRegistration();
  }
  return hr;
}

HRESULT UnregisterWechatAIBotTextService() {
  const HRESULT category_hr = UnregisterKeyboardCategory();
  const HRESULT profile_hr = UnregisterLanguageProfile();
  const HRESULT registry_hr = DeleteComServerRegistration();
  if (FAILED(category_hr)) {
    return category_hr;
  }
  return FAILED(profile_hr) ? profile_hr : registry_hr;
}
