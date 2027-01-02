#include "include/cef_app.h"
#include "include/cef_sandbox_mac.h"
#include "include/wrapper/cef_library_loader.h"
#include "../windows_renderer.h"
#include "runtime_check.h"
#include <fcntl.h>
#include <string_view>
#include <unistd.h>

// Production and comparison helpers both require the native sandbox.
// A command-line flag can never turn one into a diagnostic helper.
int main(int argc, char** argv) {
  if (argc < 2 || !getuid() || fcntl(202, F_GETFD) != -1 || fcntl(203, F_GETFD) != -1) return 70;
  std::string_view type;
  bool native = false;
  for (int i = 1; i < argc; ++i) {
    const std::string_view option(argv[i]);
    if (option.starts_with("--tao-native-transport")) {
      if (native || option != "--tao-native-transport") return 71;
      native = true;
    }
    if (option.starts_with("--type=")) {
      if (!type.empty()) return 71;
      type = option.substr(7);
    }
    for (const auto* key : {"--no-sandbox", "--disable-gpu-sandbox", "--single-process",
                            "--in-process-gpu", "--remote-debugging", "--disable-web-security",
                            "--ignore-certificate-errors", "--service-sandbox-type=none",
                            "--enable-media-stream", "--use-fake-ui-for-media-stream",
                            "--auto-accept-camera-and-microphone-capture",
                            "--auto-select-desktop-capture-source", "--auto-select-screen-capture-source",
                            "--auto-select-tab-capture-source-by-title",
#ifndef TAO_QA_MEDIA_SOURCE
                            "--use-fake-device-for-media-stream",
#endif
                            "--proxy-server", "--proxy-bypass-list", "--no-proxy-server"}) {
      if (option.starts_with(key)) return 71;
    }
  }
  if (type != "renderer" && type != "utility" && type != "gpu-process") return 71;
  if (native && type != "renderer") return 71;
#ifdef TAO_QA_RELAY_ONLY
  if (native) return 71;
#elif !defined(TAO_QA_FAILURE_PROBES)
  if (type == "renderer" && !native) return 71;
#endif
  CefScopedSandboxContext sandbox;
  if (!sandbox.Initialize(argc, argv)) return 72;
  CefScopedLibraryLoader loader;
  if (!loader.LoadInHelper() || !tao_browser::macos::LoadedSdkMatches()) return 73;
  using Renderer = tao_browser::WindowsRenderer;
  int status = CefExecuteProcess(CefMainArgs(argc, argv),
      type == "renderer" ? new Renderer(native ? Renderer::Routing::Installed :
                                                Renderer::Routing::MandatoryRelay) : nullptr, nullptr);
  return status < 0 ? 74 : status;
}
