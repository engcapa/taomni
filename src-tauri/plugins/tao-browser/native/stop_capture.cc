#include "stop_capture.h"
#include "page_tools.h"
#include "include/cef_devtools_message_observer.h"
#include "include/cef_parser.h"
#include "include/cef_request_context.h"
#include <utility>
#ifdef _WIN32
#include <process.h>
#else
#include <unistd.h>
#endif

namespace tao_browser {
namespace {
constexpr int kMic = CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE;
constexpr int kScreen = CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE;

int BrowserPid() {
#ifdef _WIN32
  return _getpid();
#else
  return getpid();
#endif
}

// Changing a content setting cancels the entire getUserMedia request. CEF
// 8127 registers one UI delegate per request and ignores OnDeviceStopped.
// Stop the selected local source in a private session. JS is never a stop
// receipt. A sole/final device still requires OnMediaAccessChange. For the
// first of two devices, require an unambiguous native Chromium stop event
// while MediaAccess holds an exclusive grant. No trace is saved or exported.
class CaptureStop final : public CefDevToolsMessageObserver {
 public:
  CaptureStop(CefRefPtr<CefBrowser> browser, int bit, std::string origin,
              std::function<void()> receipt)
      : host_(browser->GetHost()), id_(browser->GetIdentifier()), bit_(bit),
        origin_(std::move(origin)), receipt_(std::move(receipt)) {}

  void Begin() {
    registration_ = host_->AddDevToolsMessageObserver(this);
    if (!registration_ || !CefPostDelayedTask(TID_UI, new UiAction(
          [self = CefRefPtr<CaptureStop>(this)] { self->Finish(); }), 1150)) return Finish();
    if (!receipt_) return Scan();
    auto params = CefDictionaryValue::Create();
    params->SetString("categories", bit_ == kMic ? "-*,audio" :
        "-*,disabled-by-default-video_and_image_capture");
    expected_ = host_->ExecuteDevToolsMethod(0, "Tracing.start", params);
  }

  void OnDevToolsMethodResult(CefRefPtr<CefBrowser> browser, int message, bool success,
                              const void* result, size_t size) override {
    if (!host_ || !expected_ || expected_ != message || browser->GetIdentifier() != id_) return;
    expected_ = 0;
    if (!success) return Finish();
    if (phase_ == Phase::Start) {
      tracing_ = true;
      return Scan();
    }
    if (!result || !size || size > 8192) return Finish();
    auto dict = Parse(result, size);
    if (!dict || dict->HasKey("exceptionDetails")) return Finish();
    if (phase_ == Phase::Stop) {
      if (!receipt_) return Finish();
      // Allow Chromium's IO sequence to close the device before draining.
      if (!CefPostDelayedTask(TID_UI, new UiAction(
            [self = CefRefPtr<CaptureStop>(this)] { self->Drain(); }), 260)) Finish();
      return;
    }
    auto nested = dict->GetDictionary(phase_ == Phase::Prototype ? "result" : "objects");
    if (!nested || nested->GetType("objectId") != VTYPE_STRING) return Finish();
    auto object = nested->GetString("objectId");
    if (object.empty() || object.size() > 128) return Finish();
    auto params = CefDictionaryValue::Create();
    params->SetString("objectGroup", kGroup);
    if (phase_ == Phase::Prototype) {
      phase_ = Phase::Objects;
      params->SetString("prototypeObjectId", object);
      expected_ = host_->ExecuteDevToolsMethod(0, "Runtime.queryObjects", params);
      return;
    }
    phase_ = Phase::Stop;
    params->SetString("objectId", object);
    params->SetBool("silent", true);
    params->SetBool("returnByValue", true);
    auto args = CefListValue::Create();
    auto target = CefDictionaryValue::Create();
    target->SetString("value", bit_ == kScreen ? "display" : bit_ == kMic ? "audio" : "video");
    args->SetDictionary(0, target);
    auto origin = CefDictionaryValue::Create();
    origin->SetString("value", origin_);
    args->SetDictionary(1, origin);
    params->SetList("arguments", args);
    params->SetString("functionDeclaration", R"JS(function(kind, origin) {
      if (location.origin !== origin || this.length > 512) return;
      const proto = MediaStreamTrack.prototype;
      const get = name => Object.getOwnPropertyDescriptor(proto, name).get;
      const state = get("readyState"), type = get("kind");
      for (let i = 0; i < this.length; ++i) {
        const track = this[i];
        try {
          if (state.call(track) !== "live") continue;
          const s = proto.getSettings.call(track);
          if (kind === "display" ? s.displaySurface :
              type.call(track) === kind && !s.displaySurface && s.deviceId && s.groupId)
            proto.stop.call(track);
        } catch {}
      }
    })JS");
#ifdef TAO_QA_MEDIA_SOURCE
    // The signed synthetic source in CEF 158 labels the desktop "Screen"
    // but can omit displaySurface. Restrict this exception to that source.
    // Only the native media callback can complete a display revocation.
    if (bit_ == kScreen) {
      params->SetString("functionDeclaration", R"JS(function(kind, origin) {
        if (kind !== "display" || location.origin !== origin || this.length > 512) return;
        const proto = MediaStreamTrack.prototype;
        const get = name => Object.getOwnPropertyDescriptor(proto, name).get;
        const state = get("readyState"), type = get("kind"), label = get("label");
        for (let i = 0; i < this.length; ++i) {
          const track = this[i];
          try {
            if (state.call(track) !== "live" || type.call(track) !== "video") continue;
            const s = proto.getSettings.call(track);
            const desktop = "displaySurface" in s ? s.displaySurface === "monitor" :
                /^screen$/i.test(label.call(track)) && s.deviceId && !("groupId" in s) &&
                s.width > 0 && s.height > 0;
            if (desktop) proto.stop.call(track);
          } catch {}
        }
      })JS");
    }
#endif
    expected_ = host_->ExecuteDevToolsMethod(0, "Runtime.callFunctionOn", params);
  }

  void OnDevToolsEvent(CefRefPtr<CefBrowser> browser, const CefString& method,
                       const void* params, size_t size) override {
    if (!host_ || phase_ != Phase::Drain || browser->GetIdentifier() != id_) return;
    if (method != "Tracing.dataCollected" && method != "Tracing.tracingComplete") return;
    if (!params || !size || size > 1024 * 1024 || ++chunks_ > 32) return Finish();
    auto dict = Parse(params, size);
    if (!dict) return Finish();
    if (method == "Tracing.tracingComplete") {
      auto complete = std::move(receipt_);
      Finish();
      if (matches_ == 1 && dict->GetType("dataLossOccurred") == VTYPE_BOOL &&
          !dict->GetBool("dataLossOccurred") && complete) complete();
      return;
    }
    auto events = dict->GetList("value");
    if (!events || events->GetSize() > 8192) return Finish();
    for (size_t i = 0; i < events->GetSize(); ++i) {
      auto event = events->GetDictionary(i);
      if (!event) return Finish();
      const bool mic = bit_ == kMic;
      if (event->GetString("name") != (mic ? "AudioInputDevice::Stop" :
                                             "VideoCaptureManager::Close")) continue;
      const int pid = event->GetInt("pid");
      if (event->GetString("ph") != "X" || pid <= 0 ||
          (mic ? pid == BrowserPid() : pid != BrowserPid()) ||
          event->GetString("cat") != (mic ? "audio" :
              "disabled-by-default-video_and_image_capture") || ++matches_ != 1) return Finish();
    }
  }

 private:
  enum class Phase { Start, Prototype, Objects, Stop, Drain };
  static CefRefPtr<CefDictionaryValue> Parse(const void* data, size_t size) {
    auto value = CefParseJSON(data, size, JSON_PARSER_RFC);
    if (!value || value->GetType() != VTYPE_DICTIONARY) return nullptr;
    return value->GetDictionary();
  }
  void Scan() {
    phase_ = Phase::Prototype;
    auto params = CefDictionaryValue::Create();
    params->SetString("expression", "MediaStreamTrack.prototype");
    params->SetString("objectGroup", kGroup);
    params->SetBool("silent", true);
    params->SetBool("throwOnSideEffect", true);
    params->SetInt("timeout", 250);
    expected_ = host_->ExecuteDevToolsMethod(0, "Runtime.evaluate", params);
  }
  void Drain() {
    if (!host_ || !tracing_) return;
    tracing_ = false;
    phase_ = Phase::Drain;
    host_->ExecuteDevToolsMethod(0, "Tracing.end", nullptr);
  }
  void Finish() {
    if (!host_) return;
    registration_ = nullptr;
    if (tracing_) Drain();
    auto host = std::move(host_);
    auto params = CefDictionaryValue::Create();
    params->SetString("objectGroup", kGroup);
    host->ExecuteDevToolsMethod(0, "Runtime.releaseObjectGroup", params);
    receipt_ = nullptr;
  }

  static constexpr char kGroup[] = "tao-stop-local-source";
  int expected_ = 0, matches_ = 0, chunks_ = 0;
  Phase phase_ = Phase::Start;
  bool tracing_ = false;
  CefRefPtr<CefBrowserHost> host_;
  const int id_, bit_;
  const std::string origin_;
  std::function<void()> receipt_;
  CefRefPtr<CefRegistration> registration_;
  IMPLEMENT_REFCOUNTING(CaptureStop);
};
}  // namespace

void StopCapture(CefRefPtr<CefBrowser> browser, int bit,
                 const std::string& origin, const std::string& top,
                 bool current_main, std::function<void()> native_stop) {
  if (current_main && origin == top) {
    CefRefPtr<CaptureStop> stop = new CaptureStop(browser, bit, origin, std::move(native_stop));
    return stop->Begin();
  }
  // Never evaluate in an unrelated frame. A detached, ambiguous or
  // embedded grant must still be stopped, even at whole-request granularity.
  if (bit == kScreen) return;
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
