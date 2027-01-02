#include "context.h"
#include "web_policy.h"
#include "include/cef_parser.h"
#include "include/cef_resource_request_handler.h"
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
#if CEF_API_VERSION == 15800
namespace {
// Chromium can preconnect outside a page's resource handler, and can start
// a captive portal check after a certificate error. Neither operation has
// a navigation lease. Set these on the private context before its proxy.
constexpr char kPrediction[] = "net.network_prediction_options";
constexpr int kNoPreloading = 2;
constexpr char kAlternateErrors[] = "alternate_error_pages.enabled";

bool BackgroundRequestsDisabled(CefRefPtr<CefRequestContext> context) {
  auto prediction = context->GetPreference(kPrediction);
  auto errors = context->GetPreference(kAlternateErrors);
  return prediction && prediction->GetType() == VTYPE_INT && prediction->GetInt() == kNoPreloading &&
         errors && errors->GetType() == VTYPE_BOOL && !errors->GetBool();
}

bool DisableBackgroundRequests(CefRefPtr<CefRequestContext> context) {
  auto prediction = CefValue::Create();
  auto errors = CefValue::Create();
  CefString error;
  return prediction->SetInt(kNoPreloading) && errors->SetBool(false) &&
         context->CanSetPreference(kPrediction) && context->CanSetPreference(kAlternateErrors) &&
         context->SetPreference(kPrediction, prediction, error) &&
         context->SetPreference(kAlternateErrors, errors, error) &&
         BackgroundRequestsDisabled(context);
}
}  // namespace
#endif

bool Route::Valid() const {
  if (policy != Policy::ChromeDefault && policy != Policy::RestrictedFixture) return false;
  if ((Chrome() || ordinary_web) && !worker_active) return false;
  switch (kind) {
    case Kind::NativeDirect: return proxy_server.empty() && !relay_port;
    case Kind::AuthenticatedRelay:
      return proxy_server.empty() && relay_port >= 1024 && (relay_host == "127.0.0.1"
#if defined(__linux__) && defined(TAO_LINUX_RELEASE_RELAY)
          || (!Chrome() && ordinary_web && worker_active && relay_host == "10.0.2.2")
#elif defined(__linux__) && defined(TAO_QA_FAILURE_PROBES)
          || (worker_active && relay_host == "10.0.2.2")
#elif defined(__linux__)
          || (Chrome() && relay_host == "10.0.2.2")
#endif
      );
    case Kind::NativeProxy: {
      if (!Chrome() || relay_port || proxy_server.size() > 100 ||
          (!proxy_server.starts_with("http://") && !proxy_server.starts_with("socks5://")))
        return false;
      // SOCKS is not a standard URL scheme for CefParseURL. Parse the
      // authority under https, then compare the complete input, including port.
      auto authority = proxy_server.substr(proxy_server.find("://") + 3);
      auto delim = authority.rfind(':');
      if (delim == authority.npos) return false;
      const auto host = authority.substr(0, delim), port = authority.substr(delim + 1);
      if (port.empty() || port.size() > 5 || port.front() == '0' ||
          port.find_first_not_of("0123456789") != port.npos ||
          (port.size() == 5 && port > "65535") || host.empty() ||
          host.find_first_not_of("0123456789abcdef:.[]") != host.npos ||
          (host.front() != '[' && host.find_first_not_of("0123456789.") != host.npos))
        return false;
      CefURLParts parsed;
      return CefParseURL("https://" + authority, parsed) && CefString(&parsed.host) == host;
    }
    default: return false;
  }
}

class Context::Handler final : public CefRequestContextHandler, public CefResourceRequestHandler {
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
#if CEF_API_VERSION == 15800
    if (!DisableBackgroundRequests(context)) {
      ready(nullptr);
      return;
    }
#endif
    auto dict = CefDictionaryValue::Create();
    bool ok = false;
    if (route_.kind == Route::Kind::NativeDirect) {
      ok = dict->SetString("mode", "direct");
    } else if (route_.kind == Route::Kind::NativeProxy) {
      ok = dict->SetString("mode", "fixed_servers") &&
           dict->SetString("server", route_.proxy_server) &&
           dict->SetString("bypass_list", "<-loopback>");
    } else if (route_.kind == Route::Kind::AuthenticatedRelay && route_.relay_port) {
      ok = dict->SetString("mode", "fixed_servers") &&
           dict->SetString("server", "http://" + route_.relay_host + ":" + std::to_string(route_.relay_port)) &&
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

  // Pages handle their own requests. Only an active, independently
  // qualified engine can service a frame-less worker, and only with a
  // known web initiator. Standalone probes never inherit this authority.
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request,
      bool navigation, bool download, const CefString& initiator, bool& disable) override {
    if (!frame && !navigation && !download && Worker(request) &&
        Allowed(initiator.ToString(), "GET", true)) return this;
    disable = true;
    return nullptr;
  }
  ReturnValue OnBeforeResourceLoad(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      CefRefPtr<CefRequest> request, CefRefPtr<CefCallback>) override {
    return Worker(request) ? RV_CONTINUE : RV_CANCEL;
  }
  void OnProtocolExecution(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
                           CefRefPtr<CefRequest>, bool& allow) override { allow = false; }
 private:
  bool Allowed(const std::string& url, const std::string& method, bool nav) const {
    return route_.ordinary_web ? BrowserRequest(url, method, nav) : WebRequest(url, method, nav);
  }
  bool Worker(CefRefPtr<CefRequest> request) const {
    const bool relay = route_.ordinary_web && route_.kind == Route::Kind::AuthenticatedRelay;
    if ((!route_.Chrome() && !relay) || !route_.current() || !route_.worker_active ||
        !route_.worker_active() || !request) return false;
    switch (request->GetResourceType()) {
      case RT_WORKER: case RT_SHARED_WORKER: case RT_SERVICE_WORKER:
      case RT_XHR: case RT_SCRIPT: case RT_SUB_RESOURCE:
        return Allowed(request->GetURL().ToString(), request->GetMethod().ToString(), false);
      default: return false;
    }
  }
  Route route_;
  std::vector<CefRefPtr<CefRequestContext>> others_;
  Ready ready_;
  IMPLEMENT_REFCOUNTING(Handler);
};

CefRefPtr<CefRequestContext> Context::Create(Route route,
    std::vector<CefRefPtr<CefRequestContext>> others, Ready ready) {
  if (!CefCurrentlyOn(TID_UI) || !ready || !route.current || !route.current() ||
      route.ephemeral != route.directory.empty() || !route.Valid()) return nullptr;
  CefRequestContextSettings settings;
  if (!route.ephemeral) CefString(&settings.cache_path) = route.directory;
  return CefRequestContext::CreateContext(settings,
      new Handler(std::move(route), std::move(others), std::move(ready)));
}

CefRefPtr<CefRequestContext> Context::Verified() const {
  if (!CefCurrentlyOn(TID_UI) || !route_.current() || !context_->CanSetPreference("proxy"))
    return nullptr;
#if CEF_API_VERSION == 15800
  if (!BackgroundRequestsDisabled(context_)) return nullptr;
#endif
  auto effective = context_->GetPreference("proxy");
  return effective && preference_->IsEqual(effective) ? context_ : nullptr;
}
}  // namespace tao_browser
