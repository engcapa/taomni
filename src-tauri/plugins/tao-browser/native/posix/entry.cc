#include "../engine.h"
#include "include/cef_task.h"
#include "include/cef_version.h"
#include <cerrno>
#include <fcntl.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>
#include <string_view>

#ifdef __APPLE__
bool MacQuitRequested();
#endif

namespace {
using namespace tao_browser;
static_assert(std::string_view(CEF_COMMIT_HASH) == "89004482e7003e635a6178275ac8c294c1512103");
// fd 3 is a private socketpair. It is closed on exec before CEF creates a helper.
// The transport handles the independent stdin/stdout session.
constexpr int kControl = 3;
bool Live() {
  pollfd fd{kControl, 0, 0};
  return poll(&fd, 1, 0) == 0;
}
bool Read(void* dest, size_t size) {
  auto p = static_cast<unsigned char*>(dest);
  while (size) {
    const auto count = read(kControl, p, size);
    if (count < 0 && errno == EINTR) continue;
    if (count <= 0) return false;
    p += count;
    size -= count;
  }
  return true;
}
bool Text(std::string& value, size_t limit) {
  uint32_t size = 0;
  if (!Read(&size, sizeof(size)) || size > limit) return false;
  value.resize(size);
  return Read(value.data(), size) && value.find('\0') == std::string::npos;
}
bool Web(const std::string& address) {
  return address.starts_with("https://") || address.starts_with("http://");
}
}  // namespace

int RunBrowser(CefMainArgs& args) {
  timeval grace{2, 0};
  if (fcntl(kControl, F_SETFD, FD_CLOEXEC) ||
      setsockopt(kControl, SOL_SOCKET, SO_RCVTIMEO, &grace, sizeof(grace))) return 80;
  uint32_t revision = 0;
  uint16_t relay = 0;
  std::string root, cache, realm, user, secret;
  if (!Read(&revision, sizeof(revision)) || !Read(&relay, sizeof(relay)) || relay < 1024 ||
      !Text(root, 4096) || !root.starts_with("/") || !Text(cache, 4096) ||
      (!cache.empty() && !cache.starts_with(root + "/")) ||
      !Text(realm, 128) || !realm.starts_with("taomni-browser-") ||
      !Text(user, 32) || user.size() != 32 || !Text(secret, 32) || secret.size() != 32) return 81;
  EngineLease lease;
  lease.root_cache = root;
  lease.route.directory = cache;
  lease.route.ephemeral = cache.empty();
  lease.route.kind = Route::Kind::Relay;
  lease.route.relay_port = relay;
  lease.qualified = lease.route.current = [] {
#ifdef __APPLE__
    if (CefCurrentlyOn(TID_UI) && MacQuitRequested()) return false;
#endif
    return Live();
  };
  lease.take = [&, last = uint32_t{0}](uint32_t id, Services& services, std::string& target,
                                        std::function<bool(uint64_t)>& current) mutable {
    uint32_t reservation = 0;
    if (!Live() || id != last + 1 || !Read(&reservation, sizeof(reservation)) ||
        id != reservation || !Text(target, 8192) || !Web(target)) return false;
    last = id;
    current = [revision](uint64_t value) { return value == revision && Live(); };
    services.current = Live;
    services.request = [](const std::string& url, const std::string& method, bool, bool) {
      return Live() && Web(url) && (method == "GET" || method == "HEAD" || method == "POST" ||
          method == "OPTIONS" || method == "PUT" || method == "PATCH" || method == "DELETE");
    };
    services.proxy_auth = [relay, realm, user, secret](const std::string& host, int port,
        const std::string& challenge, const std::string& scheme, CefRefPtr<CefAuthCallback> callback) {
      if (!callback || host != "127.0.0.1" || port != relay || challenge != realm ||
          (scheme != "basic" && scheme != "Basic") || !Live()) return false;
      callback->Continue(CefString(user), CefString(secret));
      return true;
    };
    services.navigation = [](uint64_t, const std::string&, bool, bool, bool) {};
    services.failure = [](const std::string&) {};
    services.load_error = [](int) {};
    services.closed = [] {};
    return true;
  };
  return RunEngine(args, nullptr, std::move(lease));
}
