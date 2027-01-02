#include "engine.h"
#include "linux/bootstrap_evidence.h"
#if defined(TAO_QA_FAILURE_PROBES)
#include <filesystem>
#endif
#include "diagnostic_window.h"
#include "child_policy.h"
#ifdef __APPLE__
#include "macos/bundle_path.h"
#include "macos/compositor.h"
#include <libproc.h>
#include <unistd.h>
#endif
#ifdef _WIN32
#include "windows_launch.h"
#include "windows_gpu_image.h"
#include "windows_proxy.h"
#include "windows_readiness.h"
#include <bit>
#include <dxgi1_4.h>
#include <wrl/client.h>
#endif
#include "include/cef_task.h"
#include <cstdlib>
#include <type_traits>
#include <utility>

namespace tao_browser {
namespace {

#ifdef _WIN32
// An explicit --use-angle=d3d11 suppresses Chromium's automatic software
// choice. Inspect only DXGI adapter metadata before the one GPU launch.
// No device, renderer or web content runs in the browser for this probe.
bool SoftwareAdaptersOnly(IDXGIFactory4* factory) {
  using Microsoft::WRL::ComPtr;
  for (UINT index = 0; index < 128; ++index) {
    ComPtr<IDXGIAdapter1> adapter;
    HRESULT status = factory->EnumAdapters1(index, &adapter);
    const bool end = status == DXGI_ERROR_NOT_FOUND;
    if (end) {
      // Even a complete empty enumeration needs positive WARP evidence.
      status = factory->EnumWarpAdapter(IID_PPV_ARGS(&adapter));
    }
    DXGI_ADAPTER_DESC1 info{};
    if (status != S_OK || !adapter || adapter->GetDesc1(&info) != S_OK ||
        !(info.Flags & DXGI_ADAPTER_FLAG_SOFTWARE)) return false;
    if (end) return info.VendorId == 0x1414 && factory->IsCurrent();
  }
  return false;
}

bool SelectSystemWarp() {
  auto library = LoadLibraryExW(L"dxgi.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
  if (!library) return false;
  const auto create = std::bit_cast<decltype(&CreateDXGIFactory1)>(
      GetProcAddress(library, "CreateDXGIFactory1"));
  bool selected = false;
  if (create) {
    Microsoft::WRL::ComPtr<IDXGIFactory4> factory;
    selected = create(IID_PPV_ARGS(&factory)) == S_OK && factory && SoftwareAdaptersOnly(factory.Get());
  }
  FreeLibrary(library);
  return selected;
}
#endif

bool SafeFlags(CefRefPtr<CefCommandLine> args, bool diagnostic, bool child = false) {
  if (!args || args->HasSwitch("no-sandbox") != diagnostic) return false;
  if (args->HasSwitch("no-zygote")) {
#if defined(__linux__)
    if (!child || !diagnostic || !args->GetSwitchValue("no-zygote").empty()) return false;
#else
    (void)child;
    return false;
#endif
  }
  for (const auto* key : {"disable-gpu-sandbox", "no-zygote-sandbox",
                          "disable-namespace-sandbox", "disable-seccomp-filter-sandbox",
                          "disable-landlock-sandbox", "zygote-cmd-prefix",
                          "single-process", "in-process-gpu", "disable-web-security",
                          "enable-media-stream", "use-fake-ui-for-media-stream",
                          "auto-accept-camera-and-microphone-capture",
                          "auto-select-tab-capture-source-by-title",
#ifndef TAO_QA_MEDIA_SOURCE
                          "use-fake-device-for-media-stream",
#endif
                          "auto-select-desktop-capture-source", "auto-select-screen-capture-source",
                          "allow-sandbox-debugging", "remote-debugging-port",
                          "remote-debugging-pipe", "enable-unsafe-swiftshader", "ignore-gpu-blocklist",
                          "ignore-gpu-blacklist", "use-gpu-in-tests",
                          "ignore-certificate-errors", "disable-software-compositing-fallback",
                          "gpu-launcher", "renderer-cmd-prefix", "utility-cmd-prefix"}) {
    if (args->HasSwitch(key)) return false;
  }
  return true;
}

void RequireFeature(std::string& required, const std::string& opposite, const std::string& name) {
  if (opposite.find(name) != std::string::npos) std::_Exit(74);
  if (required.find(name) != std::string::npos) {
    if (("," + required + ",").find("," + name + ",") == std::string::npos) std::_Exit(74);
    return;
  }
  if (!required.empty()) required += ',';
  required += name;
}

// Chromium 158's standalone video capture utility requests kNoSandbox.
// Keep it in the existing browser, without admitting any extra helper.
// Audio remains sandboxed where Chromium uses a separate audio service.
void RequireMediaFeatures(std::string& enabled, const std::string& disabled) {
  RequireFeature(enabled, disabled, "RunVideoCaptureServiceInBrowserProcess");
  RequireFeature(enabled, disabled, "AudioServiceSandbox");
  // Mixed device grants use short, private native stop receipts. The
  // trace service stays inside this process, never a new utility.
  RequireFeature(enabled, disabled, "TracingServiceInProcess");
}

#ifdef _WIN32
class NetworkProbe final : public CefResolveCallback, public CefTask {
 public:
  explicit NetworkProbe(WindowsReadiness::Done done) : result_(std::move(done)) {}

  void Start(CefRefPtr<CefRequestContext> context) {
    if (!context || !CefPostDelayedTask(TID_UI, this, WindowsReadiness::kLimit.count())) {
      return result_.Fail();
    }
    // A numeric literal exercises the network IPC without DNS, a socket
    // or navigation. Use only the lease's independently verified context.
    context->ResolveHost("https://127.0.0.1", this);
  }

  void OnResolveCompleted(cef_errorcode_t result, const std::vector<CefString>& ips) override {
    result_.Reply(result == ERR_NONE, ips.size(), ips.size() == 1 ? ips.front().ToString() : "");
  }

  void Execute() override { result_.Fail(); }
  void Cancel() { result_.Cancel(); }

 private:
  WindowsReadiness result_;
  IMPLEMENT_REFCOUNTING(NetworkProbe);
};
#else
void RequireFeatures(CefRefPtr<CefCommandLine> args, bool media) {
  auto enabled = args->GetSwitchValue("enable-features").ToString();
  auto disabled = args->GetSwitchValue("disable-features").ToString();
  if (enabled.find("NetworkServiceInProcess") != std::string::npos) std::_Exit(74);
  RequireFeature(enabled, disabled, "NetworkServiceSandbox");
  if (media) RequireMediaFeatures(enabled, disabled);
#if defined(__linux__)
  RequireFeature(enabled, disabled, "NetworkServiceSyscallFilter");
  RequireFeature(enabled, disabled, "NetworkServiceFileAllowlist");
  // Chromium retries form-classification requests even after the document
  // is idle. As on Windows, keep local form handling without sending site
  // metadata to the Autofill crowdsourcing service.
  RequireFeature(disabled, enabled, "AutofillServerCommunication");
  if (media) {
    // Chromium 158 normally launches both device utilities with sandbox
    // type "none" on Linux. Keep capture and mixing in its existing
    // supervised browser, inside our private OS namespaces. Decoder and
    // renderer sandboxes, site consent and helper admission stay intact.
    constexpr char audio[] = "AudioServiceOutOfProcess";
    if (enabled.find(audio) != std::string::npos || disabled.find(audio) != std::string::npos)
      std::_Exit(74);
    if (!disabled.empty()) disabled += ',';
    disabled += audio;
  }
#endif
#ifdef __APPLE__
  if (!macos::PinSingleUseBundle(enabled, disabled)) std::_Exit(74);
#endif
  args->AppendSwitchWithValue("enable-features", enabled);
  // An OSR client has no Chrome tab strip to consume a renderer warmed
  // after the final tab closes. Account for every requested process up
  // to the shutdown barrier. This does not change site isolation.
  constexpr char spare[] = "SpareRendererForSitePerProcess";
  if (enabled.find(spare) != std::string::npos) std::_Exit(74);
  if (disabled.find(spare) == std::string::npos) {
    if (!disabled.empty()) disabled += ',';
    disabled += spare;
  }
  args->AppendSwitchWithValue("disable-features", disabled);
}
#endif

class Engine final : public CefApp, public CefBrowserProcessHandler, public CefTask {
 public:
  explicit Engine(EngineLease lease) : lease_(std::move(lease)) {}
  CefRefPtr<CefBrowserProcessHandler> GetBrowserProcessHandler() override { return this; }

  void OnBeforeCommandLineProcessing(const CefString& type, CefRefPtr<CefCommandLine> args) override {
    if (!type.empty()) return;
    if (!SafeFlags(args, lease_.diagnostic)) std::_Exit(73);
#ifdef TAO_QA_MEDIA_SOURCE
    // A separate, pinned QA executable. Provide audio and video samples
    // without access to the user's devices. Do not automate permissions.
    if (!lease_.devices || !lease_.route.Chrome() || !lease_.route.ordinary_web || lease_.diagnostic ||
        args->HasSwitch("use-fake-device-for-media-stream")) std::_Exit(73);
    args->AppendSwitch("use-fake-device-for-media-stream");
#endif
    if (lease_.route.Chrome()) {
      for (const char* key : {"enable-quic", "disable-quic", "force-webrtc-ip-handling-policy",
                              "host-resolver-rules", "proxy-server", "proxy-pac-url",
                              "proxy-bypass-list", "no-proxy-server", "tao-restricted-fixture"}) {
        if (args->HasSwitch(key)) std::_Exit(74);
      }
      args->AppendSwitch("disable-chrome-login-prompt");
    }
#ifdef _WIN32
    if (WindowsUsesStartupProxy(lease_.route) && !BindWindowsProxy(lease_.route, args)) std::_Exit(74);
    auto enabled = args->GetSwitchValue("enable-features").ToString();
    auto disabled = args->GetSwitchValue("disable-features").ToString();
    if (!network_.Configure(CEF_API_VERSION, enabled, disabled) ||
        !WindowsNetworkPolicy::DisableBackgroundTraffic(enabled, disabled)) std::_Exit(74);
    if (lease_.devices && lease_.route.ordinary_web && !lease_.diagnostic)
      RequireMediaFeatures(enabled, disabled);
    args->AppendSwitchWithValue("enable-features", enabled);
    args->AppendSwitchWithValue("disable-features", disabled);
    if (network_.Standard()) {
      if (args->HasSwitch("use-gl") || args->HasSwitch("use-angle") ||
          args->HasSwitch("disable-gpu") || args->HasSwitch("disable-gpu-compositing")) std::_Exit(74);
      args->AppendSwitch("disable-direct-composition");
      // The host audits the GPU process and its loaded graphics images
      // before allowing the first page, including the system WARP path.
      if (args->HasSwitch("enable-quic") || args->HasSwitch("force-webrtc-ip-handling-policy") ||
          args->HasSwitch("host-resolver-rules")) std::_Exit(74);
      // CEF 158 otherwise routes WebContents challenges to Chrome's login
      // dialog. OSR only answers the bound native relay, never a site login.
      if (!lease_.route.Chrome()) {
        args->AppendSwitch("disable-chrome-login-prompt");
        args->AppendSwitch("disable-quic");
        args->AppendSwitchWithValue("force-webrtc-ip-handling-policy", "disable_non_proxied_udp");
      }
      // For a fixed HTTP relay, DNS belongs to the upstream. Only the
      // loopback relay and the numeric network readiness check are local.
      if (!lease_.route.Chrome() &&
          (lease_.loopback_only || lease_.route.kind == Route::Kind::AuthenticatedRelay)) {
        const std::string rules = "EXCLUDE localhost, EXCLUDE 127.0.0.1, MAP * ~NOTFOUND";
        args->AppendSwitchWithValue("host-resolver-rules",
          lease_.local_workbench && lease_.loopback_only && lease_.route.kind == Route::Kind::NativeDirect
            ? "MAP document.taomni.test 127.0.0.1, " + rules : rules);
      }
    }
    args->AppendSwitch("disable-extensions");
    args->AppendSwitch("disable-component-extensions-with-background-pages");
    args->AppendSwitch("disable-default-apps");
#else
    RequireFeatures(args, lease_.devices && lease_.route.ordinary_web && !lease_.diagnostic);
    args->AppendSwitch("disable-extensions");
    args->AppendSwitch("disable-component-extensions-with-background-pages");
    args->AppendSwitch("disable-default-apps");
#endif
    for (const auto* key : {"disable-background-networking", "no-first-run", "disable-component-update"}) {
      args->AppendSwitch(key);
    }
    const bool ordinary = lease_.route.ordinary_web && !lease_.diagnostic;
    if (!ordinary) {
      args->AppendSwitch("disable-webgl");
      args->AppendSwitch("disable-webgl2");
    }
#ifdef _WIN32
    if (!system_warp_) args->AppendSwitch("disable-software-rasterizer");
#else
    args->AppendSwitch("disable-software-rasterizer");
#endif
#if defined(TAO_LINUX_RELEASE_RELAY)
    if (ordinary && lease_.route.Chrome() && lease_.desktop_render_node) {
      args->AppendSwitchWithValue("use-gl", "angle");
      args->AppendSwitchWithValue("use-angle", "gl-egl");
    } else {
      args->AppendSwitchWithValue("use-gl", "disabled");
      args->AppendSwitch("disable-3d-apis");
      args->AppendSwitch("disable-gpu-compositing");
      args->AppendSwitch("disable-gpu-rasterization");
    }
#elif defined(TAO_LINUX_NAMESPACE_SDK) && !defined(TAO_LINUX_IRIS)
    // Explicit software compositor comparison. This keeps an isolated
    // GPU process and its mandatory Chromium filter. No SwiftShader JIT.
    args->AppendSwitchWithValue("use-gl", "disabled");
#elif defined(__APPLE__)
    macos::ConfigureCompositor(*args.get(), macos::NeedsCpuCompositor(), ordinary);
#else
    args->AppendSwitchWithValue("use-gl", "angle");
#endif
#ifdef _WIN32
    if (network_.Standard()) {
      if (!system_warp_) args->AppendSwitch("disable-d3d11-warp");
      args->AppendSwitch("disable-skia-graphite");
    }
    args->AppendSwitchWithValue("use-angle", gpu_.Backend());
#elif defined(__APPLE__)
    args->AppendSwitch("disable-notifications");
    if (lease_.diagnostic || (!lease_.route.Chrome() && lease_.route.kind == Route::Kind::AuthenticatedRelay)) {
      args->AppendSwitch("disable-quic");
      args->AppendSwitch("disable-chrome-login-prompt");
      args->AppendSwitchWithValue("force-webrtc-ip-handling-policy", "disable_non_proxied_udp");
      args->AppendSwitchWithValue("host-resolver-rules", "EXCLUDE 127.0.0.1, MAP * ~NOTFOUND");
    }
    const auto disabled = args->GetSwitchValue("disable-features").ToString();
    args->AppendSwitchWithValue("disable-features",
        disabled.empty() ? "NativeNotifications" : disabled + ",NativeNotifications");
#else
    const bool wayland = lease_.display == EngineLease::Display::Wayland;
#if defined(TAO_LINUX_NAMESPACE_SDK) && defined(TAO_QA_FAILURE_PROBES)
    // CEF sends a WebContents 407 to GetAuthCredentials only when Chrome's
    // login prompt is disabled. The paired restricted run must use the
    // existing gateway-bound relay challenge, including on its first CONNECT.
    if (!lease_.route.Chrome() && !lease_.diagnostic &&
        lease_.route.kind == Route::Kind::AuthenticatedRelay)
      args->AppendSwitch("disable-chrome-login-prompt");
#endif
#ifdef TAO_LINUX_RELEASE_RELAY
    if (!lease_.route.Chrome()) {
      if (lease_.diagnostic || lease_.route.kind != Route::Kind::AuthenticatedRelay ||
          lease_.route.relay_host != "10.0.2.2" || lease_.route.relay_port < 1024)
        std::_Exit(74);
      args->AppendSwitch("disable-chrome-login-prompt");
      args->AppendSwitch("disable-quic");
      args->AppendSwitchWithValue("force-webrtc-ip-handling-policy", "disable_non_proxied_udp");
      args->AppendSwitchWithValue("host-resolver-rules", "EXCLUDE 10.0.2.2, MAP * ~NOTFOUND");
    }
#elif !defined(TAO_LINUX_NAMESPACE_SDK) || defined(TAO_LINUX_IRIS)
    args->AppendSwitchWithValue("use-angle", lease_.route.Chrome() ? "gl-egl" : "gl");
#endif
    args->AppendSwitchWithValue("ozone-platform", wayland ? "wayland" :
        lease_.display == EngineLease::Display::X11 ? "x11" : "headless");
    if (lease_.diagnostic) {
      // Chromium's explicit no-sandbox mode supports direct exec. Never
      // create an unprotected zygote. The normal SDK launcher continues
      // to require nested namespaces and its full kernel proof.
      args->AppendSwitch("no-zygote");
    } else {
      args->AppendSwitch("no-unsandboxed-zygote");
#if !defined(TAO_LINUX_NAMESPACE_SDK) && !defined(TAO_LINUX_RELEASE_RELAY)
      args->AppendSwitch("gpu-sandbox-start-early");
#endif
      args->AppendSwitchWithValue("gpu-sandbox-failures-fatal", "yes");
    }
#endif
  }

  void OnBeforeChildProcessLaunch(CefRefPtr<CefCommandLine> args) override {
    if (!SafeFlags(args, lease_.diagnostic, true)) std::_Exit(75);
#ifdef _WIN32
    if (DenyOptionalMetrics(network_, args)) return;
#endif
    const auto type = args->GetSwitchValue("type");
    const auto service = args->GetSwitchValue("utility-sub-type");
    const auto sandbox = args->GetSwitchValue("service-sandbox-type");
    const auto role = ChildRole(type.ToString(), service.ToString(), sandbox.ToString(), lease_.devices);
#ifdef __linux__
    // Only the verified network service lives behind the guest TAP. Rewrite
    // resolution, never the document URL, origin, Host header or TLS name.
    // Fixed routes keep Chromium's <-loopback> rule and upstream resolution.
    if (role == Role::Network && lease_.route.ordinary_web && !lease_.diagnostic &&
        lease_.route.Chrome() && lease_.route.kind == Route::Kind::NativeDirect) {
      if (args->HasSwitch("host-resolver-rules")) std::_Exit(75);
      args->AppendSwitchWithValue("host-resolver-rules",
          "MAP localhost 10.0.2.2,MAP localhost. 10.0.2.2,MAP *.localhost 10.0.2.2,"
          "MAP *.localhost. 10.0.2.2,MAP 127.0.0.1 10.0.2.2,MAP ::1 [fd00::2],"
          "MAP ::ffff:7f00:1 10.0.2.2");
    }
#endif
    if (role == Role::Zygote && lease_.diagnostic) std::_Exit(76);
    if (role == Role::Refused) {
#ifdef _WIN32
      // A public site can prompt Chromium to request a utility outside our
      // approved roles. Deny the child before launch, keeping the existing
      // sandboxed page alive. A malformed or critical launch remains fatal.
      if (lease_.public_web && network_.Standard() &&
          MayDenyUtility(type.ToString(), service.ToString()) &&
          RefuseExecutable(args)) return;
#endif
      std::_Exit(76);
    }
#ifdef _WIN32
    if (role == Role::Network) {
      if (!network_.BeginLaunch()) std::_Exit(79);
      if (network_.Standard()) {
        args->RemoveSwitch("user-data-dir");
        args->AppendSwitchWithValue("user-data-dir", lease_.network_startup);
      }
    }
    if (role == Role::Gpu && lease_.compact_gpu_directory &&
        !UseExistingGpuDirectory(args)) std::_Exit(87);
    if (role == Role::Gpu && network_.Standard()) {
      auto browser = CefCommandLine::GetGlobalCommandLine();
      if (!browser || !SafeFlags(browser, lease_.diagnostic) ||
          !gpu_.BeginIntent(browser->GetSwitchValue("use-gl").ToString(),
                            browser->GetSwitchValue("use-angle").ToString(),
                            browser->HasSwitch("disable-gpu") || browser->HasSwitch("disable-gpu-compositing") ||
                            args->HasSwitch("disable-gpu") || args->HasSwitch("disable-gpu-compositing"),
                            args->HasSwitch("use-gl"), args->GetSwitchValue("use-gl").ToString(),
                            args->HasSwitch("use-angle"), args->GetSwitchValue("use-angle").ToString())) {
        std::_Exit(88);
      }
    }
#endif
#if defined(_WIN32) || defined(__APPLE__) || defined(TAO_LINUX_RELEASE_RELAY) || defined(TAO_QA_FAILURE_PROBES)
    if (args->HasSwitch("tao-native-transport")) std::_Exit(75);
    if (role == Role::Renderer && lease_.route.Chrome() && !lease_.diagnostic &&
        lease_.route.ordinary_web) args->AppendSwitch("tao-native-transport");
#endif
    if (lease_.child_launch && !lease_.child_launch(role)) std::_Exit(89);
  }

  void OnContextInitialized() override {
    TAO_BOOTSTRAP_MARK("context-callback");
#ifdef _WIN32
    if (!network_.Launched()) return CefQuitMessageLoop();
#endif
    if (!Current()) return CefQuitMessageLoop();
    // No path or request context is accepted from a surface message.
    auto route = lease_.route;
    route.current = [active = route.current, qualified = lease_.qualified] {
      return qualified() && active();
    };
    context_owner_ = Context::Create(std::move(route), {}, [this](std::shared_ptr<Context> context) {
      if (!Current() || !context) return CefQuitMessageLoop();
      context_ = std::move(context);
#ifdef _WIN32
      if (lease_.network == WindowsNetworkSandbox::StandardAppContainer) {
        probe_ = new NetworkProbe([this](bool ready) {
          if (!ready || !Current() || !context_->Verified()) return CefQuitMessageLoop();
          // GPU startup may overlap context creation. Require independent
          // GPU evidence before a session or a page callback is admitted.
          lease_.qualified = WithGpuVerification(std::move(lease_.qualified), lease_.angle,
                                                 std::move(lease_.graphics_verified));
          if (!gpu_.Started() || !Current()) return CefQuitMessageLoop();
          BindSession();
        });
        return probe_->Start(context_->Verified());
      }
#endif
      BindSession();
    });
    if (!context_owner_) {
      TAO_BOOTSTRAP_MARK("fail-create-context");
      CefQuitMessageLoop();
    }
  }

  void Execute() override {
    if (diagnostic_) {
      if (!Current() || lease_.diagnostic_stop()) diagnostic_->Close();
      if (diagnostic_->Closed()) {
        complete_ = diagnostic_->Admitted() && Current();
        return CefQuitMessageLoop();
      }
      if (!CefPostDelayedTask(TID_UI, this, 25)) std::_Exit(77);
      return;
    }
    if (!Current()) session_->Stop();
    if (!session_->Tick()) {
      complete_ = session_->Clean() && Current();
      CefQuitMessageLoop();
      return;
    }
    if (!CefPostDelayedTask(TID_UI, this, 8)) std::_Exit(77);
  }

  // Keep this distinct from CefBaseRefCounted::Release() const. A
  // CefRefPtr<Engine> drops its reference through the concrete type and
  // must not send a second retirement request while doing so.
  bool FinishSession() {
    if (complete_ && lease_.retiring) complete_ = lease_.retiring();
#ifdef _WIN32
    if (probe_) probe_->Cancel();
    probe_ = nullptr;
#endif
    diagnostic_ = nullptr;
    session_.reset();
    context_.reset();
    context_owner_ = nullptr;
    return complete_;
  }

 private:
  void BindSession() {
    TAO_BOOTSTRAP_MARK("bind-session");
    if ((lease_.admit && !lease_.admit()) || !Current() || !context_->Verified())
      return CefQuitMessageLoop();
    if (lease_.diagnostic) {
      diagnostic_ = DiagnosticWindow::Open(context_, lease_.diagnostic_visible);
      if (!diagnostic_) return CefQuitMessageLoop();
      return Execute();
    }
    session_ = Session::Bind([this](uint32_t id, Session::Reservation& page) {
      if (!Current() || !context_->Verified() ||
          !lease_.take(id, page.services, page.destination, page.revision_current) ||
          !page.services.current) return false;
      page.context = context_;
      page.services.request_context = context_;
      page.services.chrome_transport = lease_.route.Chrome();
      page.services.ordinary_web = lease_.route.ordinary_web;
      page.services.web_downloads = lease_.web_downloads && !lease_.route.ephemeral;
      if (lease_.tools) {
        page.services.tool_flags = kDevTools | kSource | (lease_.devices ? kDevices : 0) |
                                   (lease_.route.ephemeral ? kPrivate : 0);
      }
      page.services.current = [active = std::move(page.services.current),
                               route = lease_.route.current, qualified = lease_.qualified] {
        return qualified() && route() && active();
      };
      return true;
    });
    if (!session_) return CefQuitMessageLoop();
    Execute();
  }

  bool Current() const { return lease_.qualified() && lease_.route.current(); }
  EngineLease lease_;
#ifdef _WIN32
  WindowsNetworkPolicy network_{lease_.network};
  const bool system_warp_ = WindowsSystemFallback(CEF_API_VERSION, lease_.angle,
      network_.Standard(), lease_.route.ordinary_web && lease_.public_web, lease_.diagnostic);
  WindowsGpuLaunch gpu_{lease_.angle, system_warp_ && SelectSystemWarp()};
  CefRefPtr<NetworkProbe> probe_;
#endif
  CefRefPtr<CefRequestContext> context_owner_;
  std::shared_ptr<Context> context_;
  std::shared_ptr<Session> session_;
  CefRefPtr<DiagnosticWindow> diagnostic_;
  bool complete_ = false;
  IMPLEMENT_REFCOUNTING(Engine);
};

// A non-const overload would hijack CefRefPtr's final refcount decrement.
static_assert(std::is_same_v<decltype(&Engine::Release), bool (Engine::*)() const>);
}  // namespace

int RunEngine(const CefMainArgs& args, void* sandbox_info, EngineLease lease) {
#ifdef _WIN32
  const bool standard = lease.network == WindowsNetworkSandbox::StandardAppContainer;
  if (lease.public_web && (!standard || lease.loopback_only || lease.local_workbench ||
      !lease.child_launch || (!lease.route.Chrome() &&
      (lease.route.kind != Route::Kind::AuthenticatedRelay || lease.route.relay_port < 1024))))
    return 70;
  if (!sandbox_info || !lease.network_verified || ((lease.loopback_only || lease.compact_gpu_directory) && !standard) ||
      (standard && (!lease.graphics_verified || lease.network_startup.empty() ||
                    lease.network_startup == lease.root_cache)) ||
      !WindowsAngleSupported(CEF_API_VERSION, lease.angle, standard)) return 70;
#endif
  if (lease.diagnostic && (!lease.route.Chrome() || !lease.route.ephemeral || lease.tools ||
      lease.devices || !lease.diagnostic_visible || !lease.diagnostic_stop ||
      lease.route.kind == Route::Kind::AuthenticatedRelay)) return 71;
  if (lease.route.Chrome() && (!lease.admit || !lease.child_launch)) return 71;
  if (!lease.qualified || !lease.qualified() || lease.diagnostic == bool(lease.take) ||
      lease.root_cache.empty() || !lease.route.current || !lease.route.current() || !lease.route.Valid() ||
      lease.route.ephemeral != lease.route.directory.empty() || !Transport::ProtectHandles()) return 71;
#ifdef _WIN32
  // CEF has not launched a network child at the initial qualification check.
  // From context creation onward each existing lease check includes its token.
  lease.qualified = [authorized = std::move(lease.qualified), policy = lease.network,
                     verified = std::move(lease.network_verified)] {
    return authorized() && verified(policy);
  };
#endif
#if defined(TAO_QA_FAILURE_PROBES)
  // Refuse a real, authenticated ordinary launch before CEF starts. A
  // one-use file in this disposable profile lets the observer distinguish
  // the injected failure from unrelated preflight failures. This branch
  // has no path to a less restricted engine or to another profile.
  if (!lease.diagnostic && !lease.route.ephemeral && lease.route.Chrome()) {
#ifdef _WIN32
    const std::filesystem::path base(lease.root_cache.ToWString());
#else
    const std::filesystem::path base(lease.root_cache.ToString());
#endif
    const auto marker = base / ".qa-refuse-sandbox";
    std::error_code ec;
    if (base.is_absolute() && std::filesystem::is_regular_file(
            std::filesystem::symlink_status(marker, ec)) && !ec) {
      const auto consumed = base / ".qa-refused-sandbox";
      if (!std::filesystem::exists(consumed, ec) && !ec)
        std::filesystem::rename(marker, consumed, ec);
      return 73;
    }
  }
#endif
  CefSettings settings;
  settings.command_line_args_disabled = true;
  settings.no_sandbox = lease.diagnostic;
  // An OSR opener gets an independent native Chrome Views window. Visibility
  // and focus can then be verified without adopting another process' handle.
  settings.use_views_default_popup = lease.tools;
  settings.windowless_rendering_enabled = !lease.diagnostic;
  settings.log_severity = LOGSEVERITY_DISABLE;
  CefString(&settings.root_cache_path) = lease.root_cache;
#ifdef __APPLE__
  char image[PROC_PIDPATHINFO_MAXSIZE]{};
  if (proc_pidpath(getpid(), image, sizeof(image)) <= 0 || image[sizeof(image) - 1]) return 71;
  const auto bundle = macos::EngineBundlePath(image, lease.root_cache.ToString(), lease.diagnostic);
  if (bundle.empty()) return 71;
  CefString(&settings.main_bundle_path) = std::string(bundle);
  if (CefString(&settings.main_bundle_path).ToString() != bundle) return 71;
#endif
#ifdef _WIN32
  if (standard) CefString(&settings.cache_path) = lease.root_cache.ToWString() + L"\\Default";
#endif
  CefRefPtr<Engine> engine = new Engine(std::move(lease));
  TAO_BOOTSTRAP_MARK("initialize");
  if (!CefInitialize(args, settings, engine.get(), sandbox_info)) {
#if defined(__linux__) && defined(TAO_QA_FAILURE_PROBES) && !defined(TAO_POSIX_RELEASE)
    // Only CefGetExitCode is permitted after CefInitialize returns false.
    switch (CefGetExitCode()) {
      case CEF_RESULT_CODE_PROFILE_IN_USE: TAO_BOOTSTRAP_MARK("fail-profile-in-use"); break;
      case CEF_RESULT_CODE_NORMAL_EXIT_PROCESS_NOTIFIED: TAO_BOOTSTRAP_MARK("fail-process-notified"); break;
      default: TAO_BOOTSTRAP_MARK("fail-initialize"); break;
    }
#endif
    return 72;
  }
  TAO_BOOTSTRAP_MARK("initialized");
  CefRunMessageLoop();
  const bool completed = engine->FinishSession();
  engine = nullptr;
  CefShutdown();
  return completed ? 0 : 78;
}
}  // namespace tao_browser
