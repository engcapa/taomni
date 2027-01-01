#include "stop_capture.h"
#include "page_tools.h"
#include "include/cef_devtools_message_observer.h"
#include "include/cef_parser.h"
#include "include/cef_request_context.h"
#include <utility>

namespace tao_browser {
namespace {
// Chromium subscribes camera/microphone streams to permission changes.
// CEF 8127's desktop registrar does not expose the stream stop callback.
// Use a private in-process session only to stop current display tracks. No
// media, JS object or DevTools reply is sent to a page, renderer or log.
// The native OnMediaAccessChange callback remains the only stop receipt.
class DesktopStop final : public CefDevToolsMessageObserver {
 public:
  explicit DesktopStop(CefRefPtr<CefBrowser> browser)
      : host_(browser->GetHost()), id_(browser->GetIdentifier()) {}

  void Begin() {
    registration_ = host_->AddDevToolsMessageObserver(this);
    if (!registration_ || !CefPostDelayedTask(TID_UI, new UiAction(
          [self = CefRefPtr<DesktopStop>(this)] { self->Finish(); }), 1100)) return Finish();
    auto params = CefDictionaryValue::Create();
    params->SetString("expression", "MediaStreamTrack.prototype");
    params->SetString("objectGroup", kGroup);
    params->SetBool("silent", true);
    params->SetBool("throwOnSideEffect", true);
    params->SetInt("timeout", 250);
    expected_ = host_->ExecuteDevToolsMethod(0, "Runtime.evaluate", params);
  }

  void OnDevToolsMethodResult(CefRefPtr<CefBrowser> browser, int message, bool success,
                              const void* result, size_t size) override {
    if (!host_ || !expected_ || expected_ != message || browser->GetIdentifier() != id_) return;
    expected_ = 0;
    if (!success || !result || !size || size > 8192 || phase_ >= 2) return Finish();
    auto value = CefParseJSON(result, size, JSON_PARSER_RFC);
    if (!value || value->GetType() != VTYPE_DICTIONARY) return Finish();
    auto dict = value->GetDictionary();
    if (!dict || dict->HasKey("exceptionDetails")) return Finish();
    auto nested = dict->GetDictionary(phase_ ? "objects" : "result");
    if (!nested || nested->GetType("objectId") != VTYPE_STRING) return Finish();
    auto object = nested->GetString("objectId");
    if (object.empty() || object.size() > 128) return Finish();
    auto params = CefDictionaryValue::Create();
    params->SetString("objectGroup", kGroup);
    if (phase_++ == 0) {
      params->SetString("prototypeObjectId", object);
      expected_ = host_->ExecuteDevToolsMethod(0, "Runtime.queryObjects", params);
    } else {
      params->SetString("objectId", object);
      params->SetBool("silent", true);
      params->SetBool("returnByValue", true);
      params->SetString("functionDeclaration", R"JS(function() {
        const prototype = MediaStreamTrack.prototype;
        for (let i = 0; i < this.length && i < 512; ++i) {
          const track = this[i];
          try {
            if (prototype.getSettings.call(track).displaySurface)
              prototype.stop.call(track);
          } catch {}
        }
      })JS");
      expected_ = host_->ExecuteDevToolsMethod(0, "Runtime.callFunctionOn", params);
    }
  }

 private:
  void Finish() {
    if (!host_) return;
    registration_ = nullptr;
    auto host = std::move(host_);
    auto params = CefDictionaryValue::Create();
    params->SetString("objectGroup", kGroup);
    host->ExecuteDevToolsMethod(0, "Runtime.releaseObjectGroup", params);
  }

  static constexpr char kGroup[] = "tao-stop-local-display";
  int expected_ = 0, phase_ = 0;
  CefRefPtr<CefBrowserHost> host_;
  const int id_;
  CefRefPtr<CefRegistration> registration_;
  IMPLEMENT_REFCOUNTING(DesktopStop);
};
}  // namespace

void StopCapture(CefRefPtr<CefBrowser> browser, int bit,
                 const std::string& origin, const std::string& top) {
  if (bit == CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE) {
    CefRefPtr<DesktopStop> stop = new DesktopStop(browser);
    stop->Begin();
    return;
  }
  auto context = browser->GetHost()->GetRequestContext();
  if (!context || context->IsGlobal()) return;
  auto type = bit == CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE ?
      CEF_CONTENT_SETTING_TYPE_MEDIASTREAM_MIC : CEF_CONTENT_SETTING_TYPE_MEDIASTREAM_CAMERA;
  auto previous = context->GetContentSetting(origin, top, type);
  if (previous == CEF_CONTENT_SETTING_VALUE_BLOCK) return;
  // This revocation must never persist an allow or override an OS denial.
  context->SetContentSetting(origin, top, type, CEF_CONTENT_SETTING_VALUE_BLOCK);
  CefPostDelayedTask(TID_UI, new UiAction([context, origin, top, type] {
    if (context->GetContentSetting(origin, top, type) == CEF_CONTENT_SETTING_VALUE_BLOCK)
      context->SetContentSetting(origin, top, type, CEF_CONTENT_SETTING_VALUE_DEFAULT);
  }), 500);
}

}  // namespace tao_browser
