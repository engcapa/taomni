#include "qa_services.h"
#include "../../../../src-tauri/plugins/tao-browser/native/windows_network.h"

#include <string>

int main() {
  constexpr auto network = "network.mojom.NetworkService";
  constexpr auto storage = "storage.mojom.StorageService";
  static_assert(qa::AllowedChild("utility", network, "network"));
  static_assert(qa::AllowedChild("utility", storage, "service"));
  static_assert(qa::AllowedChild("renderer", "", ""));
  static_assert(qa::AllowedChild("gpu-process", "", ""));
  static_assert(!qa::AllowedChild("utility", network, "none"));
  static_assert(!qa::AllowedChild("utility", network, ""));
  static_assert(!qa::AllowedChild("utility", network, "service"));
  static_assert(!qa::AllowedChild("utility", storage, "network"));
  static_assert(!qa::AllowedChild("utility", "unreviewed", "service"));
  static_assert(!qa::AllowedChild("renderer", network, "network"));
  static_assert(!qa::AllowedChild("gpu-process", "", "none"));
  static_assert(!qa::AllowedChild("unknown", "", ""));
  for (const auto& service : qa::kRefusedServices) {
    if (qa::AllowedChild("utility", service.name, "service")) return 4;
    const std::string_view event = qa::RefusedServiceEvent(service.name);
    if (event != service.event || !event.starts_with("launch other-") ||
        event.size() > 64 || event.find_first_not_of("abcdefghijklmnopqrstuvwxyz- ") !=
                                std::string_view::npos) {
      return 1;
    }
    const std::string invalid = std::string(service.name) + " --unknown";
    if (std::string_view(qa::RefusedServiceEvent(invalid)) != "launch other-utility") {
      return 2;
    }
  }
  for (const auto name : {"", "unknown", "network.mojom.NetworkService",
                          "storage.mojom.StorageService"}) {
    if (std::string_view(qa::RefusedServiceEvent(name)) != "launch other-utility") {
      return 3;
    }
  }
  using tao_browser::WindowsNetworkPolicy;
  using tao_browser::WindowsNetworkSandbox;
  std::string disabled = "Other";
  constexpr auto blocked = "PreconnectToSearch,AimEnabled,NetworkTimeServiceQuerying";
  if (!WindowsNetworkPolicy::DisableBackgroundTraffic("", disabled) ||
      !WindowsNetworkPolicy::DisableBackgroundTraffic("", disabled) ||
      disabled != std::string("Other,") + blocked) return 23;
  for (const auto* flag : {"PreconnectToSearch", "PreconnectToSearch:mode/1", "AimEnabled",
                           "AimEnabled<Trial", "NetworkTimeServiceQuerying"}) {
    disabled = "Other";
    if (WindowsNetworkPolicy::DisableBackgroundTraffic(flag, disabled) || disabled != "Other")
      return 24;
  }
  disabled = "NotPreconnectToSearch";
  if (WindowsNetworkPolicy::DisableBackgroundTraffic("", disabled)) return 25;
  disabled.clear();
  if (!WindowsNetworkPolicy::DisableBackgroundTraffic("Other", disabled) ||
      disabled != blocked) return 26;
  WindowsNetworkPolicy strict;
  std::string features = "Other";
  if (strict.Launched() || strict.Standard() ||
      !strict.Configure(15600, features, "") ||
      features != "Other,NetworkServiceSandbox,WinSboxNetworkServiceSandboxIsLPAC" ||
      !strict.Configure(15800, features, "") || !strict.BeginLaunch() ||
      !strict.Launched() || strict.BeginLaunch()) {
    return 5;
  }
  WindowsNetworkPolicy standard(WindowsNetworkSandbox::StandardAppContainer);
  if (standard.Configure(15800, features, "") || !standard.Standard()) return 6;
  features.clear();
  if (standard.Configure(15600, features, "") || !features.empty() ||
      !standard.Configure(15800, features, "") || features != "NetworkServiceSandbox" ||
      !standard.BeginLaunch() || standard.BeginLaunch()) return 7;
  for (const auto* flag : {"NetworkServiceInProcess", "NetworkServiceSandbox:invalid",
                           "NetworkServiceSandbox,NetworkServiceSandbox"}) {
    features = flag;
    if (standard.Configure(15800, features, "") || strict.Configure(15800, features, "")) return 8;
  }
  for (const auto* flag : {"NetworkServiceSandbox", "WinSboxNetworkServiceSandboxIsLPAC"}) {
    features.clear();
    if (strict.Configure(15800, features, flag) || standard.Configure(15800, features, flag)) return 9;
  }
  constexpr auto metrics = "chrome.mojom.ProcessorMetrics";
  if (strict.TryRejectMetrics("utility", metrics, "none") ||
      standard.TryRejectMetrics("renderer", metrics, "none") ||
      standard.TryRejectMetrics("utility", "unknown", "none") ||
      standard.TryRejectMetrics("utility", metrics, "service") ||
      !standard.TryRejectMetrics("utility", metrics, "none") ||
      standard.TryRejectMetrics("utility", metrics, "none")) return 10;
  return 0;
}
