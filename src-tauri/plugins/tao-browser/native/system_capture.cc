#include "system_capture.h"
#include "include/cef_permission_handler.h"
#include <cstdlib>
#include <string_view>

#ifdef _WIN32
#include <winrt/windows.security.authorization.appcapabilityaccess.h>
#endif

namespace tao_browser {

bool PortalRequired(int bit) {
#if defined(__linux__)
  const char* session = std::getenv("XDG_SESSION_TYPE");
  return bit == CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE &&
         session && std::string_view(session) == "wayland";
#else
  return false;
#endif
}

#ifndef __APPLE__
CaptureCheck CapturePrivacy(int bit) {
#ifdef _WIN32
  // Read-only. Do not write ConsentStore, infer permission from an absent
  // key, or ask Windows for access before the user has approved the site.
  using namespace winrt::Windows::Security::Authorization::AppCapabilityAccess;
  if (bit == CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE) return CaptureCheck::PendingDevice;
  try {
    auto access = AppCapability::Create(
        bit == CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE ? L"Webcam" : L"Microphone");
    auto status = access.CheckAccess();
    if (status == AppCapabilityAccessStatus::DeniedByUser ||
        status == AppCapabilityAccessStatus::DeniedBySystem) return CaptureCheck::PrivacyDenied;
  } catch (const winrt::hresult_error&) {
    // Older builds may not implement the capability query. Device creation
    // still has to succeed and the OS keeps enforcing its privacy settings.
  }
#elif defined(__linux__)
  // A Wayland desktop must not silently fall back to X11 screen scraping.
  // PipeWire can be socket activated. Let Chromium open the portal and
  // receive the selected stream, never open the user's PipeWire socket here.
  if (PortalRequired(bit) && (!std::getenv("WAYLAND_DISPLAY") ||
                             !std::getenv("DBUS_SESSION_BUS_ADDRESS")))
    return CaptureCheck::PortalUnavailable;
#endif
  return CaptureCheck::PendingDevice;
}

void RequestCapture(int bit, CaptureChecked checked) {
  checked(CapturePrivacy(bit));
}
#endif
}  // namespace tao_browser
