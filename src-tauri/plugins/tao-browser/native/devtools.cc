#include "devtools.h"
#include "include/cef_id_mappers.h"
#include "include/cef_parser.h"
#include "include/cef_task.h"
#include <utility>
#if defined(TAO_QA_FAILURE_PROBES)
#include <filesystem>
#endif

namespace tao_browser {
namespace {
bool Bundled(const CefString& raw) {
  CefURLParts parts;
  return raw.size() < 8192 && CefParseURL(raw, parts) &&
         CefString(&parts.scheme) == "devtools" && CefString(&parts.host) == "devtools" &&
         CefString(&parts.username).empty() && CefString(&parts.password).empty() &&
         CefString(&parts.port).empty() && CefString(&parts.path).ToString().starts_with("/bundled/");
}
}  // namespace

class DevTools::Client final : public CefClient, public CefLifeSpanHandler,
    public CefRequestHandler, public CefResourceRequestHandler, public CefDialogHandler,
    public CefPermissionHandler, public CefDownloadHandler, public CefCommandHandler,
    public CefDisplayHandler, public CefLoadHandler {
 public:
  Client(std::shared_ptr<DevTools> owner, int request)
      : owner_(std::move(owner)), request_(request) {}
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefDialogHandler> GetDialogHandler() override { return this; }
  CefRefPtr<CefPermissionHandler> GetPermissionHandler() override { return this; }
  CefRefPtr<CefDownloadHandler> GetDownloadHandler() override { return this; }
  CefRefPtr<CefCommandHandler> GetCommandHandler() override { return this; }
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }

  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  void OnLoadEnd(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame, int status) override {
    if (!owner_ || !owner_->popup_ || !owner_->popup_->IsSame(browser) || !frame->IsMain()) return;
    owner_->loaded_ = status == 200 && DevToolsDocument(frame->GetURL().ToString());
    if (!owner_->loaded_) browser->GetHost()->CloseBrowser(true);
  }

  void OnAfterCreated(CefRefPtr<CefBrowser> browser) override {
    if (owner_) owner_->Created(browser, request_);
    else browser->GetHost()->CloseBrowser(true);
  }
  void OnBeforeClose(CefRefPtr<CefBrowser> browser) override {
    if (auto owner = std::exchange(owner_, {})) owner->Closed(browser);
  }
  void OnTitleChange(CefRefPtr<CefBrowser>, const CefString&) override {
    if (owner_) owner_->Label();
  }
  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int, const CefString&,
      const CefString&, CefLifeSpanHandler::WindowOpenDisposition, bool, const CefPopupFeatures&,
      CefWindowInfo&, CefRefPtr<CefClient>&, CefBrowserSettings&, CefRefPtr<CefDictionaryValue>&,
      bool*) override { return true; }
  void OnBeforeDevToolsPopup(CefRefPtr<CefBrowser>, CefWindowInfo&, CefRefPtr<CefClient>& client,
      CefBrowserSettings&, CefRefPtr<CefDictionaryValue>&, bool*) override {
    client = new Client(nullptr, 0);
  }
  bool OnChromeCommand(CefRefPtr<CefBrowser>, int id, cef_window_open_disposition_t) override {
    // Keep the native close/edit keys. Do not open Chrome settings, another
    // inspector, remote targets, file dialogs, print or export commands.
    for (const auto* key : {"IDC_CLOSE_TAB", "IDC_CLOSE_WINDOW", "IDC_COPY", "IDC_PASTE",
                            "IDC_CUT", "IDC_UNDO", "IDC_REDO", "IDC_SELECT_ALL", "IDC_FIND"}) {
      if (id == cef_id_for_command_id_name(key)) return false;
    }
    return true;
  }
  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
                      CefRefPtr<CefRequest> request, bool, bool) override {
    return !request || !DevToolsDocument(request->GetURL().ToString());
  }
  bool OnOpenURLFromTab(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, const CefString&,
                        CefRequestHandler::WindowOpenDisposition, bool) override { return true; }
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(CefRefPtr<CefBrowser>,
      CefRefPtr<CefFrame>, CefRefPtr<CefRequest> request, bool, bool download,
      const CefString&, bool& disable) override {
    disable = download || !request || !Bundled(request->GetURL());
    return this;
  }
  ReturnValue OnBeforeResourceLoad(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      CefRefPtr<CefRequest> request, CefRefPtr<CefCallback>) override {
    return request && request->GetMethod() == "GET" && Bundled(request->GetURL())
        ? RV_CONTINUE : RV_CANCEL;
  }
  void OnProtocolExecution(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      CefRefPtr<CefRequest>, bool& allow) override { allow = false; }
  bool OnFileDialog(CefRefPtr<CefBrowser>, FileDialogMode, const CefString&, const CefString&,
      const std::vector<CefString>&, const std::vector<CefString>&, const std::vector<CefString>&,
      CefRefPtr<CefFileDialogCallback> cb) override {
    cb->Cancel();
    return true;
  }
  bool OnRequestMediaAccessPermission(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      const CefString&, uint32_t, CefRefPtr<CefMediaAccessCallback> cb) override {
    cb->Cancel();
    return true;
  }
  bool OnShowPermissionPrompt(CefRefPtr<CefBrowser>, uint64_t, const CefString&, uint32_t,
                              CefRefPtr<CefPermissionPromptCallback> cb) override {
    cb->Continue(CEF_PERMISSION_RESULT_DENY);
    return true;
  }
  bool CanDownload(CefRefPtr<CefBrowser>, const CefString&, const CefString&) override {
    return false;
  }
  bool OnBeforeDownload(CefRefPtr<CefBrowser>, CefRefPtr<CefDownloadItem>, const CefString&,
                        CefRefPtr<CefBeforeDownloadCallback>) override { return true; }
  void OnDownloadUpdated(CefRefPtr<CefBrowser>, CefRefPtr<CefDownloadItem>,
                         CefRefPtr<CefDownloadItemCallback> callback) override {
    if (callback) callback->Cancel();
  }

 private:
  std::shared_ptr<DevTools> owner_;
  const int request_;
  IMPLEMENT_REFCOUNTING(Client);
};

void DevTools::Prepare(CefRefPtr<CefClient>& client, CefBrowserSettings& settings, bool* use_default) {
  if (state_ != ToolState::Opening || !pending_ || retired_) client = new Client(nullptr, 0);
  else client = new Client(shared_from_this(), pending_);
  settings.javascript_access_clipboard = STATE_DISABLED;
  settings.javascript_dom_paste = STATE_DISABLED;
  if (use_default) *use_default = false;
}

void DevTools::Run(CefRefPtr<CefBrowser> page, const ToolRequest& request, CefRefPtr<ViewsDock> dock) {
  if (retired_ || !page || !page->IsValid() || request.document != document_ || !document_)
    return reply_(ToolState::Stale, request.request, request.document);
  if (pending_) return reply_(ToolState::Busy, request.request, request.document);
  auto host = page->GetHost();
  pending_ = request.request;
  issued_ = document_;
  if (request.action == Tool::Close || (request.action == Tool::Toggle && popup_)) {
    if (!popup_) return Finish(ToolState::Closed);
    state_ = ToolState::Closing;
    reply_(state_, pending_, issued_);
    if (host->HasDevTools()) host->CloseDevTools();
    else popup_->GetHost()->CloseBrowser(true);
    auto weak = weak_from_this();
    if (pending_ && !CefPostDelayedTask(TID_UI, new UiAction([weak, request] {
          if (auto self = weak.lock()) self->CheckClosing(request.request);
        }), 4000)) CheckClosing(request.request);
    return;
  }
  if (host->HasDevTools() != !!popup_) return Finish(ToolState::Unavailable);
  dock_ = dock;
  state_ = ToolState::Opening;
  reply_(state_, pending_, issued_);
  CefWindowInfo info;
  info.runtime_style = CEF_RUNTIME_STYLE_CHROME;
  CefBrowserSettings settings;
  settings.javascript_access_clipboard = STATE_DISABLED;
  settings.javascript_dom_paste = STATE_DISABLED;
#if defined(TAO_QA_FAILURE_PROBES)
  // A disposable, signed QA engine can exercise the platform refusal
  // path. No web preference, URL, command-line option or IPC can arm it.
  if (!popup_ && !private_) {
    const auto cache = host->GetRequestContext()->GetCachePath();
    std::error_code ec;
#if defined(_WIN32)
    const std::filesystem::path path(cache.ToWString());
#else
    const std::filesystem::path path(cache.ToString());
#endif
    if (path.is_absolute() && std::filesystem::is_regular_file(
            std::filesystem::symlink_status(path / ".qa-decline-tool", ec)) && !ec)
      return Finish(ToolState::Unavailable);
  }
#endif
  auto verified = context_ ? context_->Verified() : nullptr;
  auto bound = host->GetRequestContext();
  if (!verified || !bound || !bound->IsSame(verified)) return Finish(ToolState::Unavailable);
  if (!popup_) {
    launch_ = context_->devtools_.Begin(current_);
    if (!launch_) return Finish(ToolState::Unavailable);
  }
  host->ShowDevTools(info, new Client(shared_from_this(), pending_), settings,
                     request.action == Tool::Inspect ? request.point : CefPoint());
  if (!host->HasDevTools() && !popup_) return Finish(ToolState::Unavailable);
  CheckVisible(request.request, 80);
}

void DevTools::Created(CefRefPtr<CefBrowser> browser, int request) {
  auto verified = context_ ? context_->Verified() : nullptr;
  auto bound = browser ? browser->GetHost()->GetRequestContext() : nullptr;
  if (!launch_ || !verified || !bound || !bound->IsSame(verified) || !current_() ||
      retired_ || popup_ || state_ != ToolState::Opening || request != pending_ ||
      !browser || browser->GetHost()->IsWindowRenderingDisabled() ||
      browser->GetHost()->GetRuntimeStyle() != CEF_RUNTIME_STYLE_CHROME) {
    if (browser) browser->GetHost()->CloseBrowser(true);
    return;
  }
  popup_ = browser;
}

void DevTools::CheckVisible(int request, int attempts) {
  if (retired_ || !request || pending_ != request || state_ != ToolState::Opening) return;
  if (loaded_ && popup_ && popup_->IsValid()) {
    auto view = CefBrowserView::GetForBrowser(popup_);
    auto window = view ? view->GetWindow() : nullptr;
    if (window && window->IsVisible() && view->IsDrawn() && (!dock_ || dock_->Contains(popup_))) {
      Label();
      window->Activate();
      view->RequestFocus();
      return Finish(ToolState::Open);
    }
  }
  auto weak = weak_from_this();
  if (attempts > 0 && CefPostDelayedTask(TID_UI, new UiAction([weak, request, attempts] {
        if (auto self = weak.lock()) self->CheckVisible(request, attempts - 1);
      }), 50)) return;
  if (popup_) popup_->GetHost()->CloseBrowser(true);
  Finish(ToolState::Unavailable);
}

#if defined(_WIN32)
uintptr_t DevTools::ForegroundTarget() const {
  if (retired_ || state_ != ToolState::Open || !current_() || !popup_ || !popup_->IsValid())
    return 0;
  auto view = CefBrowserView::GetForBrowser(popup_);
  auto window = view ? view->GetWindow() : nullptr;
  return window && window->IsVisible() && view->IsDrawn() && (!dock_ || dock_->Contains(popup_))
             ? reinterpret_cast<uintptr_t>(window->GetWindowHandle()) : 0;
}
#endif

void DevTools::CheckClosing(int request) {
  if (!retired_ && pending_ == request && state_ == ToolState::Closing) {
    // TryCloseBrowser may be vetoed by a native beforeunload dialog.
    Finish(ToolState::Unavailable);
  }
}

void DevTools::Background() {
  if (!retired_ && pending_ && state_ == ToolState::Opening) {
    Finish(ToolState::Stale);
    if (popup_) popup_->GetHost()->CloseBrowser(true);
  }
}

void DevTools::Committed(int document, const std::string& url) {
  if (pending_ && issued_ != document) Background();
  document_ = document;
  CefURLParts parts;
  origin_ = CefParseURL(url, parts) ? CefString(&parts.origin).ToString() : "";
  Label();
}
void DevTools::Label() {
  if (!popup_ || !popup_->IsValid() || retired_) return;
  auto view = CefBrowserView::GetForBrowser(popup_);
  auto window = view ? view->GetWindow() : nullptr;
  if (window) window->SetTitle(std::string(private_ ? "Tao Browser · Private · DevTools · " :
                                                      "Tao Browser · DevTools · ") + origin_);
}
void DevTools::Finish(ToolState state) {
  launch_.reset();
  state_ = state;
  int request = std::exchange(pending_, 0);
  if (!retired_) reply_(state, request, request ? issued_ : document_);
}
void DevTools::Closed(CefRefPtr<CefBrowser> browser) {
  if (!popup_ || !popup_->IsSame(browser)) return;
  loaded_ = false;
  popup_ = nullptr;
  if (dock_) dock_->CloseTools();
  dock_ = nullptr;
  Finish(state_ == ToolState::Opening ? ToolState::Unavailable : ToolState::Closed);
  if (auto done = std::exchange(done_, {})) done();
}
void DevTools::Retire(std::function<void()> done) {
  launch_.reset();
  retired_ = true;
  if (!popup_) return done();
  done_ = std::move(done);
  popup_->GetHost()->CloseBrowser(true);
}
}  // namespace tao_browser
