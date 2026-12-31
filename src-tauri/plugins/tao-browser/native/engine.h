#pragma once
#include "session.h"
#include "include/cef_app.h"
#ifdef _WIN32
#include "windows_network.h"
#include "windows_graphics.h"
#endif

namespace tao_browser {

// Internal browser-process entry after the platform bootstrap has authenticated
// the install, selected the child role and acquired a native profile lease.
// No renderer or command-line representation of this type exists.
struct EngineLease {
  CefString root_cache;
  Route route;
  // The policy owner supplies one approved initial destination and services
  // for each handle. It cannot substitute the identity's request context.
  std::function<bool(uint32_t, Services&, std::string&,
                     std::function<bool(uint64_t)>&)> take;
  // Admission is re-evaluated on launch, on every tick, and on each callback.
  std::function<bool()> qualified;
#ifdef _WIN32
  // Fixed by the platform owner for one lifetime. No automatic downgrade.
  WindowsNetworkSandbox network = WindowsNetworkSandbox::LowPrivilege;
  // The owner independently monitors the network PID, sandbox, SID,
  // integrity and package rights. Missing evidence never admits a page.
  std::function<bool(WindowsNetworkSandbox)> network_verified;
  WindowsAngle angle = WindowsAngle::D3D11;
  // Required for the experimental standard container. The native owner
  // attests the same GPU PID, selected backend and device before page use.
  std::function<bool(WindowsAngle)> graphics_verified;
#endif
};

// Only the browser process enters this loop. Platform helpers must use
// CefExecuteProcess with the matching bootstrap or macOS helper sandbox.
int RunEngine(const CefMainArgs& args, void* sandbox_info, EngineLease lease);

}  // namespace tao_browser
