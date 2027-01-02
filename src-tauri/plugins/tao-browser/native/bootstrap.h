#pragma once
#include <algorithm>
#include <array>
#include <charconv>
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace tao_browser {
// Fixed-width little endian protocol, independent of Chromium's data pipes.
// Caller verifies the signed engine, native process pair and sandbox receipts.
struct Bootstrap {
  enum class Kind : uint32_t { Blocked, NativeDirect, Http, Socks5, AuthenticatedRelay };
  using Id = std::array<uint8_t, 16>;
  std::array<Id, 6> ids{};  // launch, host, generation, identity, window, surface
  uint32_t revision = 0;
  Kind kind = Kind::Blocked;
  bool restricted = false;
  bool ephemeral = false;
  bool diagnostic = false;
  uint16_t relay = 0;
  std::string server, root, cache, first;
  std::vector<uint16_t> controls;

  template <class Read>
  bool Decode(Read read) {
    if (kind != Kind::Blocked) return false;
    std::array<uint32_t, 7> words{};
    if (!read(words.data(), sizeof(words)) || words[0] != 0x334f4154 || words[1] != 3 ||
        words[2] != 15807 || words[3] < 1 || words[3] > 4 ||
        (words[4] != 1 && (words[4] != 2 || words[3] != 4 || words[5] > 1)) ||
        (words[5] != 0 && words[5] != 1 && words[5] != 3) || words[6] > 0x7fffffff ||
        !read(ids.data(), sizeof(ids))) return false;
    for (auto it = ids.begin(); it != ids.end(); ++it) {
      if (*it == Id{} || std::find(ids.begin(), it, *it) != it) return false;
    }
    if ((ids[0][6] >> 4) != 4 || (ids[0][8] & 0xc0) != 0x80) return false;
    revision = words[6];
    restricted = words[4] == 2;
    ephemeral = words[5] & 1;
    diagnostic = words[5] & 2;
    auto text = [&](std::string& value, unsigned limit) {
      uint32_t length = 0;
      if (!read(&length, sizeof(length)) || length > limit) return false;
      value.resize(length);
      return !length || (read(value.data(), length) &&
          std::none_of(value.begin(), value.end(), [](unsigned char c) { return c < 32 || c == 127; }));
    };
    if (!text(server, 100) || !text(root, 4096) || !text(cache, 4096) || !text(first, 8192) ||
        root.empty() || ephemeral != cache.empty() || diagnostic != first.empty() ||
        (!diagnostic && !first.starts_with("https://") && !first.starts_with("http://"))) return false;
#ifdef _WIN32
    constexpr char separator = '\\';
    if (root.size() < 4 || root[1] != ':' || root[2] != separator ||
        !((root[0] >= 'A' && root[0] <= 'Z') || (root[0] >= 'a' && root[0] <= 'z')) ||
        root.find_first_of(":/\"<>|*?", 2) != root.npos ||
        root.find("\\..\\") != root.npos || root.ends_with("\\..") ||
        root.find("\\.\\") != root.npos || root.ends_with("\\.") || root.ends_with(separator))
      return false;
#else
    constexpr char separator = '/';
    if (!root.starts_with('/') || root.find("/../") != root.npos || root.ends_with("/..")) return false;
#endif
    if (!ephemeral && cache != root + separator + Identity()) return false;
    switch (static_cast<Kind>(words[3])) {
      case Kind::NativeDirect: if (!server.empty()) return false; break;
      case Kind::Http: if (!server.starts_with("http://")) return false; break;
      case Kind::Socks5: if (!server.starts_with("socks5://")) return false; break;
      case Kind::AuthenticatedRelay: {
        if (diagnostic || server.empty() || server.front() == '0') return false;
        auto end = server.data() + server.size();
        auto parsed = std::from_chars(server.data(), end, relay);
        if (parsed.ec != std::errc{} || parsed.ptr != end || relay < 1024) return false;
        server.clear();
        break;
      }
      default: return false;
    }
#if defined(_WIN32) || defined(__APPLE__)
    if (!diagnostic && !restricted) {
      uint32_t count = 0;
      if (!read(&count, sizeof(count)) || !count || count > 256) return false;
      controls.resize(count);
      if (!read(controls.data(), count * sizeof(uint16_t)) || !controls.front() ||
          std::adjacent_find(controls.begin(), controls.end(),
              [](auto a, auto b) { return a >= b; }) != controls.end() ||
          !std::binary_search(controls.begin(), controls.end(), 1980)) return false;
    }
#endif
    // A second layer checks the numeric fixed-server authority with CEF's
    // own parser, before creating a request context.
    kind = static_cast<Kind>(words[3]);
    return true;
  }

  std::string Identity() const {
    const char hex[] = "0123456789abcdef";
    std::string out;
    for (size_t i = 0; i < 16; ++i) {
      if (i == 4 || i == 6 || i == 8 || i == 10) out += '-';
      out += hex[ids[3][i] >> 4];
      out += hex[ids[3][i] & 15];
    }
    return out;
  }
};
}  // namespace tao_browser
