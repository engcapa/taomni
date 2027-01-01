#include "include/cef_app.h"
#include "include/cef_sandbox_mac.h"
#include "../windows_renderer.h"
#include "include/wrapper/cef_library_loader.h"

#include <cstdlib>
#include <string_view>

int main(int argc, char** argv) {
  if (argc < 2) return 70;
  for (int i = 1; i < argc; ++i) {
    const std::string_view option(argv[i]);
    if (option.starts_with("--no-sandbox") || option.starts_with("--disable-gpu-sandbox") ||
        option.starts_with("--single-process") || option.starts_with("--remote-debugging") ||
        option.starts_with("--service-sandbox-type=none")) return 71;
  }
  CefScopedSandboxContext sandbox;
  if (!sandbox.Initialize(argc, argv)) return 72;
  CefScopedLibraryLoader loader;
  if (!loader.LoadInHelper()) return 73;
  const int result = CefExecuteProcess(CefMainArgs(argc, argv),
      new tao_browser::WindowsRenderer(tao_browser::WindowsRenderer::Routing::MandatoryRelay), nullptr);
  return result < 0 ? 74 : result;
}
