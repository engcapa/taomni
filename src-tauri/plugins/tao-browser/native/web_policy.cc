#include "web_policy.h"
#include <algorithm>
#include <array>
#include <charconv>
#include <cstdint>

#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
#else
#include <arpa/inet.h>
#endif

// Winsock 2 must precede the Windows headers pulled in by CEF.
#include "include/cef_parser.h"

namespace tao_browser {
namespace {
bool V4(const uint8_t* v) {
  const auto a = v[0], b = v[1], c = v[2], d = v[3];
  return !(a == 0 || a == 10 || a == 127 || a >= 224 ||
           (a == 100 && b >= 64 && b <= 127) || (a == 169 && b == 254) ||
           (a == 172 && b >= 16 && b <= 31) ||
           (a == 192 && (b == 168 || (b == 0 && (c == 0 || c == 2)) || (b == 88 && c == 99))) ||
           (a == 198 && (b == 18 || b == 19 || (b == 51 && c == 100))) ||
           (a == 203 && b == 0 && c == 113) ||
           (a == 8 && b == 8 && ((c == 8 && d == 8) || (c == 4 && d == 4))));
}

bool V6(const uint8_t* v) {
  if (std::all_of(v, v + 10, [](auto x) { return !x; }) && v[10] == 255 && v[11] == 255)
    return V4(v + 12);
  const auto a = (v[0] << 8) | v[1], b = (v[2] << 8) | v[3];
  return (a & 0xe000) == 0x2000 && a != 0x2002 &&
         !(a == 0x2001 && (b <= 0x1ff || b == 0xdb8 || b == 0x4860)) &&
         !(a == 0x3fff && b <= 0xfff);
}

bool Name(std::string_view host) {
  constexpr std::string_view suffixes[] = {
      "localhost", "local", "internal", "test", "invalid", "example", "onion", "lan", "home", "corp"};
  constexpr std::string_view excluded[] = {
      "google", "googleapis", "gstatic", "googleusercontent", "googlesyndication", "googleadservices",
      "googletagmanager", "googletagservices", "google-analytics", "googlevideo", "googleweblight",
      "doubleclick", "youtube", "youtube-nocookie", "ytimg", "gvt1", "gvt2", "recaptcha",
      "googleoptimize", "googledrive", "googlemail", "adservice-google"};
  if (host.ends_with('.')) host.remove_suffix(1);
  if (host.size() > 253 || host.find('.') == host.npos || host.ends_with(".home.arpa") ||
      host == "home.arpa") return false;
  while (!host.empty()) {
    auto dot = host.find('.');
    auto label = host.substr(0, dot);
    if (label.empty() || label.size() > 63 || label.starts_with('-') || label.ends_with('-') ||
        label.find_first_not_of("abcdefghijklmnopqrstuvwxyz0123456789-") != label.npos ||
        std::ranges::find(excluded, label) != std::end(excluded)) return false;
    if (dot == host.npos) return std::ranges::find(suffixes, label) == std::end(suffixes);
    host.remove_prefix(dot + 1);
  }
  return false;
}
}  // namespace

bool PublicHost(std::string_view host, unsigned port) {
  if (!port || port > 65535 || (port < 1024 && port != 80 && port != 443) ||
      host.empty() || host.find('\0') != host.npos) return false;
  std::array<uint8_t, 16> ip{};
  if (host.front() == '[' && host.back() == ']')
    return inet_pton(AF_INET6, std::string(host.substr(1, host.size() - 2)).c_str(), ip.data()) == 1 &&
           V6(ip.data());
  if (host.find_first_not_of(".0123456789") == host.npos)
    return inet_pton(AF_INET, std::string(host).c_str(), ip.data()) == 1 && V4(ip.data());
  return Name(host);
}

bool WebRequest(const std::string& url, const std::string& method, bool navigation) {
  if (url.empty() || url.size() > 8192 || url.find_first_of("\r\n\t\0", 0, 4) != url.npos ||
      (method != "GET" && method != "POST" && method != "HEAD" && method != "OPTIONS" &&
       method != "PUT" && method != "DELETE" && method != "PATCH")) return false;
  CefURLParts parts;
  if (!CefParseURL(url, parts) || !CefString(&parts.username).empty() ||
      !CefString(&parts.password).empty()) return false;
  auto scheme = CefString(&parts.scheme).ToString();
  if (scheme != "https" && scheme != "http" &&
      (navigation || method != "GET" || (scheme != "ws" && scheme != "wss"))) return false;
  const auto text = CefString(&parts.port).ToString();
  unsigned port = scheme == "http" || scheme == "ws" ? 80 : 443;
  if (!text.empty()) {
    auto end = text.data() + text.size();
    auto result = std::from_chars(text.data(), end, port);
    if (result.ec != std::errc{} || result.ptr != end) return false;
  }
  return PublicHost(CefString(&parts.host).ToString(), port);
}
}  // namespace tao_browser
