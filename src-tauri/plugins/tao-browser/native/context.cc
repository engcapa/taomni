#include "context.h"
#include "include/cef_request_context_handler.h"
#include "include/cef_task.h"
#include "include/cef_version.h"
#include <string_view>
#include <utility>

#if defined(_WIN32) && CEF_API_VERSION == 15600
static_assert(std::string_view(CEF_COMMIT_HASH) == "ee5e2fa6b9f1e76853dbb0e88f866bbbca58ee78");
#else
static_assert(CEF_API_VERSION == 15800);
static_assert(std::string_view(CEF_COMMIT_HASH) == "89004482e7003e635a6178275ac8c294c1512103");
#endif

namespace tao_browser {
class Context::Handler final : public CefRequestContextHandler {
 public:
  Handler(Route route, std::vector<CefRefPtr<CefRequestContext>> others, Ready ready)
      : route_(std::move(route)), others_(std::move(others)), ready_(std::move(ready)) {}

  void OnRequestContextInitialized(CefRefPtr<CefRequestContext> context) override {
    if (!ready_) return;
    auto ready = std::move(ready_);
    auto identities = std::move(others_);
    identities.push_back(CefRequestContext::GetGlobalContext());
    if (!context || context->IsGlobal() || !route_.current() ||
        context->GetCachePath() != route_.directory || !context->CanSetPreference("proxy")) {
      ready(nullptr);
      return;
    }
    for (const auto& other : identities) {
      if (!other || context->IsSame(other) || context->IsSharingWith(other)) {
        ready(nullptr);
        return;
      }
    }
    auto dict = CefDictionaryValue::Create();
    bool ok = false;
    if (route_.kind == Route::Kind::Direct) {
      ok = dict->SetString("mode", "direct");
    } else if (route_.kind == Route::Kind::Relay && route_.relay_port) {
      ok = dict->SetString("mode", "fixed_servers") &&
           dict->SetString("server", "http://127.0.0.1:" + std::to_string(route_.relay_port)) &&
           dict->SetString("bypass_list", "<-loopback>");
    }
    auto preference = CefValue::Create();
    CefString error;
    if (!ok || !preference->SetDictionary(dict) ||
        !context->SetPreference("proxy", preference, error)) {
      ready(nullptr);
      return;
    }
    auto configured = std::shared_ptr<Context>(new Context(route_, context, preference));
    ready(configured->Verified() ? configured : nullptr);
  }

  // A valid page always supplies its own resource handler first. Deny
  // fallback requests, including frame-less workers and standalone URL probes.
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest>, bool, bool,
      const CefString&, bool& disable) override {
    disable = true;
    return nullptr;
  }

 private:
  Route route_;
  std::vector<CefRefPtr<CefRequestContext>> others_;
  Ready ready_;
  IMPLEMENT_REFCOUNTING(Handler);
};

CefRefPtr<CefRequestContext> Context::Create(Route route,
    std::vector<CefRefPtr<CefRequestContext>> others, Ready ready) {
  if (!CefCurrentlyOn(TID_UI) || !ready || !route.current || !route.current() ||
      route.ephemeral != route.directory.empty() || route.kind == Route::Kind::Blocked ||
      (route.kind == Route::Kind::Relay) != (route.relay_port != 0)) return nullptr;
  CefRequestContextSettings settings;
  if (!route.ephemeral) CefString(&settings.cache_path) = route.directory;
  return CefRequestContext::CreateContext(settings,
      new Handler(std::move(route), std::move(others), std::move(ready)));
}

CefRefPtr<CefRequestContext> Context::Verified() const {
  if (!CefCurrentlyOn(TID_UI) || !route_.current() || !context_->CanSetPreference("proxy"))
    return nullptr;
  auto effective = context_->GetPreference("proxy");
  return effective && preference_->IsEqual(effective) ? context_ : nullptr;
}
}  // namespace tao_browser
