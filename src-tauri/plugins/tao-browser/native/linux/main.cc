#include "../posix/entry.h"
#include "isolation.h"
#if defined(TAO_QA_FAILURE_PROBES) || defined(TAO_LINUX_RELEASE_RELAY)
#include "../windows_renderer.h"
#endif
#include "include/cef_version.h"
#include "include/cef_version_info.h"
#include <fcntl.h>
#include <string_view>
#include <unistd.h>

int main(int argc, char** argv) {
  using namespace tao_browser;
  CefMainArgs args(argc, argv);
  if (argc != 1) {
    if (fcntl(posix_host::kControl, F_GETFD) >= 0 || fcntl(203, F_GETFD) >= 0 ||
        !linux_host::CheckChild(argc, argv)) return 95;
    CefRefPtr<CefApp> app;
#ifdef TAO_QA_RELAY_ONLY
    // No child switch may opt the separate signed negative control into UDP.
    app = new WindowsRenderer(WindowsRenderer::Routing::MandatoryRelay);
#elif defined(TAO_QA_FAILURE_PROBES) || defined(TAO_LINUX_RELEASE_RELAY)
    // The signed browser tags only ordinary renderers. The TAP gate and
    // its supervisor enforce the route independently of renderer APIs.
    app = new WindowsRenderer(WindowsRenderer::Routing::Installed);
#endif
    const int result = CefExecuteProcess(args, app, nullptr);
    return result < 0 ? 96 : result;
  }
  if (!cef_api_hash(CEF_API_VERSION, 0) ||
      std::string_view(cef_api_hash(CEF_API_VERSION, 0)) != CEF_API_HASH_PLATFORM ||
      std::string_view(cef_version_full()) != CEF_VERSION ||
      cef_api_version() != CEF_API_VERSION) return 97;
  return posix_host::Run(args, nullptr);
}
