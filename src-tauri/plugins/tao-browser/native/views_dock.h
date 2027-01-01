#pragma once
#include "include/cef_client.h"
#include "include/views/cef_browser_view.h"
#include "include/views/cef_window.h"

namespace tao_browser {

// A native Views opener is required for OnPopupBrowserViewCreated. The
// workbench's windowless Browser cannot be reparented or cloned into it.
// The prototype owns the original Browser from before the first navigation.
class ViewsDock : public virtual CefBaseRefCounted {
 public:
  static bool Armed(CefRefPtr<CefRequestContext> context);
  static CefRefPtr<ViewsDock> Create(CefRefPtr<CefClient> client,
      CefRefPtr<CefRequestContext> context, const CefBrowserSettings& settings);
  virtual CefRefPtr<CefBrowser> Target() = 0;
  virtual bool Contains(CefRefPtr<CefBrowser> tools) const = 0;
  virtual void Visible(bool visible) = 0;
  virtual void CloseTools() = 0;
  virtual void CloseWindow() = 0;
};
}  // namespace tao_browser
