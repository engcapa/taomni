#pragma once
#include "include/cef_download_handler.h"
#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <string>

namespace tao_browser {

// CEF owns original responses. Retrying, replaying or exporting a URL from
// this handler would lose the request's authentication and method semantics.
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

struct DownloadServices {
  // All decisions run on UI and are scoped by the native page owner. Only a
  // previously approved response gets a fresh private staging path. The
  // supervisor verifies bytes, marks origins and publishes separately.
  std::function<bool(uint64_t, const std::string&, const std::string&)> allow;
  std::function<CefString(const OriginalDownload&)> reserve;
  std::function<void(const OriginalDownload&)> progress;
};

class Downloads {
 public:
  explicit Downloads(std::shared_ptr<const DownloadServices> services);
  bool CanStart(uint64_t navigation, const std::string& address, const std::string& method);
  bool Before(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
              CefRefPtr<CefBeforeDownloadCallback> cb);
  void Update(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
              CefRefPtr<CefDownloadItemCallback> cb);
  enum class Action { Cancel, Pause, Resume };
  bool Control(uint32_t id, Action action);
  void Revoke();

 private:
  struct Task {
    OriginalDownload response;
    CefRefPtr<CefDownloadItemCallback> control;
    CefString staging;
  };
  std::shared_ptr<const DownloadServices> services_;
  std::map<uint32_t, Task> tasks_;
  bool revoked_ = false;
};
}  // namespace tao_browser
