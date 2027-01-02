#include "entry.h"
#include "../bootstrap.h"
#include "../engine.h"
#include "../web_policy.h"
#include "../relay_proof.h"

#ifdef __linux__
#include "../linux/isolation.h"
#ifdef TAO_LINUX_RELEASE_RELAY
#include "../linux/egl_probe.h"
#endif
#endif
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <sys/socket.h>
#if defined(__APPLE__)
#include <sys/un.h>
#if defined(TAO_QA_FAILURE_PROBES)
#include <stdio.h>
#include <sys/stat.h>
#endif
#ifdef TAO_MAC_DIAGNOSTIC
#include "../macos/diagnostic_identity.h"
#endif
#endif
#include <unistd.h>

#include <atomic>
#include <cerrno>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <string_view>

namespace tao_browser::posix_host {
namespace {
using Clock = std::chrono::steady_clock;
using namespace std::chrono_literals;
bool Pair() {
  if (fcntl(kControl, F_SETFD, FD_CLOEXEC) != 0 || signal(SIGPIPE, SIG_IGN) == SIG_ERR) return false;
  int type = 0;
  socklen_t length = sizeof(type);
  if (getsockopt(kControl, SOL_SOCKET, SO_TYPE, &type, &length) || type != SOCK_STREAM) return false;
#ifdef __linux__
  ucred peer{};
  length = sizeof(peer);
  return !getsockopt(kControl, SOL_SOCKET, SO_PEERCRED, &peer, &length) &&
         peer.pid == getppid() && peer.uid == getuid() && peer.gid == getgid();
#else
  uid_t uid = 0;
  gid_t gid = 0;
  pid_t pid = 0;
  length = sizeof(pid);
  return !getpeereid(kControl, &uid, &gid) && uid == getuid() && gid == getgid() &&
         !getsockopt(kControl, SOL_LOCAL, LOCAL_PEERPID, &pid, &length) && pid == getppid();
#endif
}

bool Read(void* dst, size_t length, Clock::time_point deadline) {
  auto* bytes = static_cast<unsigned char*>(dst);
  while (length) {
    auto wait = std::chrono::duration_cast<std::chrono::milliseconds>(deadline - Clock::now());
    pollfd state{kControl, POLLIN, 0};
    if (wait.count() <= 0) return false;
    int result = poll(&state, 1, static_cast<int>(wait.count()));
    if (result < 0 && errno == EINTR) continue;
    if (result != 1 || !(state.revents & POLLIN)) return false;
    auto count = recv(kControl, bytes, length, MSG_DONTWAIT);
    if (count < 0 && errno == EINTR) continue;
    if (count <= 0) return false;
    length -= static_cast<size_t>(count);
    bytes += count;
  }
  return true;
}

bool Notify(char tag) {
  return send(kControl, &tag, 1, MSG_DONTWAIT) == 1;
}

class Native final {
 public:
  explicit Native(bool (*quit)()) : quit_(quit) {}
  int Start(const CefMainArgs& args) {
    if (getuid() == 0 || !Pair() || !Notify('B')) return 81;
    const auto deadline = Clock::now() + 8s;
    if (!config_.Decode([&](void* data, size_t size) {return Read(data, size, deadline);})) return 82;
    // All six IDs must be echoed together on the same process-bound stream.
    if (send(kControl, config_.ids.data(), sizeof(config_.ids), MSG_DONTWAIT) != sizeof(config_.ids))
      return 83;
    EngineLease lease;
#ifdef TAO_QA_RELAY_ONLY
    if (config_.diagnostic || !config_.restricted ||
        config_.kind != Bootstrap::Kind::AuthenticatedRelay || config_.relay < 1024) return 84;
#elif defined(TAO_QA_FAILURE_PROBES)
    if (config_.restricted && (!config_.relay || config_.diagnostic)) return 84;
#else
    // An ordinary signed host can use a credential relay as a fixed
    // server, but cannot switch to the restricted comparison policy.
    if (config_.restricted) return 84;
#endif
#ifdef __linux__
#ifdef TAO_LINUX_RELEASE_RELAY
    const auto render_node = config_.diagnostic || config_.restricted
                                 ? linux_host::RenderNode{}
                                 : linux_host::RenderNode::Capture();
#endif
    if (!linux_host::Enter(kControl, config_.diagnostic, config_.restricted)) return 84;
#ifdef TAO_LINUX_RELEASE_RELAY
    if (!linux_host::CheckDesktopGL(render_node, lease.desktop_render_node)) return 84;
#endif
    const auto* backend = std::getenv("GDK_BACKEND");
    if (backend && std::string_view(backend) == "wayland" && std::getenv("WAYLAND_DISPLAY"))
      lease.display = EngineLease::Display::Wayland;
    else if (backend && std::string_view(backend) == "x11" && std::getenv("DISPLAY"))
      lease.display = EngineLease::Display::X11;
    else return 85;
    lease.route.relay_host = "10.0.2.2";
#elif defined(__APPLE__)
    if (fcntl(203, F_SETFD, FD_CLOEXEC) != 0) return 84;
#ifdef TAO_MAC_DIAGNOSTIC
    if (!config_.diagnostic || !config_.ephemeral || config_.restricted || config_.relay ||
        config_.kind != Bootstrap::Kind::Http || !config_.server.starts_with("http://127.0.0.1:") ||
        !config_.cache.empty() || !config_.first.empty() ||
        !macos::diagnostic::TemporaryRoot(config_.root)) return 84;
    // Only this image waits for the one-shot host grant after echoing all
    // six launch IDs. A normal packet cannot activate the diagnostic app.
    Bootstrap::Id token{};
    if (!Read(token.data(), token.size(), deadline) || token != config_.ids[0] ||
        !macos::diagnostic::BrowserOwner()) return 84;
#else
    if (config_.diagnostic) return 84;
#ifdef TAO_QA_FAILURE_PROBES
    // Reject once before CEF initialization. Neither the diagnostic app
    // nor the release binary contains this comparison hook.
    if (!config_.ephemeral) {
      const auto marker = config_.root + "/.qa-refuse-sandbox";
      struct stat info{};
      if (!lstat(marker.c_str(), &info)) {
        if (S_ISREG(info.st_mode) && info.st_uid == getuid() && info.st_nlink == 1)
          renamex_np(marker.c_str(), (config_.root + "/.qa-refused-sandbox").c_str(), RENAME_EXCL);
        return 73;
      }
      if (errno != ENOENT) return 73;
    }
#endif
#endif
#endif
    lease.route.ordinary_web = OrdinaryPage();
    lease.tools = !config_.diagnostic;
    lease.web_downloads = !config_.diagnostic;
    lease.devices = !config_.diagnostic;
    lease.diagnostic = config_.diagnostic;
    lease.root_cache = config_.root;
    lease.route.directory = config_.cache;
    lease.route.controls = config_.controls;
    lease.route.ephemeral = config_.ephemeral;
    lease.route.policy = config_.restricted ? Route::Policy::RestrictedFixture :
                                                  Route::Policy::ChromeDefault;
    switch (config_.kind) {
      case Bootstrap::Kind::NativeDirect:
        lease.route.kind = Route::Kind::NativeDirect;
        break;
      case Bootstrap::Kind::Http:
      case Bootstrap::Kind::Socks5:
        lease.route.kind = Route::Kind::NativeProxy;
        lease.route.proxy_server = config_.server;
        break;
      case Bootstrap::Kind::AuthenticatedRelay:
        lease.route.kind = Route::Kind::AuthenticatedRelay;
        lease.route.relay_port = config_.relay;
        break;
      default: return 86;
    }
    lease.route.worker_active = [this] { return active_.load() > 0 && Live(); };
    lease.route.current = lease.qualified = [this] { return Live(); };
    lease.admit = [this] {
      if (!Barrier('A')) return false;
      if (config_.relay) {
        RelayProof::Packet token{};
        bool ok = Read(token.data(), token.size(), Clock::now() + 2s) && proof_.Bind(config_.relay, token);
        RelayProof::Erase(token);
        if (!ok) return false;
      }
      return true;
    };
    lease.retiring = [this] { return Barrier('F'); };
    lease.child_launch = [](Role role) {
      switch (role) {
        case Role::Zygote: return Notify('z');
        case Role::Gpu: return Notify('g');
        case Role::Network: return Notify('n');
        case Role::Storage: return Notify('s');
        case Role::Renderer: return Notify('r');
        case Role::Audio: return Notify('a');
        case Role::Video: return Notify('v');
        default: return false;
      }
    };
    if (config_.diagnostic) {
      lease.diagnostic_visible = [this] {
        if (!Barrier('D')) return false;
        active_ = 1;
        return true;
      };
      lease.diagnostic_stop = [this] {
        char c = 0;
        auto n = recv(kControl, &c, 1, MSG_DONTWAIT);
        if (n == 1 && c == 'Q') return true;
        if (n >= 0 || (errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR)) failed_ = true;
        return !Live();
      };
    } else {
      lease.take = [this](uint32_t id, Services& services, std::string& target,
                          std::function<bool(uint64_t)>& revision) {
        return Take(id, services, target, revision);
      };
    }
    int code = RunEngine(args, nullptr, std::move(lease));
    if (code != 0) return code;
#ifdef TAO_LINUX_NAMESPACE_SDK
    if (!config_.diagnostic) {
      // Keep the guardian's parent alive until the host observes the
      // pinned GPU guardian exit. The same stream and F deadline apply.
      char response = 0;
      return !failed_ && Notify('Q') && Read(&response, 1, Clock::now() + 7s) &&
             response == 'Q' ? 0 : 94;
    }
#endif
    return !failed_ && Notify('Q') ? 0 : 94;
  }

 private:
  bool Barrier(char tag) const {
    char response = 0;
    return Live() && Notify(tag) && Read(&response, 1, Clock::now() + 7s) && response == tag && Live();
  }
  bool Live() const {
    if (failed_ || (quit_ && quit_())) return false;
    pollfd fd{kControl, 0, 0};
    int n = poll(&fd, 1, 0);
    return n == 0 || (n < 0 && errno == EINTR);
  }
  bool OrdinaryPage() const {
#ifdef TAO_QA_RELAY_ONLY
    return !config_.diagnostic && config_.restricted && config_.relay >= 1024;
#elif defined(__linux__)
    return !config_.diagnostic && !config_.restricted;
#else
    return !config_.diagnostic;
#endif
  }
  bool Allowed(const std::string& url, const std::string& method, bool nav, bool main = true) const {
    return OrdinaryPage() ? BrowserRequest(url, method, nav, main) : WebRequest(url, method, nav);
  }
  bool Take(uint32_t id, Services& services, std::string& target,
            std::function<bool(uint64_t)>& revision) {
    if (!Live() || !id || id != last_ + 1) return false;
    if (id == 1) target = config_.first;
    else {
      uint32_t reserved[2]{};
      auto deadline = Clock::now() + 250ms;
      if (!Read(reserved, sizeof(reserved), deadline) || reserved[0] != id ||
          !reserved[1] || reserved[1] > 8192) return false;
      target.resize(reserved[1]);
      if (!Read(target.data(), target.size(), deadline)) return false;
    }
    if (!Allowed(target, "GET", true)) return false;
    last_ = id;
    ++active_;
    revision = [this](uint64_t value) { return value == config_.revision && Live(); };
    services.current = [this] { return Live(); };
    services.request = [this](const auto& url, const auto& method, bool nav, bool main) {
      return Live() && Allowed(url, method, nav, main);
    };
    if (config_.relay) {
      services.proxy_auth = [this](const auto& host, int port, const auto& realm, const auto& scheme,
                                  CefRefPtr<CefAuthCallback> callback) {
        return callback && Live() && proof_.Challenge(true, host, port, realm, scheme,
            [&](std::string_view user, std::string_view password) {
              if (!Live()) return false;
              callback->Continue(CefString(std::string(user)), CefString(std::string(password)));
              return true;
            });
      };
    }
    services.navigation = [](uint64_t, const std::string&, bool, bool, bool) {};
    services.load_error = [](int) {};
    services.loaded = [] {};
    if (id == 1) services.first_renderer = [this] { return Barrier('R'); };
    services.failure = [this](const std::string& reason) {
      if (!Notify(reason == "navigation" ? 'E' : 'X')) failed_ = true;
    };
    services.closed = [this] {
      if (!active_.fetch_sub(1) || !Notify('C')) failed_ = true;
    };
    return true;
  }
  Bootstrap config_;
  bool (*quit_)();
  std::atomic<bool> failed_{false};
  std::atomic<uint32_t> active_{0};
  uint32_t last_ = 0;
#ifdef __linux__
  RelayProof proof_{RelayProof::Peer::GuestGateway};
#else
  RelayProof proof_;
#endif
};
}  // namespace

int Run(const CefMainArgs& args, bool (*quit_requested)()) {
  return Native(quit_requested).Start(args);
}
}  // namespace tao_browser::posix_host
