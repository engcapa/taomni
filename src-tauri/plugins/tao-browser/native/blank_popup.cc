#include "blank_popup.h"
#include "page_tools.h"
#include "include/views/cef_browser_view.h"
#include "include/views/cef_window.h"
#include <utility>

namespace tao_browser {
namespace {

class Reservation final : public BlankPopup,
                          public CefLifeSpanHandler,
                          public CefRequestHandler,
                          public CefRenderHandler,
                          public CefPermissionHandler,
                          public CefJSDialogHandler,
                          public CefDialogHandler,
                          public CefDownloadHandler {
 public:
  Reservation(int id, CefRefPtr<CefRequestContext> context, Navigate navigate)
      : id_(id), context_(std::move(context)), navigate_(std::move(navigate)) {}

  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefRenderHandler> GetRenderHandler() override { return this; }
  CefRefPtr<CefPermissionHandler> GetPermissionHandler() override { return this; }
  CefRefPtr<CefJSDialogHandler> GetJSDialogHandler() override { return this; }
  CefRefPtr<CefDialogHandler> GetDialogHandler() override { return this; }
  CefRefPtr<CefDownloadHandler> GetDownloadHandler() override { return this; }

  void GetViewRect(CefRefPtr<CefBrowser>, CefRect& rect) override { rect = CefRect(0, 0, 1, 1); }
  void OnPaint(CefRefPtr<CefBrowser>, PaintElementType, const RectList&, const void*, int, int) override {}

  void OnAfterCreated(CefRefPtr<CefBrowser> browser) override {
    browser_ = browser;
    auto host = browser->GetHost();
    if (!navigate_ || !host->GetRequestContext()->IsSame(context_)) return Retire();
    if (host->IsWindowRenderingDisabled()) {
      host->WasHidden(true);
    } else {
      // The CEF Views setting used by native DevTools takes precedence
      // over SetAsWindowless. Its popup is attached before this callback.
      // Retain only a verified hidden view, before navigation is unlocked.
      auto view = CefBrowserView::GetForBrowser(browser);
      auto window = view ? view->GetWindow() : nullptr;
      if (!window || !window->IsValid()) return Retire();
      window->Hide();
      if (window->IsVisible()) return Retire();
    }
    host->SetAudioMuted(true);
  }

  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                      CefRefPtr<CefRequest> request, bool, bool redirect) override {
    if (!navigate_ || !frame || !frame->IsMain() || !request) return true;
    if (request->GetURL() == "about:blank" && !redirect) return false;
    // Do not replay a form or copy its body, cookies or other headers to
    // a new request. Cancel before the blank browser performs any I/O.
    auto navigate = std::exchange(navigate_, {});
    if (!redirect && request->GetMethod() == "GET" && !request->GetPostData())
      navigate(request->GetURL());
    Retire();
    return true;
  }

  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(CefRefPtr<CefBrowser>,
      CefRefPtr<CefFrame>, CefRefPtr<CefRequest>, bool, bool, const CefString&, bool& disable) override {
    disable = true;
    return nullptr;
  }
  bool OnOpenURLFromTab(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, const CefString&,
                        CefRequestHandler::WindowOpenDisposition, bool) override { return true; }
  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int, const CefString&,
      const CefString&, CefLifeSpanHandler::WindowOpenDisposition, bool, const CefPopupFeatures&,
      CefWindowInfo&, CefRefPtr<CefClient>&, CefBrowserSettings&, CefRefPtr<CefDictionaryValue>&,
      bool*) override { return true; }
  bool OnRequestMediaAccessPermission(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, const CefString&,
      uint32_t, CefRefPtr<CefMediaAccessCallback> callback) override {
    callback->Cancel();
    return true;
  }
  bool OnShowPermissionPrompt(CefRefPtr<CefBrowser>, uint64_t, const CefString&, uint32_t,
                              CefRefPtr<CefPermissionPromptCallback> callback) override {
    callback->Continue(CEF_PERMISSION_RESULT_DENY);
    return true;
  }
  bool OnJSDialog(CefRefPtr<CefBrowser>, const CefString&, JSDialogType, const CefString&,
                  const CefString&, CefRefPtr<CefJSDialogCallback>, bool& suppress) override {
    suppress = true;
    return false;
  }
  bool OnBeforeUnloadDialog(CefRefPtr<CefBrowser>, const CefString&, bool,
                            CefRefPtr<CefJSDialogCallback> callback) override {
    callback->Continue(true, {});
    return true;
  }
  bool CanDownload(CefRefPtr<CefBrowser>, const CefString&, const CefString&) override { return false; }
  bool OnBeforeDownload(CefRefPtr<CefBrowser>, CefRefPtr<CefDownloadItem>, const CefString&,
                        CefRefPtr<CefBeforeDownloadCallback>) override { return true; }
  void OnDownloadUpdated(CefRefPtr<CefBrowser>, CefRefPtr<CefDownloadItem>,
                         CefRefPtr<CefDownloadItemCallback> callback) override {
    if (callback) callback->Cancel();
  }
  bool OnFileDialog(CefRefPtr<CefBrowser>, FileDialogMode, const CefString&, const CefString&,
      const std::vector<CefString>&, const std::vector<CefString>&, const std::vector<CefString>&,
      CefRefPtr<CefFileDialogCallback> callback) override {
    callback->Cancel();
    return true;
  }

  bool Closed() const override { return closed_; }
  void Aborted(int popup_id) override {
    if (id_ == popup_id && !browser_) Finish();
  }
  void Retire(std::function<void()> done = {}) override {
    if (closed_) {
      if (done) done();
      return;
    }
    navigate_ = {};
    if (done) done_ = std::move(done);
    if (browser_ && !closing_) {
      closing_ = true;
      browser_->GetHost()->CloseBrowser(true);
    }
  }
  void OnBeforeClose(CefRefPtr<CefBrowser>) override { Finish(); }
  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus, int,
                                 const CefString&) override { Retire(); }

 private:
  void Finish() {
    if (closed_) return;
    closed_ = true;
    browser_ = nullptr;
    context_ = nullptr;
    navigate_ = {};
    if (auto done = std::exchange(done_, {})) done();
  }
  const int id_;
  CefRefPtr<CefRequestContext> context_;
  CefRefPtr<CefBrowser> browser_;
  Navigate navigate_;
  std::function<void()> done_;
  bool closing_ = false, closed_ = false;
  IMPLEMENT_REFCOUNTING(Reservation);
};
}  // namespace

CefRefPtr<BlankPopup> BlankPopup::Reserve(int id, CefRefPtr<CefBrowser> opener,
                                         CefWindowInfo& window, Navigate navigate) {
  auto context = opener->GetHost()->GetRequestContext();
  if (!context || context->IsGlobal()) return nullptr;
  CefRefPtr<BlankPopup> popup = new Reservation(id, context, std::move(navigate));
  if (!CefPostDelayedTask(TID_UI, new UiAction([popup] { popup->Retire(); }), 15000)) return nullptr;
  window.SetAsWindowless({});
  window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
  return popup;
}
}  // namespace tao_browser
