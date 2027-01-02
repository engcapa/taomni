#pragma once
#include "include/cef_auth_callback.h"
#include "include/cef_jsdialog_handler.h"
#include <atomic>
#include <functional>
#include <memory>
#include <optional>
#include <string>

namespace tao_browser {

// The trusted workbench chooses a result for one native callback. Neither
// an origin, a file path nor a proxy credential is accepted in its reply.
using DialogEvent = std::function<void(int request, int document, int code,
                                       const std::string& body)>;
struct DialogAnswer {
  int request, document;
  bool accept;
  CefString text, username, password;
};

class PageDialogs final : public std::enable_shared_from_this<PageDialogs> {
 public:
  PageDialogs(DialogEvent emit, std::function<void()> veto)
      : emit_(std::move(emit)), veto_(std::move(veto)) {}

  void Bind(const CefString& url, int document);
  void Cancel(bool javascript_only = false);
  void Reply(const DialogAnswer& answer, bool interactive);
  bool Script(const CefString& url, cef_jsdialog_type_t type, const CefString& message,
              const CefString& initial, CefRefPtr<CefJSDialogCallback> callback);
  bool Leave(const CefString& url, int document, bool reload, CefRefPtr<CefJSDialogCallback> callback);
  // Called on IO. Only the generation counter and weak reference are shared.
  bool Authenticate(const CefString& url, const CefString& host, int port, const CefString& realm,
                    const CefString& scheme, CefRefPtr<CefAuthCallback> callback,
                    std::function<bool()> interactive);

 private:
  enum Kind { Alert = 1, Confirm, Prompt, LeavePage, Reload, Login };
  struct Pending {
    int request, document;
    Kind kind;
    CefRefPtr<CefJSDialogCallback> script;
    CefRefPtr<CefAuthCallback> auth;
  };
  bool Ask(Pending prompt, const std::string& origin, const CefString& message,
           const CefString& initial);
  void Finish(bool accept, const DialogAnswer* answer);
  std::atomic<uint64_t> generation_{0};
  DialogEvent emit_;
  std::function<void()> veto_;
  std::optional<Pending> pending_;
  std::string origin_;
  int document_ = 0, last_ = 0;
};

}  // namespace tao_browser
