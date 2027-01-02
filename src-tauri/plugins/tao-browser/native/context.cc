#include "context.h"
#include "linux/bootstrap_evidence.h"
#include "web_policy.h"
#include "include/cef_parser.h"
#include "include/cef_resource_request_handler.h"
#include "include/cef_request_context_handler.h"
#include "include/cef_task.h"
#include "include/cef_version.h"
#ifdef _WIN32
#include "include/cef_command_line.h"
#include "windows_proxy.h"
#endif
#include <algorithm>
#include <charconv>
#include <string_view>
#include <utility>

#if defined(_WIN32) && CEF_API_VERSION == 15600
static_assert(std::string_view(CEF_COMMIT_HASH) == "ee5e2fa6b9f1e76853dbb0e88f866bbbca58ee78");
#else
static_assert(CEF_API_VERSION == 15800);
static_assert(std::string_view(CEF_COMMIT_HASH) == "89004482e7003e635a6178275ac8c294c1512103");
#endif

namespace tao_browser {
namespace {
bool CheckProxy(const Route& route, CefRefPtr<CefRequestContext> context,
                CefRefPtr<CefValue> expected, bool install) {
  const bool writable = context->CanSetPreference("proxy");
  bool bound = false;
#ifdef _WIN32
  if (WindowsUsesStartupProxy(route)) {
    // A command-line preference can be read-only in CEF. Require the
    // exact lease in the process, the global context and this private
    // context. Never accept a locked system, PAC or different proxy.
    auto global = CefRequestContext::GetGlobalContext();
    auto startup = global ? global->GetPreference("proxy") : nullptr;
    if (!WindowsProxyMatches(route, CefCommandLine::GetGlobalCommandLine()) ||
        !startup || !expected->IsEqual(startup)) return false;
    bound = true;
  }
#else
  (void)route;
#endif
  if (!writable && !bound) return false;
  CefString error;
  if (install && writable && !context->SetPreference("proxy", expected, error)) return false;
  auto effective = context->GetPreference("proxy");
  return effective && expected->IsEqual(effective);
}
}  // namespace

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
#if defined(__linux__) && defined(TAO_QA_RELAY_ONLY)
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
    TAO_BOOTSTRAP_MARK("request-callback");
    auto ready = std::move(ready_);
    auto identities = std::move(others_);
    identities.push_back(CefRequestContext::GetGlobalContext());
    if (!context || context->IsGlobal() || !route_.current() ||
        context->GetCachePath() != route_.directory) {
      TAO_BOOTSTRAP_MARK("fail-context-binding");
      ready(nullptr);
      return;
    }
    for (const auto& other : identities) {
      if (!other || context->IsSame(other) || context->IsSharingWith(other)) {
        TAO_BOOTSTRAP_MARK("fail-context-isolation");
        ready(nullptr);
        return;
      }
    }
#if CEF_API_VERSION == 15800
    if (!DisableBackgroundRequests(context)) {
      TAO_BOOTSTRAP_MARK("fail-background-pref");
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
    if (!ok || !preference->SetDictionary(dict) ||
        !CheckProxy(route_, context, preference, true)) {
      TAO_BOOTSTRAP_MARK("fail-proxy-pref");
      ready(nullptr);
      return;
    }
    auto configured = std::shared_ptr<Context>(new Context(route_, context, preference));
    context_ = configured;
#if defined(__linux__) && defined(TAO_QA_FAILURE_PROBES) && !defined(TAO_POSIX_RELEASE)
    auto verified = configured->Verified();
    if (!verified) TAO_BOOTSTRAP_MARK("fail-context-verification");
    ready(verified ? configured : nullptr);
#else
    ready(configured->Verified() ? configured : nullptr);
#endif
  }

  // Pages handle their own requests. Only an active, independently
  // qualified engine can service a frame-less worker, and only with a
  // known web initiator. Standalone probes never inherit this authority.
  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request,
      bool navigation, bool download, const CefString& initiator, bool& disable) override {
    // Never undo a client veto. Only the first, unbound main GET issued
    // by ShowDevTools can use Chromium's internal document loader.
    if (!disable && !browser && !frame && navigation && !download && request &&
        request->GetResourceType() == RT_MAIN_FRAME && route_.current() &&
        route_.worker_active && route_.worker_active()) {
      auto context = context_.lock();
      if (context && context->devtools_.Consume(request->GetURL().ToString(), initiator.ToString(),
                                                request->GetMethod().ToString())) return nullptr;
    }
    if (!frame && !navigation && !download && Worker(request) &&
        Allowed(initiator.ToString(), "GET", true)) return this;
    disable = true;
    return nullptr;
  }
  ReturnValue OnBeforeResourceLoad(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
      CefRefPtr<CefRequest> request, CefRefPtr<CefCallback> callback) override {
    auto context = context_.lock();
    if (!context || !Worker(request)) return RV_CANCEL;
    return context->Authorize(request, callback, route_.worker_active);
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
  std::weak_ptr<Context> context_;
  std::vector<CefRefPtr<CefRequestContext>> others_;
  Ready ready_;
  IMPLEMENT_REFCOUNTING(Handler);
};

// The OS snapshots are vetoes, not permission to access a destination.
// Resolve ordinary direct names using the owning Chromium context before
// releasing a page or worker request. Never resolve a fixed proxy's target
// on the host, or replace its URL, Host, origin, SNI, or TLS verification.
class Context::Lookup final : public CefTask, public CefResolveCallback {
 public:
  Lookup(std::weak_ptr<Context> context, std::string origin, unsigned port, Waiter waiter)
      : context_(std::move(context)), origin_(std::move(origin)), port_(port),
        waiter_(std::move(waiter)) {}

  void Execute() override {
    if (started_) {
      if (!finished_) Complete(false);
      return;
    }
    started_ = true;
    auto owner = context_.lock();
    auto context = owner ? owner->Verified() : nullptr;
    if (!context || !waiter_.second()) return waiter_.first->Cancel();
    auto& pending = owner->lookups_;
    if (auto shared = pending.find(origin_); shared != pending.end()) {
      if (shared->second.size() >= 1024) return waiter_.first->Cancel();
      shared->second.push_back(std::move(waiter_));
      return;
    }
    if (pending.size() >= 512 || !CefPostDelayedTask(TID_UI, this, 10000))
      return waiter_.first->Cancel();
    pending[origin_].push_back(std::move(waiter_));
    context->ResolveHost(origin_, this);
  }

  void OnResolveCompleted(cef_errorcode_t result, const std::vector<CefString>& answers) override {
    if (finished_) return;
    auto owner = context_.lock();
    Complete(owner && result == ERR_NONE && !answers.empty() &&
        std::all_of(answers.begin(), answers.end(), [&](const auto& ip) {
          return BrowserAddress(ip.ToString(), port_, owner->route_.controls);
        }));
  }

 private:
  void Complete(bool permitted) {
    finished_ = true;
    if (auto owner = context_.lock()) {
      auto item = owner->lookups_.extract(origin_);
      if (item.empty()) return;
      permitted = permitted && owner->Verified();
      for (auto& [callback, current] : item.mapped()) {
        if (permitted && current()) callback->Continue();
        else callback->Cancel();
      }
    }
  }
  std::weak_ptr<Context> context_;
  const std::string origin_;
  const unsigned port_;
  Waiter waiter_;
  bool started_ = false, finished_ = false;
  IMPLEMENT_REFCOUNTING(Lookup);
};

cef_return_value_t Context::Authorize(CefRefPtr<CefRequest> request, CefRefPtr<CefCallback> callback,
                                      std::function<bool()> current) {
  if (!current || !current() || !route_.current() || !request) return RV_CANCEL;
  // Linux checks every TAP frame after resolution, including DNS changes.
  if (!route_.Chrome() || !route_.ordinary_web || route_.controls.empty()) return RV_CONTINUE;
  CefURLParts parts;
  if (!CefParseURL(request->GetURL(), parts)) return RV_CANCEL;
  const auto scheme = CefString(&parts.scheme).ToString();
  if (scheme != "http" && scheme != "https" && scheme != "ws" && scheme != "wss")
    return RV_CONTINUE;  // caller already checked the local blob/data/subframe policy
  auto host = CefString(&parts.host).ToString();
  if (host.ends_with('.')) host.pop_back();
  if (host.empty()) return RV_CANCEL;
  const auto text = CefString(&parts.port).ToString();
  const bool secure = scheme == "https" || scheme == "wss";
  unsigned port = secure ? 443 : 80;
  if (!text.empty()) {
    auto end = text.data() + text.size();
    auto value = std::from_chars(text.data(), end, port);
    if (value.ec != std::errc{} || value.ptr != end || !port || port > 65535) return RV_CANCEL;
  }
  if (host.starts_with('[') || host.find_first_not_of("0123456789.") == host.npos)
    return BrowserAddress(host, port, route_.controls) ? RV_CONTINUE : RV_CANCEL;
  if ((host == "localhost" || host.ends_with(".localhost")) &&
      std::ranges::find(route_.controls, port) != route_.controls.end()) return RV_CANCEL;
  if (route_.kind != Route::Kind::NativeDirect) return RV_CONTINUE;
  auto origin = (secure ? "https://" : "http://") + CefString(&parts.host).ToString() +
                ":" + std::to_string(port);
  if (!callback || !CefPostTask(TID_UI, new Lookup(weak_from_this(), std::move(origin), port,
                                             {callback, std::move(current)}))) return RV_CANCEL;
  return RV_CONTINUE_ASYNC;
}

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
  if (!CefCurrentlyOn(TID_UI) || !route_.current())
    return nullptr;
#if CEF_API_VERSION == 15800
  if (!BackgroundRequestsDisabled(context_)) return nullptr;
#endif
  return CheckProxy(route_, context_, preference_, false) ? context_ : nullptr;
}
}  // namespace tao_browser
