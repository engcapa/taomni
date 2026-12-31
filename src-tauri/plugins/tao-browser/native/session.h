#pragma once

#include "channel.h"
#include "transport.h"

#include <chrono>
#include <map>
#include <set>

namespace tao_browser {

// A session owns the private pipes and exactly one native identity. Each page
// reservation is made by policy code, never by a page command on the wire.
class Session final : public std::enable_shared_from_this<Session> {
 public:
  using Clock = std::chrono::steady_clock;
  struct Reservation {
    std::shared_ptr<Context> context;
    Services services;
    std::string destination;
    std::function<bool(uint64_t)> revision_current;
  };
  using Reserve = std::function<bool(uint32_t, Reservation&)>;
  static std::shared_ptr<Session> Bind(Reserve reserve);
  // UI thread. Call until false, including during asynchronous page shutdown.
  bool Tick();
  void Stop();
  bool Clean() const { return orderly_ && pages_.empty(); }

 private:
  explicit Session(Reserve reserve) : reserve_(std::move(reserve)) {}
  bool Open(uint32_t id);
  bool Dispatch(std::span<const uint8_t> message);
  Transport pipe_;
  Reserve reserve_;
  std::map<uint32_t, std::shared_ptr<Channel>> pages_;
  std::set<uint32_t> closed_;
  Clock::time_point deadline_ = Clock::now() + std::chrono::seconds(10);
  uint32_t last_ = 0;
  bool paired_ = false, stopping_ = false, orderly_ = false, acknowledged_ = false;
};

}  // namespace tao_browser
