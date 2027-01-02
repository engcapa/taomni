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
  // CreateBrowserSync can report initial loading state before returning.
  // Preserve sequence numbers but never deliver events before the open reply.
  struct Opening {
    bool ready = false;
    std::vector<std::vector<uint8_t>> events;
  };
  auto opening = std::make_shared<Opening>();
  Endpoint endpoint;
  endpoint.revision_current = std::move(reserved.revision_current);
  endpoint.send = [weak, id, opening](std::vector<uint8_t> data) {
    auto self = weak.lock();
    if (!self || self->stopping_) return false;
    if (!opening->ready) {
      if (opening->events.size() >= 8 || data.size() > 8220) return false;
      opening->events.push_back(std::move(data));
      return true;
    }
    if (self->pipe_.Enqueue(id, std::move(data))) return true;
    self->Stop();
    return false;
  };
  endpoint.disconnect = [weak, id, opening] {
    if (!opening->ready) return;
    if (auto self = weak.lock(); self && !self->stopping_ && !self->pipe_.Signal(id, "end"))
      self->Stop();
  };
  if (reserved.services.web_downloads) {
    reserved.services.checkpoint = [send = endpoint.send](uint32_t sequence) {
      // Neither a path nor an arbitrary page-controlled string crosses
      // the channel. The host already knows the foreground destination.
      std::vector<uint8_t> message{'R'};
      for (int i = 0; i < 4; ++i) message.push_back(uint8_t(sequence >> (8 * i)));
      send(std::move(message));
    };
    auto data = std::make_shared<DownloadServices>();
    data->send = endpoint.send;
    reserved.services.downloads = std::move(data);
  }
  auto channel = Channel::Attach(std::move(reserved.context), std::move(reserved.services),
                                 std::move(endpoint), std::move(reserved.destination));
  if (!channel) return false;
  pages_.emplace(id, std::move(channel));
  if (!pipe_.Signal(id, "open")) return false;
  for (auto& packet : opening->events) {
    if (!pipe_.Enqueue(id, std::move(packet))) return false;
  }
  opening->events.clear();
  opening->ready = true;
  return true;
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
    if (payload.front() == 'T') {
      // Only the paired supervisor can acknowledge a lost renderer. Every
      // previously accepted command must have drained on this same pipe.
      return payload.size() == 5 && closed_.contains(id) && page != pages_.end() &&
             page->second->Drain(ReadId(payload.subspan(1)));
    }
    if (payload.front() == 'D') {
      // Private supervisor command, outside the TB renderer sequence.
      if (page == pages_.end() || closed_.contains(id)) return id <= last_;
      if (page->second->AwaitingDrain()) return true;
      return page->second->Download(payload.subspan(1));
    }
    return page != pages_.end() && (!closed_.contains(id) || page->second->AwaitingDrain()) &&
           page->second->Receive(payload);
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
  if (Clock::now() >= deadline_ || pipe_.Failed()) {
    orderly_ = false;
    Stop();
  }
  for (int remaining = 32; remaining && !stopping_; --remaining) {
    std::vector<uint8_t> message;
    auto result = pipe_.Poll(message);
    if (result == Transport::Read::Waiting) break;
    if (result == Transport::Read::Lost || !Dispatch(message)) Stop();
  }
  for (auto it = closed_.begin(); it != closed_.end();) {
    auto page = pages_.find(*it);
    if (page != pages_.end() && page->second->AwaitingDrain()) {
      if (!stopping_) {
        ++it;
        continue;
      }
      orderly_ = false;
    }
    if (page != pages_.end()) pages_.erase(page);
    it = closed_.erase(it);
  }
  if (!stopping_ || !pages_.empty()) return true;
  if (orderly_) {
    if (!acknowledged_) acknowledged_ = pipe_.Signal(0, "Q");
    if (!acknowledged_) orderly_ = false;
    else if (!pipe_.Drained()) return true;
  }
  return false;
}
}  // namespace tao_browser
