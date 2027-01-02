#pragma once

#include "downloads.h"
#include "include/cef_frame.h"
#include "include/cef_urlrequest.h"

namespace tao_browser {

// Explicit, credential-free Range requests in the already verified page
// context. The host revalidates all metadata before writing a single byte.
class RangeClient final : public CefURLRequestClient {
 public:
  using OnDone = std::function<void(uint32_t)>;
  RangeClient(uint32_t id, std::shared_ptr<const DownloadServices> pipe, OnDone release)
      : id_(id), pipe_(std::move(pipe)), release_(std::move(release)) {}
  bool Start(CefRefPtr<CefFrame> frame, std::span<const uint8_t> payload);
  void Stop(bool detach);
  void OnRequestComplete(CefRefPtr<CefURLRequest> request) override;
  void OnDownloadData(CefRefPtr<CefURLRequest> request, const void* data, size_t length) override;
  void OnUploadProgress(CefRefPtr<CefURLRequest>, int64_t, int64_t) override {}
  void OnDownloadProgress(CefRefPtr<CefURLRequest>, int64_t, int64_t) override {}
  bool GetAuthCredentials(bool, const CefString&, int, const CefString&, const CefString&,
                          CefRefPtr<CefAuthCallback>) override { return false; }

 private:
  bool Headers(CefRefPtr<CefURLRequest> request);
  bool Send(char kind, const void* data = nullptr, size_t length = 0);
  uint32_t id_;
  std::shared_ptr<const DownloadServices> pipe_;
  OnDone release_;
  CefRefPtr<CefURLRequest> request_;
  bool started_ = false, headers_ = false, cancelled_ = false;
  IMPLEMENT_REFCOUNTING(RangeClient);
};

}  // namespace tao_browser
