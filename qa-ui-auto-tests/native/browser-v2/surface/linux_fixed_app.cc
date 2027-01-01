// Signed Linux hardware diagnostic. Only about:blank, exactly three
// resize/paint handshakes, no document command or workbench implementation.
#if !defined(__linux__) || !defined(TAO_LINUX_IRIS) || !defined(TAO_BLANK_ONLY)
#error "Linux Iris blank-only target required"
#endif
#include "include/cef_app.h"
#include "include/cef_version.h"
#include "posix_channel.h"
#include "../linux/iris/browser_lock.h"
#include "../linux/iris/client_link.h"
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
  explicit FixedApp(iris::ClientLink& link) : link_(link) {}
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
    window.external_begin_frame_enabled = true;
    window.runtime_style = CEF_RUNTIME_STYLE_ALLOY;
    CefBrowserSettings settings;
    settings.background_color = CefColorSetARGB(255, 255, 255, 255);
    if (!CefBrowserHost::CreateBrowser(window, this, "about:blank", settings, nullptr, nullptr))
      CefQuitMessageLoop();
  }

  void OnAfterCreated(CefRefPtr<CefBrowser> browser) override {
    if (probe_ || !link_.Send("created")) _exit(78);
    probe_ = browser;
    probe_->GetHost()->WasHidden(true);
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
  }

  void OnPaint(CefRefPtr<CefBrowser>, PaintElementType type, const RectList&,
               const void* pixels, int width, int height) override {
    if (stopping_) return;
    if (!enabled_ || !locked_ || !loaded_) {
      link_.Send("premature-paint");
      return Stop(false);
    }
    if (type != PET_VIEW || !pixels || height != 500 || (!paints_ && width != 800)) return Stop(false);
    if (!awaiting_ || width != width_) return;
    const auto* data = static_cast<const uint32_t*>(pixels);
    if (!data || !std::all_of(data, data + width * height, [](uint32_t p) { return p == 0xffffffffU; }))
      return Stop(false);
    awaiting_ = false;
    if (!paints_) {
      if (!Link::Publish(pixels) || !link_.Send("view-size 800 500") || !link_.Send("blank")) return Stop(false);
    } else if (!link_.Send("paint " + std::to_string(width) + " 500") || !link_.Send("heartbeat")) {
      return Stop(false);
    }
    ++paints_;
  }

  void Execute() override {
    if (stopping_) return;
    const auto op = link_.Poll();
    if (Clock::now() - heartbeat_ >= std::chrono::seconds(10)) return Stop(false);
    // First heartbeat seals the browser after the controller has retired
    // the zygotes. No frame until a fresh full census authorizes F.
    if (op == 'H' && loaded_ && !locked_) {
      if (!iris::browser::lock() || !link_.Send("browser-locked")) return Stop(false);
      heartbeat_ = Clock::now();
      locked_ = true;
    } else if (op == 'F' && locked_ && !enabled_) {
      if (!link_.Send("frame-enabled")) return Stop(false);
      heartbeat_ = Clock::now();
      enabled_ = awaiting_ = true;
      probe_->GetHost()->WasHidden(false);
      probe_->GetHost()->WasResized();
      probe_->GetHost()->Invalidate(PET_VIEW);
    } else if (op == 'H' && !awaiting_ && paints_ > 0 && paints_ <= 3) {
      heartbeat_ = Clock::now();
      awaiting_ = true;
      width_ = width_ == 800 ? 832 : 800;
      probe_->GetHost()->WasResized();
    } else if (op) {
      return Stop(op == 'Q' && !awaiting_ && paints_ == 4);
    }
    if (awaiting_ && !stopping_) probe_->GetHost()->SendExternalBeginFrame();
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

  iris::ClientLink& link_;
  Clock::time_point heartbeat_;
  CefRefPtr<CefBrowser> probe_;
  int width_ = 800, paints_ = 0;
  bool locked_ = false, enabled_ = false;
  bool awaiting_ = false, loaded_ = false, stopping_ = false, valid_ = false, completed_ = false;
  IMPLEMENT_REFCOUNTING(FixedApp);
};
}  // namespace qa::surface

int RunSurface(CefMainArgs& args) {
  qa::surface::Link output;
  qa::iris::ClientLink link;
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
