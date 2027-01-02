#pragma once

#include <string_view>
#include "include/cef_api_hash.h"
#include "include/cef_version.h"
#include "include/cef_version_info.h"

namespace tao_browser::macos {
inline bool LoadedSdkMatches() {
  // Match the loaded image as well as the signed files on disk. Check the
  // API hash first because it selects the negotiated CEF API version.
  const char* hash = cef_api_hash(CEF_API_VERSION, 0);
  const char* version = cef_version_full();
  return hash && version && std::string_view(hash) == CEF_API_HASH_PLATFORM &&
         std::string_view(version) == CEF_VERSION && cef_api_version() == CEF_API_VERSION;
}
}  // namespace tao_browser::macos
