#pragma once

#include <unknwn.h>

class WechatAIBotClassFactory final : public IClassFactory {
 public:
  WechatAIBotClassFactory();
  WechatAIBotClassFactory(const WechatAIBotClassFactory&) = delete;
  WechatAIBotClassFactory& operator=(const WechatAIBotClassFactory&) = delete;
  ~WechatAIBotClassFactory();

  STDMETHODIMP QueryInterface(REFIID iid, void** object) override;
  STDMETHODIMP_(ULONG) AddRef() override;
  STDMETHODIMP_(ULONG) Release() override;
  STDMETHODIMP CreateInstance(IUnknown* outer, REFIID iid, void** object) override;
  STDMETHODIMP LockServer(BOOL lock) override;

 private:
  LONG ref_count_ = 1;
};
