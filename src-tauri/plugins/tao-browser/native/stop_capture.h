#pragma once
#include "include/cef_browser.h"
#include <functional>

namespace tao_browser {
// A callback is supplied only for the first half of an exclusive combined
// device request. Ordinary and final releases rely on OnMediaAccessChange.
void StopCapture(CefRefPtr<CefBrowser> browser, int bit,
                 const std::string& origin, const std::string& top,
                 bool current_main, std::function<void()> native_stop);
}  // namespace tao_browser
