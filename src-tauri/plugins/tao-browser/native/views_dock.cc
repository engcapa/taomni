#include "views_dock.h"
#ifdef TAO_VIEWS_DOCK_PROTOTYPE
#include <filesystem>
#endif
#include "include/cef_task.h"
#include "include/views/cef_box_layout.h"
#include "include/views/cef_window_delegate.h"

namespace tao_browser {
namespace {
constexpr char kTitle[] = "Tao Browser · Views prototype";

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
    return target_->GetRuntimeStyle() == CEF_RUNTIME_STYLE_ALLOY &&
           tools_->GetRuntimeStyle() == CEF_RUNTIME_STYLE_CHROME &&
           target_->GetWindow() == window_ && left.width >= 240 && left.height >= 160 &&
           right.width >= 240 && right.height >= 160 && left.x + left.width <= right.x &&
           left.y < right.y + right.height && right.y < left.y + left.height;
  }

  // CEF 8127 permits multiple Alloy BrowserViews but at most one
  // Chrome BrowserView in a Chrome Window. Reserve it for DevTools.
  cef_runtime_style_t GetBrowserRuntimeStyle() override { return CEF_RUNTIME_STYLE_ALLOY; }
  cef_runtime_style_t GetWindowRuntimeStyle() override { return CEF_RUNTIME_STYLE_CHROME; }
  void OnWindowCreated(CefRefPtr<CefWindow> window) override {
    window_ = window;
    window->SetTitle(kTitle);
    window->CenterWindow(CefSize(1200, 800));
    container_ = CefPanel::CreatePanel(nullptr);
    auto settings = CefBoxLayoutSettings();
    settings.horizontal = true;
    layout_ = container_->SetToBoxLayout(settings);
    window->AddChildView(container_);
    container_->AddChildView(target_);
    layout_->SetFlexForView(target_, 3);
    container_->Layout();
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
  void Visible(bool visible) override {
    if (!window_ || closing_) return;
    if (!visible) {
      window_->Hide();
    } else if (!window_->IsVisible()) {
      window_->Show();
      if (target_) target_->RequestFocus();
    }
  }
  void CloseTools() override {
    if (!tools_ || !container_) return;
    auto old = tools_;
    tools_ = nullptr;
    container_->RemoveChildView(old);
    container_->Layout();
    if (window_) window_->SetTitle(kTitle);
    if (target_ && window_ && window_->IsVisible()) target_->RequestFocus();
  }
  bool CanClose(CefRefPtr<CefWindow>) override {
    if (closing_) return true;
    auto target = Target();
    if (tools_ && target && target->GetHost()->HasDevTools()) {
      target->GetHost()->CloseDevTools();
      return false;
    }
    return !target || target->GetHost()->TryCloseBrowser();
  }
  void CloseWindow() override {
    closing_ = true;
    if (window_) window_->Close();
  }
  void OnWindowDestroyed(CefRefPtr<CefWindow>) override {
    layout_ = nullptr;
    container_ = nullptr;
    tools_ = target_ = nullptr;
    window_ = nullptr;
  }

 private:
  bool closing_ = false;
  CefRefPtr<CefBrowserView> target_, tools_;
  CefRefPtr<CefWindow> window_;
  CefRefPtr<CefPanel> container_;
  CefRefPtr<CefBoxLayout> layout_;
  IMPLEMENT_REFCOUNTING(Dock);
};
}  // namespace

bool ViewsDock::Armed(CefRefPtr<CefRequestContext> context) {
#ifdef TAO_VIEWS_DOCK_PROTOTYPE
  // A separate signed comparison chooses the surface while opening a
  // new page. Never replay the current page or reparent its OSR canvas.
  // The test fixture removes its private marker after the target loads.
  if (!context || context->IsGlobal()) return false;
#ifdef _WIN32
  std::filesystem::path base(context->GetCachePath().ToWString());
#else
  std::filesystem::path base(context->GetCachePath().ToString());
#endif
  std::error_code error;
  return base.is_absolute() && std::filesystem::is_regular_file(
      std::filesystem::symlink_status(base / ".qa-views-target", error)) && !error;
#else
  return false;
#endif
}

CefRefPtr<ViewsDock> ViewsDock::Create(CefRefPtr<CefClient> client,
    CefRefPtr<CefRequestContext> context, const CefBrowserSettings& settings) {
  CefRefPtr<Dock> dock = new Dock;
  if (!dock->Init(client, context, settings)) return nullptr;
  return dock;
}
}  // namespace tao_browser
