#pragma once

#include <msctf.h>
#include <atomic>
#include <memory>
#include <string>
#include <windows.h>

struct WechatAIBotAsyncEditState {
  WechatAIBotAsyncEditState();
  WechatAIBotAsyncEditState(const WechatAIBotAsyncEditState&) = delete;
  WechatAIBotAsyncEditState& operator=(const WechatAIBotAsyncEditState&) = delete;
  ~WechatAIBotAsyncEditState();

  bool IsValid() const;

  HANDLE event = nullptr;
  DWORD create_error = ERROR_SUCCESS;
  HRESULT result = E_UNEXPECTED;
};

class WechatAIBotEditSession final : public ITfEditSession {
 public:
  WechatAIBotEditSession(
      ITfContext* context,
      std::wstring text,
      std::shared_ptr<WechatAIBotAsyncEditState> async_state = nullptr,
      std::shared_ptr<std::atomic<bool>> cancellation = nullptr);
  WechatAIBotEditSession(const WechatAIBotEditSession&) = delete;
  WechatAIBotEditSession& operator=(const WechatAIBotEditSession&) = delete;
  ~WechatAIBotEditSession();

  STDMETHODIMP QueryInterface(REFIID iid, void** object) override;
  STDMETHODIMP_(ULONG) AddRef() override;
  STDMETHODIMP_(ULONG) Release() override;
  STDMETHODIMP DoEditSession(TfEditCookie edit_cookie) override;

 private:
  HRESULT InsertText(TfEditCookie edit_cookie);

  LONG ref_count_ = 1;
  ITfContext* context_ = nullptr;
  std::wstring text_;
  std::shared_ptr<WechatAIBotAsyncEditState> async_state_;
  std::shared_ptr<std::atomic<bool>> cancellation_;
};
