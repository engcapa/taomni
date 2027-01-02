#include "diagnostic_window.h"
#include "web_policy.h"
#include "include/cef_client.h"
#include "include/cef_task.h"
#include "include/views/cef_box_layout.h"
#include "include/views/cef_browser_view.h"
#include "include/views/cef_browser_view_delegate.h"
#include "include/views/cef_button_delegate.h"
#include "include/views/cef_label_button.h"
#include "include/views/cef_textfield.h"
#include "include/views/cef_textfield_delegate.h"

#include <atomic>
#include <utility>

namespace tao_browser {
namespace {
constexpr char kTitle[] = "沙箱已关闭 · 临时诊断窗口";
constexpr char kStop[] = "结束诊断";
constexpr char kTrusted[] = "手动输入可信网址";
constexpr char kError[] = "仅接受允许访问的 HTTP 或 HTTPS 网址";
constexpr auto kWarning = CefColorSetARGB(255, 147, 26, 30);
constexpr auto kWhite = CefColorSetARGB(255, 255, 255, 255);

// Views chrome is owned by the native client and is outside every frame's
// paint bounds. This window has no tab transfer, command pipe or opener.
class Window final : public DiagnosticWindow, public CefBrowserViewDelegate,
                     public CefButtonDelegate, public CefTextfieldDelegate,
                     public CefClient, public CefRequestHandler,
                     public CefResourceRequestHandler, public CefLifeSpanHandler,
                     public CefDownloadHandler, public CefDialogHandler,
                     public CefPermissionHandler, public CefJSDialogHandler,
                     public CefContextMenuHandler, public CefDisplayHandler, public CefTask {
 public:
  Window(std::shared_ptr<Context> context, std::function<bool()> visible)
      : context_(std::move(context)), visible_(std::move(visible)) {}

  bool Init() {
    auto context = context_->Verified();
    if (!context || !visible_) return false;
    CefBrowserSettings settings;
    settings.javascript_access_clipboard = STATE_DISABLED;
    settings.javascript_dom_paste = STATE_DISABLED;
    view_ = CefBrowserView::CreateBrowserView(this, "about:blank", settings, nullptr, context, this);
    if (!view_ || !CefWindow::CreateTopLevelWindow(this) || !window_ || !view_->GetBrowser()) {
      Close();
      return false;
    }
    Execute();
    return true;
  }
  void Execute() override {
    if (!window_ || closing_ || admitted_) return;
    auto browser = view_->GetBrowser();
    auto host = browser ? browser->GetHost() : nullptr;
    auto frame = browser ? browser->GetMainFrame() : nullptr;
    if (!host || !context_->Verified() || !host->GetRequestContext()->IsSame(context_->Verified()) ||
        attempts_++ >= 200) return Close();
    if (!window_->IsVisible() || !warning_->IsDrawn() || !stop_->IsDrawn() || !view_->IsDrawn() ||
        !frame || frame->GetURL() != "about:blank") {
      if (!CefPostDelayedTask(TID_UI, this, 25)) Close();
      return;
    }
    if (window_->GetTitle() != kTitle || warning_->GetText() != kTitle ||
        stop_->GetText() != kStop || !visible_()) return Close();
    admitted_ = true;
    address_->SetEnabled(true);
    go_->SetEnabled(true);
    address_->RequestFocus();
  }

  cef_runtime_style_t GetBrowserRuntimeStyle() override { return CEF_RUNTIME_STYLE_ALLOY; }
  cef_runtime_style_t GetWindowRuntimeStyle() override { return CEF_RUNTIME_STYLE_ALLOY; }
  CefSize GetMinimumSize(CefRefPtr<CefView> view) override {
    return window_ && view->IsSame(window_) ? CefSize(620, 270) : CefSize();
  }
  void OnWindowCreated(CefRefPtr<CefWindow> window) override {
    window_ = window;
    window->SetTitle(kTitle);
    window->CenterWindow(CefSize(1000, 720));
    auto vertical = window->SetToBoxLayout(CefBoxLayoutSettings());
    auto bar = CefPanel::CreatePanel(nullptr);
    bar->SetBackgroundColor(kWarning);
    CefBoxLayoutSettings row;
    row.horizontal = true;
    row.inside_border_horizontal_spacing = 10;
    row.inside_border_vertical_spacing = 8;
    row.between_child_spacing = 8;
    auto layout = bar->SetToBoxLayout(row);
    auto button = [&](const std::string& label, int width) {
      auto control = CefLabelButton::CreateLabelButton(this, label);
      control->SetMinimumSize(CefSize(width, 36));
      control->SetEnabledTextColors(kWhite);
      control->SetBackgroundColor(kWarning);
      bar->AddChildView(control);
      return control;
    };
    warning_ = button(kTitle, 210);
    warning_->SetFocusable(false);
    address_ = CefTextfield::CreateTextfield(this);
    address_->SetPlaceholderText(kTrusted);
    address_->SetAccessibleName(kTrusted);
    address_->SetEnabled(false);
    bar->AddChildView(address_);
    layout->SetFlexForView(address_, 1);
    go_ = button("前往", 60);
    go_->SetEnabled(false);
    stop_ = button(kStop, 110);
    window->AddChildView(bar);
    window->AddChildView(view_);
    vertical->SetFlexForView(view_, 1);
    window->Layout();
    window->Show();
  }
  void OnButtonPressed(CefRefPtr<CefButton> button) override {
    if (button == stop_) Close();
    else if (button == go_) Navigate();
    else if (button == warning_ && address_) address_->RequestFocus();
  }
  bool OnKeyEvent(CefRefPtr<CefTextfield> field, const CefKeyEvent& event) override {
    if (field != address_ || event.type != KEYEVENT_RAWKEYDOWN || event.windows_key_code != 13 ||
        event.modifiers != 0) return false;
    Navigate();
    return true;
  }
  void Navigate() {
    if (!admitted_ || closing_ || !view_ || !window_ || !window_->IsActive() ||
        !context_->Verified()) return;
    auto browser = view_->GetBrowser();
    auto address = address_->GetText().ToString();
    if (!browser || !WebRequest(address, "GET", true)) {
      address_->SetAccessibleName(kError);
      address_->SelectAll(false);
      address_->RequestFocus();
      return;
    }
    address_->SetAccessibleName(kTrusted);
    browser->GetMainFrame()->LoadURL(address);
    view_->RequestFocus();
  }
  void OnAddressChange(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                       const CefString& url) override {
    if (frame && frame->IsMain() && address_ && url != "about:blank") address_->SetText(url);
  }
  void OnFullscreenModeChange(CefRefPtr<CefBrowser> browser, bool fullscreen) override {
    if (fullscreen) browser->GetHost()->ExitFullscreen(false);
    if (window_ && window_->IsFullscreen()) window_->SetFullscreen(false);
  }

  bool Closed() const override { return !window_ && !view_; }
  bool Admitted() const override { return admitted_; }
  void Close() override {
    if (closing_.exchange(true)) return;
    if (window_) window_->Close();
    else view_ = nullptr;
  }
  bool CanClose(CefRefPtr<CefWindow>) override {
    closing_ = true;
    auto browser = view_ ? view_->GetBrowser() : nullptr;
    return !browser || browser->GetHost()->TryCloseBrowser();
  }
  void OnWindowDestroyed(CefRefPtr<CefWindow>) override {
    closing_ = true;
    address_ = nullptr;
    warning_ = go_ = stop_ = nullptr;
    view_ = nullptr;
    window_ = nullptr;
  }
  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus, int,
                                 const CefString&) override {
    admitted_ = false;
    Close();
  }

  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }
  CefRefPtr<CefDownloadHandler> GetDownloadHandler() override { return this; }
  CefRefPtr<CefPermissionHandler> GetPermissionHandler() override { return this; }
  CefRefPtr<CefContextMenuHandler> GetContextMenuHandler() override { return this; }
  CefRefPtr<CefJSDialogHandler> GetJSDialogHandler() override { return this; }
  CefRefPtr<CefDialogHandler> GetDialogHandler() override { return this; }

  bool Allowed(CefRefPtr<CefRequest> request, bool navigate) const {
    return admitted_ && !closing_ && request &&
           WebRequest(request->GetURL().ToString(), request->GetMethod().ToString(), navigate);
  }
  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request,
                      bool, bool) override {
    if (!admitted_ && frame && frame->IsMain() && request && request->GetURL() == "about:blank")
      return false;
    return !frame || !context_->Verified() || !Allowed(request, true);
  }
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request,
      bool navigation, bool download, const CefString&, bool& disable) override {
    if (frame && !download && Allowed(request, navigation)) return this;
    disable = true;
    return nullptr;
  }
  ReturnValue OnBeforeResourceLoad(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
      CefRefPtr<CefRequest> request, CefRefPtr<CefCallback>) override {
    return frame && Allowed(request, false) ? RV_CONTINUE : RV_CANCEL;
  }
  void OnProtocolExecution(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest>,
                           bool& allow) override { allow = false; }
  bool OnOpenURLFromTab(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, const CefString&,
                        CefRequestHandler::WindowOpenDisposition, bool) override { return true; }
  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int, const CefString&,
                     const CefString&, CefLifeSpanHandler::WindowOpenDisposition, bool,
                     const CefPopupFeatures&, CefWindowInfo&, CefRefPtr<CefClient>&,
                     CefBrowserSettings&, CefRefPtr<CefDictionaryValue>&, bool*) override { return true; }
  bool CanDownload(CefRefPtr<CefBrowser>, const CefString&, const CefString&) override { return false; }
  bool OnRequestMediaAccessPermission(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, const CefString&,
      uint32_t, CefRefPtr<CefMediaAccessCallback> cb) override {
    cb->Cancel();
    return true;
  }
  bool OnShowPermissionPrompt(CefRefPtr<CefBrowser>, uint64_t, const CefString&, uint32_t,
                              CefRefPtr<CefPermissionPromptCallback> cb) override {
    cb->Continue(CEF_PERMISSION_RESULT_DENY);
    return true;
  }
  void OnBeforeContextMenu(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      CefRefPtr<CefContextMenuParams>, CefRefPtr<CefMenuModel> model) override { model->Clear(); }
  bool OnJSDialog(CefRefPtr<CefBrowser>, const CefString&, JSDialogType, const CefString&,
                  const CefString&, CefRefPtr<CefJSDialogCallback>, bool& suppress) override {
    suppress = true;
    return false;
  }
  bool OnBeforeUnloadDialog(CefRefPtr<CefBrowser>, const CefString&, bool,
                            CefRefPtr<CefJSDialogCallback> cb) override {
    cb->Continue(true, {});
    return true;
  }
  bool OnFileDialog(CefRefPtr<CefBrowser>, FileDialogMode, const CefString&, const CefString&,
      const std::vector<CefString>&, const std::vector<CefString>&, const std::vector<CefString>&,
      CefRefPtr<CefFileDialogCallback> cb) override {
    cb->Cancel();
    return true;
  }
  bool OnSelectClientCertificate(CefRefPtr<CefBrowser>, bool, const CefString&, int,
      const X509CertificateList&, CefRefPtr<CefSelectClientCertificateCallback> cb) override {
    cb->Select(nullptr);
    return true;
  }
 private:
  const std::shared_ptr<Context> context_;
  const std::function<bool()> visible_;
  CefRefPtr<CefWindow> window_;
  CefRefPtr<CefBrowserView> view_;
  CefRefPtr<CefLabelButton> warning_, go_, stop_;
  CefRefPtr<CefTextfield> address_;
  int attempts_ = 0;
  std::atomic<bool> admitted_{false}, closing_{false};
  IMPLEMENT_REFCOUNTING(Window);
};
}  // namespace

CefRefPtr<DiagnosticWindow> DiagnosticWindow::Open(std::shared_ptr<Context> context,
                                                   std::function<bool()> visible) {
  CefRefPtr<Window> window = new Window(std::move(context), std::move(visible));
  if (!window->Init()) return nullptr;
  return window;
}
}  // namespace tao_browser
