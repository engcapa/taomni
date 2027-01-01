#pragma once

#include <atomic>
#include <string>
#include <string_view>

namespace tao_browser {

// Only the native launch owner can select this. Neither command line input
// nor an unsuccessful child launch may switch the isolation policy.
enum class WindowsNetworkSandbox { LowPrivilege, StandardAppContainer };

// This permits only refusing a launch. It never authorizes a new service.
// Preserve the existing hard stop for incorrect critical service sandboxes
// and the separate, one-shot rejection policy for ProcessorMetrics.
constexpr bool MayDenyUtility(std::string_view type, std::string_view service) {
  constexpr std::string_view marker = ".mojom.";
  const auto pos = service.find(marker);
  return type == "utility" && pos != std::string_view::npos && pos > 0 &&
         pos + marker.size() < service.size() && service.size() <= 128 &&
         service.find_first_not_of("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_.") ==
             std::string_view::npos &&
         service != "network.mojom.NetworkService" && service != "storage.mojom.StorageService" &&
         service != "chrome.mojom.ProcessorMetrics";
}

static_assert(MayDenyUtility("utility", "audio.mojom.AudioService"));
static_assert(!MayDenyUtility("renderer", "audio.mojom.AudioService"));
static_assert(!MayDenyUtility("utility", "network.mojom.NetworkService"));
static_assert(!MayDenyUtility("utility", "storage.mojom.StorageService"));
static_assert(!MayDenyUtility("utility", "chrome.mojom.ProcessorMetrics"));
static_assert(!MayDenyUtility("utility", "unknown"));
static_assert(!MayDenyUtility("utility", "bad.mojom.name/arg"));

class WindowsNetworkPolicy {
 public:
  explicit WindowsNetworkPolicy(WindowsNetworkSandbox requested = WindowsNetworkSandbox::LowPrivilege)
      : requested_(requested) {}

  // Chromium 158 uses a standard AppContainer for NetworkServiceSandbox
  // unless the separate LPAC experiment is enabled. Keep both policies
  // out-of-process and require independent confirmation of the real token.
  bool Configure(int api, std::string& enabled, std::string_view disabled) const {
    constexpr std::string_view sandbox = "NetworkServiceSandbox";
    constexpr std::string_view lpac = "WinSboxNetworkServiceSandboxIsLPAC";
    const bool standard = requested_ == WindowsNetworkSandbox::StandardAppContainer;
    if ((standard && api != 15800) ||
        (!standard && requested_ != WindowsNetworkSandbox::LowPrivilege) ||
        enabled.find("NetworkServiceInProcess") != std::string::npos ||
        disabled.find(sandbox) != std::string_view::npos) {
      return false;
    }
    bool has_sandbox = false;
    bool has_lpac = false;
    std::string_view fields(enabled);
    while (!fields.empty()) {
      const auto comma = fields.find(',');
      const auto field = fields.substr(0, comma);
      if (field == sandbox && !has_sandbox) {
        has_sandbox = true;
      } else if (field == lpac && !has_lpac && !standard) {
        has_lpac = true;
      } else if (field.find(sandbox) != std::string_view::npos) {
        return false;
      }
      if (comma == std::string_view::npos) break;
      fields.remove_prefix(comma + 1);
    }
    auto append = [&](std::string_view name) {
      if (!enabled.empty()) enabled += ',';
      enabled += name;
    };
    if (!has_sandbox) append(sandbox);
    if (!standard && !has_lpac) append(lpac);
    return true;
  }

  // These Chromium services can issue requests before a private context
  // receives its route or without a page. A page lease cannot authorize them.
  static bool DisableBackgroundTraffic(std::string_view enabled, std::string& disabled) {
    auto result = disabled;
    for (const std::string_view name : {"PreconnectToSearch", "AimEnabled",
                                        "NetworkTimeServiceQuerying", "AutofillServerCommunication"}) {
      if (enabled.find(name) != std::string_view::npos) return false;
      if (result.find(name) != std::string::npos) {
        if (("," + result + ",").find("," + std::string(name) + ",") == std::string::npos)
          return false;
        continue;
      }
      if (!result.empty()) result += ',';
      result += name;
    }
    disabled = result;
    return true;
  }

  bool Standard() const {
    return requested_ == WindowsNetworkSandbox::StandardAppContainer;
  }

  bool TryRejectMetrics(std::string_view type, std::string_view service, std::string_view sandbox) {
    return Standard() && type == "utility" && service == "chrome.mojom.ProcessorMetrics" &&
           sandbox == "none" && !metrics_rejected_.exchange(true);
  }

  bool BeginLaunch() { return !launched_.exchange(true); }
  bool Launched() const { return launched_.load(); }

 private:
  const WindowsNetworkSandbox requested_;
  std::atomic<bool> launched_{false};
  std::atomic<bool> metrics_rejected_{false};
};

}  // namespace tao_browser
