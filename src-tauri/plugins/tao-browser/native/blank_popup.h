#pragma once
#include "include/cef_client.h"
#include <functional>

namespace tao_browser {

// Some sites reserve a WindowProxy in a click handler and assign its
// location after finishing asynchronous work. Keep that blank window
// inside its opener's CEF context until the first navigation, never as
// an unowned native window. A real destination still needs tab admission.
class BlankPopup : public CefClient {
 public:
  using Navigate = std::function<void(const CefString&)>;
  static CefRefPtr<BlankPopup> Reserve(int popup_id, CefRefPtr<CefBrowser> opener,
                                     CefWindowInfo& window, Navigate navigate);
  virtual bool Closed() const = 0;
  virtual void Aborted(int popup_id) = 0;
  virtual void Retire(std::function<void()> done = {}) = 0;
};

}  // namespace tao_browser
