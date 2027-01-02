#pragma once
#include "system_capture.h"
#include "include/cef_permission_handler.h"
#ifdef TAO_QA_MEDIA_SOURCE
#include "include/cef_command_line.h"
#include <initializer_list>
#endif
#include <optional>
#include <utility>

namespace tao_browser {

// A missing decision delegates to the platform, including any system prompt.
// MediaAccess calls this only after site approval, once per individual bit.
inline std::optional<CaptureCheck> CheckCaptureSource(int bit) {
  if (bit != CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE &&
      bit != CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE &&
      bit != CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE)
    return CaptureCheck::PrivacyDenied;

#ifdef TAO_QA_MEDIA_SOURCE
  // The separately pinned engine installs exactly the default Chromium test
  // devices. Recheck its effective browser command line at grant and during
  // capture. Never fall back to a physical input if the setup is missing.
  auto args = CefCommandLine::GetGlobalCommandLine();
  constexpr auto source = "use-fake-device-for-media-stream";
  if (!args || !args->HasSwitch(source) || !args->GetSwitchValue(source).empty())
    return CaptureCheck::PrivacyDenied;
  for (const char* key : {"type", "no-sandbox", "use-file-for-fake-audio-capture",
                          "use-file-for-fake-video-capture", "enable-media-stream",
                          "use-fake-ui-for-media-stream", "auto-accept-camera-and-microphone-capture",
                          "auto-select-desktop-capture-source", "auto-select-screen-capture-source",
                          "auto-select-tab-capture-source-by-title"}) {
    if (args->HasSwitch(key)) return CaptureCheck::PrivacyDenied;
  }
  // CEF's own permission handler can select the full desktop. Test cameras
  // and microphones do not replace the screen or its TCC/portal checks.
  if (bit != CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE)
    return CaptureCheck::PendingDevice;
#endif
  return std::nullopt;
}

inline CaptureCheck SourcePrivacy(int bit) {
  if (auto decision = CheckCaptureSource(bit)) return *decision;
  return CapturePrivacy(bit);
}

inline void RequestSource(int bit, CaptureChecked checked) {
  if (auto decision = CheckCaptureSource(bit)) return checked(*decision);
  RequestCapture(bit, std::move(checked));
}

}  // namespace tao_browser
