#include "include/cef_app.h"
#include "include/cef_version.h"
#include "posix_channel.h"
#include "qa_workbench.h"
#include "../windows/qa_services.h"
#include "../../../../src-tauri/plugins/tao-browser/native/child_policy.h"

#include <chrono>
#include <cstdio>
#include <climits>
#include <string_view>

#ifdef __APPLE__
bool MacQuitRequested();
#else
#include "../linux/network_policy.h"
#endif

namespace qa::surface {
static_assert(std::string_view(CEF_COMMIT_HASH) == "89004482e7003e635a6178275ac8c294c1512103");
static_assert(CEF_API_VERSION == 15800);
using Clock = std::chrono::steady_clock;

class App final : public CefApp,
                  public CefBrowserProcessHandler,
                  public CefClient,
                  public CefLifeSpanHandler,
                  public CefLoadHandler,
#ifdef TAO_BLANK_ONLY
                  public CefRequestHandler,
#endif
                  public CefRenderHandler,
                  public CefTask {
 public:
  explicit App(Link& link) : link_(link) {}

  CefRefPtr<CefBrowserProcessHandler> GetBrowserProcessHandler() override { return this; }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefRenderHandler> GetRenderHandler() override { return this; }

#ifdef TAO_BLANK_ONLY
  CefRefPtr<CefRequestHandler> GetRequestHandler() override { return this; }

  bool OnBeforeBrowse(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, CefRefPtr<CefRequest> request,
                      bool, bool redirect) override {
    return !frame || !frame->IsMain() || redirect || !request || request->GetURL() != "about:blank";
  }

  CefRefPtr<CefResourceRequestHandler> GetResourceRequestHandler(
      CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, CefRefPtr<CefRequest>, bool, bool,
      const CefString&, bool& disable) override {
    disable = true;
    return nullptr;
  }

  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus status, int code,
                                 const CefString&) override {
    link_.Send("renderer-exit " + std::to_string(static_cast<int>(status)) + " " + std::to_string(code));
    Stop(false);
  }

  void OnLoadError(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, ErrorCode code,
                   const CefString&, const CefString&) override {
    if (frame && frame->IsMain()) link_.Send("load-error " + std::to_string(static_cast<int>(code)));
  }
#endif

  void OnBeforeCommandLineProcessing(const CefString& type, CefRefPtr<CefCommandLine> args) override {
    if (!type.empty()) return;
    for (auto flag : {"disable-background-networking", "disable-component-update",
                      "no-first-run", "no-proxy-server", "disable-software-rasterizer",
                      "disable-webgl", "disable-webgl2", "disable-3d-apis"}) {
      args->AppendSwitch(flag);
    }
    args->AppendSwitchWithValue("host-resolver-rules", "MAP * ~NOTFOUND");
#ifdef TAO_CPU_BLANK
    args->AppendSwitchWithValue("use-gl", "disabled");
    args->AppendSwitch("disable-gpu-compositing");
    args->AppendSwitch("disable-gpu-rasterization");
#else
    args->AppendSwitchWithValue("use-gl", "angle");
#endif
#ifdef __APPLE__
    args->AppendSwitch("disable-notifications");
    const auto disabled = args->GetSwitchValue("disable-features").ToString();
    std::string restricted = disabled.empty() ? "NativeNotifications" : disabled + ",NativeNotifications";
#ifdef TAO_BLANK_ONLY
    // The disposable about:blank profile has no login keychain or user
    // to answer a Keychain prompt during Chromium's async initialization.
    args->AppendSwitch("use-mock-keychain");
    // This disposable QA app has no in-place updater. Avoid an external
    // hard link to its executable. Code signatures are still mandatory.
    restricted += ",MacAppCodeSignClone";
#endif
    args->AppendSwitchWithValue("disable-features", restricted);
#ifndef TAO_CPU_BLANK
    args->AppendSwitchWithValue("use-angle", "metal");
#endif
#else
    const auto disabled = args->GetSwitchValue("disable-features").ToString();
    const auto enabled = args->GetSwitchValue("enable-features").ToString();
    auto features = network_features(enabled, disabled);
    auto restricted = without_webgpu(enabled, disabled);
    if (!features || !restricted) _exit(75);
    args->AppendSwitchWithValue("enable-features", *features);
    args->AppendSwitchWithValue("disable-features", *restricted);
    args->AppendSwitch("no-unsandboxed-zygote");
    args->AppendSwitch("gpu-sandbox-start-early");
    args->AppendSwitchWithValue("gpu-sandbox-failures-fatal", "yes");
    args->AppendSwitchWithValue("ozone-platform", "headless");
#ifndef TAO_CPU_BLANK
    args->AppendSwitchWithValue("use-angle", "gl");
#endif
#endif
  }

  void OnBeforeChildProcessLaunch(CefRefPtr<CefCommandLine> args) override {
    const auto type = args->GetSwitchValue("type");
    const auto service = args->GetSwitchValue("utility-sub-type");
    const auto sandbox = args->GetSwitchValue("service-sandbox-type");
    for (auto flag : {"no-sandbox", "disable-gpu-sandbox", "in-process-gpu", "disable-web-security",
                      "no-zygote-sandbox", "single-process", "remote-debugging-port", "remote-debugging-pipe"}) {
      if (args->HasSwitch(flag)) {
        link_.Send("refused switch");
        _exit(76);
      }
    }
    const char* event = nullptr;
    using tao_browser::Role;
    switch (tao_browser::ChildRole(type.ToString(), service.ToString(), sandbox.ToString())) {
      case Role::Renderer: event = "launch renderer"; break;
      case Role::Gpu: event = "launch gpu"; break;
      case Role::Zygote: event = "launch zygote"; break;
      case Role::Network: event = "launch network"; break;
      case Role::Storage: event = "launch storage"; break;
      case Role::Refused: break;
    }
    if (!event || sandbox == "none") {
      const char* reason = "refused type";
      if (type == "utility") reason = qa::RefusedServiceEvent(service.ToString());
      if (service == "network.mojom.NetworkService") reason = "refused network";
      if (service == "storage.mojom.StorageService")
        reason = sandbox.empty() ? "refused storage-empty" : "refused storage";
      if (sandbox == "none") link_.Send("refused unsandboxed");
#if defined(TAO_BLANK_ONLY) && defined(__APPLE__)
      // Only a numeric lookup key crosses the channel. The controller
      // resolves it against identifiers in the pinned framework itself.
      if (type == "utility" && std::string_view(reason) == "launch other-utility") {
        uint64_t key = 0;
        for (unsigned char c : service.ToString()) key = 131 * key + c;
        link_.Send("service-key " + std::to_string(key));
      }
#endif
      link_.Send(reason);
      _exit(77);
    }
    if (!link_.Send(event)) _exit(78);
  }

  void OnContextInitialized() override {
    CefWindowInfo window;
    window.SetAsWindowless({});
    window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    CefBrowserSettings settings;
    settings.background_color = CefColorSetARGB(255, 255, 255, 255);
    if (!CefBrowserHost::CreateBrowser(window, this, "about:blank", settings,
                                       nullptr, nullptr)) CefQuitMessageLoop();
  }

  void OnAfterCreated(CefRefPtr<CefBrowser> browser) override {
    probe_ = browser;
#ifdef TAO_BLANK_ONLY
    link_.Send("created");
#endif
    heartbeat_ = Clock::now();
    Execute();
  }

  void GetViewRect(CefRefPtr<CefBrowser>, CefRect& rect) override {
    rect = CefRect(0, 0, 800, 500);
  }

  bool GetScreenInfo(CefRefPtr<CefBrowser>, CefScreenInfo& screen) override {
    screen.device_scale_factor = 1;
    screen.available_rect = screen.rect = CefRect(0, 0, 800, 500);
    return true;
  }

  void OnLoadEnd(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, int) override {
    if (frame->IsMain() && frame->GetURL() == "about:blank") {
#ifdef TAO_BLANK_ONLY
      link_.Send("loaded-blank");
#endif
      loaded_ = true;
      probe_->GetHost()->Invalidate(PET_VIEW);
    }
  }

  void OnPaint(CefRefPtr<CefBrowser>, PaintElementType type, const RectList&,
               const void* pixels, int width, int height) override {
#ifdef TAO_BLANK_ONLY
    if (!reported_ && type == PET_VIEW && pixels) {
      reported_ = true;
      link_.Send("view-size " + std::to_string(width) + " " + std::to_string(height));
    }
#endif
    if (painted_ || !loaded_ || type != PET_VIEW || !pixels || width != 800 || height != 500) return;
    const auto* data = static_cast<const uint32_t*>(pixels);
    if (std::all_of(data, data + width * height, [](uint32_t p) { return p == 0xffffffffU; })) {
      if (!Link::Publish(pixels)) {
        link_.Send("publish-error");
        return Stop(false);
      }
      painted_ = link_.Send("blank");
      if (!painted_) Stop(false);
#ifdef TAO_BLANK_ONLY
    } else if (!nonwhite_) {
      nonwhite_ = true;
      link_.Send("nonwhite");
#endif
    }
  }

  void Execute() override {
#if defined(__APPLE__) && defined(TAO_BLANK_ONLY)
    if (closed_) {
      std::fprintf(stderr, "TAO_TRACE CefQuitMessageLoop enter\n");
      CefQuitMessageLoop();
      std::fprintf(stderr, "TAO_TRACE CefQuitMessageLoop return\n");
      return;
    }
#endif
    if (stopping_) return;
#ifdef __APPLE__
    if (MacQuitRequested()) return Stop(false);
#endif
    Command command{};
    const auto op = link_.Poll(command);
    if (Clock::now() - heartbeat_ >= std::chrono::seconds(10)) return Stop(false);
    if (op == 'H') {
      heartbeat_ = Clock::now();
      if (!link_.Send("heartbeat")) return Stop(false);
      acknowledged_ = painted_;
#ifdef TAO_BLANK_ONLY
    } else if (op) {
      return Stop(op == 'Q' && acknowledged_);
#else
    } else if (op == 'F' && acknowledged_ && !workbench_) {
      probe_->GetHost()->WasHidden(true);
      workbench_ = new Workbench([this](const std::string& event) { return link_.Send(event); },
                                 Link::Publish);
      if (!link_.Send("released")) return Stop(false);
    } else if (op == 'W' && workbench_) {
      if (!workbench_->Dispatch(command)) return Stop(false);
    } else if (op) {
      return Stop(op == 'Q' && workbench_);
#endif
    }
    if (!CefPostDelayedTask(TID_UI, this, 10)) Stop(false);
  }

  void OnBeforeClose(CefRefPtr<CefBrowser>) override {
    std::fprintf(stderr, "TAO_TRACE OnBeforeClose id=%d\n", probe_->GetIdentifier());
    probe_ = nullptr;
    completed_ = stopping_ && valid_ && link_.Send("closed");
#if defined(__APPLE__) && defined(TAO_BLANK_ONLY)
    // Unwind the AppKit close callback before ending the browser loop.
    closed_ = true;
    if (CefPostTask(TID_UI, this)) return;
    completed_ = false;
#endif
    CefQuitMessageLoop();
  }

  bool Complete() const { return completed_; }

 private:
  void Stop(bool valid) {
    if (stopping_) return;
    stopping_ = true;
    valid_ = valid;
    auto close = [owner = probe_] { owner->GetHost()->CloseBrowser(true); };
    if (workbench_) workbench_->Shutdown(close);
    else {
      std::fprintf(stderr, "TAO_TRACE CloseBrowser id=%d\n", probe_->GetIdentifier());
      close();
    }
  }

  Link& link_;
  Clock::time_point heartbeat_;
  CefRefPtr<CefBrowser> probe_;
  CefRefPtr<Workbench> workbench_;
  bool loaded_ = false, painted_ = false, acknowledged_ = false;
#ifdef TAO_BLANK_ONLY
  bool reported_ = false, nonwhite_ = false;
#ifdef __APPLE__
  bool closed_ = false;
#endif
#endif
  bool stopping_ = false, valid_ = false, completed_ = false;

  IMPLEMENT_REFCOUNTING(App);
};
}  // namespace qa::surface

int RunSurface(CefMainArgs& args) {
  qa::surface::Link link;
  char root[PATH_MAX]{};
  if (!link.Open() || !qa::surface::Link::BindOutput() || !getcwd(root, sizeof(root)) || mkdir("profile", 0700) ||
      !link.Send("bootstrap " CEF_VERSION)) return 80;
  CefSettings settings;
  settings.command_line_args_disabled = true;
  settings.windowless_rendering_enabled = true;
  settings.no_sandbox = false;
  CefString(&settings.root_cache_path) = std::string(root) + "/profile";
  CefString(&settings.log_file) = std::string(root) + "/cef.log";
  CefRefPtr<qa::surface::App> app(new qa::surface::App(link));
  if (!CefInitialize(args, settings, app.get(), nullptr)) return 81;
  CefRunMessageLoop();
  const bool completed = app->Complete();
  app = nullptr;
#if defined(__APPLE__) && defined(TAO_BLANK_ONLY)
  if (completed) link.Send("loop-ended");
#endif
  std::fprintf(stderr, "TAO_TRACE CefShutdown enter\n");
  CefShutdown();
  std::fprintf(stderr, "TAO_TRACE CefShutdown return\n");
  return completed && link.Send("shutdown") ? 0 : 82;
}
