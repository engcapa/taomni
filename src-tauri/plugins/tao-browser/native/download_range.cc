#include "download_range.h"
#include "download_range_owner.h"

#include "include/cef_parser.h"
#include "web_policy.h"

#include <algorithm>
#include <cstring>
#include <utility>

namespace tao_browser {

bool RangeClient::Start(CefRefPtr<CefFrame> frame, std::span<const uint8_t> payload) {
  if (std::exchange(started_, true) || !release_ || cancelled_) return false;
  auto failed = [this] { Send('F'); return false; };
  if (!frame || !frame->IsValid() || !frame->IsMain() || payload.size() > 32760) return failed();
  auto parsed = CefParseJSON(payload.data(), payload.size(), JSON_PARSER_RFC);
  if (!parsed || parsed->GetType() != VTYPE_DICTIONARY) return failed();
  auto d = parsed->GetDictionary();
  const std::string url = d->GetString("address").ToString();
  const std::string range = d->GetString("range").ToString();
  const std::string tag = d->GetString("tag").ToString();
  if (d->GetSize() != 3 || !WebRequest(url, "GET", false) || !url.starts_with("https://") ||
      url.find_first_of("?#") != url.npos || !range.starts_with("bytes=") ||
      range.size() < 8 || range.size() > 20 || range.back() != '-' ||
      !std::all_of(range.begin() + 6, range.end() - 1, [](char c) { return c >= '0' && c <= '9'; }) ||
      tag.size() < 3 || tag.size() > 512 || tag.front() != '"' || tag.back() != '"' ||
      !std::all_of(tag.begin() + 1, tag.end() - 1, [](char c) { return c >= 33 && c < 127 && c != '"'; }))
    return failed();
  auto request = CefRequest::Create();
  request->SetURL(url);
  request->SetMethod("GET");
  request->SetFlags(UR_FLAG_DISABLE_CACHE | UR_FLAG_STOP_ON_REDIRECT);
  request->SetHeaderByName("Range", range, true);
  request->SetHeaderByName("If-Range", tag, true);
  request_ = frame->CreateURLRequest(request, this);
  if (!request_) Send('F');
  return !!request_;
}

bool RangeClient::Send(char kind, const void* data, size_t length) {
  if (!release_ || !pipe_ || length > 32760) return false;
  std::vector<uint8_t> message(7 + length);
  message[0] = 'D';
  message[1] = 'X';
  for (int i = 0; i < 4; ++i) message[i + 2] = static_cast<uint8_t>(id_ >> (8 * i));
  message[6] = static_cast<uint8_t>(kind);
  if (length) std::memcpy(message.data() + 7, data, length);
  return pipe_->send(std::move(message));
}

bool RangeClient::Headers(CefRefPtr<CefURLRequest> request) {
  auto response = request->GetResponse();
  if (!response || request->ResponseWasCached()) return false;
  auto metadata = CefDictionaryValue::Create();
  metadata->SetInt("status", response->GetStatus());
  metadata->SetString("range", response->GetHeaderByName("Content-Range"));
  metadata->SetString("length", response->GetHeaderByName("Content-Length"));
  metadata->SetString("tag", response->GetHeaderByName("ETag"));
  metadata->SetString("encoding", response->GetHeaderByName("Content-Encoding"));
  auto value = CefValue::Create();
  value->SetDictionary(metadata);
  const auto json = CefWriteJSON(value, JSON_WRITER_DEFAULT).ToString();
  headers_ = !json.empty() && Send('H', json.data(), json.size());
  return headers_ && response->GetStatus() == 206;
}

void RangeClient::OnDownloadData(CefRefPtr<CefURLRequest> request, const void* data, size_t length) {
  if (cancelled_ || !release_) return;
  if (!data || !OwnsRange(this, request_, request) || (!headers_ && !Headers(request))) {
    Stop(false);
    return;
  }
  auto* input = static_cast<const uint8_t*>(data);
  while (length) {
    const size_t next = std::min<size_t>(32760, length);
    if (!Send('B', input, next)) {
      Stop(false);
      return;
    }
    input += next;
    length -= next;
  }
}

void RangeClient::OnRequestComplete(CefRefPtr<CefURLRequest> request) {
  const bool owned = !cancelled_ && release_ && OwnsRange(this, request_, request);
  request_ = nullptr;
  if (!release_) return;
  if (owned && !headers_ && request->GetResponse()) Headers(request);
  Send(cancelled_ ? 'C' : owned && headers_ && request->GetRequestStatus() == UR_SUCCESS ? 'T' : 'F');
  auto release = std::move(release_);
  release(id_);
}

void RangeClient::Stop(bool detach) {
  if (detach) release_ = nullptr;
  if (cancelled_) return;
  cancelled_ = true;
  if (auto request = request_) request->Cancel();
}

}  // namespace tao_browser
