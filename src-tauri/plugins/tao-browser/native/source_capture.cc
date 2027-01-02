#include "source_capture.h"
#include "source_text.h"
#include <algorithm>
#include <cstring>
#include <atomic>
#include <utility>

namespace tao_browser {
namespace {
std::string WithoutFragment(const std::string& url) {
  return url.substr(0, url.find('#'));
}
std::string Lower(std::string value) {
  for (auto& c : value) {
    if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
  }
  return value;
}
bool NoStore(CefRefPtr<CefResponse> response) {
  // GetHeaderByName returns only the first field in CEF 8127. Inspect
  // duplicate Cache-Control fields too. No response headers are retained.
  CefResponse::HeaderMap fields;
  response->GetHeaderMap(fields);
  return std::any_of(fields.begin(), fields.end(), [](const auto& item) {
    return Lower(item.first.ToString()) == "cache-control" &&
        Lower(item.second.ToString()).find("no-store") != std::string::npos;
  });
}
}  // namespace

struct SourceCapture::Candidate {
  explicit Candidate(std::string target) : url(std::move(target)) {}
  const std::string url;
  std::atomic<bool> html{false}, replayable{false};
  std::atomic<ToolState> result{ToolState::Incomplete};
  // IO owns all mutable data until the terminal release store. The reader
  // will only access the body after an acquire of Original.
  SourceBytes bytes;
  std::string charset;
  uint64_t request = 0;
  bool approved = false, filtering = false, drained = false, succeeded = false;

  void Finish() {
    if (drained && succeeded && approved)
      result.store(bytes.Available() ? ToolState::Original : ToolState::TooLarge);
  }
};

namespace {
class CopyFilter final : public CefResponseFilter {
 public:
  explicit CopyFilter(std::weak_ptr<SourceCapture::Candidate> target) : target_(std::move(target)) {}
  ~CopyFilter() override {
    if (auto entry = target_.lock()) {
      entry->drained = true;
      entry->Finish();
    }
  }
  bool InitFilter() override { return true; }
  FilterStatus Filter(void* data, size_t size, size_t& read, void* output,
                      size_t capacity, size_t& written) override {
    read = written = std::min(size, capacity);
    if (written) {
      if (auto entry = target_.lock(); entry && entry->approved) {
        entry->bytes.Pass(data, size, output, capacity);
      } else {
        std::memcpy(output, data, written);
      }
    }
    return read < size ? RESPONSE_FILTER_NEED_MORE_DATA : RESPONSE_FILTER_DONE;
  }

 private:
  std::weak_ptr<SourceCapture::Candidate> target_;
  IMPLEMENT_REFCOUNTING(CopyFilter);
};
}  // namespace

void SourceCapture::Begin(const std::string& url) {
  std::lock_guard guard(pending_);
  candidate_ = std::make_shared<Candidate>(WithoutFragment(url));
}
void SourceCapture::Commit(int document, const std::string& url) {
  document_ = document;
  std::lock_guard guard(pending_);
  committed_ = std::move(candidate_);
  if (committed_ && committed_->url != WithoutFragment(url)) committed_.reset();
}
void SourceCapture::Abort() {
  std::lock_guard guard(pending_);
  candidate_.reset();
}
void SourceCapture::Reset() {
  Abort();
  document_ = 0;
  committed_.reset();
}

void SourceCapture::Bind(CefRefPtr<CefRequest> request) {
  std::lock_guard guard(pending_);
  auto entry = candidate_;
  if (!entry || !request || request->GetResourceType() != RT_MAIN_FRAME ||
      entry->url != WithoutFragment(request->GetURL())) return;
  auto id = request->GetIdentifier();
  if (!id || entry->request) {
    // Ambiguous overlapping requests may not be promoted by a URL match.
    entry->approved = false;
    entry->result.store(ToolState::Unsupported);
    return;
  }
  std::erase_if(io_, [](const auto& item) { return item.second.expired(); });
  entry->request = id;
  io_[id] = entry;
}

std::shared_ptr<SourceCapture::Candidate> SourceCapture::Find(CefRefPtr<CefRequest> request) {
  if (!request || request->GetResourceType() != RT_MAIN_FRAME) return {};
  auto found = io_.find(request->GetIdentifier());
  if (found == io_.end()) return {};
  auto entry = found->second.lock();
  if (!entry || entry->url != WithoutFragment(request->GetURL())) return {};
  return entry;
}

void SourceCapture::Headers(CefRefPtr<CefRequest> request, CefRefPtr<CefResponse> response) {
  auto entry = Find(request);
  if (!entry || !response || entry->result.load() != ToolState::Incomplete) return;
  if (response->GetStatus() < 200 || response->GetStatus() >= 300 ||
      response->GetStatus() == 206 || Lower(response->GetMimeType()) != "text/html" ||
      !response->GetHeaderByName("Content-Range").empty() ||
      Lower(response->GetHeaderByName("Content-Disposition")).find("attachment") != std::string::npos) {
    entry->result.store(ToolState::Unsupported);
    return;
  }
  entry->html.store(true);
  if (!retain_ || NoStore(response)) {
    entry->result.store(ToolState::NotRetained);
    return;
  }
  entry->charset = response->GetCharset().ToString();
  entry->approved = true;
}

CefRefPtr<CefResponseFilter> SourceCapture::Filter(CefRefPtr<CefRequest> request) {
  auto entry = Find(request);
  if (!entry || !entry->approved || entry->filtering) return nullptr;
  entry->filtering = true;
  return new CopyFilter(entry);
}

void SourceCapture::Complete(CefRefPtr<CefRequest> request, bool success, int64_t encoded_length) {
  auto entry = Find(request);
  if (!entry) return;
  io_.erase(entry->request);
  if (!success) {
    entry->approved = false;
    entry->bytes.Discard();
    entry->result.store(ToolState::Incomplete);
  } else if (entry->approved) {
    entry->succeeded = true;
    if (request->GetMethod() == "GET" && !request->GetPostData() &&
        request->GetHeaderByName("Authorization").empty() &&
        request->GetHeaderByName("Proxy-Authorization").empty()) {
      entry->replayable.store(true);
    }
    if (!entry->filtering && encoded_length == 0) entry->result.store(ToolState::Empty);
    else entry->Finish();
  }
}

bool SourceCapture::Replayable(int document, const std::string& url) const {
  return document == document_ && committed_ && committed_->url == url &&
      url.starts_with("https://") && url.find_first_of("?#") == std::string::npos &&
      committed_->replayable.load();
}

ToolState SourceCapture::Read(int document, bool original, std::string& utf8) const {
  if (!document || document != document_) return ToolState::Stale;
  if (!committed_) return ToolState::Incomplete;
  auto result = committed_->result.load();
  if (!original) return committed_->html.load() ? ToolState::Snapshot : result;
  if (result != ToolState::Original) return result;
  switch (DecodeSource(committed_->bytes.Read(), committed_->charset, utf8)) {
    case SourceResult::Ok: return ToolState::Original;
    case SourceResult::Empty: return ToolState::Empty;
    case SourceResult::Encoding: return ToolState::Encoding;
    case SourceResult::TooLarge: return ToolState::TooLarge;
  }
  return ToolState::SourceFailed;
}
}  // namespace tao_browser
