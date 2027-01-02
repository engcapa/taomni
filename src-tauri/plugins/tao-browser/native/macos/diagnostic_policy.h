#pragma once

#include "../child_policy.h"

namespace tao_browser::macos {
// The diagnostic image requires the exact launch roles authorized by its
// owner. It can neither impersonate a sandboxed helper nor enable devices.
inline Role DiagnosticRole(int argc, const char* const* argv) {
  if (!argv || argc < 3 || argc > 1024) return Role::Refused;
  std::string_view type, service, sandbox;
  bool unsandboxed = false;
  for (int i = 1; i < argc; ++i) {
    if (!argv[i]) return Role::Refused;
    const std::string_view flag(argv[i]);
    if (flag.starts_with("--no-sandbox")) {
      if (flag != "--no-sandbox" || unsandboxed) return Role::Refused;
      unsandboxed = true;
    }
    for (const auto* key : {
             "--disable-gpu-sandbox", "--single-process", "--in-process-gpu", "--remote-debugging",
             "--disable-web-security", "--ignore-certificate-errors", "--enable-media-stream",
             "--use-fake-", "--auto-accept-", "--auto-select-", "--tao-native-transport",
             "--renderer-cmd-prefix", "--gpu-launcher", "--utility-cmd-prefix"}) {
      if (flag.starts_with(key)) return Role::Refused;
    }
    auto take = [&](std::string_view key, std::string_view& destination) {
      if (!flag.starts_with(key)) return true;
      if (!destination.empty() || key.size() == flag.size()) return false;
      destination = flag.substr(key.size());
      return true;
    };
    if (!take("--type=", type) || !take("--utility-sub-type=", service) ||
        !take("--service-sandbox-type=", sandbox)) return Role::Refused;
  }
  auto role = ChildRole(type, service, sandbox);
  if (!unsandboxed || (role != Role::Renderer && role != Role::Gpu &&
                       role != Role::Network && role != Role::Storage)) return Role::Refused;
  return role;
}
}  // namespace tao_browser::macos
