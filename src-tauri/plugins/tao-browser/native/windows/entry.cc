#include "include/cef_app.h"
#include "include/cef_parser.h"
#include "include/cef_sandbox_win.h"
#include "include/cef_task.h"
#include "include/cef_version.h"
#include "../engine.h"
#include "../bootstrap.h"
#include "../web_policy.h"
#include "../windows_relay.h"
#include "../windows_renderer.h"
#include "control.h"
#include "diagnostic.h"
#include <atomic>
#include <cstring>
#include <string_view>

#if !defined(CEF_USE_BOOTSTRAP) || (!defined(_M_X64) && !defined(_M_ARM64)) || CEF_API_VERSION != 15800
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

class Installed final {
 public:
  int Run(const CefMainArgs& args, void* sandbox) {
    if (!control_.Attach(false) || !session_.Attach(true) || !control_.Signal('B')) return 81;
    EngineLease lease;
    if (!Configure(lease, GetTickCount64() + 5000)) return 82;
    if (lease.diagnostic)
      return Diagnostic(control_, session_).Run(args, sandbox, std::move(lease));
    if (!InScope(first_)) return 83;
    lease.tools = true;
    lease.route.ordinary_web = public_web_;
    lease.web_downloads = public_web_;
    lease.devices = public_web_;
    lease.route.worker_active = [this] { return active_.load() && Live(); };
    lease.admit = [this] { return network_ && gpu_ && Live(); };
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
        case Role::Audio: return public_web_ && control_.Signal('a');
        case Role::Video: return public_web_ && control_.Signal('v');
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
      ++active_;
      current = [this](uint64_t value) { return value == revision_ && Live(); };
      services.current = [this] { return Live(); };
      services.request = [this](const std::string& url, const std::string& method, bool nav, bool main) {
        return Live() && (public_web_ ? BrowserRequest(url, method, nav, main)
                                     : method == "GET" && InScope(url));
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
      services.closed = [this] {
        if (!active_.fetch_sub(1) || !control_.Signal('C')) failed_ = true;
      };
      return true;
    };
    const int status = RunEngine(args, sandbox, std::move(lease));
    if (status) return status;
    return control_.Signal('Q') ? 0 : 84;
  }

 private:
  bool Configure(EngineLease& lease, ULONGLONG until) {
    uint32_t magic = 0;
    if (!control_.Bytes(&magic, sizeof(magic), until)) return false;
    std::string startup;
    if (magic == 15807) {
      // The old wire version belongs only to the signed loopback fixtures.
      // A zero port or a public scope cannot upgrade it to a native route.
      std::array<uint32_t, 3> fields{};
      std::string root, cache;
      if (!control_.Bytes(fields.data(), sizeof(fields), until) ||
          fields[0] > 0x7fffffff || fields[1] > 65535 || fields[1] < 1024 ||
          fields[2] < 1024 || fields[2] > 65535 ||
          !control_.Text(root, 1024, until) || !control_.Text(cache, 1024, until) ||
          !control_.Text(startup, 1024, until) || !control_.Text(first_, 8192, until) ||
          root.empty() || startup.empty() || startup == root ||
          (!cache.empty() && !cache.starts_with(root + "\\"))) return false;
      revision_ = fields[0];
      relay_port_ = static_cast<uint16_t>(fields[1]);
      prefix_ = (first_.starts_with("https://") ? "https://127.0.0.1:" :
                 "http://document.taomni.test:") + std::to_string(fields[2]) + "/";
      lease.root_cache = root;
      lease.route.directory = cache;
      lease.route.ephemeral = cache.empty();
      lease.route.kind = Route::Kind::AuthenticatedRelay;
      lease.route.relay_port = relay_port_;
    } else {
      Bootstrap config;
      if (magic != 0x334f4154 || !config.Decode([&](void* data, size_t size) {
        if (magic) {
          if (size != 28) return false;
          std::memcpy(data, &magic, sizeof(magic));
          data = static_cast<unsigned char*>(data) + sizeof(magic);
          size -= sizeof(magic);
          magic = 0;
        }
        return size <= 8192 && control_.Bytes(data, static_cast<DWORD>(size), until);
      }) || !control_.Text(startup, 1024, until) ||
          startup.empty() || startup == config.root ||
          !control_.Attest(config.ids.data(), sizeof(config.ids))) return false;
      if (config.diagnostic) {
        // No ordinary launch can enter this branch, including an ephemeral
        // OSR tab. This requires a second, mode-specific exchange.
        if (!AuthorizeDiagnostic(control_, session_, config, until)) return false;
        lease.diagnostic = true;
      } else {
        public_web_ = true;
      }
      first_ = config.first;
      revision_ = config.revision;
      relay_port_ = config.relay;
      lease.root_cache = config.root;
      lease.route.directory = config.cache;
      lease.route.controls = config.controls;
      lease.route.ephemeral = config.ephemeral;
      lease.route.policy = config.restricted ? Route::Policy::RestrictedFixture
                                             : Route::Policy::ChromeDefault;
      switch (config.kind) {
        case Bootstrap::Kind::NativeDirect:
          lease.route.kind = Route::Kind::NativeDirect;
          break;
        case Bootstrap::Kind::Http:
        case Bootstrap::Kind::Socks5:
          lease.route.kind = Route::Kind::NativeProxy;
          lease.route.proxy_server = config.server;
          break;
        case Bootstrap::Kind::AuthenticatedRelay:
          lease.route.kind = Route::Kind::AuthenticatedRelay;
          lease.route.relay_port = config.relay;
          break;
        default: return false;
      }
    }
    lease.network_startup = startup;
    return true;
  }

  bool InScope(const std::string& url) const {
    return public_web_ ? BrowserRequest(url, "GET", true) : !prefix_.empty() && url.starts_with(prefix_);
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
  std::atomic<uint32_t> active_{0};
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
  // Native renderer policy is selected only by the admitted browser parent.
  const int code = CefExecuteProcess(
      args, new WindowsRenderer(WindowsRenderer::Routing::Installed), sandbox);
  if (code >= 0) return code;
  auto command = CefCommandLine::CreateCommandLine();
  command->InitFromString(GetCommandLineW());
  if (command->HasSwitches() || command->HasArguments()) return 85;
  command = nullptr;
  return bootstrap::Installed().Run(args, sandbox);
}
