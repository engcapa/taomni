#pragma once

#include "include/cef_client.h"
#include "include/cef_request_context.h"
#include "qa_documents.h"
#include "qa_surface_command.h"

#include <algorithm>
#include <functional>
#include <vector>

namespace qa {

// One UI-thread owner. Never expose a browser, a working directory, a renderer
// handle or a page-supplied string to the WebView. Frame storage has one slot.
class Workbench final : public CefClient,
                        public CefLifeSpanHandler,
                        public CefRenderHandler,
                        public CefLoadHandler,
                        public CefRequestHandler,
                        public CefContextMenuHandler {
 public:
  using Notify = std::function<bool(const std::string&)>;
  using Publish = std::function<bool(const void*)>;
  using Done = std::function<void()>;

  Workbench(Notify notify, Publish publish)
      : notify_(std::move(notify)), publish_(std::move(publish)) {}

  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefRenderHandler> GetRenderHandler() override { return this; }
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefContextMenuHandler> GetContextMenuHandler() override { return this; }

  void OnBeforeContextMenu(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
                           CefRefPtr<CefContextMenuParams>, CefRefPtr<CefMenuModel> model) override {
    model->Clear();
  }

  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int, const CefString&,
                     const CefString&, CefLifeSpanHandler::WindowOpenDisposition,
                     bool, const CefPopupFeatures&, CefWindowInfo&, CefRefPtr<CefClient>&,
                     CefBrowserSettings&, CefRefPtr<CefDictionaryValue>&, bool*) override {
    return true;
  }

  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                      CefRefPtr<CefRequest> request, bool, bool redirect) override {
    return redirect || !Allowed(frame, request);
  }

  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request,
      bool navigation, bool download, const CefString&, bool& disable) override {
    if (download || !navigation || !Allowed(frame, request)) disable = true;
    return nullptr;
  }

  void GetViewRect(CefRefPtr<CefBrowser>, CefRect& rect) override {
    rect = CefRect(0, 0, 800, 500);
  }

  bool GetScreenInfo(CefRefPtr<CefBrowser>, CefScreenInfo& screen) override {
    screen.device_scale_factor = 1;
    screen.available_rect = screen.rect = CefRect(0, 0, 800, 500);
    return true;
  }

  void OnPaint(CefRefPtr<CefBrowser> browser, PaintElementType type, const RectList&,
               const void* pixels, int width, int height) override {
    if (!IsActive(browser) || type != PET_VIEW || hidden_ || !page_ || failed_) return;
    if (!pixels || width != 800 || height != 500) {
      Fail();
      return;
    }
    if (pending_) {
      dirty_ = true;
      return;
    }
    if (++sequence_ == 0) ++sequence_;
    pending_ = sequence_;
    sent_epoch_ = epoch_;
    sent_tab_ = active_;
    dirty_ = false;
    if (!publish_(pixels) || !notify_("view " + Identity() + " " + std::to_string(sequence_))) Fail();
  }

  void OnLoadingStateChange(CefRefPtr<CefBrowser> browser, bool, bool, bool) override {
    if (IsActive(browser)) Status(browser);
  }

  void OnLoadEnd(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame, int) override {
    if (frame->IsMain() && IsActive(browser)) Status(browser);
  }

  void OnLoadError(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, ErrorCode code,
                   const CefString&, const CefString&) override {
    if (code != ERR_ABORTED) Fail();
  }

  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus, int,
                                 const CefString&) override {
    Fail();
  }

  void OnBeforeClose(CefRefPtr<CefBrowser> browser) override {
    auto it = std::find_if(tabs_.begin(), tabs_.end(), [&](const Tab& tab) {
      return tab.browser->IsSame(browser);
    });
    if (it == tabs_.end() || !it->closing) {
      Fail();
      return;
    }
    tabs_.erase(it);
    if (tabs_.empty() && done_) {
      auto done = std::move(done_);
      done();
    }
  }

  void Shutdown(Done done) {
    active_ = 0;
    if (tabs_.empty()) {
      done();
      return;
    }
    done_ = std::move(done);
    std::vector<CefRefPtr<CefBrowserHost>> closing;
    for (auto& tab : tabs_) {
      if (!tab.closing) closing.push_back(tab.browser->GetHost());
      tab.closing = true;
    }
    for (auto& host : closing) host->CloseBrowser(true);
  }

  bool Dispatch(const Command& cmd) {
    if (failed_ || done_ || !cmd.Valid()) return false;
    if (cmd.action == 'P') {
      if (cmd.detail != pending_ || cmd.epoch != sent_epoch_ || cmd.tab != sent_tab_) return false;
      pending_ = 0;
      if (dirty_ && active_ && !hidden_) Find(active_)->GetHost()->Invalidate(PET_VIEW);
      return true;
    }
    if (cmd.epoch != epoch_) return false;
    auto browser = Find(cmd.tab);
    if (cmd.action == 'N' || cmd.action == 'J') {
      if (browser || cmd.tab <= highest_ || tabs_.size() >= 8) return false;
      CefWindowInfo window;
      window.SetAsWindowless({});
      window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
      CefBrowserSettings settings;
      settings.windowless_frame_rate = 30;
      const bool isolated = cmd.action == 'J';
      auto context = isolated ? CefRequestContext::CreateContext(CefRequestContextSettings(), nullptr)
                              : CefRequestContext::GetGlobalContext();
      if (!context || !CheckStorage(context, isolated)) return false;
      // Never send the first document before the actual browser has returned
      // the requested context. Check all live and asynchronously closing tabs.
      browser = CefBrowserHost::CreateBrowserSync(window, this, "", settings, nullptr, context);
      if (!browser) return false;
      auto bound = browser->GetHost()->GetRequestContext();
      const bool valid = bound && bound->IsSame(context) && CheckStorage(bound, isolated);
      tabs_.push_back({cmd.tab, browser, false, bound, isolated});
      highest_ = cmd.tab;
      if (!valid || (isolated && !notify_("isolated " + std::to_string(cmd.tab)))) return false;
      browser->GetMainFrame()->LoadURL(documents_.Get(1));
    }
    if (!browser) return false;
    auto host = browser->GetHost();
    if (cmd.action == 'N' || cmd.action == 'J' || cmd.action == 'A') {
      if (active_ && active_ != cmd.tab) Hide(Find(active_)->GetHost());
      active_ = cmd.tab;
      ++epoch_;
      page_ = 0;
      host->WasHidden(hidden_);
      Status(browser);
      return !failed_;
    }
    if (cmd.action == 'X') {
      if (active_ == cmd.tab) {
        active_ = 0;
        ++epoch_;
      }
      for (auto& tab : tabs_) {
        if (tab.id == cmd.tab) tab.closing = true;
      }
      host->CloseBrowser(true);
      return true;
    }
    if (cmd.tab != active_) return false;
    if (cmd.action == 'H' || cmd.action == 'V') {
      hidden_ = cmd.action == 'H';
      if (hidden_) Hide(host);
      else {
        host->WasHidden(false);
        Status(browser);
      }
      return true;
    }
    if (hidden_) return false;
    switch (cmd.action) {
      case 'G': browser->GetMainFrame()->LoadURL(documents_.Get(cmd.detail)); break;
      case 'B': if (browser->CanGoBack()) browser->GoBack(); break;
      case 'F': if (browser->CanGoForward()) browser->GoForward(); break;
      case 'R': browser->Reload(); break;
      case 'S': browser->StopLoad(); break;
      case 'D': host->SetFocus(true); break;
      case 'U': host->SetFocus(false); break;
      case 'C': case 'M': case 'L': Mouse(host, cmd); break;
      case 'K': case 'T': Key(host, cmd); break;
      default: return false;
    }
    return !failed_;
  }

 private:
  struct Tab {
    uint8_t id;
    CefRefPtr<CefBrowser> browser;
    bool closing;
    CefRefPtr<CefRequestContext> context;
    bool isolated;
  };

  bool CheckStorage(CefRefPtr<CefRequestContext> context, bool isolated) const {
    auto global = CefRequestContext::GetGlobalContext();
    if (!global) return false;
    if (isolated) {
      if (context->IsGlobal() || !context->GetCachePath().empty() ||
          context->IsSame(global) || context->IsSharingWith(global)) return false;
    } else if (!context->IsGlobal() || !context->IsSame(global)) {
      return false;
    }
    for (const auto& tab : tabs_) {
      if (!isolated && !tab.isolated) continue;
      if (!tab.context || context->IsSame(tab.context) || context->IsSharingWith(tab.context) ||
          tab.context->IsSharingWith(context)) return false;
    }
    return true;
  }

  // The IO thread only sees immutable data.
  bool Allowed(CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request) const {
    if (!frame || !frame->IsMain() || !request || request->GetMethod() != "GET") return false;
    const auto url = request->GetURL().ToString();
    return url == "about:blank" || documents_.Page(url) != 0;
  }

  CefRefPtr<CefBrowser> Find(uint8_t id) const {
    for (const auto& tab : tabs_) {
      if (tab.id == id && !tab.closing) return tab.browser;
    }
    return nullptr;
  }

  bool IsActive(CefRefPtr<CefBrowser> browser) const {
    auto active = Find(active_);
    return active && browser->IsSame(active);
  }

  std::string Identity() const {
    return std::to_string(active_) + " " + std::to_string(epoch_);
  }

  void Status(CefRefPtr<CefBrowser> browser) {
    auto frame = browser->GetMainFrame();
    page_ = frame ? documents_.Page(frame->GetURL().ToString()) : 0;
    const int flags = (browser->CanGoBack() ? 1 : 0) | (browser->CanGoForward() ? 2 : 0) |
                      (browser->IsLoading() ? 4 : 0);
    if (!notify_("state " + Identity() + " " + std::to_string(page_) + " " +
                 std::to_string(flags))) Fail();
    if (page_ && !hidden_) browser->GetHost()->Invalidate(PET_VIEW);
  }

  void Fail() {
    if (!failed_) notify_("frame-error");
    failed_ = true;
  }

  static void Hide(CefRefPtr<CefBrowserHost> host) {
    host->SetFocus(false);
    host->WasHidden(true);
  }

  static void Mouse(CefRefPtr<CefBrowserHost> host, const Command& cmd) {
    CefMouseEvent mouse;
    mouse.x = cmd.x;
    mouse.y = cmd.y;
    host->SendMouseMoveEvent(mouse, false);
    if (cmd.action == 'L') host->SendMouseWheelEvent(mouse, 0, cmd.detail == 1 ? 120 : -120);
    if (cmd.action != 'C') return;
    host->SetFocus(true);
    mouse.modifiers = EVENTFLAG_LEFT_MOUSE_BUTTON;
    host->SendMouseClickEvent(mouse, MBT_LEFT, false, 1);
    mouse.modifiers = 0;
    host->SendMouseClickEvent(mouse, MBT_LEFT, true, 1);
  }

  static void Key(CefRefPtr<CefBrowserHost> host, const Command& cmd) {
    if (cmd.action == 'T') {
      const char16_t text[] = {static_cast<char16_t>(cmd.detail), 0};
      host->ImeCommitText(CefString(text), CefRange(UINT32_MAX, UINT32_MAX), 0);
      return;
    }
    CefKeyEvent key;
    key.windows_key_code = cmd.detail;
    key.type = KEYEVENT_RAWKEYDOWN;
    host->SendKeyEvent(key);
    if (cmd.detail == 13 || cmd.detail == 8) {
      key.type = KEYEVENT_CHAR;
      key.character = key.unmodified_character = static_cast<char16_t>(cmd.detail);
      host->SendKeyEvent(key);
    }
    key.type = KEYEVENT_KEYUP;
    host->SendKeyEvent(key);
  }

  const Documents documents_;
  const Notify notify_;
  const Publish publish_;
  Done done_;
  std::vector<Tab> tabs_;
  uint32_t epoch_ = 1, sent_epoch_ = 0;
  uint16_t sequence_ = 0, pending_ = 0;
  uint8_t active_ = 0, highest_ = 0, sent_tab_ = 0;
  int page_ = 0;
  bool hidden_ = false, failed_ = false, dirty_ = false;

  IMPLEMENT_REFCOUNTING(Workbench);
};

}  // namespace qa
