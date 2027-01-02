// Exercise the production policy with an OS veto and a controllable browser
// command line. No real TCC, AppCapability or device calls in this test.
#include <cassert>
#include <map>
#include <string>

struct CefCommandLine {
  static inline CefCommandLine* current = nullptr;
  static auto GetGlobalCommandLine() { return current; }
  std::map<std::string, std::string> switches;
  bool HasSwitch(const char* key) const { return switches.contains(key); }
  std::string GetSwitchValue(const char* key) const { return switches.at(key); }
};

#include "capture_policy.h"

namespace tao_browser {
int queried = 0, requested = 0;
CaptureCheck platform = CaptureCheck::PrivacyDenied;
CaptureCheck CapturePrivacy(int bit) {
  assert(!queried);
  queried = bit;
  return platform;
}
void RequestCapture(int bit, CaptureChecked checked) {
  assert(!requested);
  requested = bit;
  checked(platform);
}

void Verify(int bit, CaptureCheck expected, bool uses_system) {
  requested = queried = 0;
  int calls = 0;
  RequestSource(bit, [&](CaptureCheck result) {
    assert(result == expected);
    ++calls;
  });
  assert(calls == 1 && requested == (uses_system ? bit : 0));
  assert(SourcePrivacy(bit) == expected);
  assert(queried == (uses_system ? bit : 0));
}
}  // namespace tao_browser

int main() {
  using namespace tao_browser;
  constexpr int mic = CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE;
  constexpr int camera = CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE;
  constexpr int screen = CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE;
  constexpr auto denied = CaptureCheck::PrivacyDenied;
  constexpr auto pending = CaptureCheck::PendingDevice;
  constexpr auto source = "use-fake-device-for-media-stream";
  CefCommandLine args;
  args.switches[source] = "";
  CefCommandLine::current = &args;
  for (int bit : {mic, camera}) {
#ifdef TAO_QA_MEDIA_SOURCE
    Verify(bit, pending, false);
    CefCommandLine::current = nullptr;
    Verify(bit, denied, false);
    CefCommandLine::current = &args;
    args.switches.clear();
    Verify(bit, denied, false);
    args.switches[source] = "display-media-type=window";
    Verify(bit, denied, false);
    args.switches[source] = "";
    for (auto key : {"no-sandbox", "type", "enable-media-stream", "use-fake-ui-for-media-stream",
                     "auto-accept-camera-and-microphone-capture", "auto-select-screen-capture-source",
                     "use-file-for-fake-audio-capture", "use-file-for-fake-video-capture"}) {
      args.switches[key] = "";
      Verify(bit, denied, false);
      args.switches.erase(key);
    }
    Verify(bit, pending, false);
#else
    // Even a forged fake-device switch cannot change an ordinary OS denial.
    Verify(bit, denied, true);
    platform = pending;
    Verify(bit, pending, true);
    platform = denied;
    Verify(bit, denied, true);
#endif
  }
  Verify(screen, denied, true);
  platform = CaptureCheck::PortalUnavailable;
  Verify(screen, platform, true);
  platform = pending;
  Verify(screen, pending, true);
  for (int bit : {0, -1, mic | camera, camera | screen, CEF_MEDIA_PERMISSION_DESKTOP_AUDIO_CAPTURE})
    Verify(bit, denied, false);
}
