#pragma once

#include <string>

namespace tao_browser {

// The installed engine has one profile lease and one route for its entire
// lifetime. Resolve the global proxy preference before Chromium creates a
// system NetworkContext. Waiting for the private context would let Windows
// fetch a PAC file while the signed engine is still being admitted.
template<class Route>
bool WindowsUsesStartupProxy(const Route& route) {
  return route.Chrome() || route.ordinary_web;
}

template<class Route>
std::string WindowsFixedServer(const Route& route) {
  if (route.kind == Route::Kind::NativeProxy) return route.proxy_server;
  if (route.kind == Route::Kind::AuthenticatedRelay)
    return "http://" + route.relay_host + ":" + std::to_string(route.relay_port);
  return {};
}

template<class Route, class Command>
bool WindowsProxyMatches(const Route& route, const Command& command) {
  if (!command || command->HasSwitch("proxy-pac-url") || command->HasSwitch("proxy-auto-detect"))
    return false;
  if (route.kind == Route::Kind::NativeDirect)
    return command->HasSwitch("no-proxy-server") &&
           command->GetSwitchValue("no-proxy-server").empty() &&
           !command->HasSwitch("proxy-server") && !command->HasSwitch("proxy-bypass-list");
  const auto server = WindowsFixedServer(route);
  return !server.empty() && !command->HasSwitch("no-proxy-server") &&
         command->HasSwitch("proxy-server") && command->GetSwitchValue("proxy-server") == server &&
         command->HasSwitch("proxy-bypass-list") &&
         command->GetSwitchValue("proxy-bypass-list") == "<-loopback>";
}

template<class Route, class Command>
bool BindWindowsProxy(const Route& route, const Command& command) {
  if (!command || !route.Valid() || !WindowsUsesStartupProxy(route)) return false;
  for (const auto* key : {"proxy-server", "proxy-bypass-list", "no-proxy-server",
                          "proxy-pac-url", "proxy-auto-detect"}) {
    if (command->HasSwitch(key)) return false;
  }
  if (route.kind == Route::Kind::NativeDirect) {
    command->AppendSwitch("no-proxy-server");
  } else {
    const auto server = WindowsFixedServer(route);
    if (server.empty()) return false;
    // Only the validated numeric endpoint is available here. Secrets
    // stay in the separate authenticated relay, outside Chromium.
    command->AppendSwitchWithValue("proxy-server", server);
    command->AppendSwitchWithValue("proxy-bypass-list", "<-loopback>");
  }
  return WindowsProxyMatches(route, command);
}

}  // namespace tao_browser
