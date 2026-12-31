#pragma once

#include <windows.h>
#include <algorithm>
#include <array>
#include <cstdint>
#include <string>
#include <string_view>

namespace tao_browser {

// Only the route owner's local challenge is eligible. Upstream authentication
// stays with the Rust forwarder. No process argument or page carries this data.
class WindowsRelay final {
 public:
  using Packet = std::array<char, 96>;
  WindowsRelay() = default;
  WindowsRelay(const WindowsRelay&) = delete;
  WindowsRelay& operator=(const WindowsRelay&) = delete;
  ~WindowsRelay() { SecureZeroMemory(data_.data(), data_.size()); }

  bool Bind(uint16_t port, const Packet& data) {
    if (port_ || port < 1024 ||
        !std::all_of(data.begin(), data.end(), [](char c) {
          return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f');
        })) return false;
    const std::string_view bytes(data.data(), data.size());
    if (bytes.substr(0, 32) == bytes.substr(32, 32) ||
        bytes.substr(0, 32) == bytes.substr(64) || bytes.substr(32, 32) == bytes.substr(64))
      return false;
    data_ = data;
    port_ = port;
    return true;
  }

  template <typename Answer>
  bool Challenge(bool proxy, std::string_view host, int port, std::string_view realm,
                 std::string_view scheme, Answer answer) const {
    constexpr std::string_view prefix = "taomni-browser-";
    if (!proxy || !port_ || port != port_ || host != "127.0.0.1" ||
        !realm.starts_with(prefix) || realm.substr(prefix.size()) != Part(0) ||
        scheme.size() != 5 || _strnicmp(scheme.data(), "basic", 5)) return false;
    return answer(Part(1), Part(2));
  }

 private:
  std::string_view Part(size_t field) const { return {data_.data() + field * 32, 32}; }
  Packet data_{};
  uint16_t port_ = 0;
};
}  // namespace tao_browser
