// Exercise the real pre-admission link. There is no forwarder on this TAP.
#include "linux/isolation.h"

#include <arpa/inet.h>
#include <net/if.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

#include <array>
#include <cassert>
#include <cstdio>
#include <cerrno>
#include <cstring>
#include <string>
#include <string_view>

namespace {
void CheckRoute(int family, const char* destination, const char* expected) {
  const int fd = socket(family, SOCK_DGRAM | SOCK_CLOEXEC, 0);
  assert(fd >= 0);
  sockaddr_storage peer{};
  peer.ss_family = family;
  const bool v6 = family == AF_INET6;
  auto* addr4 = reinterpret_cast<sockaddr_in*>(&peer);
  auto* addr6 = reinterpret_cast<sockaddr_in6*>(&peer);
  if (v6) {
    addr6->sin6_port = htons(443);
    assert(inet_pton(family, destination, &addr6->sin6_addr) == 1);
  } else {
    addr4->sin_port = htons(443);
    assert(inet_pton(family, destination, &addr4->sin_addr) == 1);
  }
  // UDP connect only performs route and source selection. Send no data,
  // wait for no advertisements and allow no retries before the first lookup.
  socklen_t length = v6 ? sizeof(*addr6) : sizeof(*addr4);
  int result = connect(fd, reinterpret_cast<sockaddr*>(&peer), length);
  if (!expected) {
    assert(result == -1 && errno == ENETUNREACH);
  } else {
    assert(result == 0);
    assert(!getsockname(fd, reinterpret_cast<sockaddr*>(&peer), &length));
    char text[INET6_ADDRSTRLEN]{};
    const void* source = v6 ? static_cast<void*>(&addr6->sin6_addr)
                            : static_cast<void*>(&addr4->sin_addr);
    assert(inet_ntop(family, source, text, sizeof(text)));
    if (std::string_view(text) != expected) std::fprintf(stderr, "source %s expected %s\n", text, expected);
    assert(std::string_view(text) == expected);
  }
  assert(!close(fd));
}
}  // namespace

int main(int argc, char** argv) {
  assert(argc == 3);
  const bool restricted = std::string_view(argv[1]) == "ipv4";
  assert(restricted || std::string_view(argv[1]) == "dual");
  struct stat current{};
  assert(!stat("/proc/self/ns/net", &current));
  assert(std::to_string(current.st_ino) != argv[2]);
  assert(if_nametoindex("lo") == 1 && !if_nametoindex("tao0"));
  int pair[2];
  assert(!socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair));
  assert(tao_browser::linux_host::ConfigureNetwork(pair[0], restricted));
  char tag = 0;
  iovec io{&tag, 1};
  alignas(cmsghdr) std::array<unsigned char, CMSG_SPACE(sizeof(int))> data{};
  msghdr message{};
  message.msg_iov = &io;
  message.msg_iovlen = 1;
  message.msg_control = data.data();
  message.msg_controllen = data.size();
  assert(recvmsg(pair[1], &message, MSG_DONTWAIT | MSG_CMSG_CLOEXEC) == 1);
  assert(tag == 'T' && !(message.msg_flags & MSG_CTRUNC));
  const auto* header = CMSG_FIRSTHDR(&message);
  assert(header && header->cmsg_level == SOL_SOCKET && header->cmsg_type == SCM_RIGHTS &&
         header->cmsg_len == CMSG_LEN(sizeof(int)));
  int tap = -1;
  std::memcpy(&tap, CMSG_DATA(header), sizeof(tap));
  assert(tap >= 0 && if_nametoindex("tao0") == 2);
  CheckRoute(AF_INET6, "2001:db8::1", restricted ? nullptr : "fd00::f");
  CheckRoute(AF_INET, "192.0.2.1", "10.0.2.15");
  assert(!close(tap) && !close(pair[1]) && !close(pair[0]));
}
