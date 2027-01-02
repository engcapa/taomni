// A real Darwin descriptor and PCB, without a browser, external DNS or traffic.
// The test callback checks the ABI and failure propagation only. The Rust
// census tests independently apply the production DesktopRoute to each peer.
#include <assert.h>
#include "macos/census.c"

struct Expected {
  int family;
  const void* address;
  uint16_t port;
  int verdict;
};
static unsigned calls;

static int observe(const void* context, uint16_t family, const uint8_t* data,
                   uint16_t port, uint16_t protocol) {
  const struct Expected* peer = context;
  assert(family == peer->family && port == peer->port && protocol == IPPROTO_UDP);
  assert(!memcmp(data, peer->address, family == 4 ? 4 : 16));
  ++calls;
  return peer->verdict;
}

static void check(int family) {
  const int fd = socket(family, SOCK_DGRAM, IPPROTO_UDP);
  assert(fd >= 0);
  const struct sockaddr_in v4 = {.sin_len = sizeof(v4), .sin_family = AF_INET,
                                .sin_port = htons(1980), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
  const struct sockaddr_in6 v6 = {.sin6_len = sizeof(v6), .sin6_family = AF_INET6,
                                 .sin6_port = htons(1980), .sin6_addr = IN6ADDR_LOOPBACK_INIT};
  const int ipv4 = family == AF_INET;
  struct Expected peer = {.family = ipv4 ? 4 : 6, .port = 1980,
                          .address = ipv4 ? (const void*)&v4.sin_addr : (const void*)&v6.sin6_addr};
  const struct TaoNative native = {.route = &peer, .peer = observe};
  const struct TaoBinding relay = {.port = 1980, .diagnostic = 1};
  int matches = 0;
  calls = 0;
  assert(tao_mac_socket(getpid(), fd, 'n', NULL, &native, 0, &matches) == 1);
  assert(tao_mac_socket(getpid(), fd, 'n', &relay, NULL, 0, &matches) == RELAY_UDP_NO_PEER);
  assert(!calls);
  // UDP connect records the tuple. Do not send any payload.
  assert(connect(fd, ipv4 ? (const struct sockaddr*)&v4 : (const struct sockaddr*)&v6,
                 ipv4 ? sizeof(v4) : sizeof(v6)) == 0);
  assert(tao_mac_socket(getpid(), fd, 'r', NULL, &native, 0, &matches) == WRONG_ROLE);
  assert(tao_mac_socket(getpid(), fd, 'n', &relay, NULL, 0, &matches) == RELAY_UDP_PEER);
  assert(!calls);
  const int outcomes[][2] = {{1, 1}, {0, UDP_PEER}, {2, UDP_PEER}, {-28, UDP_PEER},
                             {-29, -29}, {-30, -30}, {-31, -31}, {-32, -32}, {-33, -33},
                             {-34, UDP_PEER}};
  for (unsigned i = 0; i < sizeof(outcomes) / sizeof(outcomes[0]); ++i) {
    peer.verdict = outcomes[i][0];
    assert(tao_mac_socket(getpid(), fd, 'n', NULL, &native, 0, &matches) == outcomes[i][1]);
    assert(calls == i + 1 && !matches);
  }
  assert(close(fd) == 0);
}

static void relay_tcp(void) {
  for (uint16_t diagnostic = 0; diagnostic <= 1; ++diagnostic) {
    const struct TaoBinding relay = {.port = 1980, .diagnostic = diagnostic};
    struct socket_info s = {.soi_family = AF_INET, .soi_type = SOCK_STREAM,
                            .soi_kind = SOCKINFO_TCP, .soi_protocol = IPPROTO_TCP};
    struct in_sockinfo* peer = &s.soi_proto.pri_tcp.tcpsi_ini;
    assert(relay_peer(&s, &relay) == RELAY_TCP_NO_PEER);
    peer->insi_fport = htons(relay.port);
    assert(relay_peer(&s, &relay) == RELAY_TCP_ADDRESS);
    peer->insi_faddr.ina_46.i46a_addr4.s_addr = htonl(INADDR_LOOPBACK);
    assert(relay_peer(&s, &relay) == 1);
    assert(relay_peer(&s, NULL) == RELAY_PEER);
    peer->insi_fport = htons(relay.port + 1);
    assert(relay_peer(&s, &relay) == RELAY_TCP_PORT);
    peer->insi_fport = htons(relay.port);
    s.soi_family = AF_INET6;
    assert(relay_peer(&s, &relay) == RELAY_FAMILY);
    s.soi_family = AF_INET;
    s.soi_protocol = 0;
    assert(relay_peer(&s, &relay) == SOCKET_KIND);
    s.soi_protocol = IPPROTO_TCP;
    s.soi_options = SO_ACCEPTCONN;
    assert(relay_peer(&s, &relay) == TCP_LISTENER);
    s.soi_options = 0;
    s.soi_proto.pri_tcp.tcpsi_state = TSI_S_LISTEN;
    assert(relay_peer(&s, &relay) == TCP_LISTENER);
  }
}

int main(void) {
  check(AF_INET);
  check(AF_INET6);
  relay_tcp();
  return 0;
}
