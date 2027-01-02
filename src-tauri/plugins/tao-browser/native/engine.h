#pragma once
#include "session.h"
#include "include/cef_app.h"
#include "child_policy.h"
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
  // The installed owner opts in. Old candidates never see additional packets.
  bool tools = false;
  bool web_downloads = false;
  bool devices = false;
  // Only an independently redeemed proposal may populate the diagnostic
  // callbacks. A diagnostic has no surface, first URL, tools or devices.
  bool diagnostic = false;
  std::function<bool()> diagnostic_visible;
  std::function<bool()> diagnostic_stop;
  // Read-back barrier between installing context preferences and binding a
  // session. No external event or page command may release it.
  std::function<bool()> admit;
  // The authenticated owner may distinguish a verified quiescent engine
  // from an unannounced loss of a critical process during navigation.
  std::function<bool()> retiring;
  std::function<bool(Role)> child_launch;
#ifdef __linux__
  enum class Display { Headless, X11, Wayland };
  Display display = Display::Headless;
  bool desktop_render_node = false;
#endif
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
  // Standard containers receive a separate empty, read-only startup
  // directory from the profile owner. No browser data path is inherited.
  CefString network_startup;
  // For isolated loopback qualification only. Real routes must supply
  // their own DNS policy and cannot obtain a lease through this flag.
  bool loopback_only = false;
  bool local_workbench = false;
  // Only the installed host can select public pages on a fixed relay.
  bool public_web = false;
  // Keep compact canonical directories. Longer paths require a sufficiently
  // short existing alias that names the same file on the same volume.
  bool compact_gpu_directory = false;
  // Required for the standard container. The native owner
  // attests the same GPU PID, selected backend and device before page use.
  std::function<bool(WindowsAngle)> graphics_verified;
#endif
};

// Only the browser process enters this loop. Platform helpers must use
// CefExecuteProcess with the matching bootstrap or macOS helper sandbox.
int RunEngine(const CefMainArgs& args, void* sandbox_info, EngineLease lease);

}  // namespace tao_browser
