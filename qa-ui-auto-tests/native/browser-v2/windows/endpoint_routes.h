#pragma once

#include <cstdint>
#include <cstring>
#include <map>
#include <utility>

// All access runs on the single ETW consumer thread, then on the reporter
// after the consumer has joined. Do not store addresses or message bytes.
class RouteSockets {
 public:
  using Key = std::pair<std::uint32_t, std::uint64_t>;

  // Exact Windows SOCKADDR_IN6 including family, port, zero flow label
  // and zero scope ID. This is a passive decoder, never a socket target.
  static bool Matches(const void* address, std::size_t length) {
    constexpr unsigned char probe[28] = {
        23, 0, 1, 0xbb, 0, 0, 0, 0,
        0x20, 1, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88,
        0, 0, 0, 0};
    return address && length == sizeof(probe) && !std::memcmp(address, probe, sizeof(probe));
  }

  void Created(Key key) {
    if (key.second) open_.try_emplace(key);
  }
  void Connected(Key key, bool has_data) {
    auto item = open_.find(key);
    if (item == open_.end()) return;
    item->second.connected = true;
    item->second.sent |= has_data;
  }
  void Sent(Key key) {
    if (auto item = open_.find(key); item != open_.end()) item->second.sent = true;
  }
  void Closed(Key key) {
    auto item = open_.find(key);
    if (item == open_.end()) return;
    if (item->second.connected) {
      if (item->second.sent) ++sent;
      else ++quiet;
    }
    open_.erase(item);
  }
  unsigned long Pending() const {
    unsigned long count = 0;
    for (const auto& entry : open_) if (entry.second.connected) ++count;
    return count;
  }
  unsigned long sent = 0, quiet = 0;

 private:
  struct State { bool connected = false, sent = false; };
  std::map<Key, State> open_;
};
