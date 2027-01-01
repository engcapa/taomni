#include "views_dock.h"
#include "include/cef_task.h"
#include "include/views/cef_box_layout.h"
#include "include/views/cef_window_delegate.h"

namespace tao_browser {
namespace {
class Dock final : public ViewsDock, public CefBrowserViewDelegate, public CefWindowDelegate {
 public:
  bool Init(CefRefPtr<CefClient> client, CefRefPtr<CefRequestContext> context,
            const CefBrowserSettings& settings) {
    if (!CefCurrentlyOn(TID_UI) || !client || !context || context->IsGlobal()) return false;
    target_ = CefBrowserView::CreateBrowserView(client, "", settings, nullptr, context, this);
    if (!target_) return false;
    auto window = CefWindow::CreateTopLevelWindow(this);
    if (window && container_ && Target()) return true;
    CloseWindow();
    return false;
  }
  CefRefPtr<CefBrowser> Target() override {
    return target_ ? target_->GetBrowser() : nullptr;
  }
  bool Contains(CefRefPtr<CefBrowser> browser) const override {
    if (!browser || !tools_ || !tools_->GetBrowser() ||
        !tools_->GetBrowser()->IsSame(browser) || !tools_->IsDrawn() ||
        tools_->GetWindow() != window_ || !target_ || !target_->IsDrawn()) return false;
    auto left = target_->GetBoundsInScreen();
    auto right = tools_->GetBoundsInScreen();
    return left.width > 0 && left.height > 0 && right.width > 0 && right.height > 0 &&
           left.x + left.width <= right.x;
  }

  cef_runtime_style_t GetBrowserRuntimeStyle() override { return CEF_RUNTIME_STYLE_CHROME; }
  cef_runtime_style_t GetWindowRuntimeStyle() override { return CEF_RUNTIME_STYLE_CHROME; }
  void OnWindowCreated(CefRefPtr<CefWindow> window) override {
    window_ = window;
    window->SetTitle("Tao Browser");
    window->CenterWindow(CefSize(1200, 800));
    container_ = CefPanel::CreatePanel(nullptr);
    auto settings = CefBoxLayoutSettings();
    settings.horizontal = true;
    layout_ = container_->SetToBoxLayout(settings);
    window->AddChildView(container_);
    container_->AddChildView(target_);
    layout_->SetFlexForView(target_, 3);
    window->Show();
    target_->RequestFocus();
  }
  bool OnPopupBrowserViewCreated(CefRefPtr<CefBrowserView> opener,
      CefRefPtr<CefBrowserView> popup, bool is_devtools) override {
    if (!is_devtools || !popup || opener != target_ || !window_ || !container_ ||
        tools_ || popup->GetWindow() || !Target()) return false;
    auto browser = popup->GetBrowser();
    if (!browser || !browser->GetHost()->GetRequestContext()->IsSame(
        Target()->GetHost()->GetRequestContext())) return false;
    tools_ = popup;
    container_->AddChildView(tools_);
    layout_->SetFlexForView(tools_, 2);
    container_->Layout();
    tools_->RequestFocus();
    return true;
  }
  void CloseTools() override {
    if (!tools_ || !container_) return;
    auto old = tools_;
    tools_ = nullptr;
    container_->RemoveChildView(old);
    container_->Layout();
    if (target_) target_->RequestFocus();
  }
  bool CanClose(CefRefPtr<CefWindow>) override {
    auto target = Target();
    return !target || target->GetHost()->TryCloseBrowser();
  }
  void CloseWindow() override {
    if (window_) window_->Close();
  }
  void OnWindowDestroyed(CefRefPtr<CefWindow>) override {
    layout_ = nullptr;
    container_ = nullptr;
    tools_ = target_ = nullptr;
    window_ = nullptr;
  }

 private:
  CefRefPtr<CefBrowserView> target_, tools_;
  CefRefPtr<CefWindow> window_;
  CefRefPtr<CefPanel> container_;
  CefRefPtr<CefBoxLayout> layout_;
  IMPLEMENT_REFCOUNTING(Dock);
};
}  // namespace

CefRefPtr<ViewsDock> ViewsDock::Create(CefRefPtr<CefClient> client,
    CefRefPtr<CefRequestContext> context, const CefBrowserSettings& settings) {
  CefRefPtr<Dock> dock = new Dock;
  if (!dock->Init(client, context, settings)) return nullptr;
  return dock;
}
}  // namespace tao_browser
