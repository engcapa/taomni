#pragma once

#include <array>
#include <optional>
#include <string>
#include <string_view>

namespace qa {
constexpr std::array<std::string_view, 3> kNetworkPolicy = {
    "NetworkServiceSandbox", "NetworkServiceSyscallFilter", "NetworkServiceFileAllowlist"};

// Only request protection. The independent process observer still has to
// prove the effective sandbox of every actual service, including replacements.
inline std::optional<std::string> network_features(std::string_view enabled,
                                                   std::string_view disabled) {
  std::array<bool, kNetworkPolicy.size()> present{};
  for (bool enabling : {true, false}) {
    auto list = enabling ? enabled : disabled;
    if (list.empty()) continue;
    if (list.ends_with(',')) return std::nullopt;
    while (!list.empty()) {
      auto end = list.find(',');
      const auto token = list.substr(0, end);
      if (token.empty()) return std::nullopt;
      for (unsigned char ch : token) {
        if (ch <= ' ' || ch > '~') return std::nullopt;
      }
      if (enabling && token.find("NetworkServiceInProcess") != token.npos) {
        return std::nullopt;
      }
      for (size_t i = 0; i < kNetworkPolicy.size(); ++i) {
        const auto feature = kNetworkPolicy[i];
        if (token.find(feature) == token.npos) continue;
        // Do not override a conflicting policy, trial binding or parameter.
        if (!enabling || token != feature || present[i]) return std::nullopt;
        present[i] = true;
      }
      if (end == list.npos) break;
      list.remove_prefix(end + 1);
    }
  }
  std::string combined(enabled);
  for (size_t i = 0; i < kNetworkPolicy.size(); ++i) {
    if (present[i]) continue;
    if (!combined.empty()) combined += ',';
    combined += kNetworkPolicy[i];
  }
  return combined;
}
// Only the fixed offline software compositor experiment uses this policy.
// Preserve the existing feature lists and refuse a conflicting field trial.
inline std::optional<std::string> without_webgpu(std::string_view enabled,
                                                std::string_view disabled) {
  constexpr std::string_view feature = "WebGPUService";
  if (enabled.find(feature) != enabled.npos || !network_features(enabled, disabled)) {
    return std::nullopt;
  }
  std::string result(disabled);
  bool present = false;
  while (!disabled.empty()) {
    const auto end = disabled.find(',');
    const auto token = disabled.substr(0, end);
    if (token.find(feature) != token.npos) {
      if (present || token != feature) return std::nullopt;
      present = true;
    }
    if (end == disabled.npos) break;
    disabled.remove_prefix(end + 1);
  }
  if (!present) {
    if (!result.empty()) result += ',';
    result += feature;
  }
  return result;
}
}  // namespace qa
