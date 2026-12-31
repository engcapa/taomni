// Isolated Windows CEF control window. Only the compiled fixture is reachable.
#include "include/cef_app.h"
#include "include/cef_browser.h"
#include "include/cef_client.h"
#include "include/cef_parser.h"
#include "include/cef_preference.h"
#include "include/cef_request_context.h"
#include "include/cef_sandbox_win.h"
#include "include/cef_version.h"

#include <atomic>
#include <cstdlib>
#include <cstring>
#include <string>

#include "control.h"
#if defined(TAO_SIGNED_ENGINE)
#include "qa_engine.h"
#include "../../../../src-tauri/plugins/tao-browser/native/windows_renderer.h"
#endif
#include "qa_profile.h"
#include "qa_offscreen.h"
#include "qa_services.h"
#include "../../../../src-tauri/plugins/tao-browser/native/windows_gpu_image.h"
#include "../../../../src-tauri/plugins/tao-browser/native/windows_launch.h"
#include "../surface/qa_workbench.h"

#if !defined(CEF_USE_BOOTSTRAP) || !defined(_M_X64) || \
    !((CEF_API_VERSION == 15800 && CEF_VERSION_MAJOR == 158 && CEF_VERSION_PATCH == 7) || \
      (CEF_API_VERSION == 15600 && CEF_VERSION_MAJOR == 156 && CEF_VERSION_PATCH == 35))
#error "Windows CEF QA requires the pinned x64 sandbox bootstrap and stable API"
#endif

namespace {

inline bool SafeChildFlags(CefRefPtr<CefCommandLine> args) {
  for (const auto* key : {"no-sandbox", "disable-gpu-sandbox", "no-zygote-sandbox",
                          "single-process", "in-process-gpu", "disable-web-security",
                          "remote-debugging-port", "remote-debugging-pipe",
                          "allow-sandbox-debugging", "enable-unsafe-swiftshader", "ignore-certificate-errors",
                          "gpu-launcher", "renderer-cmd-prefix", "utility-cmd-prefix"}) {
    if (args->HasSwitch(key)) return false;
  }
  return true;
}

bool Matches(const char* actual, const char* expected) {
  return actual && std::strcmp(actual, expected) == 0;
}

bool Compatible(const cef_version_info_t* version) {
  return version && version->size == sizeof(*version) &&
         !version->libcef_path && !version->installer_error_code &&
         version->cef_version_major == CEF_VERSION_MAJOR &&
         version->cef_version_minor == CEF_VERSION_MINOR &&
         version->cef_version_patch == CEF_VERSION_PATCH &&
         version->cef_commit_number == CEF_COMMIT_NUMBER &&
         version->chrome_version_major == CHROME_VERSION_MAJOR &&
         version->chrome_version_minor == CHROME_VERSION_MINOR &&
         version->chrome_version_build == CHROME_VERSION_BUILD &&
         version->chrome_version_patch == CHROME_VERSION_PATCH &&
         !std::memcmp(version->sandbox_compat_hash, CEF_SANDBOX_COMPAT_HASH, 17) &&
         Matches(cef_api_hash(CEF_API_VERSION, 0), CEF_API_HASH_PLATFORM) &&
         Matches(cef_api_hash(CEF_API_VERSION, 2), CEF_COMMIT_HASH) &&
         Matches(cef_api_hash(CEF_API_VERSION, 3), CEF_SANDBOX_COMPAT_HASH) &&
         Matches(cef_version_full(), CEF_VERSION) &&
         cef_api_version() == CEF_API_VERSION;
}

const char kFixture[] = R"HTML(<!doctype html><html lang="en">
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy"
 content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>Waiting for paint</title>
<style>
html {background:#173756;color:white;font:19px 'Segoe UI',sans-serif}
body {margin:0;padding:62px 9%} h1 {margin:0 0 10px;font-size:36px}
p {color:#ccdeee} button,input {padding:12px;font:inherit;border:0;border-radius:6px}
button {background:#5de1bf;color:#143655;cursor:pointer}
</style>
<h1>Taomni Browser</h1>
<p>Isolated Windows CEF fixture</p>
<input id="text" placeholder="Type here" aria-label="Text input">
<button id="change">Change color</button>
<script>
let seq=0;
function paint() {
  document.documentElement.style.background = seq%2 ? '#733753' : '#173756';
  document.title = 'Taomni QA frame ' + seq;
}
document.getElementById('change').onclick = () => { ++seq; paint() };
requestAnimationFrame(() => requestAnimationFrame(paint));
</script></html>)HTML";

class Client final : public CefApp,
                     public CefBrowserProcessHandler,
                     public CefClient,
                     public CefLifeSpanHandler,
                     public CefLoadHandler,
                     public CefDisplayHandler,
                     public CefRequestHandler,
                     public CefResolveCallback,
                     public CefTask {
 public:
  Client(qa::Control& control, const std::wstring& cache,
         const std::wstring& root, qa::Surface surface)
      : control_(control), cache_(cache),
        startup_(qa::IsolatedStartup(surface) ? root + L"\\network-startup" : L""),
        d3d11_on_12_(qa::D3D11On12Surface(surface)),
        service_only_(surface == qa::Surface::ServiceCheck),
        network_check_(service_only_ || surface == qa::Surface::NetworkCheck ||
                       surface == qa::Surface::AppContainerCheck ||
                       surface == qa::Surface::AppContainerOsrCheck ||
                       surface == qa::Surface::DirectOsrCheck),
        network_(qa::StandardSurface(surface)
                     ? tao_browser::WindowsNetworkSandbox::StandardAppContainer
                     : tao_browser::WindowsNetworkSandbox::LowPrivilege) {
    if (qa::OffscreenSurface(surface)) {
      offscreen_ = new qa::Offscreen(control, root);
      if (qa::WorkbenchSurface(surface)) {
        workbench_root_ = root + L"\\view.bgra";
      }
    }
  }

  CefRefPtr<CefRenderHandler> GetRenderHandler() override { return offscreen_; }

  CefRefPtr<CefBrowserProcessHandler> GetBrowserProcessHandler() override {
    return this;
  }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefDisplayHandler> GetDisplayHandler() override { return this; }
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }

  void OnBeforeCommandLineProcessing(const CefString& process_type,
                                     CefRefPtr<CefCommandLine> args) override {
    if (process_type.empty()) {
      // Request Chromium's isolated network service as well as seeding
      // the profile preference. The supervisor still checks its real token.
      auto features = args->GetSwitchValue("enable-features").ToString();
      auto disabled = args->GetSwitchValue("disable-features").ToString();
      if (!network_.Configure(CEF_API_VERSION, features, disabled) ||
          !tao_browser::WindowsNetworkPolicy::DisableBackgroundTraffic(features, disabled)) {
        std::_Exit(74);
      }
      args->AppendSwitchWithValue("enable-features", features);
      args->AppendSwitchWithValue("disable-features", disabled);
      if (offscreen_ || network_check_) {
        args->AppendSwitchWithValue("use-gl", "angle");
        args->AppendSwitchWithValue("use-angle", d3d11_on_12_ ? "d3d11on12" : "d3d11");
        if (network_.Standard() && offscreen_) {
          args->AppendSwitch("disable-d3d11-warp");
          args->AppendSwitch("disable-skia-graphite");
        }
        args->AppendSwitch("disable-software-rasterizer");
      }
      args->AppendSwitch("disable-background-networking");
      args->AppendSwitch("disable-component-update");
      if (network_.Standard()) args->AppendSwitch("disable-direct-composition");
      if (service_only_ || (network_.Standard() && offscreen_)) {
        args->AppendSwitch("disable-gpu-early-init");
      }
      args->AppendSwitch("disable-extensions");
      args->AppendSwitch("disable-component-extensions-with-background-pages");
      args->AppendSwitch("disable-default-apps");
      args->AppendSwitch("no-first-run");
      args->AppendSwitch("no-proxy-server");
      // Only ResolveHost receives this literal. No URL load, DNS lookup or
      // socket is needed to round-trip through the network service.
      args->AppendSwitchWithValue("host-resolver-rules", network_check_
          ? "EXCLUDE 127.0.0.1, MAP * ~NOTFOUND" : "MAP * ~NOTFOUND");
    }
  }

  void OnBeforeChildProcessLaunch(CefRefPtr<CefCommandLine> args) override {
    const auto type = args->GetSwitchValue("type");
    const auto service = args->GetSwitchValue("utility-sub-type");
    const auto sandbox = args->GetSwitchValue("service-sandbox-type");
    const bool safe = SafeChildFlags(args);
    if (safe && tao_browser::DenyOptionalMetrics(network_, args)) {
      if (!control_.Send("denied metrics")) std::_Exit(86);
      return;
    }
    const bool allowed = safe && qa::AllowedChild(type.ToString(), service.ToString(), sandbox.ToString());
    if (allowed && service == "network.mojom.NetworkService" && !network_.BeginLaunch()) {
      control_.Send("launch network");
      std::_Exit(85);
    }
    if (!allowed) {
      const bool network = type == "utility" && service == "network.mojom.NetworkService";
      control_.Send(network ? "launch unverified-network"
                            : type == "utility" ? qa::RefusedServiceEvent(service.ToString())
                                                : "launch other-unknown");
      std::_Exit(85);
    }
    const char* event = nullptr;
    // Record launch intent before a missing dependency could end the child.
    // Never forward a command line or a handle through the control pipe.
    if (type == "renderer") {
      event = "launch renderer";
    } else if (type == "gpu-process") {
      if (offscreen_ && network_.Standard() &&
          !tao_browser::UseExistingGpuDirectory(args)) std::_Exit(91);
      event = "launch gpu";
    } else if (type == "utility" && service == "network.mojom.NetworkService") {
      if (!startup_.empty()) {
        // CEF normally propagates the browser's private DIR_USER_DATA.
        // Only this service gets an empty, read-only startup directory.
        args->RemoveSwitch("user-data-dir");
        args->AppendSwitchWithValue("user-data-dir", startup_);
      }
      event = "launch network";
    } else if (type == "utility" && service == "storage.mojom.StorageService") {
      event = "launch storage";
    }
    if (!event || !control_.Send(event)) std::_Exit(86);
  }

  void OnContextInitialized() override {
    auto context = CefRequestContext::GetGlobalContext();
    if (!context || context->GetCachePath().ToWString() != cache_) {
      control_.Send("profile-error 2");
      CefQuitMessageLoop();
      return;
    }
    auto prefs = CefPreferenceManager::GetGlobalPreferenceManager();
    auto requested = prefs ? prefs->GetPreference("net.network_service_sandbox")
                           : nullptr;
    if (!requested || requested->GetType() != VTYPE_BOOL || !requested->GetBool()) {
      control_.Send("profile-error 3");
      CefQuitMessageLoop();
      return;
    }
    if (!control_.Send("profile-ready")) {
      CefQuitMessageLoop();
      return;
    }
    if (service_only_) {
      // No browser or renderer. Give the startup services time to settle
      // before the supervisor takes the first independent token sample.
      if (!CefPostDelayedTask(TID_UI, this, 500)) Close(false);
      return;
    }
    if (!network_check_) {
      const char* page = offscreen_ ? qa::kInputPage : kFixture;
      fixture_ = "data:text/html;base64," + CefBase64Encode(page, std::strlen(page)).ToString();
    }
    CefWindowInfo window;
    if (offscreen_) {
      window.SetAsWindowless(nullptr);
    } else {
      window.SetAsPopup(nullptr, "Taomni CEF QA");
    }
    window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    window.bounds = CefRect(80, 80, 800, 500);
    CefBrowserSettings settings;
    // SetAsWindowless enables transparent painting by default. The
    // supervisor requires an actual opaque blank frame before any release.
    if (offscreen_) settings.background_color = CefColorSetARGB(255, 255, 255, 255);
    if (!CefBrowserHost::CreateBrowser(window, this, "about:blank", settings,
                                       nullptr, nullptr)) {
      control_.Send("create-error");
      CefQuitMessageLoop();
    }
  }

  bool OnBeforePopup(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, int,
                     const CefString&, const CefString&, CefLifeSpanHandler::WindowOpenDisposition,
                     bool, const CefPopupFeatures&, CefWindowInfo&,
                     CefRefPtr<CefClient>&, CefBrowserSettings&,
                     CefRefPtr<CefDictionaryValue>&, bool*) override {
    return true;
  }

  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                      CefRefPtr<CefRequest> request, bool, bool redirect) override {
    const auto url = request->GetURL().ToString();
    return redirect || !frame->IsMain() ||
           (url != "about:blank" && (!released_ || url != fixture_));
  }

  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest> request,
      bool, bool download, const CefString&, bool& disable) override {
    const auto url = request->GetURL().ToString();
    if (download || (url != "about:blank" && (!released_ || url != fixture_))) {
      disable = true;
    }
    return nullptr;
  }

  void OnAfterCreated(CefRefPtr<CefBrowser> browser) override {
    browser_ = browser;
    if (offscreen_) {
      if (!browser->GetHost()->IsWindowRenderingDisabled() || !control_.Send("offscreen")) {
        Close(false);
        return;
      }
    } else {
      const auto hwnd = browser->GetHost()->GetWindowHandle();
      control_.Send("window " + std::to_string(reinterpret_cast<uintptr_t>(hwnd)));
    }
    Execute();
  }

  void OnLoadEnd(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, int) override {
    if (frame->IsMain()) {
      const auto url = frame->GetURL().ToString();
      if (url == "about:blank") {
        blank_ = control_.Send("blank");
        if (!offscreen_) next_check_ = GetTickCount64() + 1000;
      } else if (url == fixture_ && released_) {
        loaded_ = control_.Send("loaded");
      }
    }
  }

  void OnTitleChange(CefRefPtr<CefBrowser>, const CefString& title) override {
    if (offscreen_ && offscreen_->InputSent() && title == "Taomni QA frame 1") {
      input_ack_ = control_.Send("input-ready");
    } else if (released_ && title == "Taomni QA frame 0") {
      painted_ = control_.Send("script-ready");
    }
  }

  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus,
                                 int code, const CefString&) override {
    control_.Send("renderer-exit " + std::to_string(code));
    Close(false);
  }

  void OnLoadError(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, ErrorCode code,
                   const CefString&, const CefString&) override {
    control_.Send("load-error " + std::to_string(code));
    Close(false);
  }

  void OnResolveCompleted(cef_errorcode_t result,
                          const std::vector<CefString>& ips) override {
    if (closing_) return;
    if (!network_check_ || !resolving_ || result != ERR_NONE ||
        ips.size() != 1 || ips.front() != "127.0.0.1") {
      control_.Send("network-error");
      Close(false);
      return;
    }
    resolving_ = false;
    if (!control_.Send("network-reply " + std::to_string(++replies_))) {
      Close(false);
    }
    next_check_ = GetTickCount64() + 1000;
  }

  void Execute() override {
    if (closing_ || (!browser_ && !service_only_)) {
      return;
    }
    qa::Command packet{};
    const char command = control_.Poll(workbench_root_.empty() ? nullptr : &packet);
    if (network_check_) {
      // No controller commands, including navigation, are valid here.
      const auto now = GetTickCount64();
      if (command || now - last_heartbeat_ > 10000) {
        Close(false);
        return;
      }
      if (service_only_ && !next_check_) {
        if (!control_.Send("service-ready")) return Close(false);
        next_check_ = now + 1000;
      }
      if (offscreen_ && blank_ && !next_check_ && offscreen_->BlankPainted()) {
        next_check_ = now + 1000;
      }
      if ((service_only_ || blank_) && next_check_ && !resolving_ && now >= next_check_) {
        if (replies_ == 5) {
          Close(control_.Send("network-complete"));
          return;
        }
        resolving_ = true;
        CefRequestContext::GetGlobalContext()->ResolveHost("https://127.0.0.1", this);
      }
    } else if (command == 'H') {
      if (!control_.Send("heartbeat")) {
        Close(false);
        return;
      }
      last_heartbeat_ = GetTickCount64();
    } else if (GetTickCount64() - last_heartbeat_ > 10000) {
      control_.Send("heartbeat-expired");
      Close(false);
      return;
    } else if (command == 'F' && blank_ && !released_ &&
               (!offscreen_ || offscreen_->BeginDocument())) {
      released_ = true;
      browser_->GetMainFrame()->LoadURL(fixture_);
    } else if (command == 'I' && offscreen_ && loaded_ && painted_) {
      if (!offscreen_->Input(browser_->GetHost())) Close(false);
    } else if (command == 'W' && input_ack_ && offscreen_ && offscreen_->Complete()) {
      if (!workbench_) {
        browser_->GetHost()->SetFocus(false);
        browser_->GetHost()->WasHidden(true);
        workbench_ = new qa::Workbench(
            [this](const std::string& line) { return control_.Send(line); },
            [this](const void* pixels) { return qa::StoreFrame(workbench_root_, pixels); });
      }
      if (!workbench_->Dispatch(packet)) Close(false);
    } else if (command == 'Q') {
      Close(loaded_ && painted_ && (!offscreen_ || (input_ack_ && offscreen_->Complete())));
    } else if (command != 0) {
      Close(false);
    }
    if (!closing_ && !CefPostDelayedTask(TID_UI, this, 10)) {
      Close(false);
    }
  }

  void OnBeforeClose(CefRefPtr<CefBrowser>) override {
    closing_ = true;
    browser_ = nullptr;
    closed_ = control_.Send("closed");
    CefQuitMessageLoop();
  }

  bool Complete() const { return valid_ && (service_only_ || closed_); }

 private:
  void Close(bool valid) {
    if (service_only_ && !closing_) {
      valid_ = valid;
      closing_ = true;
      CefQuitMessageLoop();
      return;
    }
    if (browser_ && !closing_) {
      valid_ = valid;
      closing_ = true;
      if (workbench_) {
        auto owner = browser_;
        workbench_->Shutdown([owner] { owner->GetHost()->CloseBrowser(true); });
      } else {
        browser_->GetHost()->CloseBrowser(true);
      }
    }
  }

  qa::Control& control_;
  const std::wstring cache_;
  const std::wstring startup_;
  const bool d3d11_on_12_;
  const bool service_only_;
  const bool network_check_;
  tao_browser::WindowsNetworkPolicy network_;
  bool resolving_ = false;
  int replies_ = 0;
  ULONGLONG next_check_ = 0;
  CefRefPtr<qa::Offscreen> offscreen_;
  CefRefPtr<qa::Workbench> workbench_;
  std::wstring workbench_root_;
  bool input_ack_ = false;
  ULONGLONG last_heartbeat_ = GetTickCount64();
  CefRefPtr<CefBrowser> browser_;
  std::string fixture_;
  bool blank_ = false;
  std::atomic_bool released_{false};
  bool loaded_ = false;
  bool painted_ = false;
  bool closing_ = false;
  bool valid_ = false;
  bool closed_ = false;

  IMPLEMENT_REFCOUNTING(Client);
};

}  // namespace

CEF_BOOTSTRAP_EXPORT int RunWinMain(HINSTANCE instance, LPWSTR, int,
                                    void* sandbox_info,
                                    cef_version_info_t* version) {
  if (!sandbox_info || !Compatible(version)) {
    return 80;
  }
  CefMainArgs args(instance);
#if defined(TAO_SIGNED_ENGINE)
  const int code = CefExecuteProcess(args, new tao_browser::WindowsRenderer(), sandbox_info);
#else
  const int code = CefExecuteProcess(args, nullptr, sandbox_info);
#endif
  if (code >= 0) {
    return code;
  }
  qa::Control control;
  auto command = CefCommandLine::CreateCommandLine();
  command->InitFromString(GetCommandLineW());
  if (command->HasSwitches() || command->HasArguments() ||
      !control.Connect() ||
      !control.Send("bootstrap " CEF_VERSION " " CEF_SANDBOX_COMPAT_HASH)) {
    return 81;
  }
  command = nullptr;
  const auto root = qa::ReadRunDirectory();
  const auto surface = qa::ReadSurface();
  if (root.empty() || surface == qa::Surface::Invalid ||
      (qa::IsolatedStartup(surface) &&
       !qa::OrdinaryPath(root + L"\\network-startup", true))) {
    control.Send("profile-error 1");
    return 84;
  }
#if defined(TAO_SIGNED_ENGINE)
  if (surface == qa::Surface::Engine || surface == qa::Surface::Relay) {
    return qa::RunSignedEngine(args, sandbox_info, control, root, surface == qa::Surface::Relay);
  }
#endif
  const auto profile = root + L"\\profile";
  const auto cache = profile + L"\\Default";
  CefSettings settings;
  settings.command_line_args_disabled = true;
  settings.windowless_rendering_enabled = qa::OffscreenSurface(surface);
  CefString(&settings.root_cache_path) = profile;
  CefString(&settings.cache_path) = cache;
  CefString(&settings.log_file) = root + L"\\cef.log";
  CefString(&settings.locale) = "en-US";
  CefRefPtr<Client> client(new Client(control, cache, root, surface));
  if (!CefInitialize(args, settings, client.get(), sandbox_info)) {
    control.Send("initialize-error " + std::to_string(CefGetExitCode()));
    return 82;
  }
  CefRunMessageLoop();
  const bool complete = client->Complete();
  client = nullptr;
  CefShutdown();
  return control.Send("shutdown") && complete ? 0 : 83;
}
