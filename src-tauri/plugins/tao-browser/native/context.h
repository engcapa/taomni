#pragma once
#include "include/cef_request_context.h"
#include <functional>
#include <memory>
#include <vector>

namespace tao_browser {

// Construct only after a native profile lease and route resolution. The
// directory is supplied by the host. An ephemeral identity has no path.
struct Route {
  enum class Kind { Blocked, NativeDirect, NativeProxy, AuthenticatedRelay };
  enum class Policy { RestrictedFixture, ChromeDefault };
  Policy policy = Policy::RestrictedFixture;
  // Fixed, canonical numeric endpoint. Never accept a PAC URL, bypass,
  // credential or "direct://" in a proxy list.
  std::string proxy_server;
  std::string relay_host = "127.0.0.1";
  bool Chrome() const { return policy == Policy::ChromeDefault; }
  bool Valid() const;
  std::function<bool()> worker_active;
  Kind kind = Kind::Blocked;
  uint16_t relay_port = 0;
  // Separate page scope from transport: a macOS ordinary page uses the
  // authenticated TCP relay. A diagnostic direct route remains public-only.
  bool ordinary_web = false;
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
