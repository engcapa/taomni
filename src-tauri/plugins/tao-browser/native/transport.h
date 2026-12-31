#pragma once

#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <deque>
#include <mutex>
#include <span>
#include <thread>
#include <vector>

namespace tao_browser {
// One private pair of anonymous pipes supplied at process creation. Neither
// renderer nor child helpers receive a path, listener, command line or token.
class Transport final {
 public:
  ~Transport();
  static bool ProtectHandles();
  bool Bind();
  bool Drained();
  bool Failed() const { return failed_.load(); }
  enum class Read { Waiting, Complete, Lost };
  Read Poll(std::vector<uint8_t>& message);
  bool Send(uint32_t surface, std::span<const uint8_t> data);
  bool Enqueue(uint32_t surface, std::vector<uint8_t> data);
  bool Signal(uint32_t surface, const char* event);

 private:
  struct Packet {
    uint32_t surface;
    std::vector<uint8_t> bytes;
  };
  void Pump();
  std::atomic<bool> stop_{false}, failed_{false};
  std::thread writer_;
  std::mutex mutex_;
  std::condition_variable ready_;
  std::deque<Packet> queue_;
  size_t buffered_ = 0;
  std::vector<uint8_t> incoming_;
  uint32_t length_ = 0;
};
}  // namespace tao_browser
