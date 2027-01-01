#pragma once

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>

namespace endpoint_udp {
// Microsoft-Windows-TCPIP, UdpEndpointSendMessages (1169). Unlike the
// executing thread's PID, the payload identifies the owner of this endpoint.
// Skip both length-prefixed socket addresses without copying either one.
inline std::optional<std::uint32_t> Owner(const void* bytes, std::size_t size,
                                          std::size_t pointer_size, unsigned version) {
  if (!bytes || (pointer_size != 4 && pointer_size != 8) || version > 1)
    return std::nullopt;
  const auto* data = static_cast<const unsigned char*>(bytes);
  std::size_t offset = pointer_size + 2 * sizeof(std::uint32_t);
  if (size < offset) return std::nullopt;
  for (int index = 0; index < 2; ++index) {
    std::uint32_t length = 0;
    if (size - offset < sizeof(length)) return std::nullopt;
    std::memcpy(&length, data + offset, sizeof(length));
    offset += sizeof(length);
    if (length > size - offset) return std::nullopt;
    offset += length;
  }
  // v1 appends the UInt64 ProcessStartKey after Pid.
  std::uint32_t pid = 0;
  if (size - offset != sizeof(pid) + version * sizeof(std::uint64_t)) return std::nullopt;
  std::memcpy(&pid, data + offset, sizeof(pid));
  if (!pid) return std::nullopt;
  return pid;
}
}  // namespace endpoint_udp
