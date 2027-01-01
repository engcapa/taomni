#include "engine.h"
#include "include/cef_version.h"

static_assert(CEF_API_VERSION == CEF_VERSION_MAJOR * 100);
static_assert((CEF_VERSION_MAJOR == 158 && CEF_VERSION_PATCH == 7)
#ifdef _WIN32
              || (CEF_VERSION_MAJOR == 156 && CEF_VERSION_PATCH == 35)
#endif
);

namespace {
// Retain RunEngine through dead stripping without invoking it or publishing
// the address. The QA build only records the resulting library's digest.
auto* volatile entry = &tao_browser::RunEngine;
}

extern "C"
#ifdef _WIN32
__declspec(dllexport)
#else
__attribute__((visibility("default")))
#endif
bool TaoEngineLinked() {
  return entry != nullptr;
}
