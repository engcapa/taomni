#include "diagnostic_identity.h"
#include "diagnostic_policy.h"
#include "runtime_check.h"
#include "../windows_renderer.h"
#include "include/cef_app.h"
#include "include/wrapper/cef_library_loader.h"
#include <fcntl.h>

// This is a different signed executable. It has no TCC device entitlements,
// sandbox entry point, OSR bridge or developer tools. Use the same fixed
// transport guard as the ordinary signed restricted browser.
int main(int argc, char** argv) {
  using namespace tao_browser;
  const auto role = macos::DiagnosticRole(argc, argv);
  if (!getuid() || fcntl(202, F_GETFD) != -1 || fcntl(203, F_GETFD) != -1 ||
      role == Role::Refused || !macos::diagnostic::HelperOwner()) return 70;
  CefScopedLibraryLoader loader;
  if (!loader.LoadInHelper() || !macos::LoadedSdkMatches()) return 73;
  int status = CefExecuteProcess(CefMainArgs(argc, argv),
      role == Role::Renderer ? new WindowsRenderer(WindowsRenderer::Routing::MandatoryRelay) : nullptr, nullptr);
  return status < 0 ? 74 : status;
}
