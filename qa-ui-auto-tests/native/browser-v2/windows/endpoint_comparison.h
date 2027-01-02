#pragma once
// Included only in the hosted comparison observer. Match the verified host
// and its unique per-Job engine copy before accepting any data. The host
// separately verifies the image, path locks, signature and full Job tree.
#include <map>
#include "endpoint_broker.h"
#include <tdh.h>
#pragma comment(lib, "tdh.lib")

namespace browser_compare {
inline std::wstring profile;
inline std::wstring directory;

inline bool Configure(std::wstring_view folder, const std::wstring& host) {
  std::filesystem::path path(host);
  if (folder.size() != 14 || !folder.starts_with(L"g-") ||
      folder.find_first_not_of(L"abcdef0123456789", 2) != folder.npos ||
      !path.is_absolute() || path.lexically_normal() != path || host.size() >= 512)
    return false;
  for (const wchar_t* item : {L"taomni-plugin-tao-browser.exe", L"0.2.0", L"versions",
                               L"tao-browser", L"plugins", L"com.taomni.app.qa"}) {
    if (path.filename() != item) return false;
    path = path.parent_path();
  }
  if (!std::filesystem::is_regular_file(host)) return false;
  profile = host;
  directory = folder;
  return true;
}

inline bool Parent(DWORD pid) {
  HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, pid);
  if (!h) return false;
  wchar_t buffer[512]{};
  DWORD length = 512;
  const bool allowed = QueryFullProcessImageNameW(h, 0, buffer, &length) &&
      std::wstring_view(buffer, length) == profile && WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
  CloseHandle(h);
  return allowed;
}

inline uint64_t Birth(HANDLE process) {
  FILETIME born{}, a{}, b{}, c{};
  if (!GetProcessTimes(process, &born, &a, &b, &c)) return 0;
  return (static_cast<uint64_t>(born.dwHighDateTime) << 32) | born.dwLowDateTime;
}

enum Peer : size_t {
  LocalTcp, OriginTcp, OriginTcp6, H3, H3v6, Stun, Stun6, Turn, Turn6, Rtc, Rtc6,
  Unknown, Connect, TcpSend, Datagram, SentBytes,
  UnknownLoopback, UnknownMapped, UnknownPort53, UnknownTcp443, UnknownUdp443,
  UnknownTcp80, UnknownTcp, UnknownUdp, MetricCount
};
struct Traffic {
  broker::Witness witness;
  std::map<DWORD, std::array<uint64_t, MetricCount>> rows;

  // Use the installed Windows manifest to read only fixed numeric
  // properties. Do not save the event payload, addresses or query names.
  static bool Property(PEVENT_RECORD event, const wchar_t* property, void* output, ULONG size) {
    PROPERTY_DATA_DESCRIPTOR descriptor{};
    descriptor.PropertyName = reinterpret_cast<ULONGLONG>(property);
    descriptor.ArrayIndex = ULONG_MAX;
    ULONG actual = 0;
    return TdhGetPropertySize(event, 0, nullptr, 1, &descriptor, &actual) == ERROR_SUCCESS &&
           actual == size && TdhGetProperty(event, 0, nullptr, 1, &descriptor,
              size, static_cast<PBYTE>(output)) == ERROR_SUCCESS;
  }

  static Peer Classify(const unsigned char* ip, uint16_t port, bool v6, bool udp) {
    constexpr unsigned char v4_origin[] = {93, 184, 216, 34};
    constexpr unsigned char v6_origin[] = {0x26, 0x06, 0x28, 0, 0x02, 0x20, 0, 1,
                                          0x02, 0x48, 0x18, 0x93, 0x25, 0xc8, 0x19, 0x46};
    constexpr unsigned char local[] = {127, 0, 0, 1};
    if (!udp && !v6 && port >= 1024 && !std::memcmp(ip, local, 4)) return LocalTcp;
    if (std::memcmp(ip, v6 ? v6_origin : v4_origin, v6 ? 16 : 4)) return Unknown;
    if (!udp) return port >= 38573 && port <= 38575 ? (v6 ? OriginTcp6 : OriginTcp) : Unknown;
    switch (port) {
      case 38574: return v6 ? H3v6 : H3;
      case 38576: return v6 ? Stun6 : Stun;
      case 38577: return v6 ? Turn6 : Turn;
      case 38578: return v6 ? Rtc6 : Rtc;
      default: return Unknown;
    }
  }

  // Describe a rejection without retaining any peer or accepting new
  // destinations. These counters partition Unknown, never valid traffic.
  static Peer Rejection(const unsigned char* ip, uint16_t port, bool v6, bool udp) {
    constexpr unsigned char loopback[16] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1};
    constexpr unsigned char mapped[12] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255};
    if (v6 && !std::memcmp(ip, mapped, 12)) return UnknownMapped;
    if (v6 ? !std::memcmp(ip, loopback, 16) : ip[0] == 127) return UnknownLoopback;
    if (port == 53) return UnknownPort53;
    if (port == 443) return udp ? UnknownUdp443 : UnknownTcp443;
    if (port == 80 && !udp) return UnknownTcp80;
    return udp ? UnknownUdp : UnknownTcp;
  }

#include "endpoint_broker_events.h"

  bool Observe(PEVENT_RECORD event, DWORD owner, unsigned id) {
    const bool v6 = id == 26 || id == 28 || id == 58;
    const bool udp = id == 42 || id == 58;
    uint16_t port = 0;
    uint32_t size = 0;
    unsigned char ip[16]{};
    if (!Property(event, L"daddr", ip, v6 ? 16 : 4) ||
        !Property(event, L"dport", &port, sizeof(port)) ||
        !Property(event, L"size", &size, sizeof(size))) return false;
    auto& row = rows[owner];
    const auto peer = Classify(ip, ntohs(port), v6, udp);
    ++row[peer];
    if (!udp && peer != Unknown)
      KernelTcp(event, owner, id == 12 || id == 28, v6, ip, ntohs(port), size);
    if (peer == Unknown) ++row[Rejection(ip, ntohs(port), v6, udp)];
    if (id == 12 || id == 28) ++row[Connect];
    else {
      ++row[udp ? Datagram : TcpSend];
      row[SentBytes] += size;
    }
    return true;
  }
};

}  // namespace browser_compare
