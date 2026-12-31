#include "qa_services.h"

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
  return 0;
}
