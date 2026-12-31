// Signed Linux hardware diagnostic. Only about:blank, exactly three
// resize/paint handshakes, no document command or workbench implementation.
#if !defined(__linux__) || !defined(TAO_LINUX_IRIS) || !defined(TAO_BLANK_ONLY)
#error "Linux Iris blank-only target required"
#endif
#include "include/cef_app.h"
#include "include/cef_version.h"
#include "posix_channel.h"
#include "../linux/network_policy.h"
#include "../../../../src-tauri/plugins/tao-browser/native/child_policy.h"

#include <algorithm>
#include <chrono>
#include <climits>
#include <string_view>

namespace qa::surface {
static_assert(std::string_view(CEF_COMMIT_HASH) == "89004482e7003e635a6178275ac8c294c1512103");
static_assert(CEF_API_VERSION == 15800);
using Clock = std::chrono::steady_clock;

class FixedApp final : public CefApp,
                       public CefBrowserProcessHandler,
                       public CefClient,
                       public CefLifeSpanHandler,
                       public CefLoadHandler,
                       public CefRequestHandler,
                       public CefRenderHandler,
                       public CefTask {
 public:
  explicit FixedApp(Link& link) : link_(link) {}
  CefRefPtr<CefBrowserProcessHandler> GetBrowserProcessHandler() override { return this; }
  CefRefPtr<CefLifeSpanHandler> GetLifeSpanHandler() override { return this; }
  CefRefPtr<CefLoadHandler> GetLoadHandler() override { return this; }
  CefRefPtr<CefRenderHandler> GetRenderHandler() override { return this; }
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

  void OnRenderProcessTerminated(CefRefPtr<CefBrowser>, TerminationStatus, int, const CefString&) override {
    Stop(false);
  }

  void OnLoadError(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>, ErrorCode,
                   const CefString&, const CefString&) override {
    Stop(false);
  }

  void OnBeforeCommandLineProcessing(const CefString& type, CefRefPtr<CefCommandLine> args) override {
    if (!type.empty()) return;
    for (auto flag : {"disable-background-networking", "disable-component-update", "no-first-run",
                      "no-proxy-server", "disable-software-rasterizer", "disable-webgl", "disable-webgl2",
                      "disable-3d-apis", "no-unsandboxed-zygote", "gpu-sandbox-start-early"}) {
      args->AppendSwitch(flag);
    }
    // No video is permitted in this profile. Avoid opening a second DRM
    // client and transient VA-API threads before the GPU sandbox check.
    args->AppendSwitch("disable-accelerated-video-decode");
    args->AppendSwitchWithValue("host-resolver-rules", "MAP * ~NOTFOUND");
    const auto disabled = args->GetSwitchValue("disable-features").ToString();
    const auto enabled = args->GetSwitchValue("enable-features").ToString();
    auto features = network_features(enabled, disabled);
    auto restricted = without_webgpu(enabled, disabled);
    if (!features || !restricted) _exit(75);
    args->AppendSwitchWithValue("enable-features", *features);
    args->AppendSwitchWithValue("disable-features", *restricted);
    args->AppendSwitchWithValue("gpu-sandbox-failures-fatal", "yes");
    args->AppendSwitchWithValue("ozone-platform", "headless");
    args->AppendSwitchWithValue("use-gl", "angle");
    args->AppendSwitchWithValue("use-angle", "gl-egl");
  }

  void OnBeforeChildProcessLaunch(CefRefPtr<CefCommandLine> args) override {
    const auto type = args->GetSwitchValue("type");
    const auto service = args->GetSwitchValue("utility-sub-type");
    const auto sandbox = args->GetSwitchValue("service-sandbox-type");
    for (auto flag : {"no-sandbox", "disable-gpu-sandbox", "in-process-gpu", "disable-web-security",
                      "no-zygote-sandbox", "single-process", "remote-debugging-port", "remote-debugging-pipe",
                      "disable-gpu-compositing", "disable-gpu-rasterization", "disable-seccomp-filter-sandbox"}) {
      if (args->HasSwitch(flag)) _exit(76);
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
    if (!event || sandbox == "none" || !link_.Send(event)) _exit(77);
  }

  void OnContextInitialized() override {
    CefWindowInfo window;
    window.SetAsWindowless({});
    window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    CefBrowserSettings settings;
    settings.background_color = CefColorSetARGB(255, 255, 255, 255);
    if (!CefBrowserHost::CreateBrowser(window, this, "about:blank", settings, nullptr, nullptr))
      CefQuitMessageLoop();
  }

  void OnAfterCreated(CefRefPtr<CefBrowser> browser) override {
    if (probe_ || !link_.Send("created")) _exit(78);
    probe_ = browser;
    heartbeat_ = Clock::now();
    Execute();
  }

  void GetViewRect(CefRefPtr<CefBrowser>, CefRect& rect) override {
    rect = CefRect(0, 0, width_, 500);
  }

  bool GetScreenInfo(CefRefPtr<CefBrowser>, CefScreenInfo& screen) override {
    screen.device_scale_factor = 1;
    screen.available_rect = screen.rect = CefRect(0, 0, 1024, 768);
    return true;
  }

  void OnLoadEnd(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame, int) override {
    if (loaded_ || !frame->IsMain() || frame->GetURL() != "about:blank" || !link_.Send("loaded-blank"))
      return Stop(false);
    loaded_ = true;
    probe_->GetHost()->Invalidate(PET_VIEW);
  }

  void OnPaint(CefRefPtr<CefBrowser>, PaintElementType type, const RectList&,
               const void* pixels, int width, int height) override {
    if (!loaded_ || stopping_ || !awaiting_ || type != PET_VIEW || width != width_ || height != 500) return;
    const auto* data = static_cast<const uint32_t*>(pixels);
    if (!data || !std::all_of(data, data + width * height, [](uint32_t p) { return p == 0xffffffffU; }))
      return Stop(false);
    awaiting_ = false;
    if (!held_) {
      // The internal warm-up is deliberately a different size. Never
      // publish it or accept a queued callback as the requested frame.
      held_ = true;
      if (!link_.Send("paint-held")) Stop(false);
      return;
    }
    if (!paints_) {
      if (!Link::Publish(pixels) || !link_.Send("view-size 800 500") || !link_.Send("blank")) return Stop(false);
    } else if (!link_.Send("paint " + std::to_string(width) + " 500") || !link_.Send("heartbeat")) {
      return Stop(false);
    }
    ++paints_;
  }

  void Execute() override {
    if (stopping_) return;
    Command command{};
    const auto op = link_.Poll(command);
    if (Clock::now() - heartbeat_ >= std::chrono::seconds(10)) return Stop(false);
    if (op == 'F' && held_ && !awaiting_ && !paints_ && width_ == 768) {
      heartbeat_ = Clock::now();
      width_ = 800;
      awaiting_ = true;
      probe_->GetHost()->WasResized();
    } else if (op == 'H' && !awaiting_ && paints_ > 0 && paints_ <= 3) {
      heartbeat_ = Clock::now();
      awaiting_ = true;
      width_ = width_ == 800 ? 832 : 800;
      probe_->GetHost()->WasResized();
    } else if (op) {
      return Stop(op == 'Q' && !awaiting_ && paints_ == 4);
    }
    if (!CefPostDelayedTask(TID_UI, this, 10)) Stop(false);
  }

  void OnBeforeClose(CefRefPtr<CefBrowser>) override {
    probe_ = nullptr;
    completed_ = stopping_ && valid_ && link_.Send("closed");
    CefQuitMessageLoop();
  }

  bool Complete() const { return completed_; }

 private:
  void Stop(bool valid) {
    if (stopping_) return;
    stopping_ = true;
    valid_ = valid;
    if (probe_) probe_->GetHost()->CloseBrowser(true);
    else CefQuitMessageLoop();
  }

  Link& link_;
  Clock::time_point heartbeat_;
  CefRefPtr<CefBrowser> probe_;
  int width_ = 768, paints_ = 0;
  bool held_ = false;
  bool awaiting_ = true, loaded_ = false, stopping_ = false, valid_ = false, completed_ = false;
  IMPLEMENT_REFCOUNTING(FixedApp);
};
}  // namespace qa::surface

int RunSurface(CefMainArgs& args) {
  qa::surface::Link link;
  char root[PATH_MAX]{};
  if (!link.Open() || !qa::surface::Link::BindOutput() || !getcwd(root, sizeof(root)) || mkdir("profile", 0700) ||
      !link.Send("bootstrap " CEF_VERSION)) return 80;
  // The network broker can write only below these fresh leaf directories.
  // Fail on any pre-existing entry, including a link in the private profile.
  for (const char* directory : {"profile/Default", "profile/Default/Cache",
                                "profile/Default/Cache/Cache_Data", "profile/Default/Shared Dictionary",
                                "profile/Default/Shared Dictionary/cache"}) {
    if (mkdir(directory, 0700) != 0) return 80;
  }
  CefSettings settings;
  settings.command_line_args_disabled = true;
  settings.windowless_rendering_enabled = true;
  settings.no_sandbox = false;
  CefString(&settings.root_cache_path) = std::string(root) + "/profile";
  CefString(&settings.log_file) = std::string(root) + "/cef.log";
  CefRefPtr<qa::surface::FixedApp> app(new qa::surface::FixedApp(link));
  if (!CefInitialize(args, settings, app.get(), nullptr)) return 81;
  CefRunMessageLoop();
  const bool completed = app->Complete();
  app = nullptr;
  CefShutdown();
  return completed && link.Send("shutdown") ? 0 : 82;
}
