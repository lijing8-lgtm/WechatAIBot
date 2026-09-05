#include "edit_session.h"

#include <utility>

#include "dll_log.h"

extern LONG g_object_count;

WechatAIBotAsyncEditState::WechatAIBotAsyncEditState()
    : event(CreateEventW(nullptr, TRUE, FALSE, nullptr)) {
  if (event == nullptr) {
    create_error = GetLastError();
  }
}

WechatAIBotAsyncEditState::~WechatAIBotAsyncEditState() {
  if (event != nullptr) {
    CloseHandle(event);
    event = nullptr;
  }
}

bool WechatAIBotAsyncEditState::IsValid() const {
  return event != nullptr;
}

WechatAIBotEditSession::WechatAIBotEditSession(
    ITfContext* context,
    std::wstring text,
    std::shared_ptr<WechatAIBotAsyncEditState> async_state,
    std::shared_ptr<std::atomic<bool>> cancellation)
    : context_(context),
      text_(std::move(text)),
      async_state_(std::move(async_state)),
      cancellation_(std::move(cancellation)) {
  InterlockedIncrement(&g_object_count);
  if (context_ != nullptr) {
    context_->AddRef();
  }
}

WechatAIBotEditSession::~WechatAIBotEditSession() {
  if (context_ != nullptr) {
    context_->Release();
    context_ = nullptr;
  }
  InterlockedDecrement(&g_object_count);
}

STDMETHODIMP WechatAIBotEditSession::QueryInterface(REFIID iid, void** object) {
  if (object == nullptr) {
    return E_POINTER;
  }
  *object = nullptr;

  if (iid == IID_IUnknown || iid == IID_ITfEditSession) {
    *object = static_cast<ITfEditSession*>(this);
    AddRef();
    return S_OK;
  }

  return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) WechatAIBotEditSession::AddRef() {
  return static_cast<ULONG>(InterlockedIncrement(&ref_count_));
}

STDMETHODIMP_(ULONG) WechatAIBotEditSession::Release() {
  const ULONG count = static_cast<ULONG>(InterlockedDecrement(&ref_count_));
  if (count == 0) {
    delete this;
  }
  return count;
}

STDMETHODIMP WechatAIBotEditSession::DoEditSession(TfEditCookie edit_cookie) {
  const HRESULT hr = cancellation_ && cancellation_->load()
                         ? HRESULT_FROM_WIN32(ERROR_CANCELLED)
                         : InsertText(edit_cookie);
  if (async_state_) {
    async_state_->result = hr;
    if (async_state_->event != nullptr) {
      SetEvent(async_state_->event);
    }
  }
  return hr;
}

HRESULT WechatAIBotEditSession::InsertText(TfEditCookie edit_cookie) {
  if (context_ == nullptr) {
    return E_UNEXPECTED;
  }
  if (cancellation_ && cancellation_->load()) {
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }

  ITfInsertAtSelection* insert_at_selection = nullptr;
  HRESULT hr = context_->QueryInterface(IID_ITfInsertAtSelection,
                                        reinterpret_cast<void**>(
                                            &insert_at_selection));
  ImeDiagLog("edit_session", "QueryInterface InsertAtSelection", static_cast<long>(hr));
  if (FAILED(hr)) {
    return hr;
  }

  ITfRange* query_range = nullptr;
  hr = insert_at_selection->InsertTextAtSelection(
      edit_cookie, TF_IAS_QUERYONLY, text_.c_str(),
      static_cast<LONG>(text_.size()), &query_range);
  ImeDiagLog("edit_session", "InsertTextAtSelection QUERYONLY", static_cast<long>(hr));
  if (query_range != nullptr) {
    query_range->Release();
    query_range = nullptr;
  }

  if (SUCCEEDED(hr) && cancellation_ && cancellation_->load()) {
    hr = HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }

  if (SUCCEEDED(hr)) {
    ITfRange* committed_range = nullptr;
    hr = insert_at_selection->InsertTextAtSelection(
        edit_cookie, 0, text_.c_str(), static_cast<LONG>(text_.size()),
        &committed_range);
    ImeDiagLog("edit_session", "InsertTextAtSelection COMMIT", static_cast<long>(hr));
    if (committed_range != nullptr) {
      if (SUCCEEDED(hr)) {
        const HRESULT collapse_hr =
            committed_range->Collapse(edit_cookie, TF_ANCHOR_END);
        if (SUCCEEDED(collapse_hr)) {
          TF_SELECTION selection = {};
          selection.range = committed_range;
          selection.style.ase = TF_AE_END;
          selection.style.fInterimChar = FALSE;
          (void)context_->SetSelection(edit_cookie, 1, &selection);
        }
      }
      committed_range->Release();
    }
  }

  insert_at_selection->Release();
  return hr;
}
