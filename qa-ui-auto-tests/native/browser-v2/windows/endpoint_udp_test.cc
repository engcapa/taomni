#include "endpoint_udp.h"
#include "endpoint_routes.h"

#include <cassert>
#include <vector>

namespace {
using endpoint_udp::Owner;
using Buffer = std::vector<unsigned char>;

void Append(Buffer& body, std::uint32_t value) {
  auto offset = body.size();
  body.resize(offset + sizeof(value));
  std::memcpy(body.data() + offset, &value, sizeof(value));
}

void Check(std::size_t width, unsigned version, std::uint32_t local, std::uint32_t remote) {
  Buffer data(width + 8, 0);
  Append(data, local);
  data.resize(data.size() + local, 0xaa);
  Append(data, remote);
  data.resize(data.size() + remote, 0xbb);
  const auto field = data.size();
  Append(data, 4721);
  if (version == 1) data.resize(data.size() + 8, 0xcc);
  assert(Owner(data.data(), data.size(), width, version) == 4721u);
  for (std::size_t size = 0; size < data.size(); ++size)
    assert(!Owner(data.data(), size, width, version));
  assert(!Owner(data.data(), data.size(), width, 2));
  assert(!Owner(data.data(), data.size(), 0, version));
  assert(!Owner(nullptr, data.size(), width, version));
  data.push_back(0);
  assert(!Owner(data.data(), data.size(), width, version));
  data.pop_back();
  std::memset(data.data() + field, 0, 4);
  assert(!Owner(data.data(), data.size(), width, version));
  std::memset(data.data() + width + 8, 0xff, 4);
  assert(!Owner(data.data(), data.size(), width, version));
}
}  // namespace

int main() {
  Buffer probe{23, 0, 1, 0xbb, 0, 0, 0, 0,
               0x20, 1, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88,
               0, 0, 0, 0};
  assert(RouteSockets::Matches(probe.data(), probe.size()));
  assert(!RouteSockets::Matches(nullptr, probe.size()));
  assert(!RouteSockets::Matches(probe.data(), probe.size() - 1));
  for (auto& byte : probe) {
    byte ^= 1;
    assert(!RouteSockets::Matches(probe.data(), probe.size()));
    byte ^= 1;
  }
  probe.push_back(0);
  assert(!RouteSockets::Matches(probe.data(), probe.size()));
  RouteSockets routes;
  for (auto key : {RouteSockets::Key{1, 13}, RouteSockets::Key{2, 13}}) {
    routes.Created(key);
    routes.Connected(key, false);
    routes.Connected(key, false);
  }
  routes.Sent({2, 13});
  routes.Closed({1, 13});
  routes.Closed({1, 13});
  assert(routes.quiet == 1 && routes.Pending() == 1 && !routes.sent);
  routes.Closed({2, 13});
  routes.Created({2, 13});
  routes.Connected({2, 13}, true);
  routes.Closed({2, 13});
  assert(routes.quiet == 1 && !routes.Pending() && routes.sent == 2);
  for (auto width : {4u, 8u}) {
    for (auto version : {0u, 1u}) {
      Check(width, version, 16, 16);
      Check(width, version, 28, 28);
      Check(width, version, 0, 16);
      Check(width, version, 28, 0);
    }
  }
}
