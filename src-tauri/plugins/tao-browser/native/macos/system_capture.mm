#import <AVFoundation/AVFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#include "../page_tools.h"
#include "../system_capture.h"
#include "include/cef_permission_handler.h"

namespace tao_browser {
namespace {
AVMediaType MediaType(int bit) {
  return bit == CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE ? AVMediaTypeAudio : AVMediaTypeVideo;
}
}  // namespace

CaptureCheck CapturePrivacy(int bit) {
  if (bit == CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE)
    return CGPreflightScreenCaptureAccess() ? CaptureCheck::PendingDevice : CaptureCheck::PrivacyDenied;
  const auto status = [AVCaptureDevice authorizationStatusForMediaType:MediaType(bit)];
  // A reset to NotDetermined also invalidates an earlier site grant.
  // Only RequestCapture, after site approval, may initiate another prompt.
  return status == AVAuthorizationStatusAuthorized
      ? CaptureCheck::PendingDevice : CaptureCheck::PrivacyDenied;
}

void RequestCapture(int bit, CaptureChecked checked) {
  // Only reached after site approval, including a separate explicit
  // selection for every screen share. An OS grant is not a site grant.
  if (bit == CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE) {
    const bool allowed = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess();
    return checked(allowed ? CaptureCheck::PendingDevice : CaptureCheck::PrivacyDenied);
  }
  const auto type = MediaType(bit);
  if ([AVCaptureDevice authorizationStatusForMediaType:type] != AVAuthorizationStatusNotDetermined)
    return checked(CapturePrivacy(bit));
  [AVCaptureDevice requestAccessForMediaType:type completionHandler:^(BOOL allowed) {
    CefPostTask(TID_UI, new UiAction([checked, allowed] {
      checked(allowed ? CaptureCheck::PendingDevice : CaptureCheck::PrivacyDenied);
    }));
  }];
}
}  // namespace tao_browser
