#include "windows_readiness.h"
#include "windows_graphics.h"
#include "windows_proxy.h"

#include <chrono>
#include <map>
#include <string_view>

namespace {
struct ProxyRoute {
  enum class Kind { NativeDirect, NativeProxy, AuthenticatedRelay, Blocked };
  Kind kind = Kind::NativeDirect;
  std::string proxy_server;
  std::string relay_host = "127.0.0.1";
  int relay_port = 48762;
  bool ordinary_web = true;
  bool valid = true;
  bool Valid() const { return valid; }
  bool Chrome() const { return kind == Kind::NativeDirect || kind == Kind::NativeProxy; }
};

struct Switches {
  std::map<std::string, std::string> values;
  bool HasSwitch(const char* name) const { return values.count(name) == 1; }
  std::string GetSwitchValue(const char* name) const {
    return HasSwitch(name) ? values.at(name) : "";
  }
  void AppendSwitch(const char* name) { values.emplace(name, ""); }
  void AppendSwitchWithValue(const char* name, const std::string& value) {
    values.emplace(name, value);
  }
};

bool StartupProxy() {
  using namespace tao_browser;
  using Kind = ProxyRoute::Kind;
  ProxyRoute route;
  Switches cmd;
  if (!BindWindowsProxy(route, &cmd) || cmd.values.size() != 1 ||
      !cmd.HasSwitch("no-proxy-server") || BindWindowsProxy(route, &cmd)) return false;
  cmd.values["no-proxy-server"] = "false";
  if (WindowsProxyMatches(route, &cmd)) return false;
  for (const auto* key : {"proxy-pac-url", "proxy-auto-detect", "proxy-server",
                          "proxy-bypass-list", "no-proxy-server"}) {
    cmd.values = {{key, ""}};
    if (BindWindowsProxy(route, &cmd) || cmd.values.size() != 1) return false;
  }
  for (const std::string endpoint : {"http://127.0.0.1:8080", "socks5://[::1]:1080",
                                     "http://127.0.0.1:48762"}) {
    cmd.values.clear();
    const bool relay = endpoint.ends_with(":48762");
    route.kind = relay ? Kind::AuthenticatedRelay : Kind::NativeProxy;
    route.proxy_server = relay ? "" : endpoint;
    if (!BindWindowsProxy(route, &cmd) || cmd.values.size() != 2 ||
        cmd.GetSwitchValue("proxy-server") != endpoint ||
        cmd.GetSwitchValue("proxy-bypass-list") != "<-loopback>") return false;
    for (const auto* key : {"proxy-auto-detect", "proxy-pac-url", "no-proxy-server",
                            "proxy-server", "proxy-bypass-list"}) {
      Switches changed = cmd;
      changed.values[key] = "";
      if (WindowsProxyMatches(route, &changed)) return false;
    }
  }
  route.relay_port++;
  if (WindowsProxyMatches(route, &cmd)) return false;
  cmd.values.clear();
  route.ordinary_web = false;
  if (BindWindowsProxy(route, &cmd)) return false;
  route.ordinary_web = true;
  route.kind = Kind::Blocked;
  if (BindWindowsProxy(route, &cmd)) return false;
  route.kind = Kind::NativeDirect;
  route.valid = false;
  return !BindWindowsProxy(route, &cmd) && cmd.values.empty();
}

bool GraphicsPolicy() {
  using namespace tao_browser;
  constexpr auto direct = WindowsAngle::D3D11;
  constexpr auto layered = WindowsAngle::D3D11On12;
  static_assert(WindowsSystemFallback(15800, direct, true, true, false));
  static_assert(WindowsSystemFallback(15800, direct, true, false, true));
  static_assert(!WindowsSystemFallback(15800, direct, true, false, false));
  static_assert(!WindowsSystemFallback(15800, direct, true, true, true));
  static_assert(!WindowsSystemFallback(15800, direct, false, true, false));
  static_assert(!WindowsSystemFallback(15800, layered, true, true, false));
  static_assert(!WindowsSystemFallback(15600, direct, true, true, false));
  static_assert(WindowsAngleSupported(15600, direct, false));
  static_assert(WindowsAngleSupported(15800, direct, false));
  static_assert(WindowsAngleSupported(15800, direct, true));
  static_assert(WindowsAngleSupported(15800, layered, true));
  static_assert(!WindowsAngleSupported(15600, layered, true));
  static_assert(!WindowsAngleSupported(15600, direct, true));
  static_assert(!WindowsAngleSupported(15800, layered, false));
  static_assert(!WindowsAngleSupported(15800, static_cast<WindowsAngle>(99), true));

  WindowsGpuLaunch software(direct, true);
  constexpr std::string_view warp = "d3d11-warp-webgl";
  if (warp != software.Backend() ||
      !software.BeginIntent("angle", warp, false, false, "", true, warp) ||
      software.Begin("angle", warp, false) ||
      WindowsGpuLaunch(direct).Begin("angle", warp, false) ||
      WindowsGpuLaunch(layered, true).Begin("angle", warp, false) ||
      WindowsGpuLaunch(direct, true).Begin("angle", "d3d11-warp", false) ||
      WindowsGpuLaunch(direct, true).BeginIntent("angle", warp, false, true, "angle", true, "d3d11") ||
      WindowsGpuLaunch(direct, true).BeginIntent("angle", "d3d11", false, true, "angle", true, warp))
    return false;

  for (auto mode : {direct, layered}) {
    WindowsGpuLaunch gpu(mode);
    const char* name = WindowsBackend(mode);
    WindowsGpuLaunch late(mode);
    if (!late.BeginIntent("angle", name, false, false, "", true, name) || !late.Started() ||
        late.BeginIntent("angle", name, false, true, "angle", true, name)) return false;
    if (WindowsGpuLaunch(mode).BeginIntent("angle", name, false, true, "", true, name) ||
        WindowsGpuLaunch(mode).BeginIntent("angle", name, false, true, "disabled", true, name) ||
        WindowsGpuLaunch(mode).BeginIntent("angle", name, true, false, "", true, name) ||
        WindowsGpuLaunch(mode).BeginIntent("angle", name, false, false, "", true, "swiftshader") ||
        WindowsGpuLaunch(mode).BeginIntent("", name, false, false, "", true, name)) return false;
    if (gpu.Started() || !gpu.Begin("angle", name, false) || !gpu.Started() ||
        gpu.Begin("angle", name, false)) return false;
    if (WindowsGpuLaunch(mode).Begin("disabled", name, false) ||
        WindowsGpuLaunch(mode).Begin("angle", name, true) ||
        WindowsGpuLaunch(mode).Begin("angle", "swiftshader", false) ||
        WindowsGpuLaunch(mode).Begin("angle", WindowsBackend(mode == layered ? direct : layered), false)) {
      return false;
    }
  }

  bool owner = true;
  bool device = true;
  int checks = 0;
  auto authorized = [&] { return owner; };
  auto observed = [&](WindowsAngle requested) {
    ++checks;
    return device && requested == layered;
  };
  auto current = WithGpuVerification(authorized, layered, observed);
  if (WithGpuVerification(authorized, layered, {})() ||
      WithGpuVerification(authorized, direct, observed)() || !current()) return false;
  device = false;
  if (current()) return false;
  device = true;
  owner = false;
  return !current() && checks == 3;
}
}  // namespace

int main() {
  if (!StartupProxy()) return 5;
  if (!GraphicsPolicy()) return 4;
  using namespace std::chrono_literals;
  using Check = tao_browser::WindowsReadiness;
  constexpr Check::Clock::time_point start{};
  auto verify = [=](bool ok, size_t count, std::string_view address,
                    Check::Clock::duration elapsed, bool expected) {
    int replies = 0;
    bool admitted = false;
    Check check([&](bool value) { ++replies; admitted = value; }, start);
    check.Reply(ok, count, address, start + elapsed);
    check.Reply(true, 1, "127.0.0.1", start + 2s);
    check.Fail();
    return replies == 1 && admitted == expected;
  };
  if (!verify(true, 1, "127.0.0.1", Check::kLimit - 1ms, true) ||
      !verify(true, 1, "127.0.0.1", Check::kLimit, false) ||
      !verify(false, 1, "127.0.0.1", 5ms, false) ||
      !verify(true, 0, "", 1ms, false) ||
      !verify(true, 2, "127.0.0.1", 1ms, false) ||
      !verify(true, 1, "127.0.0.2", 5ms, false)) return 1;

  int callbacks = 0;
  Check timeout([&](bool accepted) { callbacks += accepted ? 10 : 1; }, start);
  timeout.Fail();
  timeout.Reply(true, 1, "127.0.0.1", start + 5s);
  if (callbacks != 1) return 2;

  Check disposed([&](bool) { ++callbacks; }, start);
  disposed.Cancel();
  disposed.Reply(true, 1, "127.0.0.1", start + 50ms);
  disposed.Fail();
  return callbacks == 1 ? 0 : 3;
}
