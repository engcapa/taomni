#include "include/cef_app.h"
#include "include/cef_parser.h"
#include "include/cef_sandbox_win.h"
#include "include/cef_task.h"
#include "include/cef_version.h"
#include "../engine.h"
#include "../windows_relay.h"
#include "../windows_renderer.h"
#include "control.h"
#include <atomic>
#include <cstring>
#include <string_view>

#if !defined(CEF_USE_BOOTSTRAP) || !defined(_M_X64) || CEF_API_VERSION != 15800
#error "The Windows candidate requires the pinned CEF 158 x64 sandbox bootstrap."
#endif

namespace tao_browser::bootstrap {
namespace {
bool Compatible(const cef_version_info_t* v) {
  auto match = [](const char* value, const char* expected) {
    return value && std::strcmp(value, expected) == 0;
  };
  return v && v->size == sizeof(*v) && !v->libcef_path && !v->installer_error_code &&
         v->cef_version_major == 158 && v->cef_version_minor == 0 && v->cef_version_patch == 7 &&
         v->cef_commit_number == CEF_COMMIT_NUMBER && v->chrome_version_major == CHROME_VERSION_MAJOR &&
         v->chrome_version_minor == CHROME_VERSION_MINOR && v->chrome_version_build == CHROME_VERSION_BUILD &&
         v->chrome_version_patch == CHROME_VERSION_PATCH &&
         !std::memcmp(v->sandbox_compat_hash, CEF_SANDBOX_COMPAT_HASH, 17) &&
         match(cef_api_hash(CEF_API_VERSION, 0), CEF_API_HASH_PLATFORM) &&
         match(cef_api_hash(CEF_API_VERSION, 2), CEF_COMMIT_HASH) &&
         match(cef_api_hash(CEF_API_VERSION, 3), CEF_SANDBOX_COMPAT_HASH) &&
         match(cef_version_full(), CEF_VERSION) && cef_api_version() == CEF_API_VERSION;
}

// The verified host chooses an immutable scope before the first document.
// A fixture cannot navigate into the Internet scope (or vice versa).
constexpr uint32_t kPublicWeb = 0xffffffffu;

bool WebUrl(std::string_view url) {
  return url.starts_with("https://") || url.starts_with("http://");
}

class Installed final {
 public:
  int Run(const CefMainArgs& args, void* sandbox) {
    if (!control_.Attach(false) || !session_.Attach(true) || !control_.Signal('B')) return 81;
    const auto until = GetTickCount64() + 5000;
    std::array<uint32_t, 4> fields{};
    std::string root, cache, startup;
    if (!control_.Bytes(fields.data(), sizeof(fields), until) || fields[0] != 15807 ||
        fields[1] > 0x7fffffff || fields[2] > 65535 || fields[2] < 1024 ||
        (fields[3] != kPublicWeb && (fields[3] < 1024 || fields[3] > 65535)) ||
        !control_.Text(root, 1024, until) || !control_.Text(cache, 1024, until) ||
        !control_.Text(startup, 1024, until) || !control_.Text(first_, 8192, until) ||
        root.empty() || startup.empty() || startup == root ||
        (!cache.empty() && !cache.starts_with(root + "\\"))) return 82;
    revision_ = fields[1];
    relay_port_ = static_cast<uint16_t>(fields[2]);
    public_web_ = fields[3] == kPublicWeb;
    if (!public_web_) {
      prefix_ = (first_.starts_with("https://") ? "https://127.0.0.1:" :
                 "http://document.taomni.test:") + std::to_string(fields[3]) + "/";
    }
    if (!InScope(first_)) return 83;
    EngineLease lease;
    lease.root_cache = root;
    lease.tools = true;
    lease.route.directory = cache;
    lease.route.ephemeral = cache.empty();
    lease.route.kind = Route::Kind::AuthenticatedRelay;
    lease.route.relay_port = relay_port_;
    lease.network_startup = startup;
    lease.public_web = public_web_;
    lease.loopback_only = !public_web_;
    lease.local_workbench = !public_web_;
    lease.compact_gpu_directory = true;
    lease.network = WindowsNetworkSandbox::StandardAppContainer;
    lease.angle = WindowsAngle::D3D11;
    lease.route.current = lease.qualified = [this] { return Live(); };
    lease.network_verified = [this](WindowsNetworkSandbox policy) {
      return policy == WindowsNetworkSandbox::StandardAppContainer && Check(false);
    };
    lease.graphics_verified = [this](WindowsAngle angle) {
      return angle == WindowsAngle::D3D11 && Check(true);
    };
    lease.child_launch = [this](Role role) {
      switch (role) {
        case Role::Gpu: return control_.Signal('g');
        case Role::Network: return control_.Signal('n');
        case Role::Renderer: return control_.Signal('r');
        case Role::Storage: return control_.Signal('s');
        default: return false;
      }
    };
    lease.take = [this](uint32_t id, Services& services, std::string& target,
                        std::function<bool(uint64_t)>& current) {
      if (!Live() || !gpu_ || !id || id != last_ + 1) return false;
      if (id == 1) {
        target = first_;
      } else {
        uint32_t reserved = 0;
        const auto deadline = GetTickCount64() + 150;
        if (!control_.Bytes(&reserved, sizeof(reserved), deadline) || reserved != id ||
            !control_.Text(target, 8192, deadline)) return false;
      }
      if (!InScope(target)) return false;
      last_ = id;
      current = [this](uint64_t value) { return value == revision_ && Live(); };
      services.current = [this] { return Live(); };
      services.request = [this](const std::string& url, const std::string& method, bool, bool) {
        if (!Live() || !InScope(url)) return false;
        if (method == "GET") return true;
        return public_web_ && (method == "HEAD" || method == "OPTIONS" || method == "POST" ||
            method == "PUT" || method == "PATCH" || method == "DELETE");
      };
      if (relay_port_) services.proxy_auth = [this](const std::string& host, int port,
          const std::string& realm, const std::string& scheme, CefRefPtr<CefAuthCallback> callback) {
        return callback && Live() && proxy_.Challenge(true, host, port, realm, scheme,
            [&](std::string_view user, std::string_view password) {
              if (!Live()) return false;
              callback->Continue(CefString(std::string(user)), CefString(std::string(password)));
              return true;
            });
      };
      services.navigation = [](uint64_t, const std::string&, bool, bool, bool) {};
      services.load_error = [this](int code) {
        if (!control_.LoadError(code)) failed_ = true;
      };
      services.failure = [this](const std::string& reason) {
        if (reason != "navigation" && !control_.Signal('X')) failed_ = true;
      };
      services.closed = [this] { if (!control_.Signal('C')) failed_ = true; };
      return true;
    };
    const int status = RunEngine(args, sandbox, std::move(lease));
    if (status) return status;
    return control_.Signal('Q') ? 0 : 84;
  }

 private:
  bool InScope(const std::string& url) const {
    // Page::Allowed validates the parsed scheme and credentials. The
    // authenticated host checks the exact destination on every connection.
    return public_web_ ? WebUrl(url) : !prefix_.empty() && url.starts_with(prefix_);
  }
  bool Live() const { return !failed_ && control_.Live() && session_.Live(); }
  bool Check(bool gpu) {
    auto& done = gpu ? gpu_ : network_;
    if (!Live()) return false;
    if (done.load()) return true;
    if (!CefCurrentlyOn(TID_UI) || !control_.Signal(gpu ? 'G' : 'N')) return false;
    const auto deadline = GetTickCount64() + 4500;
    char verdict = 0;
    if (!control_.Bytes(&verdict, 1, deadline) || verdict != (gpu ? 'G' : 'N')) {
      failed_ = true;
      return false;
    }
    if (gpu && relay_port_) {
      WindowsRelay::Packet packet{};
      const bool bound = control_.Bytes(packet.data(), static_cast<DWORD>(packet.size()), deadline) &&
                         proxy_.Bind(relay_port_, packet);
      SecureZeroMemory(packet.data(), packet.size());
      if (!bound) {
        failed_ = true;
        return false;
      }
    }
    done = true;
    return true;
  }

  Pipe control_, session_;
  std::atomic<bool> network_{false}, gpu_{false}, failed_{false};
  WindowsRelay proxy_;
  uint16_t relay_port_ = 0;
  bool public_web_ = false;
  uint32_t last_ = 0, revision_ = 0;
  std::string first_, prefix_;
};
}  // namespace
}  // namespace tao_browser::bootstrap

CEF_BOOTSTRAP_EXPORT int RunWinMain(HINSTANCE instance, LPWSTR, int, void* sandbox,
                                    cef_version_info_t* version) {
  using namespace tao_browser;
  if (!sandbox || !bootstrap::Compatible(version)) return 80;
  CefMainArgs args(instance);
  // Installed::Run requires a nonzero authenticated relay for every lease.
  const int code = CefExecuteProcess(
      args, new WindowsRenderer(WindowsRenderer::Routing::Installed), sandbox);
  if (code >= 0) return code;
  auto command = CefCommandLine::CreateCommandLine();
  command->InitFromString(GetCommandLineW());
  if (command->HasSwitches() || command->HasArguments()) return 85;
  command = nullptr;
  return bootstrap::Installed().Run(args, sandbox);
}
