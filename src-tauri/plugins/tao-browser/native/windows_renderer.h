#pragma once

#include "include/cef_app.h"
#include "include/cef_render_process_handler.h"
#include "include/cef_v8.h"
#include <cstdlib>

namespace tao_browser {

// A fixed renderer policy runs in each new context before document script.
// No API for script execution, page input or host object is exposed.
// CEF 158's SetValue on a WindowProxy can unwrap an empty V8 Maybe<bool>.
// Define and verify the properties in their own realm in one checked call.
// Neither the address nor any string from a page or IPC enters the source.
inline constexpr char kTransportPolicy[] = R"JS((() => {
  const names = ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCIceTransport",
                 "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"];
  for (const name of names) {
    const locked = {__proto__: null, value: void 0, configurable: false,
                    writable: false, enumerable: false};
    if (!Reflect.defineProperty(globalThis, name, locked)) return false;
    const actual = Object.getOwnPropertyDescriptor(globalThis, name);
    if (!actual || actual.configurable || actual.writable || actual.value !== void 0 ||
        globalThis[name] !== void 0) return false;
  }
  return true;
})())JS";

class WindowsRenderer final : public CefApp, public CefRenderProcessHandler {
 public:
  CefRefPtr<CefRenderProcessHandler> GetRenderProcessHandler() override { return this; }

  void OnContextCreated(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame>,
                        CefRefPtr<CefV8Context> context) override {
    CefRefPtr<CefV8Value> result;
    CefRefPtr<CefV8Exception> exception;
    if (!context || !context->IsValid() ||
        !context->Eval(kTransportPolicy, {}, 1, result, exception) || exception ||
        !result || !result->IsBool() || !result->GetBoolValue()) std::_Exit(90);
  }

 private:
  IMPLEMENT_REFCOUNTING(WindowsRenderer);
};

}  // namespace tao_browser
