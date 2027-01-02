#include "downloads.h"
#include "download_range.h"
#include "include/cef_parser.h"

#include <algorithm>
#include <charconv>
#include <filesystem>
#include <utility>

namespace tao_browser {
namespace {
constexpr int64_t kLimit = 8LL * 1024 * 1024 * 1024;
using State = OriginalDownload::State;
OriginalDownload Snapshot(uint64_t navigation, CefRefPtr<CefDownloadItem> item) {
  return {item->GetId(), navigation, item->GetOriginalUrl().ToString(), item->GetURL().ToString(),
          item->GetReceivedBytes(), item->GetTotalBytes(), item->IsPaused(),
          item->IsComplete() ? State::Completed : item->IsCanceled() ? State::Canceled :
          item->IsInterrupted() ? State::Interrupted : State::Receiving};
}
bool Sane(const OriginalDownload& d) {
  return d.navigation && d.id && !d.original.empty() && !d.final_url.empty() &&
         d.original.size() <= 8192 && d.final_url.size() <= 8192 &&
         d.total >= -1 && d.total <= kLimit && d.received >= 0 && d.received <= kLimit &&
         (d.total <= 0 || d.received <= d.total);
}
bool Matches(const OriginalDownload& a, const OriginalDownload& b) {
  return a.navigation == b.navigation && a.original == b.original && a.final_url == b.final_url &&
         a.id == b.id && b.received >= a.received && (a.total <= 0 || a.total == b.total);
}
std::string Lower(std::string value) {
  for (auto& c : value) {
    if (c >= 'A' && c <= 'Z') c = static_cast<char>(c + ('a' - 'A'));
  }
  return value;
}
std::string Single(const CefResponse::HeaderMap& headers, const std::string& name) {
  std::optional<std::string> result;
  for (const auto& [key, value] : headers) {
    if (Lower(key.ToString()) != name) continue;
    if (result || value.length() > 512) return "invalid-multiple-values";
    result = value.ToString();
  }
  return result.value_or("");
}
bool Send(const DownloadServices& services, const OriginalDownload& d, const char* state,
          const std::string* digest = nullptr, const std::string* tag = nullptr) {
  auto info = CefDictionaryValue::Create();
  info->SetString("event", state);
  info->SetDouble("id", static_cast<double>(d.id));
  info->SetDouble("received", static_cast<double>(d.received));
  if (d.total > 0) info->SetDouble("total", static_cast<double>(d.total));
  if (digest) {
    info->SetString("address", d.final_url);
    info->SetString("original", d.original);
    if (!digest->empty()) info->SetString("digest", *digest);
    if (tag && !tag->empty()) info->SetString("tag", *tag);
  }
  auto value = CefValue::Create();
  value->SetDictionary(info);
  auto json = CefWriteJSON(value, JSON_WRITER_OMIT_DOUBLE_TYPE_PRESERVATION).ToString();
  if (json.empty() || json.size() > 32766) return false;
  std::vector<uint8_t> bytes{'D'};
  bytes.insert(bytes.end(), json.begin(), json.end());
  return services.send(std::move(bytes));
}
}  // namespace

Downloads::Downloads(std::shared_ptr<const DownloadServices> services)
    : services_(std::move(services)) {}

Downloads::~Downloads() { Revoke(); }

bool Downloads::CanStart(uint64_t navigation, const std::string& url, const std::string& method) {
  if (revoked_ || !services_ || !services_->send || tasks_.size() >= 4 || !navigation ||
      url.empty() || url.size() > 8192 || (method != "GET" && method != "POST")) return false;
  std::erase_if(permits_, [navigation](const auto& entry) { return entry.second.first != navigation; });
  if (permits_.size() >= 4) return false;
  return permits_.emplace(url, std::pair{navigation, method == "GET"}).second;
}

// This is the IO callback. A response can supply a validator only for a
// top-level, single representation. Never collect cookies or headers for disk.
void Downloads::Headers(CefRefPtr<CefRequest> request, CefRefPtr<CefResponse> response) {
  if (!services_ || !request || !response || request->GetResourceType() != RT_MAIN_FRAME) return;
  std::lock_guard guard(mutex_);
  headers_.reset();
  const auto url = request->GetURL().ToString();
  if (url.size() > 8192 || response->GetStatus() != 200) return;
  CefResponse::HeaderMap map;
  response->GetHeaderMap(map);
  if (!Lower(Single(map, "content-disposition")).starts_with("attachment")) return;
  auto digest = Single(map, "content-digest");
  auto legacy = Single(map, "digest");
  if (!legacy.empty()) digest = digest.empty() ? legacy : "conflicting-digests";
  const auto length = Single(map, "content-length");
  int64_t size = 0;
  const auto [end, error] = std::from_chars(length.data(), length.data() + length.size(), size);
  const auto policy = Lower(Single(map, "cache-control"));
  const auto encoding = Lower(Single(map, "content-encoding"));
  const auto tag = Single(map, "etag");
  // Only immutable public HTTPS GETs with a digest, exact size and strong
  // validator are eligible for an explicit byte-range request.
  const bool resumable = request->GetMethod() == "GET" && !request->GetPostData() &&
      url.starts_with("https://") && url.find_first_of("?#") == std::string::npos &&
      request->GetHeaderByName("Authorization").empty() && request->GetHeaderByName("Cookie").empty() &&
      Single(map, "set-cookie").empty() && Single(map, "vary").empty() && !digest.empty() &&
      (encoding.empty() || encoding == "identity") && Lower(Single(map, "accept-ranges")) == "bytes" &&
      (policy == "public, immutable" || policy == "immutable, public") &&
      error == std::errc{} && end == length.data() + length.size() && size > 0 && size <= kLimit &&
      tag.size() >= 3 && tag.front() == '"' && tag.back() == '"';
  headers_ = HeadersForDownload{url, std::move(digest), resumable ? tag : "", size};
}

bool Downloads::Begin(const OriginalDownload& d, bool get) {
  HeadersForDownload evidence{};
  {
    std::lock_guard guard(mutex_);
    if (headers_ && headers_->url == d.final_url) evidence = std::move(*headers_);
    headers_.reset();
  }
  if (!get || d.final_url != d.original || d.total != evidence.size) evidence.etag.clear();
  return Send(*services_, d, "begin", &evidence.digest, &evidence.etag);
}

void Downloads::Report(const OriginalDownload& d) {
  const char* state = d.state == State::Completed ? "complete" :
      d.state == State::Canceled ? "cancelled" : d.state == State::Interrupted ? "interrupted" :
      d.paused ? "paused" : "receiving";
  Send(*services_, d, state);
}

bool Downloads::Before(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
                       CefRefPtr<CefBeforeDownloadCallback> cb) {
  if (!services_ || !services_->send || revoked_ || !item || !item->IsValid() || !cb) return false;
  const auto d = Snapshot(navigation, item);
  if (!Sane(d) || d.state != State::Receiving) return false;
  auto permission = permits_.extract(d.original);
  if (permission.empty() && d.final_url != d.original) permission = permits_.extract(d.final_url);
  if (permission.empty() || permission.mapped().first != navigation) return false;
  auto found = tasks_.find(d.id);
  if (found == tasks_.end() && tasks_.size() >= 4) return false;
  if (found != tasks_.end() && (!found->second.staging.empty() || found->second.waiting ||
      !Matches(found->second.response, d))) return false;
  if (!Begin(d, permission.mapped().second)) return false;
  auto& task = tasks_[d.id];
  task.response = d;
  task.waiting = cb;
  return true;
}

void Downloads::Update(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
                       CefRefPtr<CefDownloadItemCallback> cb) {
  if (!cb) return;
  if (revoked_ || !services_ || !services_->send || !item || !item->IsValid()) {
    cb->Cancel();
    return;
  }
  auto found = tasks_.find(item->GetId());
  // Progress for an already authorized response stays with its first
  // document even if the user navigates this tab while the bytes arrive.
  auto d = Snapshot(found == tasks_.end() ? navigation : found->second.response.navigation, item);
  if (!Sane(d) || (found == tasks_.end() && tasks_.size() >= 4) ||
      (found != tasks_.end() && !Matches(found->second.response, d))) {
    if (found != tasks_.end()) {
      auto failed = found->second.response;
      const bool active = !found->second.staging.empty() || found->second.waiting;
      tasks_.erase(found);
      failed.state = State::Interrupted;
      if (active) Report(failed);
    }
    cb->Cancel();
    return;
  }
  if (d.state == State::Receiving) {
    auto& task = tasks_[d.id];
    task.control = cb;
    task.response = d;
    if (!task.staging.empty()) Report(d);
    return;
  }
  if (found == tasks_.end()) return;
  const auto staging = found->second.staging;
  const bool waiting = !!found->second.waiting;
  tasks_.erase(found);
  if (staging.empty() && !waiting) return;
  if (d.state == State::Completed &&
      (staging.empty() || item->GetFullPath() != staging || (d.total > 0 && d.received != d.total)))
    d.state = State::Interrupted;
  Report(d);
}

bool Downloads::Control(std::span<const uint8_t> body, CefRefPtr<CefFrame> frame) {
  if (revoked_ || !services_ || body.size() < 5) return false;
  const uint8_t action = body.front();
  uint32_t id = 0;
  for (int i = 0; i < 4; ++i) id |= uint32_t(body[1 + i]) << (8 * i);
  if (id >= 0x40000000u && id < 0x80000000u) {
    if (action == 'N') {
      if (!frame || ranges_.size() >= 4 || ranges_.contains(id)) return false;
      CefRefPtr<RangeClient> client = new RangeClient(id, services_, [this](auto key) { ranges_.erase(key); });
      ranges_[id] = client;
      if (!client->Start(frame, body.subspan(5))) ranges_.erase(id);
      return true;
    }
    if (body.size() != 5 || (action != 'P' && action != 'C')) return false;
    if (auto item = ranges_.find(id); item != ranges_.end()) {
      auto client = item->second;
      client->Stop(false);
    }
    return true;
  }
  if (!id || (action != 'B' && body.size() != 5)) return false;
  auto it = tasks_.find(id);
  if (it == tasks_.end()) return true;  // Terminal update won the race.
  auto& task = it->second;
  if (action == 'B') {
    if (!task.waiting || !task.staging.empty() || body.size() <= 5 || body.size() > 32768) return false;
    std::string path(body.begin() + 5, body.end());
    if (path.find('\0') != std::string::npos) return false;
    CefString location(path);
    if (!std::filesystem::path(location.ToString16()).is_absolute()) return false;
    task.staging = location;
    auto begin = std::move(task.waiting);
    begin->Continue(location, false);
    return true;
  }
  auto cb = task.control;
  if (action == 'C') {
    auto stopped = task.response;
    tasks_.erase(it);
    if (cb) cb->Cancel();
    stopped.state = State::Canceled;
    Report(stopped);
    return true;
  }
  if (!cb || task.staging.empty()) return false;
  if (action == 'P') cb->Pause();
  else if (action == 'R') cb->Resume();
  else return false;
  return true;
}

void Downloads::Revoke() {
  if (revoked_) return;
  revoked_ = true;
  auto ranges = std::move(ranges_);
  for (auto& [key, client] : ranges) client->Stop(true);
  auto tasks = std::move(tasks_);
  permits_.clear();
  for (auto& [id, task] : tasks) {
    if (task.control) task.control->Cancel();
    if (!task.staging.empty() || task.waiting) {
      task.response.state = State::Canceled;
      Report(task.response);
    }
  }
}
}  // namespace tao_browser
