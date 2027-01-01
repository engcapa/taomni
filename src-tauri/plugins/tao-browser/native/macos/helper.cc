#include "include/cef_app.h"
#include "include/cef_sandbox_mac.h"
#include "include/wrapper/cef_library_loader.h"
#include "../windows_renderer.h"
#include <fcntl.h>
#include <string_view>
#include <unistd.h>

// This signed helper belongs only to the fixed-relay comparison bundle.
// It can never be selected as a no-sandbox helper by a command-line flag.
int main(int argc, char** argv) {
  if (argc < 2 || !getuid() || fcntl(202, F_GETFD) != -1 || fcntl(203, F_GETFD) != -1) return 70;
  std::string_view type;
  for (int i = 1; i < argc; ++i) {
    const std::string_view option(argv[i]);
    if (option.starts_with("--type=")) {
      if (!type.empty()) return 71;
      type = option.substr(7);
    }
    for (const auto* key : {"--no-sandbox", "--disable-gpu-sandbox", "--single-process",
                            "--in-process-gpu", "--remote-debugging", "--disable-web-security",
                            "--ignore-certificate-errors", "--service-sandbox-type=none",
                            "--enable-media-stream", "--tao-native-transport"}) {
      if (option.starts_with(key)) return 71;
    }
  }
  if (type != "renderer" && type != "utility" && type != "gpu-process") return 71;
  CefScopedSandboxContext sandbox;
  if (!sandbox.Initialize(argc, argv)) return 72;
  CefScopedLibraryLoader loader;
  if (!loader.LoadInHelper()) return 73;
  using Renderer = tao_browser::WindowsRenderer;
  int status = CefExecuteProcess(CefMainArgs(argc, argv),
      type == "renderer" ? new Renderer(Renderer::Routing::MandatoryRelay) : nullptr, nullptr);
  return status < 0 ? 74 : status;
}
