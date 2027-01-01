#pragma once
#include <functional>

namespace tao_browser {

// Available means only that no explicit OS veto was observed. The actual
// device service, desktop picker and stream notification are authoritative.
enum class CaptureCheck { PendingDevice, PrivacyDenied, PortalUnavailable };
using CaptureChecked = std::function<void(CaptureCheck)>;

CaptureCheck CapturePrivacy(int bit);
void RequestCapture(int bit, CaptureChecked checked);
bool PortalRequired(int bit);

}  // namespace tao_browser
