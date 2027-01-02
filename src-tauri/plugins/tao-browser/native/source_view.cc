#include "source_view.h"
#include "source_navigation.h"
#include "include/cef_request_context_handler.h"
#include <algorithm>
#include <atomic>
#include <cstring>
#include <utility>

namespace tao_browser {
namespace {
// Only an in-memory resource handler can serve this exact top-level request.
// It has no route to a socket, a file or the target's cookie/cache context.
bool Document(CefRefPtr<CefRequest> request) {
  return request && SourceDocument(request->GetMethod().ToString(), request->GetURL().ToString());
}

class MemoryBody final : public CefResourceHandler {
 public:
  explicit MemoryBody(std::string data) : data_(std::move(data)) {}
  bool Open(CefRefPtr<CefRequest> request, bool& handled, CefRefPtr<CefCallback>) override {
    handled = true;
    return Document(request);
  }
  void GetResponseHeaders(CefRefPtr<CefResponse> response, int64_t& length, CefString&) override {
    length = static_cast<int64_t>(data_.size());
    response->SetStatus(200);
    response->SetMimeType("text/html");
    response->SetCharset("UTF-8");
    response->SetHeaderByName("Cache-Control", "no-store", true);
    response->SetHeaderByName("X-Content-Type-Options", "nosniff", true);
    response->SetHeaderByName("Referrer-Policy", "no-referrer", true);
    response->SetHeaderByName("Content-Security-Policy",
        "sandbox; default-src 'none'; style-src 'unsafe-inline'; "
        "base-uri 'none'; form-action 'none'; frame-ancestors 'none'", true);
  }
  bool Read(void* output, int requested, int& read, CefRefPtr<CefResourceReadCallback>) override {
    read = 0;
    if (requested <= 0 || offset_ >= data_.size()) return false;
    auto count = std::min(static_cast<size_t>(requested), data_.size() - offset_);
    std::memcpy(output, data_.data() + offset_, count);
    offset_ += count;
    read = static_cast<int>(count);
    return true;
  }
  void Cancel() override {}

 private:
  std::string data_;
  size_t offset_ = 0;
  IMPLEMENT_REFCOUNTING(MemoryBody);
};

class Reader final : public SourceView, public CefRequestContextHandler, public CefRequestHandler,
    public CefResourceRequestHandler, public CefRenderHandler, public CefLifeSpanHandler,
    public CefLoadHandler, public CefContextMenuHandler, public CefPermissionHandler {
 public:
  Reader(std::string body, Events events) : events_(std::move(events)), body_(std::move(body)) {}
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefRenderHandler> GetRenderHandler() override { return this; }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefContextMenuHandler> GetContextMenuHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefPermissionHandler> GetPermissionHandler() override { return this; }

  void Start() override {
    context_ = CefRequestContext::CreateContext(CefRequestContextSettings(), this);
    if (!context_) Finish();
  }
  void OnRequestContextInitialized(CefRefPtr<CefRequestContext> context) override {
    if (closing_) return;
    if (!context || context->IsGlobal() || !context->GetCachePath().empty() ||
        !context->IsSame(context_)) return Finish();
    CefWindowInfo info;
    info.SetAsWindowless({});
    info.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    CefBrowserSettings settings;
    settings.javascript = STATE_DISABLED;
    settings.javascript_access_clipboard = STATE_DISABLED;
    settings.javascript_dom_paste = STATE_DISABLED;
    settings.local_storage = STATE_DISABLED;
    settings.image_loading = STATE_DISABLED;
    // Supply the only permitted document up front. An empty browser followed
    // by LoadURL can launch and discard a renderer before the first census.
    // OnBeforeBrowse checks the context even if startup re-enters this client.
    browser_ = CefBrowserHost::CreateBrowserSync(info, this, kSourceUrl, settings, nullptr, context);
    if (!browser_) return Finish();
    if (!OwnsContext(browser_)) return Stop();
    Viewport(visible_, width_, height_, focus_);
  }
  void Stop() override {
    if (closing_.exchange(true)) return;
    if (browser_) browser_->GetHost()->CloseBrowser(true);
    else Finish();
  }
  CefRefPtr<CefBrowserHost> Host() override {
    return browser_ && !closing_ ? browser_->GetHost() : nullptr;
  }
  void Viewport(bool visible, int width, int height, bool focus) override {
    visible_ = visible;
    width_ = width;
    height_ = height;
    focus_ = visible && focus;
    if (auto host = Host()) {
      host->WasHidden(!visible);
      host->SetFocus(focus_);
      if (visible) {
        host->WasResized();
        host->Invalidate(PET_VIEW);
      }
    }
  }
  void GetViewRect(CefRefPtr<CefBrowser>, CefRect& rect) override {
    rect = CefRect(0, 0, width_, height_);
  }
  void OnPaint(CefRefPtr<CefBrowser>, PaintElementType type, const RectList&,
               const void* pixels, int w, int h) override {
    if (visible_ && !closing_ && loaded_ && type == PET_VIEW && events_.paint)
      events_.paint(w, h, pixels);
  }
  void OnLoadEnd(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, int status) override {
    if (!closing_ && frame->IsMain() && frame->GetURL() == kSourceUrl && !loaded_) {
      loaded_ = status == 200 && navigation_.Served();
      if (auto callback = std::exchange(events_.loaded, {})) callback(loaded_);
      if (auto host = Host(); loaded_ && host && visible_) host->Invalidate(PET_VIEW);
    }
  }
  void OnLoadError(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                   ErrorCode, const CefString&, const CefString&) override {
    if (!closing_ && frame->IsMain()) Stop();
  }
  void OnBeforeClose(CefRefPtr<CefBrowser>) override { Finish(); }
  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus,
                                 int, const CefString&) override { Stop(); }
  bool OnBeforeBrowse(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame,
                      CefRefPtr<CefRequest> request, bool, bool redirect) override {
    return closing_ || redirect || !browser || !frame || !frame->IsMain() || !Document(request) ||
        !navigation_.Bind(browser->GetIdentifier(), OwnsContext(browser));
  }
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(CefRefPtr<CefBrowser> browser,
      CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request, bool navigation, bool download,
      const CefString&, bool& disable) override {
    disable = true;
    if (!closing_ && browser && navigation_.Pending(browser->GetIdentifier()) &&
        frame && frame->IsMain() &&
        navigation && !download && Document(request)) return this;
    return nullptr;
  }
  CefRefPtr<CefResourceHandler> GetResourceHandler(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame,
      CefRefPtr<CefRequest> request) override {
    if (!closing_ && browser && frame && frame->IsMain() && Document(request) &&
        navigation_.Consume(browser->GetIdentifier()))
      return new MemoryBody(std::move(body_));
    return nullptr;
  }
  void OnProtocolExecution(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest>,
                           bool& allow) override { allow = false; }
  bool OnOpenURLFromTab(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, const CefString&,
                        CefRequestHandler::WindowOpenDisposition, bool) override { return true; }
  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int, const CefString&,
      const CefString&, CefLifeSpanHandler::WindowOpenDisposition, bool, const CefPopupFeatures&,
      CefWindowInfo&, CefRefPtr<CefClient>&, CefBrowserSettings&, CefRefPtr<CefDictionaryValue>&,
      bool*) override { return true; }
  void OnBeforeContextMenu(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      CefRefPtr<CefContextMenuParams>, CefRefPtr<CefMenuModel> model) override { model->Clear(); }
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

 private:
  // Request context access stays on the UI thread. IO callbacks only observe
  // the bound browser ID and still disable the default network loader.
  bool OwnsContext(CefRefPtr<CefBrowser> browser) const {
    if (!browser || !context_) return false;
    auto bound = browser->GetHost()->GetRequestContext();
    return bound && !bound->IsGlobal() && bound->GetCachePath().empty() && bound->IsSame(context_);
  }
  void Finish() {
    CefRefPtr<Reader> keep_alive(this);
    closing_ = true;
    browser_ = nullptr;
    context_ = nullptr;
    if (auto closed = std::exchange(events_.closed, {})) closed();
    events_ = {};
  }
  Events events_;
  std::string body_;
  SourceNavigation navigation_;
  std::atomic<bool> closing_{false};
  CefRefPtr<CefRequestContext> context_;
  CefRefPtr<CefBrowser> browser_;
  bool visible_ = false, focus_ = false, loaded_ = false;
  int width_ = 800, height_ = 500;
  IMPLEMENT_REFCOUNTING(Reader);
};
}  // namespace

CefRefPtr<SourceView> SourceView::Create(std::string html, Events events) {
  return new Reader(std::move(html), std::move(events));
}
}  // namespace tao_browser
