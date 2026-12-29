#include "qa_services.h"

#include <string>

int main() {
  for (const auto& service : qa::kRefusedServices) {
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
