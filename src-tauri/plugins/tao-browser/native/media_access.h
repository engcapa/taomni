#pragma once
#include "include/cef_browser.h"
#include "system_capture.h"
#include "include/cef_permission_handler.h"
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <optional>

namespace tao_browser {

// Public to the page channel only. There is no origin, permission mask,
// capture source ID or script in a renderer response.
enum class MediaChoice { Deny, Block, AllowOnce, AllowSession, ShareDesktop, Revoke };
using MediaEvent = std::function<void(int kind, int request, int document, int code,
                                      const std::string& origins)>;
class MediaAccess final : public std::enable_shared_from_this<MediaAccess> {
 public:
  explicit MediaAccess(MediaEvent emit) : emit_(std::move(emit)) {}
  void Request(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame, int document,
               const CefString& origin, uint32_t mask, CefRefPtr<CefMediaAccessCallback> callback);
  void Decide(int id, int document, MediaChoice choice, bool interactive);
  bool Owns(bool video, bool audio) const;
  void Changed(bool video, bool audio);
  void Cancel(CefRefPtr<CefFrame> replacing = nullptr);
  void Navigated(CefRefPtr<CefFrame> frame);
  void Retire();

 private:
  struct Grant;
  struct Track {
    int request, document, bit;
    CefRefPtr<CefFrame> frame;
    std::string origin, top;
    bool started = false, stopping = false;
    int stopped_code = 3;
    std::shared_ptr<Grant> grant;
    bool shared = false;
  };
  struct Batch {
    CefRefPtr<CefMediaAccessCallback> callback;
    Track next;
    int grant = 0;
    int remaining = 0;
    int checking = 0;
  };
  bool Current(const Track& track) const;
  void Ask();
  void Next();
  void CheckSystem(int remaining);
  void Watch(int bit, int request);
  void Stop(int bit);
  void Expire(int bit, int request);
  void Announce(const Track& track, int code) const;
  void Reject(int code, int denied_bit = 0);

  MediaEvent emit_;
  std::optional<Batch> batch_;
  std::deque<Batch> waiting_;
  std::map<int, Track> granted_;
  int last_ = 0;
  bool retired_ = false;
  bool video_in_use_ = false;
  bool DualVideo() const;
  void MarkShared();
};

}  // namespace tao_browser
