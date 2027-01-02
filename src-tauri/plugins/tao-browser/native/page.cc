#include "page.h"
#include "blank_popup.h"
#include "page_input.h"
#include "page_popup.h"
#include "devtools.h"
#include "page_source.h"
#include "include/cef_parser.h"
#include "include/cef_task.h"

#include <atomic>
#include <utility>

namespace tao_browser {
namespace {
#ifndef _WIN32
// The first POSIX renderer proves its sandbox in about:blank before the
// supervisor releases the real URL. Chromium can keep that internal entry
// in history. Inspect the actual list instead of counting loads, since
// redirects, reload, pushState and history eviction all change it differently.
class PreviousEntry final : public CefNavigationEntryVisitor {
 public:
  bool Visit(CefRefPtr<CefNavigationEntry> entry, bool current, int index, int) override {
    if (current) {
      available = index > 0 && previous_;
      return false;
    }
    previous_ = entry && entry->IsValid() && entry->GetURL() != "about:blank";
    return true;
  }
  bool available = false;

 private:
  bool previous_ = false;
  IMPLEMENT_REFCOUNTING(PreviousEntry);
};
#endif

class Client final : public Page,
                     public CefLifeSpanHandler,
                     public CefRenderHandler,
                     public CefLoadHandler,
                     public CefRequestHandler,
                     public CefResourceRequestHandler,
                     public CefPermissionHandler,
                     public CefDisplayHandler,
                     public CefFindHandler,
                     public CefDialogHandler,
                     public CefJSDialogHandler,
                     public CefContextMenuHandler,
                     public CefDownloadHandler {
 public:
  explicit Client(std::shared_ptr<const Services> services) : services_(std::move(services)), downloads_(services_->downloads) {}

  bool Create(CefRefPtr<CefRequestContext> context) {
    if (!CefCurrentlyOn(TID_UI) || !context || context->IsGlobal() || !Current()) return false;
    CefWindowInfo window;
    window.SetAsWindowless({});
    window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    CefBrowserSettings settings;
    settings.windowless_frame_rate = 30;
#ifdef _WIN32
    // The workbench presents an opaque page, including its first empty view.
    settings.background_color = CefColorSetARGB(255, 255, 255, 255);
#endif
    settings.javascript_access_clipboard = STATE_DISABLED;
    settings.javascript_dom_paste = STATE_DISABLED;
    if (services_->tool_flags & kSource) {
      source_ = std::make_shared<PageSource>(!(services_->tool_flags & kPrivate), services_->tool_reply,
          [this](int w, int h, const void* pixels) { Deliver(w, h, pixels); });
    }
    if (services_->ordinary_web && services_->tool_flags && services_->dialog && services_->stay)
      dialogs_ = std::make_shared<PageDialogs>(services_->dialog, services_->stay);
    if ((services_->tool_flags & kDevices) && services_->media_event)
      media_ = std::make_shared<MediaAccess>(services_->media_event);
    tools_ = std::make_shared<DevTools>(services_->tool_reply, services_->tool_flags & kPrivate,
                                        services_->request_context, services_->current);
#ifdef TAO_VIEWS_DOCK_PROTOTYPE
    if ((services_->tool_flags & kDevTools) && !(services_->tool_flags & kPrivate) &&
        !services_->first_renderer && ViewsDock::Armed(context)) {
      dock_ = ViewsDock::Create(this, context, settings);
      if (!dock_) return false;
    }
#endif
    warming_ = bool(services_->first_renderer);
    auto browser = dock_ ? dock_->Target() :
        CefBrowserHost::CreateBrowserSync(window, this, warming_ ? "about:blank" : "", settings, nullptr, context);
    if (!browser) return false;
    browser_ = browser;
    auto bound = browser_->GetHost()->GetRequestContext();
    if (!bound || !bound->IsSame(context) || !Current()) {
      Close(true);
      return false;
    }
    Hide();
    if (services_->tool_flags) services_->tool_capabilities(services_->tool_flags, 0);
    return true;
  }

  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefRenderHandler> GetRenderHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }

  // CEF 8127 passes false for Chromium 158's scroll_to_match parameter.
  // Use only the native final selection rectangle. Pixel deltas avoid
  // platform-dependent wheel line settings and keep focus in the search box.
  CefRefPtr<CefFindHandler> GetFindHandler() override { return this; }
  void OnFindResult(CefRefPtr<CefBrowser> browser, int id, int count,
                    const CefRect& match, int ordinal, bool final) override {
    if (!final || id <= last_match_ || count < 1 || ordinal < 1 || match.height <= 0 || find_.empty() ||
        !Interactive() || navigating_ || displaying_ || !browser_->IsSame(browser)) return;
    last_match_ = id;
    if (match.y >= 0 && int64_t{match.y} + match.height <= height_) return;
    CefMouseEvent event;
    event.x = width_ / 2;
    event.y = height_ / 2;
    auto args = CefDictionaryValue::Create();
    args->SetString("type", "mouseWheel");
    args->SetInt("x", event.x);
    args->SetInt("y", event.y);
    args->SetInt("deltaX", 0);
    args->SetDouble("deltaY", double(match.y) + match.height / 2 - event.y);
    browser->GetHost()->ExecuteDevToolsMethod(0, "Input.dispatchMouseEvent", args);
  }

  bool OnCursorChange(CefRefPtr<CefBrowser> browser, CefCursorHandle,
                      cef_cursor_type_t type, const CefCursorInfo&) override {
    if (!Interactive() || !browser || !browser_->IsSame(browser) || !document_ ||
        warming_ || navigating_ || displaying_ || !services_->cursor) return false;
    services_->cursor(document_, PageCursor(type));
    return true;
  }

  CefRefPtr<CefPermissionHandler> GetPermissionHandler() override { return this; }
  CefRefPtr<CefDialogHandler> GetDialogHandler() override { return this; }
  CefRefPtr<CefJSDialogHandler> GetJSDialogHandler() override { return this; }
  CefRefPtr<CefContextMenuHandler> GetContextMenuHandler() override { return this; }
  CefRefPtr<CefDownloadHandler> GetDownloadHandler() override { return this; }

#if defined(_WIN32)
  uintptr_t ToolWindow() const override { return tools_ ? tools_->ForegroundTarget() : 0; }
#endif
  void PageTool(const ToolRequest& request) override {
    auto fail = [&](ToolState state) {
      services_->tool_reply(state, request.request, request.document);
    };
    if (!Interactive() || displaying_ || !document_ || request.document != document_ || navigating_)
      return fail(ToolState::Stale);
    if (request.action == Tool::Inspect &&
        (request.point.IsEmpty() || request.point.x < 0 || request.point.y < 0 ||
         request.point.x >= width_ || request.point.y >= height_ ||
         static_cast<uint64_t>(request.frame) != frame_ || pending_ || dirty_))
      return fail(ToolState::InvalidPoint);
    if (request.action == Tool::Source && source_) {
      return source_->Run(browser_->GetMainFrame(),
          {SourceAction::Original, document_, request.request});
    }
    if (request.action == Tool::Source || !(services_->tool_flags & kDevTools))
      return fail(ToolState::Unavailable);
    tools_->Run(browser_, request, dock_);
  }
  void SourceControl(const SourceCommand& command) override {
    if (source_ && command.action == SourceAction::Close) return source_->Run(nullptr, command);
    if (source_ && Interactive() && !navigating_ && displaying_ == command.document &&
        command.document == document_) return source_->Run(browser_->GetMainFrame(), command);
    if (command.request) services_->tool_reply(ToolState::Stale, command.request, command.document);
  }
  void OnBeforeDevToolsPopup(CefRefPtr<CefBrowser>, CefWindowInfo&, CefRefPtr<CefClient>& client,
      CefBrowserSettings& settings, CefRefPtr<CefDictionaryValue>&, bool* use_default) override {
    tools_->Prepare(client, settings, use_default);
  }
  bool Navigate(const std::string& url) override {
    if (!Interactive() || displaying_ || !Allowed(url, "GET", true, true)) return false;
    if (services_->checkpoint) {
      if (resume_sequence_ == UINT32_MAX) return false;
      ++resume_sequence_;
      resume_target_ = url;
      resume_pending_ = false;
    }
    if (warming_) {
      after_warmup_ = url;
      return true;
    }
    browser_->GetMainFrame()->LoadURL(url);
    return true;
  }
  bool Execute(Command command, const CefString& text) override {
    if (!Interactive()) return false;
    if (displaying_ && command != Command::FindNext && command != Command::FindPrevious &&
        command != Command::EndFind) return false;
    auto host = Target();
    if (!host) return displaying_ != 0;
    switch (command) {
      case Command::Back:
      case Command::Forward: {
        // The toolbar reflects the last asynchronous loading-state event.
        // A second click can reach us after the history entry disappeared.
        // Refresh that state without turning a legal input into a bad packet.
        const bool back = BackAvailable(browser_, browser_->CanGoBack());
        const bool forward = browser_->CanGoForward();
        if (command == Command::Back && back) browser_->GoBack();
        else if (command == Command::Forward && forward) browser_->GoForward();
        else services_->navigation(navigation_, "", browser_->IsLoading(), back, forward);
        break;
      }
      case Command::Stop: browser_->StopLoad(); break;
      case Command::Reload: browser_->Reload(); break;
      case Command::FindNext:
      case Command::FindPrevious:
        if (text.empty() || text.size() > 1024) return false;
        host->Find(text, command == Command::FindNext, false, true);
        find_ = text;
        break;
      case Command::ZoomIn:
      case Command::ZoomOut:
      case Command::ZoomReset: {
        const auto step = command == Command::ZoomIn ? CEF_ZOOM_COMMAND_IN :
                          command == Command::ZoomOut ? CEF_ZOOM_COMMAND_OUT : CEF_ZOOM_COMMAND_RESET;
        if (host->CanZoom(step)) host->Zoom(step);
        break;
      }
      case Command::EndFind:
        host->StopFinding(true);
        find_.clear();
        break;
      default: return false;
    }
    return true;
  }
  bool Show(int width, int height, bool focused, int source) override {
    if (!browser_ || !Current() || width < 1 || width > 4096 || height < 1 || height > 4096)
      return false;
    if (width != width_ || height != height_ || displaying_ != source) popup_.Show(false);
    width_ = width;
    height_ = height;
    visible_ = true;
    focused_ = focused;
    if (displaying_ != source) {
      find_.clear();
      dirty_ = false;
    }
    if (source && media_) media_->Cancel();
    if (source && dialogs_) dialogs_->Cancel();
    if (source && blank_) blank_->Retire();
    displaying_ = source;
    auto host = browser_->GetHost();
    if (source_) source_->Viewport(source, width, height, focused);
    if (dock_) dock_->Visible(!displaying_);
    if (displaying_) {
      host->SetFocus(false);
      if (!dock_) host->WasHidden(true);
      return source_ != nullptr;
    }
    if (dock_) {
      host->SetFocus(focused);
      return true;
    }
    host->WasHidden(false);
    host->WasResized();
    host->SetFocus(focused);
    host->Invalidate(PET_VIEW);
    return true;
  }
  void Hide() override {
    if (blank_) blank_->Retire();
    menu_.Reset();
    popup_.Show(false);
    if (media_) media_->Cancel();
    if (dialogs_) dialogs_->Cancel();
    visible_ = focused_ = false;
    tools_->Background();
    if (source_) source_->Viewport(0, width_, height_, false);
    if (!browser_) return;
    auto host = browser_->GetHost();
    if (dock_) dock_->Visible(false);
    else host->ImeCancelComposition();
    host->SetFocus(false);
    if (!dock_) host->WasHidden(true);
  }
  void Key(const CefKeyEvent& event) override {
    if (!Interactive() || !focused_ || (dock_ && !displaying_)) return;
    if (displaying_) {
      // Only viewport navigation reaches the inert reader. Clipboard
      // actions require explicit, separate workbench gestures.
      if (event.modifiers || event.windows_key_code < 33 || event.windows_key_code > 40) return;
    }
    if (auto host = Target()) {
      if (!displaying_ && PageEditShortcut(browser_, event)) return;
      host->SendKeyEvent(event);
      if (!displaying_ && event.type == KEYEVENT_RAWKEYDOWN && event.windows_key_code == 13 &&
          !(event.modifiers & (EVENTFLAG_CONTROL_DOWN | EVENTFLAG_COMMAND_DOWN | EVENTFLAG_ALT_DOWN))) {
        CefKeyEvent enter = event;
        enter.type = KEYEVENT_CHAR;
        enter.character = enter.unmodified_character = 13;
        host->SendKeyEvent(enter);
      }
    }
  }
  void Pointer(const CefMouseEvent& event, cef_mouse_button_type_t button,
               bool up, int clicks) override {
    if (!Interactive() || (dock_ && !displaying_) || !Inside(event) || clicks < 0 || clicks > 3) return;
    auto host = Target();
    if (!host || (displaying_ && button != MBT_LEFT)) return;
    if (!clicks) {
      host->SendMouseMoveEvent(event, false);
    } else if (button == MBT_LEFT || button == MBT_MIDDLE || button == MBT_RIGHT) {
      host->SetFocus(true);
      focused_ = true;
      host->SendMouseClickEvent(event, button, up, clicks);
    }
  }
  void Wheel(const CefMouseEvent& event, int dx, int dy) override {
    if (Interactive() && (!dock_ || displaying_) && Inside(event)) {
      if (auto host = Target()) host->SendMouseWheelEvent(event, dx, dy);
    }
  }
  void Compose(const CefString& text, int from, int to, bool commit) override {
    if (dock_ || displaying_ || !Interactive() || !focused_ || text.size() > 8192 || from < 0 || to < from ||
        static_cast<size_t>(to) > text.size()) return;
    auto host = browser_->GetHost();
    if (commit) host->ImeCommitText(text, CefRange::InvalidRange(), 0);
    else if (text.empty()) host->ImeCancelComposition();
    else host->ImeSetComposition(text, {}, CefRange::InvalidRange(), CefRange(from, to));
  }
  bool Download(std::span<const uint8_t> body) override {
    return Current() && browser_ && downloads_.Control(body, browser_->GetMainFrame());
  }
  void Close(bool revoked) override {
    if (!browser_) return;
    if (revoked) {
      revoked_.store(true);
      downloads_.Revoke();
      Hide();
      browser_->StopLoad();
    }
    browser_->GetHost()->CloseBrowser(revoked);
  }

  void GetViewRect(CefRefPtr<CefBrowser>, CefRect& rect) override {
    rect = CefRect(0, 0, width_, height_);
  }
  void OnPopupShow(CefRefPtr<CefBrowser> browser, bool show) override {
    if (!browser_ || !browser_->IsSame(browser)) return;
    popup_.Show(show && Interactive() && !displaying_);
    if (!show && Interactive() && !displaying_) browser_->GetHost()->Invalidate(PET_VIEW);
  }
  void OnPopupSize(CefRefPtr<CefBrowser> browser, const CefRect& rect) override {
    if (browser_ && browser_->IsSame(browser) && !displaying_) popup_.Resize(rect);
  }
  void OnPaint(CefRefPtr<CefBrowser> browser, PaintElementType type, const RectList&,
               const void* pixels, int width, int height) override {
    if (!Interactive() || displaying_ || !browser_->IsSame(browser)) return;
    if (type == PET_POPUP && popup_.Paint(pixels, width, height))
      browser_->GetHost()->Invalidate(PET_VIEW);
    if (type == PET_VIEW) Deliver(width, height, pixels);
  }
  void Deliver(int width, int height, const void* pixels) {
    if (!Interactive() || !pixels || width != width_ || height != height_) return;
    if (pending_) {
      dirty_ = true;
      return;
    }
    if (++frame_ == 0) ++frame_;
    pending_ = frame_;
    dirty_ = false;
    services_->paint(frame_, width, height, displaying_ ? pixels : popup_.Compose(pixels, width, height));
  }
  void Acknowledge(uint64_t frame) override {
    if (!frame || frame != pending_) return;
    pending_ = 0;
    if (dirty_ && Interactive()) {
      if (auto host = Target()) host->Invalidate(PET_VIEW);
    }
  }
  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                      CefRefPtr<CefRequest> request, bool, bool redirect) override {
    if (warming_) return !frame || !frame->IsMain() || !request || request->GetURL() != "about:blank";
    if (!frame || !request || !Allowed(request->GetURL(), request->GetMethod(), true, frame->IsMain()))
      return true;
    if (media_) media_->Cancel(frame);
    if (frame->IsMain()) {
      if (services_->checkpoint) {
        resume_pending_ = !resume_pending_ && !redirect && request->GetMethod() == "GET" &&
            !request->GetPostData() && resume_target_ == request->GetURL().ToString();
        if (!resume_pending_) resume_target_.clear();
      }
      if (source_) source_->Capture().Begin(request->GetURL());
      ++navigation_;
      find_.clear();
      navigating_ = true;
      if (blank_) blank_->Retire();
      if (dialogs_) dialogs_->Bind(request->GetURL(), 0);
      if (services_->tool_flags) services_->tool_capabilities(services_->tool_flags, 0);
    }
    return false;
  }
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request,
      bool navigation, bool download, const CefString&, bool& disable) override {
    // Frameless worker requests are checked by this identity's Context
    // handler, including the web initiator and the live page count.
    if (services_->ordinary_web && !frame && !navigation && !download && request && Current())
      return nullptr;
    if (!frame || !request || (download && !services_->downloads) ||
        !Allowed(request->GetURL(), request->GetMethod(),
                 navigation || request->GetResourceType() == RT_MAIN_FRAME ||
                     request->GetResourceType() == RT_SUB_FRAME,
                 frame->IsMain())) {
      disable = true;
      return nullptr;
    }
    return this;
  }
  ReturnValue OnBeforeResourceLoad(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
      CefRefPtr<CefRequest> request, CefRefPtr<CefCallback> callback) override {
    if (!frame || !request || !Allowed(request->GetURL(), request->GetMethod(),
        request->GetResourceType() == RT_MAIN_FRAME || request->GetResourceType() == RT_SUB_FRAME,
        frame->IsMain())) return RV_CANCEL;
    if (source_ && frame->IsMain() && request->GetResourceType() == RT_MAIN_FRAME)
      source_->Capture().Bind(request);
    if (services_->request_context)
      return services_->request_context->Authorize(request, callback,
          [self = CefRefPtr<Client>(this)] { return self->Current(); });
    return RV_CONTINUE;
  }
  bool OnResourceResponse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest> request,
                          CefRefPtr<CefResponse> response) override {
    if (source_ && Current()) source_->Capture().Headers(request, response);
    if (services_->downloads && Current()) downloads_.Headers(request, response);
    return false;
  }
  CefRefPtr<CefResponseFilter> GetResourceResponseFilter(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      CefRefPtr<CefRequest> request, CefRefPtr<CefResponse>) override {
    return source_ && Current() ? source_->Capture().Filter(request) : nullptr;
  }
  void OnResourceLoadComplete(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest> request,
      CefRefPtr<CefResponse>, URLRequestStatus status, int64_t length) override {
    if (source_) source_->Capture().Complete(request, status == UR_SUCCESS, length);
  }
  void OnProtocolExecution(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
                           CefRefPtr<CefRequest>, bool& allow) override { allow = false; }
  bool OnOpenURLFromTab(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame,
                        const CefString& url, CefRequestHandler::WindowOpenDisposition disposition,
                        bool user_gesture) override {
    // CEF can surface an ordinary cross-origin top-level navigation here.
    // Keep it in this tab and let OnBeforeBrowse validate the actual method.
    if (disposition == CEF_WOD_CURRENT_TAB) {
      return !browser || !browser->IsSame(browser_) || !frame || !frame->IsValid() ||
             !Allowed(url, "GET", true, true);
    }
    return OpenLink(browser, frame, url, disposition, user_gesture);
  }
  bool OnBeforePopup(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame, int popup_id,
                     const CefString& url, const CefString&,
                     CefLifeSpanHandler::WindowOpenDisposition disposition, bool user_gesture,
                     const CefPopupFeatures&, CefWindowInfo& window, CefRefPtr<CefClient>& client,
                     CefBrowserSettings&, CefRefPtr<CefDictionaryValue>&, bool*) override {
    if (!url.empty() && url != "about:blank")
      return OpenLink(browser, frame, url, disposition, user_gesture);
    if (!user_gesture || !services_->ordinary_web || dock_ || !Interactive() || navigating_ ||
        displaying_ || !document_ || !browser || !browser->IsSame(browser_) || !frame ||
        !frame->IsValid() || !frame->IsMain() || (blank_ && !blank_->Closed())) return true;
    blank_ = BlankPopup::Reserve(popup_id, browser_, window,
        [self = CefRefPtr<Client>(this), frame, disposition, doc = document_](const CefString& target) {
          if (self->document_ == doc) self->OpenLink(self->browser_, frame, target, disposition, true);
        });
    if (!blank_) return true;
    client = blank_;
    return false;
  }
  void OnBeforePopupAborted(CefRefPtr<CefBrowser>, int popup_id) override {
    if (blank_) blank_->Aborted(popup_id);
  }

  bool BackAvailable(CefRefPtr<CefBrowser> browser, bool back) const {
#ifndef _WIN32
    if (back && services_->first_renderer) {
      CefRefPtr<PreviousEntry> previous = new PreviousEntry();
      browser->GetHost()->GetNavigationEntries(previous, false);
      return previous->available;
    }
#endif
    return back;
  }

  void OnAddressChange(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame,
                       const CefString& url) override {
    if (!browser_ || !browser || !browser_->IsSame(browser) || !frame || !frame->IsMain() ||
        !services_->ordinary_web || !services_->address || warming_ || navigating_ || !document_ ||
        !Allowed(url, "GET", true, true)) return;
    services_->address(document_, url.ToString());
  }
  void OnLoadingStateChange(CefRefPtr<CefBrowser> browser, bool loading, bool back, bool forward) override {
    if (Current()) services_->navigation(navigation_, "", loading, BackAvailable(browser, back), forward);
  }
  void OnLoadStart(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame,
                   TransitionType) override {
    menu_.Reset();
    popup_.Show(false);
    if (media_) media_->Navigated(frame);
    if (frame->IsMain() && Current() && !warming_) {
      if (services_->checkpoint) services_->checkpoint(0);
      auto url = frame->GetURL().ToString();
      services_->navigation(navigation_, url, true, BackAvailable(browser, browser->CanGoBack()),
                            browser->CanGoForward());
      if (services_->tool_flags && Allowed(url, "GET", true, true)) {
        if (document_ == INT_MAX) return Close(true);
        ++document_;
        navigating_ = false;
        if (source_) source_->Committed(document_, url);
        tools_->Committed(document_, url);
        services_->tool_capabilities(services_->tool_flags, document_);
        if (dialogs_) dialogs_->Bind(url, document_);
        OnAddressChange(browser, frame, url);
      }
    }
  }
  void OnLoadEnd(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, int status) override {
    if (warming_ && frame->IsMain()) {
      if (!Current() || frame->GetURL() != "about:blank" || !services_->first_renderer())
        return Close(true);
      warming_ = false;
      if (!after_warmup_.empty()) frame->LoadURL(std::exchange(after_warmup_, {}));
      return;
    }
    if (frame->IsMain() && Current() && services_->checkpoint) {
      auto url = frame->GetURL().ToString();
      const bool eligible = !navigating_ && status >= 200 && status < 300 && source_ &&
          source_->Capture().Replayable(document_, url);
      if (eligible && resume_pending_ && url == resume_target_)
        services_->checkpoint(resume_sequence_);
      resume_pending_ = false;
      resume_target_.clear();
    }
    if (frame->IsMain() && status >= 200 && status < 400 && Current() && services_->loaded &&
        Allowed(frame->GetURL(), "GET", true, true)) services_->loaded();
  }
  void OnLoadError(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, ErrorCode code,
                   const CefString&, const CefString&) override {
    if (frame->IsMain() && Current() && code == ERR_ABORTED && navigating_ && services_->tool_flags) {
      navigating_ = false;
      if (source_) source_->Capture().Abort();
      if (dialogs_) dialogs_->Bind(frame->GetURL(), document_);
      services_->tool_capabilities(services_->tool_flags, document_);
    }
    if (frame->IsMain() && code != ERR_ABORTED && Current()) {
      if (source_) source_->LoadFailed();
      if (dialogs_) dialogs_->Bind({}, 0);
      if (services_->load_error) services_->load_error(static_cast<int>(code));
      services_->failure("navigation");
    }
  }
  bool GetAuthCredentials(CefRefPtr<CefBrowser> browser, const CefString& url, bool proxy, const CefString& host,
      int port, const CefString& realm, const CefString& scheme, CefRefPtr<CefAuthCallback> cb) override {
    if (!Current()) return false;
    if (proxy) return services_->proxy_auth && services_->proxy_auth(
        host.ToString(), port, realm.ToString(), scheme.ToString(), cb);
    // Never share login data with the independent proxy callback. CEF
    // delivers this request on IO, so re-check the surface on UI.
    return dialogs_ && browser && dialogs_->Authenticate(url, host, port, realm, scheme, cb,
        [self = CefRefPtr<Client>(this), browser] {
          return self->Interactive() && !self->displaying_ && !self->warming_ &&
                 self->browser_->IsSame(browser);
        });
  }
  bool OnCertificateError(CefRefPtr<CefBrowser>, cef_errorcode_t, const CefString&,
                          CefRefPtr<CefSSLInfo>, CefRefPtr<CefCallback>) override { return false; }
  bool OnSelectClientCertificate(CefRefPtr<CefBrowser>, bool, const CefString&, int,
      const X509CertificateList&, CefRefPtr<CefSelectClientCertificateCallback> cb) override {
    cb->Select(nullptr);
    return true;
  }
  bool OnRequestMediaAccessPermission(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame,
      const CefString& origin, uint32_t mask, CefRefPtr<CefMediaAccessCallback> cb) override {
    if (media_ && Interactive() && !navigating_ && !displaying_ && browser_->IsSame(browser))
      media_->Request(browser, frame, document_, origin, mask, cb);
    else cb->Cancel();
    return true;
  }
  void MediaDecision(int request, int document, MediaChoice choice) override {
    if (media_) media_->Decide(request, document, choice,
        Interactive() && !displaying_ && !navigating_ && document == document_);
  }
  void OnMediaAccessChange(CefRefPtr<CefBrowser> browser, bool video, bool audio) override {
    if (!browser_ || !browser_->IsSame(browser)) return;
    if (media_ && Current() && media_->Owns(video, audio)) media_->Changed(video, audio);
    else if (video || audio) Close(true);
  }
  bool OnShowPermissionPrompt(CefRefPtr<CefBrowser>, uint64_t, const CefString&, uint32_t,
                              CefRefPtr<CefPermissionPromptCallback> cb) override {
    cb->Continue(CEF_PERMISSION_RESULT_DENY);
    return true;
  }
  bool OnFileDialog(CefRefPtr<CefBrowser> browser, FileDialogMode mode, const CefString&, const CefString&,
      const std::vector<CefString>&, const std::vector<CefString>&, const std::vector<CefString>&,
      CefRefPtr<CefFileDialogCallback> cb) override {
    // Delegate to Chromium's FileSelectHelper and native OS picker. Only
    // Chromium receives the selected paths and grants access to the
    // requesting frame. Save/download dialogs have a separate owner.
    if (services_->ordinary_web && Interactive() && !navigating_ && !displaying_ && document_ &&
        browser && browser_->IsSame(browser) &&
        (mode == FILE_DIALOG_OPEN || mode == FILE_DIALOG_OPEN_MULTIPLE ||
         mode == FILE_DIALOG_OPEN_FOLDER)) return false;
    cb->Cancel();
    return true;
  }
  void OnBeforeContextMenu(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame,
      CefRefPtr<CefContextMenuParams> params, CefRefPtr<CefMenuModel> model) override {
    model->Clear();
    if (!Interactive() || !document_ || displaying_ || navigating_ || !frame || !frame->IsValid() ||
        !services_->menu || !browser || !browser_->IsSame(browser) || !params) return;
    auto link = params->GetLinkUrl();
    if (link.empty() || !Allowed(link, "GET", true, true)) link.clear();
    menu_.Present(frame, params, document_, link.ToString(), services_->menu);
  }
  void MenuAction(int token, int document, const std::string& action) override {
    if (!Interactive() || displaying_ || navigating_ || document != document_) return;
    menu_.Run(browser_, token, document, action, services_->new_tab);
  }
  bool OnJSDialog(CefRefPtr<CefBrowser> browser, const CefString& url, JSDialogType type,
                  const CefString& message, const CefString& initial,
                  CefRefPtr<CefJSDialogCallback> cb, bool& suppress) override {
    suppress = !(dialogs_ && Interactive() && !navigating_ && !displaying_ && browser &&
        browser_->IsSame(browser) && dialogs_->Script(url, type, message, initial, cb));
    return !suppress;
  }
  void OnResetDialogState(CefRefPtr<CefBrowser>) override {
    if (dialogs_) dialogs_->Cancel(true);
  }
  void DialogDecision(const DialogAnswer& answer) override {
    if (dialogs_) dialogs_->Reply(answer, Interactive() && !displaying_);
  }
  bool OnBeforeUnloadDialog(CefRefPtr<CefBrowser> browser, const CefString&, bool reload,
                            CefRefPtr<CefJSDialogCallback> cb) override {
    if (dialogs_ && Interactive() && !displaying_ && browser && browser_->IsSame(browser) &&
        dialogs_->Leave(browser->GetMainFrame()->GetURL(), document_, reload, cb)) return true;
    cb->Continue(!Current() || (services_->allow_unload && services_->allow_unload(reload)), {});
    return true;
  }
  bool CanDownload(CefRefPtr<CefBrowser>, const CefString& url, const CefString& method) override {
    return Interactive() && Allowed(url, method, false, true) &&
           downloads_.CanStart(navigation_, url.ToString(), method.ToString());
  }
  bool OnBeforeDownload(CefRefPtr<CefBrowser>, CefRefPtr<CefDownloadItem> item, const CefString&,
                        CefRefPtr<CefBeforeDownloadCallback> cb) override {
    // Destroying the uncalled callback after returning true cancels on
    // both CEF runtime styles. Never yield to Chrome's default file picker.
    if (Interactive()) downloads_.Before(navigation_, item, cb);
    return true;
  }
  void OnDownloadUpdated(CefRefPtr<CefBrowser>, CefRefPtr<CefDownloadItem> item,
                         CefRefPtr<CefDownloadItemCallback> cb) override {
    if (!Current()) { if (cb) cb->Cancel(); return; }
    downloads_.Update(navigation_, item, cb);
  }
  void OnRenderProcessTerminated(CefRefPtr<CefBrowser> browser, TerminationStatus status, int,
                                 const CefString&) override {
    if (!Current()) return Close(true);
    // A lost renderer is local to each affected browser. The supervisor
    // still verifies every process and must reject failed launches, code
    // integrity failures, invalid identities and unclassified terminations.
    const bool local = status == TS_PROCESS_CRASHED || status == TS_PROCESS_OOM ||
#if CEF_API_ADDED(15800)
                       status == TS_EVICTED_FOR_MEMORY ||
#endif
                       status == TS_PROCESS_WAS_KILLED;
    if (local && browser && browser_ && browser_->IsSame(browser) &&
        !warming_ && services_->renderer_lost) services_->renderer_lost();
    else services_->failure("renderer-terminated");
    Close(true);
  }
  void OnBeforeClose(CefRefPtr<CefBrowser>) override {
    if (media_) media_->Retire();
    if (dialogs_) dialogs_->Cancel();
    revoked_.store(true);
    browser_ = nullptr;
    downloads_.Revoke();
    auto dock = std::move(dock_);
    auto finish = [closed = services_->closed, dock, tools = tools_] {
      tools->Retire([closed, dock] {
        if (dock) dock->CloseWindow();
        closed();
      });
    };
    auto retire = [source = source_, finish = std::move(finish)]() mutable {
      if (source) source->Retire(std::move(finish));
      else finish();
    };
    if (blank_) blank_->Retire(std::move(retire));
    else retire();
  }

 private:
  CefRefPtr<CefBrowserHost> Target() {
    if (displaying_) return source_ ? source_->Host() : nullptr;
    return browser_->GetHost();
  }
  bool Inside(const CefMouseEvent& event) const {
    return event.x >= 0 && event.y >= 0 && event.x < width_ && event.y < height_;
  }
  bool OpenLink(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame, const CefString& url,
                cef_window_open_disposition_t disposition, bool gesture) {
    // Always cancel the unmanaged native window. Forward only Chrome's
    // trusted user gesture on this visible document. The receiving tab is
    // independently admitted and has no JS window.opener or native bridge.
    const bool background = disposition == CEF_WOD_NEW_BACKGROUND_TAB;
    const bool tab = background || disposition == CEF_WOD_NEW_FOREGROUND_TAB ||
                     disposition == CEF_WOD_NEW_POPUP || disposition == CEF_WOD_NEW_WINDOW;
    if (!gesture || !tab || !Interactive() || navigating_ || displaying_ || !document_ ||
        !browser || !browser->IsSame(browser_) || !frame || !frame->IsValid() ||
        !services_->new_tab || !Allowed(url, "GET", true, true)) return true;
    const auto address = url.ToString();
    if (address.size() <= 8192) services_->new_tab(document_, background, address);
    return true;
  }
  bool Current() const { return !revoked_.load() && services_->current(); }
  bool Interactive() const { return browser_ && visible_ && Current(); }
  bool Allowed(const CefString& url, const CefString& method, bool navigation, bool main) const {
    if (!Current()) return false;
    if (services_->ordinary_web)
      return url.size() <= 2u * 1024 * 1024 &&
          services_->request(url.ToString(), method.ToString(), navigation, main);
    CefURLParts parts;
    if (url.size() > 8192 || !CefParseURL(url, parts) ||
        !CefString(&parts.username).empty() || !CefString(&parts.password).empty()) return false;
    auto scheme = CefString(&parts.scheme).ToString();
    return (scheme == "http" || scheme == "https" ||
            (services_->chrome_transport && !navigation && (scheme == "ws" || scheme == "wss"))) &&
        services_->request(url.ToString(), method.ToString(), navigation, main);
  }
  const std::shared_ptr<const Services> services_;
  Downloads downloads_;
  std::shared_ptr<DevTools> tools_;
  std::shared_ptr<MediaAccess> media_;
  std::shared_ptr<PageDialogs> dialogs_;
  CefRefPtr<BlankPopup> blank_;
  std::shared_ptr<PageSource> source_;
  int displaying_ = 0;
  CefRefPtr<ViewsDock> dock_;
  int document_ = 0;
  bool navigating_ = false;
  bool warming_ = false;
  std::string after_warmup_;
  uint32_t resume_sequence_ = 0;
  std::string resume_target_;
  bool resume_pending_ = false;
  PageMenu menu_;
  PagePopup popup_;
  std::atomic<bool> revoked_{false};
  CefRefPtr<CefBrowser> browser_;
  CefString find_;
  int last_match_ = -1;
  int width_ = 800, height_ = 500;
  uint64_t navigation_ = 0, frame_ = 0, pending_ = 0;
  bool visible_ = false, focused_ = false, dirty_ = false;
  IMPLEMENT_REFCOUNTING(Client);
};
}  // namespace

CefRefPtr<Page> Page::Open(std::shared_ptr<Context> context,
                           std::shared_ptr<const Services> services) {
  if (!services || !services->current || !services->request || !services->navigation ||
      !services->paint || !services->failure || !services->closed) return nullptr;
  CefRefPtr<Client> client = new Client(std::move(services));
  if (!context || !client->Create(context->Verified())) return nullptr;
  return client;
}
}  // namespace tao_browser
