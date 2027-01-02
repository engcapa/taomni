#pragma once
#include "page_tools.h"
#include "include/cef_response_filter.h"
#include "include/cef_response.h"
#include <map>
#include <memory>
#include <mutex>

namespace tao_browser {

// Per Browser. Navigation begins on UI before OnBeforeResourceLoad on IO.
// A candidate is consumed exactly once by the corresponding UI commit.
// Only a matching final main request can write to it.
class SourceCapture {
 public:
  struct Candidate;
  explicit SourceCapture(bool retain) : retain_(retain) {}
  void Begin(const std::string& url);
  void Commit(int document, const std::string& url);
  bool Replayable(int document, const std::string& url) const;
  void Abort();
  void Reset();
  ToolState Read(int document, bool original, std::string& utf8) const;

  void Bind(CefRefPtr<CefRequest> request);
  void Headers(CefRefPtr<CefRequest> request, CefRefPtr<CefResponse> response);
  CefRefPtr<CefResponseFilter> Filter(CefRefPtr<CefRequest> request);
  void Complete(CefRefPtr<CefRequest> request, bool success, int64_t encoded_length);

 private:
  std::shared_ptr<Candidate> Find(CefRefPtr<CefRequest> request);
  const bool retain_;
  std::mutex pending_;
  std::shared_ptr<Candidate> candidate_;  // guarded by pending_
  std::shared_ptr<Candidate> committed_;  // UI only
  int document_ = 0;
  std::map<uint64_t, std::weak_ptr<Candidate>> io_;
};
}  // namespace tao_browser
