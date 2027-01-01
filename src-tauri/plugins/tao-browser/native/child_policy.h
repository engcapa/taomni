#pragma once

#include <string_view>

namespace tao_browser {
// Exact launch intents. A launch intent never replaces OS sandbox evidence.
enum class Role { Refused, Renderer, Gpu, Network, Storage, Zygote, Audio, Video };

constexpr Role ChildRole(std::string_view type, std::string_view service,
                         std::string_view sandbox, bool devices = false) {
  if (type == "utility") {
    if (service == "network.mojom.NetworkService" && sandbox == "network")
      return Role::Network;
    if (devices && service == "audio.mojom.AudioService" && sandbox == "audio")
      return Role::Audio;
    if (devices && service == "video_capture.mojom.VideoCaptureService" &&
        sandbox == "video_capture") return Role::Video;
#ifdef __linux__
    constexpr auto storage = "utility";
#else
    constexpr auto storage = "service";
#endif
    if (service == "storage.mojom.StorageService" && sandbox == storage)
      return Role::Storage;
  } else if (service.empty() && sandbox.empty()) {
    if (type == "renderer") return Role::Renderer;
    if (type == "gpu-process") return Role::Gpu;
#ifdef __linux__
    if (type == "zygote") return Role::Zygote;
#endif
  }
  return Role::Refused;
}

static_assert(ChildRole("utility", "network.mojom.NetworkService", "network") == Role::Network);
static_assert(ChildRole("utility", "network.mojom.NetworkService", "none") == Role::Refused);
static_assert(ChildRole("utility", "storage.mojom.StorageService", "none") == Role::Refused);
static_assert(ChildRole("utility", "mac_notifications.mojom.MacNotificationProvider", "none") == Role::Refused);
static_assert(ChildRole("renderer", "unexpected", "") == Role::Refused);
static_assert(ChildRole("utility", "audio.mojom.AudioService", "audio") == Role::Refused);
static_assert(ChildRole("utility", "audio.mojom.AudioService", "none", true) == Role::Refused);
static_assert(ChildRole("utility", "video_capture.mojom.VideoCaptureService", "none", true) == Role::Refused);
static_assert(ChildRole("gpu-process", "", "none") == Role::Refused);
#ifdef __linux__
static_assert(ChildRole("utility", "storage.mojom.StorageService", "utility") == Role::Storage);
static_assert(ChildRole("utility", "storage.mojom.StorageService", "service") == Role::Refused);
#else
static_assert(ChildRole("utility", "storage.mojom.StorageService", "service") == Role::Storage);
static_assert(ChildRole("utility", "storage.mojom.StorageService", "utility") == Role::Refused);
#endif
}  // namespace tao_browser
