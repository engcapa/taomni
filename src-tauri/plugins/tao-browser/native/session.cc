#include "session.h"
#include "include/cef_task.h"

namespace tao_browser {
namespace {
uint32_t ReadId(std::span<const uint8_t> bytes) {
  uint32_t value = 0;
  for (int i = 0; i < 4; ++i) value |= uint32_t(bytes[i]) << (8 * i);
  return value;
}
}  // namespace

std::shared_ptr<Session> Session::Bind(Reserve reserve) {
  if (!CefCurrentlyOn(TID_UI) || !reserve) return nullptr;
  auto session = std::shared_ptr<Session>(new Session(std::move(reserve)));
  return session->pipe_.Bind() ? session : nullptr;
}

bool Session::Open(uint32_t id) {
  // Monotone handles prevent a delayed command from reaching a reused tab.
  if (!id || id <= last_ || pages_.size() >= 32) return false;
  Reservation reserved;
  if (!reserve_(id, reserved) || !reserved.services.closed ||
      !reserved.revision_current || !reserved.context) return false;
  last_ = id;
  auto weak = weak_from_this();
  auto& closed = reserved.services.closed;
  closed = [weak, id, release = std::move(closed)] {
    if (auto self = weak.lock()) self->closed_.insert(id);
    release();
  };
  Endpoint endpoint;
  endpoint.revision_current = std::move(reserved.revision_current);
  endpoint.send = [weak, id](std::vector<uint8_t> data) {
    auto self = weak.lock();
    return self && !self->stopping_ && self->pipe_.Send(id, data);
  };
  endpoint.disconnect = [weak, id] {
    if (auto self = weak.lock(); self && !self->stopping_ && !self->pipe_.Signal(id, "end"))
      self->Stop();
  };
  auto channel = Channel::Attach(std::move(reserved.context), std::move(reserved.services),
                                 std::move(endpoint), std::move(reserved.destination));
  if (!channel) return false;
  pages_.emplace(id, std::move(channel));
  return pipe_.Signal(id, "open");
}

bool Session::Dispatch(std::span<const uint8_t> message) {
  if (message.size() < 5) return false;
  const uint32_t id = ReadId(message);
  auto payload = message.subspan(4);
  if (!paired_) {
    if (id || payload.size() != 17 || payload.front() != 'H') return false;
    paired_ = pipe_.Send(0, payload);
    return paired_;
  }
  if (id) {
    auto page = pages_.find(id);
    return page != pages_.end() && !closed_.contains(id) && page->second->Receive(payload);
  }
  switch (payload.front()) {
    case 'P':
      if (payload.size() != 1) return false;
      deadline_ = Clock::now() + std::chrono::seconds(10);
      return pipe_.Signal(0, "P");
    case 'O':
      return payload.size() == 5 && Open(ReadId(payload.subspan(1)));
    case 'Q':
      if (payload.size() != 1) return false;
      orderly_ = true;
      Stop();
      return true;
    default:
      return false;
  }
}

void Session::Stop() {
  if (stopping_) return;
  stopping_ = true;
  for (auto& [id, page] : pages_) page->Shutdown();
}

bool Session::Tick() {
  if (!CefCurrentlyOn(TID_UI)) return false;
  if (Clock::now() >= deadline_) Stop();
  for (int remaining = 32; remaining && !stopping_; --remaining) {
    std::vector<uint8_t> message;
    auto result = pipe_.Poll(message);
    if (result == Transport::Read::Waiting) break;
    if (result == Transport::Read::Lost || !Dispatch(message)) Stop();
  }
  for (auto id : closed_) pages_.erase(id);
  closed_.clear();
  if (!stopping_ || !pages_.empty()) return true;
  if (orderly_) orderly_ = pipe_.Signal(0, "Q");
  return false;
}
}  // namespace tao_browser
