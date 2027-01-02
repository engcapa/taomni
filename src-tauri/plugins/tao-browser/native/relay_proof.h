#pragma once

#include <cstring>
#ifdef _WIN32
#include <windows.h>
#else
#include <strings.h>
#endif
#include <algorithm>
#include <array>
#include <cstdint>
#include <string>
#include <string_view>

namespace tao_browser {

// Only the route owner's local challenge is eligible. Upstream authentication
// stays with the Rust forwarder. No process argument or page carries this data.
class RelayProof final {
 public:
  using Packet = std::array<char, 96>;
  enum class Peer { Loopback, GuestGateway };
  explicit RelayProof(Peer host = Peer::Loopback) : host_(host) {}
  RelayProof(const RelayProof&) = delete;
  RelayProof& operator=(const RelayProof&) = delete;
  ~RelayProof() { Erase(data_); }

  static void Erase(Packet& value) {
#ifdef _WIN32
    SecureZeroMemory(value.data(), value.size());
#else
    volatile char* dst = value.data();
    for (size_t i = 0; i < value.size(); ++i) dst[i] = 0;
#endif
  }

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
    if (!proxy || !port_ || port != port_ || host != (host_ == Peer::GuestGateway ? "10.0.2.2" : "127.0.0.1") ||
        !realm.starts_with(prefix) || realm.substr(prefix.size()) != Part(0) ||
        scheme.size() != 5 || !Basic(scheme)) return false;
    return answer(Part(1), Part(2));
  }

 private:
  std::string_view Part(size_t field) const { return {data_.data() + field * 32, 32}; }
  static bool Basic(std::string_view scheme) {
#ifdef _WIN32
    return _strnicmp(scheme.data(), "basic", 5) == 0;
#else
    return strncasecmp(scheme.data(), "basic", 5) == 0;
#endif
  }
  const Peer host_;
  Packet data_{};
  uint16_t port_ = 0;
};
}  // namespace tao_browser
