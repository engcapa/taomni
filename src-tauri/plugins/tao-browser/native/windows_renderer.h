#pragma once

#include "include/cef_app.h"
#include "include/cef_render_process_handler.h"
#include "include/cef_v8.h"
#include <cstdlib>
#include <string>

namespace tao_browser {

// A fixed renderer policy runs in each new context before document script.
// No API for script execution, page input or host object is exposed.
// CEF 158 calls us before Blink installs secure-context interfaces. A
// strict script creating an iframe can make Blink's later SetLazyDataProperty
// throw if we have reserved that name. For a secure child on the installed
// fixed relay, leave the pending WebTransport binding to Blink. Its sessions
// are rejected at the same network boundary as Worker sessions. Keep the
// immutable RTC guards in every frame and WebTransport on the main window.
inline constexpr char kTransportPolicy[] = R"JS((relayChild => {
  const names = ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCIceTransport",
                 "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"];
  for (const name of names) {
    if (relayChild && name === "WebTransport" && globalThis.isSecureContext === true &&
        !Reflect.has(globalThis, name)) continue;
    const locked = {__proto__: null, value: void 0, configurable: false,
                    writable: false, enumerable: false};
    if (!Reflect.defineProperty(globalThis, name, locked)) return false;
    const actual = Object.getOwnPropertyDescriptor(globalThis, name);
    if (!actual || actual.configurable || actual.writable || actual.value !== void 0 ||
        globalThis[name] !== void 0) return false;
  }
  return true;
}))JS";

class WindowsRenderer final : public CefApp, public CefRenderProcessHandler {
 public:
  enum class Routing { Unspecified, MandatoryRelay, Installed };
  explicit WindowsRenderer(Routing routing = Routing::Unspecified) : routing_(routing) {}

  CefRefPtr<CefRenderProcessHandler> GetRenderProcessHandler() override { return this; }

  void OnContextCreated(CefRefPtr<CefBrowser>, CefRefPtr<CefFrame> frame,
                        CefRefPtr<CefV8Context> context) override {
    // Only the authenticated browser process can create a Chrome-default
    // renderer. No V8 callback touches its globals, including strict child
    // frames and secure contexts whose bindings are still being installed.
    auto line = CefCommandLine::GetGlobalCommandLine();
    if (line && routing_ == Routing::Installed && line->HasSwitch("tao-native-transport")) return;
    // Both sources are constants. No IPC, URL or page string is evaluated.
    static const auto locked = std::string(kTransportPolicy) + "(false)";
    static const auto relay_child = std::string(kTransportPolicy) + "(true)";
    const auto restricted = routing_ == Routing::Installed ? Routing::MandatoryRelay : routing_;
    const bool child = restricted == Routing::MandatoryRelay && frame && !frame->IsMain();
    const auto& policy = child ? relay_child : locked;
    CefRefPtr<CefV8Value> result;
    CefRefPtr<CefV8Exception> exception;
    if (!context || !context->IsValid() ||
        !context->Eval(policy, {}, 1, result, exception) || exception ||
        !result || !result->IsBool() || !result->GetBoolValue()) std::_Exit(90);
  }

 private:
  const Routing routing_;
  IMPLEMENT_REFCOUNTING(WindowsRenderer);
};

}  // namespace tao_browser
