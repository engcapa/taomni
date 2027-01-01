#pragma once
#include "include/cef_request_context.h"
#include <functional>
#include <memory>
#include <vector>

namespace tao_browser {

// Construct only after a native profile lease and route resolution. The
// directory is supplied by the host. An ephemeral identity has no path.
struct Route {
  enum class Kind { Blocked, Direct, Relay };
  Kind kind = Kind::Blocked;
  uint16_t relay_port = 0;
  bool ephemeral = true;
  CefString directory;
  std::function<bool()> current;
};

class Context final {
 public:
  using Ready = std::function<void(std::shared_ptr<Context>)>;
  static CefRefPtr<CefRequestContext> Create(Route route,
      std::vector<CefRefPtr<CefRequestContext>> other_identities, Ready ready);
  CefRefPtr<CefRequestContext> Verified() const;

 private:
  class Handler;
  Context(Route route, CefRefPtr<CefRequestContext> context, CefRefPtr<CefValue> preference)
      : route_(std::move(route)), context_(context), preference_(preference) {}
  Route route_;
  CefRefPtr<CefRequestContext> context_;
  CefRefPtr<CefValue> preference_;
};
}  // namespace tao_browser
