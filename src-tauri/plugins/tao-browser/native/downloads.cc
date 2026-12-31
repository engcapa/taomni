#include "downloads.h"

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
}  // namespace

Downloads::Downloads(std::shared_ptr<const DownloadServices> services)
    : services_(std::move(services)) {}

bool Downloads::CanStart(uint64_t navigation, const std::string& url, const std::string& method) {
  return !revoked_ && services_ && services_->allow && services_->reserve && services_->progress &&
         tasks_.size() < 4 && navigation && services_->allow(navigation, url, method);
}

bool Downloads::Before(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
                       CefRefPtr<CefBeforeDownloadCallback> cb) {
  if (!services_ || !services_->reserve || !services_->progress || revoked_ ||
      !item || !item->IsValid() || !cb) return false;
  auto d = Snapshot(navigation, item);
  if (!Sane(d) || d.state != State::Receiving) return false;
  auto found = tasks_.find(d.id);
  if (found == tasks_.end() && tasks_.size() >= 4) return false;
  if (found != tasks_.end() && (!found->second.staging.empty() || !Matches(found->second.response, d)))
    return false;
  auto staging = services_->reserve(d);
  if (revoked_ || staging.empty() ||
      !std::filesystem::path(staging.ToString16()).is_absolute()) return false;
  auto& task = tasks_[d.id];
  task.response = d;
  task.staging = staging;
  cb->Continue(staging, false);
  return true;
}

void Downloads::Update(uint64_t navigation, CefRefPtr<CefDownloadItem> item,
                       CefRefPtr<CefDownloadItemCallback> cb) {
  if (!cb) return;
  if (revoked_ || !services_ || !services_->progress || !item || !item->IsValid()) {
    cb->Cancel();
    return;
  }
  const auto d = Snapshot(navigation, item);
  auto found = tasks_.find(d.id);
  if (!Sane(d) || (found == tasks_.end() && tasks_.size() >= 4) ||
      (found != tasks_.end() && !Matches(found->second.response, d))) {
    cb->Cancel();
    return;
  }
  // CEF may deliver the first progress notification before Before().
  if (d.state == State::Receiving) {
    auto& task = tasks_[d.id];
    task.control = cb;
    task.response = d;
    if (!task.staging.empty()) services_->progress(d);
    return;
  }
  if (found == tasks_.end()) return;
  const auto staging = found->second.staging;
  tasks_.erase(found);
  if (staging.empty()) return;
  if (d.state == State::Completed &&
      (item->GetFullPath() != staging || (d.total > 0 && d.received != d.total))) {
    auto failed = d;
    failed.state = State::Interrupted;
    services_->progress(failed);
    return;
  }
  services_->progress(d);
}

bool Downloads::Control(uint32_t id, Action action) {
  auto it = tasks_.find(id);
  if (it == tasks_.end() || revoked_ || !it->second.control || it->second.staging.empty())
    return false;
  auto cb = it->second.control;
  if (action == Action::Cancel) cb->Cancel();
  else if (action == Action::Pause && !it->second.response.paused) cb->Pause();
  else if (action == Action::Resume && it->second.response.paused) cb->Resume();
  else return false;
  return true;
}

void Downloads::Revoke() {
  revoked_ = true;
  auto tasks = std::move(tasks_);
  for (auto& [id, task] : tasks) {
    if (task.control) task.control->Cancel();
    if (!task.staging.empty()) {
      task.response.state = State::Canceled;
      services_->progress(task.response);
    }
  }
}
}  // namespace tao_browser
