#pragma once
#include "include/cef_browser.h"

namespace tao_browser {
// Only a verified MediaAccess entry can request revocation. No renderer
// code, method name or object identifier crosses the page protocol.
void StopCapture(CefRefPtr<CefBrowser> browser, int bit,
                 const std::string& origin, const std::string& top);
}  // namespace tao_browser
