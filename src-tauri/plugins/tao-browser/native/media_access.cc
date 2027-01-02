#include "media_access.h"
#include "capture_policy.h"
#include "page_tools.h"
#include "stop_capture.h"
#include "include/cef_parser.h"
#include "include/cef_request_context.h"
#include "include/cef_task.h"
#include <climits>
#include <vector>

namespace tao_browser {
namespace {
constexpr int kMic = CEF_MEDIA_PERMISSION_DEVICE_AUDIO_CAPTURE;
constexpr int kCamera = CEF_MEDIA_PERMISSION_DEVICE_VIDEO_CAPTURE;
constexpr int kScreen = CEF_MEDIA_PERMISSION_DESKTOP_VIDEO_CAPTURE;
constexpr int kDesktopAudio = CEF_MEDIA_PERMISSION_DESKTOP_AUDIO_CAPTURE;
constexpr int kDenied = 0, kApproved = 1, kStarted = 2,
              kCancelled = 4, kUnavailable = 5, kStopping = 6,
              kPrivacyDenied = 8, kPortalUnavailable = 9, kSharedVideo = 11;

int Failure(CaptureCheck result) {
  if (result == CaptureCheck::PrivacyDenied) return kPrivacyDenied;
  if (result == CaptureCheck::PortalUnavailable) return kPortalUnavailable;
  return 0;
}

std::string Secure(const CefString& url) {
  CefURLParts parts;
  if (url.empty() || !CefParseURL(url, parts) || CefString(&parts.scheme) != "https" ||
      !CefString(&parts.username).empty() || !CefString(&parts.password).empty()) return {};
  auto origin = CefString(&parts.origin).ToString();
  if (origin.ends_with('/')) origin.pop_back();
  return origin.size() <= 512 && origin.starts_with("https://") ? origin : std::string{};
}

bool SameFrame(CefRefPtr<CefFrame> a, CefRefPtr<CefFrame> b) {
  return a && b && a->IsValid() && b->IsValid() && a->GetIdentifier() == b->GetIdentifier();
}

bool Includes(CefRefPtr<CefFrame> replaced, CefRefPtr<CefFrame> frame) {
  if (!replaced || replaced->IsMain()) return true;
  for (int i = 0; i < 64 && frame && frame->IsValid(); ++i) {
    if (SameFrame(replaced, frame)) return true;
    if (frame->IsMain()) return false;
    frame = frame->GetParent();
  }
  return true;
}
}  // namespace

// All grants and callbacks are confined to TID_UI. Chromium reports a
// combined request as active until both devices are gone. Its process-wide
// close events are attributable only if no other grant can overlap.
struct MediaAccess::Grant {
  explicit Grant(bool joint) : combined(joint), generation(++issued) { ++live; }
  ~Grant() { --live; }
  bool Exclusive() const { return live == 1 && issued == generation; }
  const bool combined;
  const uint64_t generation;
  static inline uint64_t issued = 0, live = 0;
};

bool MediaAccess::Current(const Track& track) const {
  if (retired_ || !track.frame || !track.frame->IsValid() ||
      Secure(track.frame->GetURL()) != track.origin) return false;
  auto browser = track.frame->GetBrowser();
  if (!browser || !browser->IsValid()) return false;
  auto top = browser->GetMainFrame();
  if (!top || !top->IsValid() || Secure(top->GetURL()) != track.top) return false;
  // Chromium checks the document's permissions policy before invoking CEF.
  // Reject opaque, detached, inherited and non-secure ancestor contexts too.
  auto frame = track.frame;
  for (int i = 0; i < 64 && frame && frame->IsValid(); ++i) {
    if (Secure(frame->GetURL()).empty()) return false;
    if (frame->IsMain()) return SameFrame(frame, top);
    frame = frame->GetParent();
  }
  return false;
}

void MediaAccess::Request(CefRefPtr<CefBrowser> browser, CefRefPtr<CefFrame> frame, int document,
                          const CefString& origin, uint32_t mask,
                          CefRefPtr<CefMediaAccessCallback> callback) {
  if (!callback) return;
  if (retired_ || !document || !browser || !frame || !frame->IsValid() || !frame->GetBrowser() ||
      !frame->GetBrowser()->IsSame(browser) || !browser->GetMainFrame() ||
      last_ > INT_MAX - 2) return callback->Cancel();
  // A screen picker may request desktop sound as well. Never grant it.
  if (mask == (kScreen | kDesktopAudio)) mask = kScreen;
  if (mask != kMic && mask != kCamera && mask != (kMic | kCamera) && mask != kScreen)
    return callback->Cancel();
  // CEF has one video indicator for camera and screen. Each gets a
  // distinct, single-use decision. A second grant for the same device or
  // an unrelated frame cannot inherit that aggregate signal.
  for (const auto& [bit, track] : granted_) {
    if ((mask & bit) || track.stopping || !Current(track) || track.document != document ||
        !SameFrame(track.frame, frame)) return callback->Cancel();
    if (track.grant && track.grant->combined && (mask & (kMic | kCamera)))
      return callback->Cancel();
  }
  Track first{0, document, 0, frame, Secure(origin), Secure(browser->GetMainFrame()->GetURL())};
  if (first.origin.empty() || first.top.empty() || !Current(first)) return callback->Cancel();
  // A conferencing site can ask separately for audio and video in
  // parallel. Serialize the questions and retain each CEF callback, with
  // at most one outstanding request for each device on this document.
  if (batch_) {
    if (batch_->next.document != document || !SameFrame(frame, batch_->next.frame) ||
        (mask & (batch_->next.bit | batch_->remaining | batch_->grant)) || waiting_.size() >= 2)
      return callback->Cancel();
    for (const auto& item : waiting_) {
      if (mask & item.remaining) return callback->Cancel();
    }
    waiting_.push_back(Batch{callback, first, 0, static_cast<int>(mask)});
    return;
  }
  batch_.emplace(Batch{callback, first, 0, static_cast<int>(mask)});
  Ask();
}

void MediaAccess::Next() {
  while (!batch_ && !waiting_.empty()) {
    auto item = std::move(waiting_.front());
    waiting_.pop_front();
    auto& track = item.next;
    if (!Current(track)) {
      item.callback->Cancel();
      continue;
    }
    Request(track.frame->GetBrowser(), track.frame, track.document, track.origin,
            item.remaining, std::move(item.callback));
  }
}

void MediaAccess::Ask() {
  auto& batch = *batch_;
  auto& track = batch.next;
  track.request = ++last_;
  track.bit = batch.remaining & -batch.remaining;
  batch.remaining &= ~track.bit;
  emit_(8, track.request, track.document, track.bit, track.origin + "\n" + track.top);
  if (!CefPostDelayedTask(TID_UI, new UiAction([weak = weak_from_this(), id = track.request] {
        if (auto self = weak.lock(); self && self->batch_ && self->batch_->next.request == id)
          self->Reject(kCancelled);
      }), 60000)) Reject(kCancelled);
}

void MediaAccess::Announce(const Track& track, int code) const {
  if (!retired_) emit_(9, track.request, track.document, code, {});
}

void MediaAccess::Reject(int code, int denied_bit) {
  if (!batch_) return;
  auto batch = std::move(*batch_);
  batch_.reset();
  // During OS review the last item is already in granted_. Emit exactly
  // one result per request, with the actionable failure after cancellations.
  Track failed = batch.next;
  for (int bit : {kMic, kCamera, kScreen}) {
    if (!(batch.grant & bit)) continue;
    auto track = granted_.extract(bit);
    if (!track) continue;
    if (bit == (denied_bit ? denied_bit : failed.bit)) failed = track.mapped();
    else Announce(track.mapped(), kCancelled);
  }
  Announce(failed, code);
  batch.callback->Cancel();
  Next();
}

void MediaAccess::Decide(int id, int document, MediaChoice choice, bool interactive) {
  if (retired_) return;
  if (choice == MediaChoice::Revoke) {
    for (const auto& [bit, track] : granted_) {
      if (track.request == id && track.document == document) {
        if (batch_ && (batch_->grant & bit)) return Reject(kCancelled);
        return Stop(bit);
      }
    }
    return;
  }
  if (!batch_ || batch_->checking || batch_->next.request != id ||
      batch_->next.document != document) return;
  auto track = batch_->next;
  if (!interactive || !Current(track)) return Reject(kCancelled);
  if (choice == MediaChoice::Deny || choice == MediaChoice::Block) return Reject(kDenied);
  if ((track.bit == kScreen) != (choice == MediaChoice::ShareDesktop))
    return Reject(kCancelled);
  granted_.emplace(track.bit, track);
  batch_->grant |= track.bit;
  Announce(track, kApproved);
  if (batch_->remaining) return Ask();
  CheckSystem(batch_->grant);
}

void MediaAccess::CheckSystem(int remaining) {
  if (!batch_) return;
  if (!Current(batch_->next)) return Reject(kCancelled);
  if (remaining) {
    const int bit = remaining & -remaining;
    batch_->checking = bit;
    const int id = batch_->next.request;
    return RequestSource(bit, [weak = weak_from_this(), bit, remaining, id](CaptureCheck result) {
      auto self = weak.lock();
      if (!self || !self->batch_ || self->batch_->checking != bit ||
          self->batch_->next.request != id) return;
      if (int failure = Failure(result)) return self->Reject(failure, bit);
      self->CheckSystem(remaining & ~bit);
    });
  }
  for (const auto& [bit, member] : granted_) {
    if (!(batch_->grant & bit)) continue;
    if (int failure = Failure(SourcePrivacy(bit))) return Reject(failure, bit);
  }
  auto completed = std::move(*batch_);
  batch_.reset();
  for (const auto& [bit, member] : granted_) {
    if ((completed.grant & bit) && !CefPostDelayedTask(TID_UI,
          new UiAction([weak = weak_from_this(), bit, request = member.request] {
            if (auto self = weak.lock()) self->Expire(bit, request);
          }), 30000)) {
      batch_.emplace(std::move(completed));
      return Reject(kCancelled);
    }
  }
  // getUserMedia requires all requested bits. Individual prompts must all
  // succeed before the single native callback is allowed to continue.
  auto group = std::make_shared<Grant>(completed.grant == (kMic | kCamera));
  for (auto& [bit, member] : granted_) {
    if (completed.grant & bit) member.grant = group;
  }
  completed.callback->Continue(completed.grant);
  // No bit transition is guaranteed when another video source starts.
  if (video_in_use_ && DualVideo()) MarkShared();
  Next();
}

void MediaAccess::Expire(int bit, int request) {
  auto it = granted_.find(bit);
  if (it == granted_.end() || it->second.request != request || it->second.started || it->second.shared) return;
  // Some OS denials do not produce a stream callback. A late start after
  // retirement would be unowned and must never be displayed as a grant.
  const int failure = Failure(SourcePrivacy(bit));
  Announce(it->second, failure ? failure : PortalRequired(bit) ? kPortalUnavailable : kUnavailable);
  granted_.erase(it);
}

void MediaAccess::Watch(int bit, int request) {
  auto it = granted_.find(bit);
  if (retired_ || it == granted_.end() || it->second.request != request || it->second.stopping) return;
  auto& track = it->second;
  const int failure = Failure(SourcePrivacy(bit));
  if (failure || !Current(track)) {
    if (failure) track.stopped_code = failure;
    return Stop(bit);
  }
  if (!CefPostDelayedTask(TID_UI, new UiAction([weak = weak_from_this(), bit, request] {
        if (auto self = weak.lock()) self->Watch(bit, request);
      }), 2000)) Stop(bit);
}

bool MediaAccess::Owns(bool video, bool audio) const {
  auto has = [this](int bit) { return granted_.contains(bit) && (!batch_ || !(batch_->grant & bit)); };
  return (!video || has(kCamera) || has(kScreen)) && (!audio || has(kMic));
}

bool MediaAccess::DualVideo() const {
  auto issued = [this](int bit) {
    auto it = granted_.find(bit);
    return it != granted_.end() && it->second.grant != nullptr;
  };
  return issued(kCamera) && issued(kScreen);
}

void MediaAccess::MarkShared() {
  // Do not turn an aggregate signal into a per-device start receipt or
  // remember it as session permission. Keep both grants visible/revocable.
  for (int bit : {kCamera, kScreen}) {
    auto& track = granted_.at(bit);
    if (track.stopping || track.shared) continue;
    track.shared = true;
    Announce(track, kSharedVideo);
    if (!track.started) Watch(bit, track.request);
  }
}

void MediaAccess::Changed(bool video, bool audio) {
  if (retired_) return;
  video_in_use_ = video;
  if (video && DualVideo()) MarkShared();
  for (auto it = granted_.begin(); it != granted_.end();) {
    auto& [bit, track] = *it;
    const bool active = bit == kMic ? audio : video;
    if (batch_ && (batch_->grant & bit)) { ++it; continue; }
    if (active && !track.started && !track.shared && !track.stopping) {
      if (!Current(track)) { Stop(bit); ++it; continue; }
      track.started = true;
      Announce(track, kStarted);
      Watch(bit, track.request);
    } else if (!active && (track.started || track.shared || track.stopping)) {
      const int failure = Failure(SourcePrivacy(bit));
      Announce(track, failure ? failure : track.stopped_code);
      it = granted_.erase(it);
      continue;
    }
    ++it;
  }
}

void MediaAccess::Stop(int bit) {
  auto it = granted_.find(bit);
  if (it == granted_.end() || it->second.stopping) return;
  auto& track = it->second;
  track.stopping = true;
  Announce(track, kStopping);
  auto browser = track.frame->GetBrowser();
  if (!browser || !browser->IsValid()) return;
  const auto request = track.request;
  if (!CefPostDelayedTask(TID_UI, new UiAction([weak = weak_from_this(), bit, request, browser] {
        if (auto self = weak.lock(); self && !self->retired_) {
          auto pending = self->granted_.find(bit);
          if (pending != self->granted_.end() && pending->second.request == request && browser->IsValid())
            browser->GetHost()->CloseBrowser(true);
        }
      }), 1500)) return browser->GetHost()->CloseBrowser(true);
  bool current_main = (track.started || track.shared) && Current(track) && track.frame->IsMain();
  std::function<void()> native_stop;
  if (current_main && track.grant && track.grant->combined && granted_.size() == 2 &&
      granted_.contains(kCamera) && granted_.contains(kMic)) {
    const auto& other = granted_.at(bit == kMic ? kCamera : kMic);
    current_main = track.grant->Exclusive() && other.grant == track.grant &&
        other.started && !other.stopping && Current(other);
    if (current_main) native_stop = [weak = weak_from_this(), bit, request] {
      auto self = weak.lock();
      if (!self || self->retired_ || self->granted_.size() != 2) return;
      auto it = self->granted_.find(bit);
      if (it == self->granted_.end()) return;
      auto& member = it->second;
      if (member.request != request || !member.stopping || !self->Current(member) ||
          !member.grant || !member.grant->Exclusive()) return;
      const int failure = Failure(SourcePrivacy(bit));
      self->Announce(member, failure ? failure : member.stopped_code);
      self->granted_.erase(it);
    };
  }
  StopCapture(browser, bit, track.origin, track.top, current_main, std::move(native_stop));
}

void MediaAccess::Cancel(CefRefPtr<CefFrame> replacing) {
  if (!batch_ || !Includes(replacing, batch_->next.frame)) return;
  auto waiting = std::move(waiting_);
  waiting_.clear();
  for (auto& item : waiting) item.callback->Cancel();
  Reject(kCancelled);
}

void MediaAccess::Navigated(CefRefPtr<CefFrame> frame) {
  Cancel(frame);
  for (auto& [bit, track] : granted_) {
    if (Includes(frame, track.frame)) Stop(bit);
  }
}

void MediaAccess::Retire() {
  retired_ = true;
  Cancel();
  granted_.clear();
}
}  // namespace tao_browser
