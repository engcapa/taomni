// Darwin's proc_info ABI stays within this file. Return a bounded set of
// birth times and role codes, never arguments, content or inherited paths.
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <libproc.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/proc_info.h>
#include <sys/sysctl.h>
#include <unistd.h>

#include "browser_image.h"

typedef int (*SandboxCheck)(pid_t, const char*, int, ...);
struct TaoProcess {
  uint64_t birth;
  int32_t pid;
  uint32_t role;
};

struct TaoBinding {
  uint16_t port;
  uint16_t diagnostic;
};
_Static_assert(sizeof(struct TaoBinding) == 4, "binding ABI differs from Rust");

// Valid only during one synchronous sample. The Rust owner retains the
// immutable route and its independently derived local control port set.
struct TaoNative {
  const void* route;
  int (*peer)(const void*, uint16_t, const uint8_t*, uint16_t, uint16_t);
};

int tao_mac_diagnostic_supported(void) {
  SandboxCheck check = (SandboxCheck)dlsym(RTLD_DEFAULT, "sandbox_check");
  return check && check(getpid(), NULL, 0) == 0;
}

int tao_mac_admit(int group, const char* app) {
  if (group <= 1 || !app) return 0;
  struct proc_bsdinfo info;
  char path[PROC_PIDPATHINFO_MAXSIZE];
  return proc_pidinfo(group, PROC_PIDTBSDINFO, 0, &info, sizeof(info)) == sizeof(info) &&
      info.pbi_ppid == (uint32_t)getpid() && info.pbi_pgid == (uint32_t)group &&
      info.pbi_pid == (uint32_t)group && info.pbi_uid == getuid() &&
      proc_pidpath(group, path, sizeof(path)) > 0 && tao_browser_image(app, path) == 1 &&
      tao_single_image(path);
}

static int role_for(pid_t pid, int diagnostic, int native) {
  int query[] = {CTL_KERN, KERN_PROCARGS2, pid};
  size_t size = 256 * 1024;
  char* data = malloc(size);
  if (!data) return 0;
  int role = 0;
  if (sysctl(query, 3, data, &size, NULL, 0) == 0 && size > sizeof(int)) {
    int argc = 0, unsandboxed = 0, transport = 0;
    memcpy(&argc, data, sizeof(argc));
    char* p = data + sizeof(int);
    char* end = data + size;
    while (p < end && *p) ++p;
    while (p < end && !*p) ++p;
    const char *type = NULL, *service = NULL, *sandbox = NULL;
    if (argc <= 1 || argc > 1024) goto done;
    for (int i = 0; i < argc; ++i) {
      if (p >= end || !memchr(p, '\0', end - p)) goto done;
      if (strncmp(p, "--type=", 7) == 0) {
        if (type) goto done;
        type = p + 7;
      } else if (strncmp(p, "--utility-sub-type=", 19) == 0) {
        if (service) goto done;
        service = p + 19;
      } else if (strncmp(p, "--service-sandbox-type=", 23) == 0) {
        if (sandbox) goto done;
        sandbox = p + 23;
      }
      if (!strncmp(p, "--no-sandbox", 12)) {
        if (unsandboxed || strcmp(p, "--no-sandbox")) goto done;
        unsandboxed = 1;
      }
      if (!strncmp(p, "--tao-native-transport", sizeof("--tao-native-transport") - 1)) {
        if (!native || transport || strcmp(p, "--tao-native-transport")) goto done;
        transport = 1;
      }
      if (!strncmp(p, "--proxy-", 8) || !strncmp(p, "--no-proxy-server", 17) ||
          (native && (!strncmp(p, "--disable-quic", 14) || !strncmp(p, "--enable-quic", 13) ||
                      !strncmp(p, "--host-resolver-rules", 21) ||
                      !strncmp(p, "--force-webrtc-ip-handling-policy", 33)))) goto done;
      if (!strncmp(p, "--remote-debugging", 18) || !strncmp(p, "--disable-gpu-sandbox", 21))
        goto done;
      p += strlen(p) + 1;
    }
    if (!type || unsandboxed != diagnostic || transport != (native && !strcmp(type, "renderer"))) goto done;
    if (!service && !sandbox) {
      if (!strcmp(type, "renderer")) role = 'r';
      if (!strcmp(type, "gpu-process")) role = 'g';
    } else if (service && sandbox && !strcmp(type, "utility")) {
      if (!strcmp(service, "network.mojom.NetworkService") && !strcmp(sandbox, "network")) role = 'n';
      if (!strcmp(service, "storage.mojom.StorageService") && !strcmp(sandbox, "service")) role = 's';
      if (!diagnostic && !strcmp(service, "audio.mojom.AudioService") && !strcmp(sandbox, "audio")) role = 'a';
      if (!diagnostic && !strcmp(service, "video_capture.mojom.VideoCaptureService") &&
          !strcmp(sandbox, "video_capture")) role = 'v';
    }
  }
done:
  free(data);
  return role;
}

static int valid_binding(const struct TaoBinding* binding) {
  return binding && binding->diagnostic <= 1 && binding->port >= 1024;
}

// XNU exports a snapshot of a protocol control block, not a connect event.
// Every accepted peer still goes through the Rust route. A freshly created
// socket can have no endpoint at all. It must be inert, never a listener.
static int pristine_tcp(const struct socket_info* s, const struct in_sockinfo* peer) {
  const struct in6_addr empty = IN6ADDR_ANY_INIT;
  return s->soi_proto.pri_tcp.tcpsi_state == TSI_S_CLOSED &&
         !(s->soi_state & (SOI_S_ISCONNECTED | SOI_S_ISCONNECTING | SOI_S_ISDISCONNECTING |
                           SOI_S_INCOMP | SOI_S_COMP)) && !(s->soi_options & SO_ACCEPTCONN) &&
         !s->soi_qlen && !s->soi_incqlen && !s->soi_snd.sbi_cc && !s->soi_rcv.sbi_cc &&
         !peer->insi_fport && !peer->insi_lport &&
         !memcmp(&peer->insi_faddr.ina_6, &empty, sizeof(empty)) &&
         !memcmp(&peer->insi_laddr.ina_6, &empty, sizeof(empty));
}

enum { FD_CHANGED = -10, FD_DENIED = -11, FD_LIST = -12, WRONG_ROLE = -13,
       TCP_LISTENER = -14, SOCKET_KIND = -15, TCP_PEER = -16, UDP_PEER = -17,
       RELAY_PEER = -18, SOCKET_ADDRESS = -19, TCP_NO_PEER = -20,
       RELAY_UDP_NO_PEER = -34, RELAY_UDP_PEER = -35, RELAY_FAMILY = -36,
       RELAY_TCP_NO_PEER = -37, RELAY_TCP_ADDRESS = -38, RELAY_TCP_PORT = -39 };

static int ordinary_peer(const struct socket_info* s, const struct TaoNative* native) {
  const struct in_sockinfo* peer;
  int protocol = s->soi_protocol;
  // bsd/kern/socket_info.c reports SOCKINFO_TCP only for a stream with
  // a real TCP control block and IPPROTO_TCP or the default protocol.
  if ((protocol == IPPROTO_TCP || protocol == 0) && s->soi_type == SOCK_STREAM &&
      s->soi_kind == SOCKINFO_TCP) {
    protocol = IPPROTO_TCP;
    if (s->soi_proto.pri_tcp.tcpsi_state == TSI_S_LISTEN ||
        (s->soi_options & SO_ACCEPTCONN)) return TCP_LISTENER;
    peer = &s->soi_proto.pri_tcp.tcpsi_ini;
    if (!peer->insi_fport) return pristine_tcp(s, peer) ? 1 : TCP_NO_PEER;
  } else if (protocol == IPPROTO_UDP && s->soi_type == SOCK_DGRAM && s->soi_kind == SOCKINFO_IN) {
    peer = &s->soi_proto.pri_in;
    // An unconnected UDP descriptor has no observable peer. It is never
    // proof of a datagram, a remote address, ICE or HTTP/3.
    if (!peer->insi_fport) return 1;
  } else {
    return SOCKET_KIND;
  }
  // A dual-stack descriptor can have an IPv4 PCB. The leading twelve
  // bytes of ina_46 are padding, not an IPv6 address or a mapped prefix.
  int v4 = (peer->insi_vflag & (INI_IPV4 | INI_IPV6)) == INI_IPV4;
  if (!v4 && (s->soi_family != AF_INET6 ||
              (peer->insi_vflag & (INI_IPV4 | INI_IPV6)) != INI_IPV6))
    return SOCKET_ADDRESS;
  const uint8_t* data = v4 ? (const uint8_t*)&peer->insi_faddr.ina_46.i46a_addr4
                           : (const uint8_t*)&peer->insi_faddr;
  int verdict = native->peer(native->route, v4 ? 4 : 6, data,
                             ntohs((uint16_t)peer->insi_fport), (uint16_t)protocol);
  if (verdict == 1) return 1;
  if (protocol == IPPROTO_TCP) return TCP_PEER;
  // Only forward the fixed UDP veto categories in macos/census.rs.
  // A zero, unknown or otherwise unexpected result is still a rejection.
  return verdict >= -33 && verdict <= -29 ? verdict : UDP_PEER;
}

// Both restricted and diagnostic helpers require the exact IPv4 TCP relay.
// Even an inert or unconnected socket is a veto. These categories describe
// only the observed socket shape, not a request, protocol exchange or leak.
static int relay_peer(const struct socket_info* s, const struct TaoBinding* binding) {
  if (!valid_binding(binding)) return RELAY_PEER;
  if (s->soi_type == SOCK_DGRAM && s->soi_protocol == IPPROTO_UDP && s->soi_kind == SOCKINFO_IN)
    return s->soi_proto.pri_in.insi_fport ? RELAY_UDP_PEER : RELAY_UDP_NO_PEER;
  if (s->soi_family != AF_INET) return RELAY_FAMILY;
  if (s->soi_type != SOCK_STREAM || s->soi_kind != SOCKINFO_TCP) return SOCKET_KIND;
  if (s->soi_proto.pri_tcp.tcpsi_state == TSI_S_LISTEN || (s->soi_options & SO_ACCEPTCONN))
    return TCP_LISTENER;
  const struct in_sockinfo* peer = &s->soi_proto.pri_tcp.tcpsi_ini;
  if (!peer->insi_fport) return RELAY_TCP_NO_PEER;
  if (s->soi_protocol != IPPROTO_TCP) return SOCKET_KIND;
  if (ntohl(peer->insi_faddr.ina_46.i46a_addr4.s_addr) != INADDR_LOOPBACK) return RELAY_TCP_ADDRESS;
  if (ntohs((uint16_t)peer->insi_fport) != binding->port) return RELAY_TCP_PORT;
  return 1;
}

int tao_mac_socket(pid_t pid, int fd, int role, const struct TaoBinding* binding,
                   const struct TaoNative* native, uint16_t source, int* matches) {
  struct socket_fdinfo info;
  errno = 0;
  int size = proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, &info, sizeof(info));
  if (size != sizeof(info)) {
    if (size <= 0 && (errno == EBADF || errno == ENOTSOCK)) return FD_CHANGED;
    return FD_DENIED;
  }
  const struct socket_info* s = &info.psi;
  if (s->soi_family != AF_INET && s->soi_family != AF_INET6) return 1;
  if (role != 'n') return WRONG_ROLE;
  if (native) return source ? RELAY_PEER : ordinary_peer(s, native);
  int status = relay_peer(s, binding);
  if (status != 1) return status;
  const struct in_sockinfo* connection = &s->soi_proto.pri_tcp.tcpsi_ini;
  // Only an established *outbound* socket owned by this particular
  // network helper can authorize a connection to the diagnostic relay.
  if (source && ntohs((uint16_t)connection->insi_lport) == source &&
      ntohl(connection->insi_laddr.ina_46.i46a_addr4.s_addr) == INADDR_LOOPBACK &&
      s->soi_proto.pri_tcp.tcpsi_state == TSI_S_ESTABLISHED)
    ++*matches;
  return 1;
}

static int endpoints(pid_t pid, int role, const struct TaoBinding* binding,
                     const struct TaoNative* native, uint16_t source) {
  // PIDLISTFDS and PIDFDSOCKETINFO take separate file-table locks. A stale
  // slot requires a whole new snapshot, never skipping that descriptor.
  // A known policy violation or inaccessible socket always ends the audit.
  for (unsigned attempt = 0; attempt < 3; ++attempt) {
    struct proc_fdinfo entries[4096];
    int size = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, entries, sizeof(entries));
    if (size <= 0 || size >= (int)sizeof(entries) || size % sizeof(entries[0])) return FD_LIST;
    int matches = 0, stale = 0;
    for (size_t i = 0; i < (size_t)size / sizeof(entries[0]); ++i) {
      if (entries[i].proc_fdtype != PROX_FDTYPE_SOCKET) continue;
      int status = tao_mac_socket(pid, entries[i].proc_fd, role, binding, native, source, &matches);
      if (status == FD_CHANGED) stale = 1;
      else if (status != 1) return status;
    }
    if (!stale) return !source || matches == 1 ? 1 : RELAY_PEER;
  }
  return FD_CHANGED;
}

static int helper_matches(const char* app, const char* path, const char* suffix) {
  char expected[PROC_PIDPATHINFO_MAXSIZE];
  int n = snprintf(expected, sizeof(expected),
                   "%s/Contents/Frameworks/taomni_browser Helper%s.app/Contents/MacOS/taomni_browser Helper%s",
                   app, suffix, suffix);
  return n > 0 && n < (int)sizeof(expected) && !strcmp(path, expected);
}

// Chromium 158 GpuProcessHost selects CHILD_NORMAL for Metal. An unexpected
// signed variant is still a rejection. Keep it distinct from an unrelated
// image without passing the path or command line to the host receipt.
int tao_mac_image_status(const char* app, int role, const char* path) {
  if (!app || !path || app[0] != '/') return -5;
  if (role == 'b') return tao_browser_image(app, path);
  if (role == 'r') {
    if (helper_matches(app, path, " (Renderer)")) return 1;
    return helper_matches(app, path, "") ? -22 : -23;
  }
  if (role != 'g' && role != 'n' && role != 's' && role != 'a' && role != 'v') return -5;
  if (helper_matches(app, path, "")) return 1;
  if (role == 'g') return helper_matches(app, path, " (GPU)") ? -24 : -25;
  if (role == 'n') return -26;
  if (role == 's') return -27;
  return -28;
}

int tao_mac_sample(int group, const char* app, const struct TaoBinding* binding,
                   const struct TaoNative* native, struct TaoProcess* output, int capacity) {
  if (group <= 1 || !app || !output || capacity <= 0 || capacity > 256 || !binding) return -1;
  if (native ? (!native->route || !native->peer || binding->diagnostic || binding->port)
             : !valid_binding(binding)) return -1;
  pid_t pids[257];
  int bytes = proc_listpids(PROC_PGRP_ONLY, group, pids, sizeof(pids));
  if (bytes <= 0 || bytes > (int)(capacity * sizeof(pid_t)) || bytes % sizeof(pid_t)) return -1;
  int count = bytes / sizeof(pid_t);
  SandboxCheck check = (SandboxCheck)dlsym(RTLD_DEFAULT, "sandbox_check");
  if (!check) return -2;
  for (int i = 0; i < count; ++i) {
    int pid = pids[i];
    struct proc_bsdinfo before, after;
    char path[PROC_PIDPATHINFO_MAXSIZE];
    if (pid <= 1 || proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &before, sizeof(before)) != sizeof(before) ||
        before.pbi_pid != (uint32_t)pid || before.pbi_pgid != (uint32_t)group ||
        before.pbi_ppid != (uint32_t)(pid == group ? getpid() : group) ||
        before.pbi_uid != getuid() || proc_pidpath(pid, path, sizeof(path)) <= 0) return -3;
    int role = pid == group ? 'b' : role_for(pid, binding->diagnostic, native != NULL);
    if (role != 'b') {
      if (!role) return -4;
      if (!binding->diagnostic && check(pid, NULL, 0) != 1) return -8;
      if (!binding->diagnostic && check(pid, "file-write-data", 1, app) != 1) return -9;
    }
    int image = tao_mac_image_status(app, role, path);
    if (image != 1) return image;
    if (!tao_single_image(path)) return -46;
    if (binding->diagnostic && check(pid, NULL, 0) != 0) return -8;
    int status = endpoints(pid, role, binding, native, 0);
    if (status != 1) return status < 0 ? status : -6;
    if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &after, sizeof(after)) != sizeof(after) ||
        after.pbi_start_tvsec != before.pbi_start_tvsec ||
        after.pbi_start_tvusec != before.pbi_start_tvusec || after.pbi_ppid != before.pbi_ppid ||
        after.pbi_pgid != before.pbi_pgid) return -7;
    // exec preserves PID, parent, group and start time. The path validated
    // before reading descriptors cannot attest the image after an exec.
    char current[PROC_PIDPATHINFO_MAXSIZE];
    if (proc_pidpath(pid, current, sizeof(current)) <= 0 || strcmp(current, path)) return -45;
    if (!tao_single_image(current)) return -46;
    output[i] = (struct TaoProcess){
      .birth = before.pbi_start_tvsec * 1000000ull + before.pbi_start_tvusec,
      .pid = pid, .role = (uint32_t)role};
  }
  return count;
}

// Run before forwarding each HTTP request or CONNECT. Re-read the peer
// after the descriptor snapshot to reject a dead process or a reused PID.
// The ordinary browser's wire challenge remains a separate requirement.
int tao_mac_authorize(int group, const char* app, int pid, uint64_t birth,
                      uint16_t listener, uint16_t client) {
  if (pid <= 1 || !birth || client < 1024 || client == listener ||
      !tao_mac_admit(group, app)) return 0;
  const struct TaoBinding binding = { .port = listener, .diagnostic = 1 };
  struct TaoProcess values[256];
  int count = tao_mac_sample(group, app, &binding, NULL, values, 256);
  int matches = 0;
  for (int i = 0; i < count; ++i) {
    if (values[i].role != 'n') continue;
    if (values[i].pid != pid || values[i].birth != birth) return 0;
    ++matches;
  }
  if (matches != 1 || endpoints(pid, 'n', &binding, NULL, client) != 1) return 0;
  struct proc_bsdinfo peer;
  return proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &peer, sizeof(peer)) == sizeof(peer) &&
         peer.pbi_pgid == (uint32_t)group && peer.pbi_ppid == (uint32_t)group &&
         peer.pbi_uid == getuid() &&
         peer.pbi_start_tvsec * 1000000ull + peer.pbi_start_tvusec == birth;
}

int tao_mac_retired(const char* app) {
  pid_t pids[32768];
  size_t n = strlen(app);
  int bytes = proc_listpids(PROC_UID_ONLY, getuid(), pids, sizeof(pids));
  if (!n || bytes <= 0 || bytes >= (int)sizeof(pids) || bytes % sizeof(pid_t)) return 0;
  for (size_t i = 0; i < (size_t)bytes / sizeof(pid_t); ++i) {
    char path[PROC_PIDPATHINFO_MAXSIZE];
    if (proc_pidpath(pids[i], path, sizeof(path)) > 0 && !strncmp(path, app, n) && path[n] == '/')
      return 0;
  }
  return 1;
}
