#pragma once
#include "include/cef_download_handler.h"
#include "include/cef_request.h"
#include "include/cef_response.h"

#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <vector>

class CefFrame;

namespace tao_browser {
class RangeClient;

// Only the supervised native session sees these messages. The WebView
// receives a task ID, progress and a neutral name. It cannot set a path.
struct DownloadServices {
  std::function<bool(std::vector<uint8_t>)> send;
};

struct OriginalDownload {
  uint32_t id;
  uint64_t navigation;
  std::string original;
  std::string final_url;
  int64_t received;
  int64_t total;
  bool paused;
  enum class State { Receiving, Completed, Canceled, Interrupted } state;
};

class Downloads {
 public:
  explicit Downloads(std::shared_ptr<const DownloadServices> services);
  ~Downloads();
  bool CanStart(uint64_t navigation, const std::string& address, const std::string& method);
  void Headers(CefRefPtr<CefRequest> request, CefRefPtr<CefResponse> response);
  bool Before(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
              CefRefPtr<CefBeforeDownloadCallback> cb);
  void Update(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
              CefRefPtr<CefDownloadItemCallback> cb);
  bool Control(std::span<const uint8_t> body, CefRefPtr<CefFrame> frame);
  void Revoke();

 private:
  struct Task {
    OriginalDownload response{};
    CefRefPtr<CefDownloadItemCallback> control;
    CefRefPtr<CefBeforeDownloadCallback> waiting;
    CefString staging;
  };
  struct HeadersForDownload {
    std::string url;
    std::string digest;
    std::string etag;
    int64_t size;
  };
  bool Begin(const OriginalDownload& download, bool get);
  void Report(const OriginalDownload& download);
  std::shared_ptr<const DownloadServices> services_;
  std::map<uint32_t, Task> tasks_;
  std::map<uint32_t, CefRefPtr<RangeClient>> ranges_;
  std::map<std::string, std::pair<uint64_t, bool>> permits_;
  std::mutex mutex_;
  std::optional<HeadersForDownload> headers_;
  bool revoked_ = false;
};
}  // namespace tao_browser
