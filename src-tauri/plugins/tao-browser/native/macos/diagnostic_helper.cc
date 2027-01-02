#include "diagnostic_identity.h"
#include "diagnostic_policy.h"
#include "runtime_check.h"
#include "include/cef_app.h"
#include "include/wrapper/cef_library_loader.h"
#include <fcntl.h>

// This is a different signed executable. It has no TCC device entitlements,
// sandbox entry point, OSR bridge, developer tools or renderer extension.
int main(int argc, char** argv) {
  using namespace tao_browser;
  if (!getuid() || fcntl(202, F_GETFD) != -1 || fcntl(203, F_GETFD) != -1 ||
      macos::DiagnosticRole(argc, argv) == Role::Refused || !macos::diagnostic::HelperOwner()) return 70;
  CefScopedLibraryLoader loader;
  if (!loader.LoadInHelper() || !macos::LoadedSdkMatches()) return 73;
  int status = CefExecuteProcess(CefMainArgs(argc, argv), nullptr, nullptr);
  return status < 0 ? 74 : status;
}
