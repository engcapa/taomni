#pragma once

#include "include/cef_app.h"
#include "include/cef_render_process_handler.h"
#include "include/cef_v8.h"
#include <cstdlib>

namespace tao_browser {

// The same renderer bootstrap must run for each new frame, before document
// script. This removes the page APIs in addition to the browser's UDP policy.
// No JavaScript bridge, host object or executable page source is installed.
class WindowsRenderer final : public CefApp, public CefRenderProcessHandler {
 public:
  CefRefPtr<CefRenderProcessHandler> GetRenderProcessHandler() override { return this; }

  void OnContextCreated(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
                        CefRefPtr<CefV8Context> context) override {
    auto global = context->GetGlobal();
    auto disabled = CefV8Value::CreateUndefined();
    constexpr auto flags = static_cast<cef_v8_propertyattribute_t>(
        V8_PROPERTY_ATTRIBUTE_READONLY | V8_PROPERTY_ATTRIBUTE_DONTDELETE);
    for (const char* key : {"RTCPeerConnection", "webkitRTCPeerConnection", "RTCIceTransport",
                            "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"}) {
      if (!global || !disabled || !global->SetValue(key, disabled, flags)) std::_Exit(90);
      auto actual = global->GetValue(key);
      if (!actual || !actual->IsUndefined()) std::_Exit(90);
    }
  }

 private:
  IMPLEMENT_REFCOUNTING(WindowsRenderer);
};

}  // namespace tao_browser
