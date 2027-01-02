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

namespace {
bool BrowserV4(const uint8_t* ip, unsigned port) {
  return ip[0] != 0 && ip[0] < 224 && !(ip[0] == 127 && port == 1980) &&
         !(ip[0] == 169 && ip[1] == 254 && ip[2] == 169 && ip[3] == 254);
}

bool BrowserHost(std::string_view host, unsigned port) {
  if (!port || port > 65535 || host.empty() || host.find('\0') != host.npos) return false;
  // Chromium enforces Fetch's blocked ports. The process boundary and
  // authenticated relay check them independently on the canonical address.
  std::array<uint8_t, 16> ip{};
  if (host.front() == '[' && host.back() == ']') {
    if (inet_pton(AF_INET6, std::string(host.substr(1, host.size() - 2)).c_str(), ip.data()) != 1)
      return false;
    if (std::all_of(ip.begin(), ip.begin() + 10, [](auto x) { return !x; })) {
      if (ip[10] == 255 && ip[11] == 255) return BrowserV4(ip.data() + 12, port);
      return std::all_of(ip.begin() + 10, ip.begin() + 15, [](auto x) { return !x; }) &&
             ip[15] == 1 && port != 1980;
    }
    return (ip[0] & 0xe0) == 0x20 || (ip[0] & 0xfe) == 0xfc ||
           (ip[0] == 0xfe && ip[1] >= 0x80);
  }
  if (host.find_first_not_of(".0123456789") == host.npos)
    return inet_pton(AF_INET, std::string(host).c_str(), ip.data()) == 1 && BrowserV4(ip.data(), port);
  if (host.ends_with('.')) host.remove_suffix(1);
  constexpr std::string_view reserved[] = {
      "asset.localhost", "ipc.localhost", "plugin.localhost", "taomni.localhost",
      "taomni-plugin.localhost", "taomni-preview.localhost", "tauri.localhost",
      "wry.localhost", "metadata.google.internal", "document.taomni.test"};
  if (host.empty() || host.size() > 253 || host.ends_with('.') ||
      std::ranges::find(reserved, host) != std::end(reserved) ||
      host.ends_with(".taomni.localhost") || host.ends_with(".tauri.localhost") ||
      (port == 1980 && (host == "localhost" || host.ends_with(".localhost")))) return false;
  while (!host.empty()) {
    const auto dot = host.find('.');
    const auto label = host.substr(0, dot);
    if (label.empty() || label.size() > 63 ||
        label.find_first_not_of("abcdefghijklmnopqrstuvwxyz0123456789-_") != label.npos) return false;
    if (dot == host.npos) return true;
    host.remove_prefix(dot + 1);
  }
  return false;
}

bool Request(const std::string& url, const std::string& method, bool navigation, bool browser) {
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
  const auto host = CefString(&parts.host).ToString();
  return browser ? BrowserHost(host, port) : PublicHost(host, port);
}
}  // namespace

bool WebRequest(const std::string& url, const std::string& method, bool navigation) {
  return Request(url, method, navigation, false);
}
bool BrowserRequest(const std::string& url, const std::string& method, bool navigation,
                    bool main_frame) {
  // These objects live in Chromium's own origin/storage partition. Do not
  // rewrite them into network requests, grant a file read or pass their
  // contents to the parent. A new tab and a top-level URL remain HTTP(S).
  if ((!navigation || !main_frame) && (method == "GET" || method == "HEAD")) {
    if (url.starts_with("data:"))
      return url.size() <= 2u * 1024 * 1024 && url.find(',') != url.npos &&
             url.find_first_of("\r\n\t\0", 0, 4) == url.npos;
    if (url.starts_with("blob:") && url.size() <= 8192)
      return Request(url.substr(5), "GET", true, true);
    if (!main_frame && url.starts_with("about:") && url.size() <= 8192) {
      const auto page = std::string_view(url).substr(0, url.find('#'));
      return page == "about:blank" || page == "about:srcdoc";
    }
  }
  return Request(url, method, navigation, true);
}

bool BrowserAddress(std::string_view address, unsigned port, std::span<const uint16_t> controls) {
  if (address.empty() || address.find('\0') != address.npos || !port || port > 65535) return false;
  if (address.starts_with('[') && address.ends_with(']'))
    address = address.substr(1, address.size() - 2);
  std::array<uint8_t, 16> bytes{};
  const std::string text(address);
  const auto loopback = std::ranges::find(controls, port) != controls.end();
  if (inet_pton(AF_INET, text.c_str(), bytes.data()) == 1)
    return BrowserV4(bytes.data(), port) && !(loopback && bytes[0] == 127);
  if (inet_pton(AF_INET6, text.c_str(), bytes.data()) != 1 ||
      !BrowserHost("[" + text + "]", port)) return false;
  if (loopback && std::all_of(bytes.begin(), bytes.begin() + 10, [](auto x) { return !x; })) {
    if (bytes[10] == 255 && bytes[11] == 255) return bytes[12] != 127;
    return false;
  }
  return true;
}
}  // namespace tao_browser
