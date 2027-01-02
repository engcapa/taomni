#pragma once
#include "context.h"
#include "include/views/cef_window.h"
#include "include/views/cef_window_delegate.h"

namespace tao_browser {
class DiagnosticWindow : public CefWindowDelegate {
 public:
  static CefRefPtr<DiagnosticWindow> Open(std::shared_ptr<Context> context,
                                         std::function<bool()> visible);
  virtual void Close() = 0;
  virtual bool Closed() const = 0;
  virtual bool Admitted() const = 0;
};
}  // namespace tao_browser
