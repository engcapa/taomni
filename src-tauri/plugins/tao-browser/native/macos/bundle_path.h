#pragma once

#include <string_view>

namespace tao_browser::macos {
// Chromium's GetAppBundlePath stops at the first ".app" path component.
// The production profile itself is named com.taomni.app. Select the signed
// inner app from the running image and the independently supplied CEF root.
// Never set browser_subprocess_path: Chromium must still select each helper.
inline std::string_view EngineBundlePath(std::string_view image, std::string_view cache,
                                         bool diagnostic) {
  constexpr std::string_view kRuntime = "/.cef-runtime-";
  constexpr std::string_view kBundle = "/taomni_browser.app";
  constexpr std::string_view kExecutable = "/Contents/MacOS/taomni_browser";
  if (!cache.starts_with('/') || !cache.ends_with("/cef") || cache.size() <= 4 ||
      cache.find("/../") != cache.npos || cache.find("/./") != cache.npos ||
      cache.find("//") != cache.npos || cache.find('\0') != cache.npos)
    return {};
  cache.remove_suffix(4);
  if (!image.starts_with(cache)) return {};
  auto tail = image.substr(cache.size());
  if (!tail.starts_with(kRuntime)) return {};
  tail.remove_prefix(kRuntime.size());
  if (tail.size() < 36) return {};
  for (size_t i = 0; i < 36; ++i) {
    const char c = tail[i];
    if (i == 8 || i == 13 || i == 18 || i == 23) {
      if (c != '-') return {};
    } else if (!((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) {
      return {};
    }
  }
  tail.remove_prefix(36);
  if (diagnostic) {
    constexpr std::string_view kDiagnostic = "/diagnostic";
    if (!tail.starts_with(kDiagnostic)) return {};
    tail.remove_prefix(kDiagnostic.size());
  }
  if (!tail.starts_with(kBundle) || tail.substr(kBundle.size()) != kExecutable) return {};
  return image.substr(0, image.size() - kExecutable.size());
}
}  // namespace tao_browser::macos
