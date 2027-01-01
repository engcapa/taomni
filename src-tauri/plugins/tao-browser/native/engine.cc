#include "engine.h"
#include "child_policy.h"
#ifdef _WIN32
#include "windows_launch.h"
#include "windows_gpu_image.h"
#include "windows_readiness.h"
#endif
#include "include/cef_task.h"
#include <cstdlib>
#include <utility>

namespace tao_browser {
namespace {

bool SafeFlags(CefRefPtr<CefCommandLine> args) {
  for (const auto* key : {"no-sandbox", "disable-gpu-sandbox", "no-zygote-sandbox",
                          "single-process", "in-process-gpu", "disable-web-security",
                          "enable-media-stream", "use-fake-ui-for-media-stream",
                          "auto-select-desktop-capture-source", "auto-select-screen-capture-source",
                          "allow-sandbox-debugging", "remote-debugging-port",
                          "remote-debugging-pipe", "enable-unsafe-swiftshader",
                          "ignore-certificate-errors", "disable-software-compositing-fallback",
                          "gpu-launcher", "renderer-cmd-prefix", "utility-cmd-prefix"}) {
    if (args->HasSwitch(key)) return false;
  }
  return true;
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
void RequireFeatures(CefRefPtr<CefCommandLine> args) {
  auto enabled = args->GetSwitchValue("enable-features").ToString();
  const auto disabled = args->GetSwitchValue("disable-features").ToString();
  if (enabled.find("NetworkServiceInProcess") != std::string::npos) std::_Exit(74);
  auto require = [&](const std::string& name) {
    if (disabled.find(name) != std::string::npos) std::_Exit(74);
    if (enabled.find(name) != std::string::npos) {
      if (("," + enabled + ",").find("," + name + ",") == std::string::npos) std::_Exit(74);
      return;
    }
    if (!enabled.empty()) enabled += ',';
    enabled += name;
  };
  require("NetworkServiceSandbox");
#if defined(__linux__)
  require("NetworkServiceSyscallFilter");
  require("NetworkServiceFileAllowlist");
#endif
  args->AppendSwitchWithValue("enable-features", enabled);
}
#endif

class Engine final : public CefApp, public CefBrowserProcessHandler, public CefTask {
 public:
  explicit Engine(EngineLease lease) : lease_(std::move(lease)) {}
  CefRefPtr<CefBrowserProcessHandler> GetBrowserProcessHandler() override { return this; }

  void OnBeforeCommandLineProcessing(const CefString& type, CefRefPtr<CefCommandLine> args) override {
    if (!type.empty()) return;
    if (!SafeFlags(args)) std::_Exit(73);
#ifdef _WIN32
    auto enabled = args->GetSwitchValue("enable-features").ToString();
    auto disabled = args->GetSwitchValue("disable-features").ToString();
    if (!network_.Configure(CEF_API_VERSION, enabled, disabled) ||
        !WindowsNetworkPolicy::DisableBackgroundTraffic(enabled, disabled)) std::_Exit(74);
    args->AppendSwitchWithValue("enable-features", enabled);
    args->AppendSwitchWithValue("disable-features", disabled);
    if (network_.Standard()) {
      if (args->HasSwitch("use-gl") || args->HasSwitch("use-angle") ||
          args->HasSwitch("disable-gpu") || args->HasSwitch("disable-gpu-compositing")) std::_Exit(74);
      args->AppendSwitch("disable-direct-composition");
      // The standard policy requires a real GPU before allowing the first
      // page. Do not defer GPU launch until after a session is admitted.
      if (args->HasSwitch("enable-quic") || args->HasSwitch("force-webrtc-ip-handling-policy") ||
          args->HasSwitch("host-resolver-rules")) std::_Exit(74);
      // CEF 158 otherwise routes WebContents challenges to Chrome's login
      // dialog. OSR only answers the bound native relay, never a site login.
      args->AppendSwitch("disable-chrome-login-prompt");
      args->AppendSwitch("disable-quic");
      args->AppendSwitchWithValue("force-webrtc-ip-handling-policy", "disable_non_proxied_udp");
      // For a fixed HTTP relay, DNS belongs to the upstream. Only the
      // loopback relay and the numeric network readiness check are local.
      if (lease_.loopback_only || lease_.route.kind == Route::Kind::Relay) {
        const std::string rules = "EXCLUDE localhost, EXCLUDE 127.0.0.1, MAP * ~NOTFOUND";
        args->AppendSwitchWithValue("host-resolver-rules",
          lease_.local_workbench && lease_.loopback_only && lease_.route.kind == Route::Kind::Direct
            ? "MAP document.taomni.test 127.0.0.1, " + rules : rules);
      }
    }
    args->AppendSwitch("disable-extensions");
    args->AppendSwitch("disable-component-extensions-with-background-pages");
    args->AppendSwitch("disable-default-apps");
#else
    RequireFeatures(args);
#endif
    for (const auto* key : {"disable-background-networking", "no-first-run", "disable-component-update",
                            "disable-software-rasterizer", "disable-webgl", "disable-webgl2"}) {
      args->AppendSwitch(key);
    }
    args->AppendSwitchWithValue("use-gl", "angle");
#ifdef _WIN32
    if (network_.Standard()) {
      args->AppendSwitch("disable-d3d11-warp");
      args->AppendSwitch("disable-skia-graphite");
    }
    args->AppendSwitchWithValue("use-angle", WindowsBackend(lease_.angle));
#elif defined(__APPLE__)
    args->AppendSwitch("disable-notifications");
    const auto disabled = args->GetSwitchValue("disable-features").ToString();
    args->AppendSwitchWithValue("disable-features",
        disabled.empty() ? "NativeNotifications" : disabled + ",NativeNotifications");
    args->AppendSwitchWithValue("use-angle", "metal");
#else
    args->AppendSwitchWithValue("use-angle", "gl");
    args->AppendSwitchWithValue("ozone-platform", "headless");
    args->AppendSwitch("no-unsandboxed-zygote");
    args->AppendSwitch("gpu-sandbox-start-early");
    args->AppendSwitchWithValue("gpu-sandbox-failures-fatal", "yes");
#endif
  }

  void OnBeforeChildProcessLaunch(CefRefPtr<CefCommandLine> args) override {
    if (!SafeFlags(args)) std::_Exit(75);
#ifdef _WIN32
    if (DenyOptionalMetrics(network_, args)) return;
#endif
    const auto type = args->GetSwitchValue("type");
    const auto service = args->GetSwitchValue("utility-sub-type");
    const auto sandbox = args->GetSwitchValue("service-sandbox-type");
    const auto role = ChildRole(type.ToString(), service.ToString(), sandbox.ToString());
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
      if (!browser || !SafeFlags(browser) ||
          !gpu_.BeginIntent(browser->GetSwitchValue("use-gl").ToString(),
                            browser->GetSwitchValue("use-angle").ToString(),
                            browser->HasSwitch("disable-gpu") || browser->HasSwitch("disable-gpu-compositing") ||
                            args->HasSwitch("disable-gpu") || args->HasSwitch("disable-gpu-compositing"),
                            args->HasSwitch("use-gl"), args->GetSwitchValue("use-gl").ToString(),
                            args->HasSwitch("use-angle"), args->GetSwitchValue("use-angle").ToString())) {
        std::_Exit(88);
      }
    }
    if (lease_.child_launch && !lease_.child_launch(role)) std::_Exit(89);
#endif
  }

  void OnContextInitialized() override {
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
    if (!context_owner_) CefQuitMessageLoop();
  }

  void Execute() override {
    if (!Current()) session_->Stop();
    if (!session_->Tick()) {
      complete_ = session_->Clean() && Current();
      CefQuitMessageLoop();
      return;
    }
    if (!CefPostDelayedTask(TID_UI, this, 8)) std::_Exit(77);
  }

  bool Release() {
#ifdef _WIN32
    if (probe_) probe_->Cancel();
    probe_ = nullptr;
#endif
    session_.reset();
    context_.reset();
    context_owner_ = nullptr;
    return complete_;
  }

 private:
  void BindSession() {
    session_ = Session::Bind([this](uint32_t id, Session::Reservation& page) {
      if (!Current() || !context_->Verified() ||
          !lease_.take(id, page.services, page.destination, page.revision_current) ||
          !page.services.current) return false;
      page.context = context_;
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
  WindowsGpuLaunch gpu_{lease_.angle};
  CefRefPtr<NetworkProbe> probe_;
#endif
  CefRefPtr<CefRequestContext> context_owner_;
  std::shared_ptr<Context> context_;
  std::shared_ptr<Session> session_;
  bool complete_ = false;
  IMPLEMENT_REFCOUNTING(Engine);
};
}  // namespace

int RunEngine(const CefMainArgs& args, void* sandbox_info, EngineLease lease) {
#ifdef _WIN32
  const bool standard = lease.network == WindowsNetworkSandbox::StandardAppContainer;
  if (lease.public_web && (!standard || lease.loopback_only || lease.local_workbench ||
      !lease.child_launch || lease.route.kind != Route::Kind::Relay || lease.route.relay_port < 1024))
    return 70;
  if (!sandbox_info || !lease.network_verified || ((lease.loopback_only || lease.compact_gpu_directory) && !standard) ||
      (standard && (!lease.graphics_verified || lease.network_startup.empty() ||
                    lease.network_startup == lease.root_cache)) ||
      !WindowsAngleSupported(CEF_API_VERSION, lease.angle, standard)) return 70;
#endif
  if (!lease.qualified || !lease.qualified() || !lease.take || lease.root_cache.empty() ||
      !lease.route.current || !lease.route.current() || lease.route.kind == Route::Kind::Blocked ||
      lease.route.ephemeral != lease.route.directory.empty() || !Transport::ProtectHandles()) return 71;
#ifdef _WIN32
  // CEF has not launched a network child at the initial qualification check.
  // From context creation onward each existing lease check includes its token.
  lease.qualified = [authorized = std::move(lease.qualified), policy = lease.network,
                     verified = std::move(lease.network_verified)] {
    return authorized() && verified(policy);
  };
#endif
  CefSettings settings;
  settings.command_line_args_disabled = true;
  settings.no_sandbox = false;
  // An OSR opener gets an independent native Chrome Views window. Visibility
  // and focus can then be verified without adopting another process' handle.
  settings.use_views_default_popup = lease.tools;
  settings.windowless_rendering_enabled = true;
  settings.log_severity = LOGSEVERITY_DISABLE;
  CefString(&settings.root_cache_path) = lease.root_cache;
#ifdef _WIN32
  if (standard) CefString(&settings.cache_path) = lease.root_cache.ToWString() + L"\\Default";
#endif
  CefRefPtr<Engine> engine = new Engine(std::move(lease));
  if (!CefInitialize(args, settings, engine.get(), sandbox_info)) return 72;
  CefRunMessageLoop();
  const bool completed = engine->Release();
  engine = nullptr;
  CefShutdown();
  return completed ? 0 : 78;
}
}  // namespace tao_browser
