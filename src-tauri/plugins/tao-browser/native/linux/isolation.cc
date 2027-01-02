#include "isolation.h"
#include "fork_policy.h"
#ifdef TAO_LINUX_RELEASE_RELAY
#include "retirement.h"
#endif
#ifdef TAO_LINUX_NAMESPACE_SDK
#include "namespace_entry.h"
#endif

#include <arpa/inet.h>
#include <fcntl.h>
#include <linux/capability.h>
#include <linux/if_tun.h>
#include <linux/ipv6.h>
#include <net/if.h>
#include <net/route.h>
#include <linux/rtnetlink.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#include <array>
#include <cerrno>
#include <cstdlib>
#include <cstring>
#include <string>
#include <string_view>

namespace tao_browser::linux_host {
namespace {
bool Put(const char* path, const std::string& text) {
  int fd = open(path, O_WRONLY | O_CLOEXEC | O_NOFOLLOW);
  if (fd == -1) return false;
  auto size = write(fd, text.data(), text.size());
  return close(fd) == 0 && size == static_cast<ssize_t>(text.size());
}

// A memfd lives on an internal mount outside the process mount tree.
// Linux rejects a bind of that descriptor with EINVAL. Create the files
// on a fresh, private tmpfs, seal the entire filesystem before exposing
// any of them, then restore the original shared-memory mount.
constexpr char kStaging[] = "/dev/shm";
constexpr unsigned long kSafe = MS_NOSUID | MS_NODEV | MS_NOEXEC;
struct ResolverFile {
  const char* path;
  const char* destination;
  std::string_view content;

  bool Stage() const {
    int fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd < 0) return false;
    bool ok = write(fd, content.data(), content.size()) == static_cast<ssize_t>(content.size()) &&
              fchmod(fd, 0444) == 0;
    return close(fd) == 0 && ok;
  }

  bool Bind() const {
    if (mount(path, destination, nullptr, MS_BIND, nullptr) ||
        mount(nullptr, destination, nullptr, MS_BIND | MS_REMOUNT | MS_RDONLY | kSafe, nullptr))
      return false;
    return Verify();
  }

  bool Verify() const {
    // Read back the exact target through its system path. In particular
    // resolv.conf can itself be a symlink into /run/systemd/resolve/.
    int fd = open(destination, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return false;
    struct stat info{};
    std::array<char, 256> bytes{};
    bool ok = fstat(fd, &info) == 0 && S_ISREG(info.st_mode) && info.st_nlink == 1 &&
              info.st_size == static_cast<off_t>(content.size()) &&
              read(fd, bytes.data(), bytes.size()) == info.st_size &&
              content == std::string_view(bytes.data(), content.size());
    return close(fd) == 0 && ok;
  }
};

constexpr char kResolverRoot[] = "/dev/shm/tao-resolver";
constexpr ResolverFile kResolverFiles[] = {
    {"/dev/shm/tao-resolver/resolv.conf", "/etc/resolv.conf",
     "nameserver 10.0.2.3\noptions ndots:1 attempts:2 timeout:2\n"},
    {"/dev/shm/tao-resolver/nsswitch.conf", "/etc/nsswitch.conf",
     "passwd: files\ngroup: files\nhosts: files dns\nservices: files\n"
     "protocols: files\nnetworks: files\n"},
    {"/dev/shm/tao-resolver/hosts", "/etc/hosts", "127.0.0.1 localhost\n::1 localhost\n"},
};

bool PrivateResolver() {
  // No host nscd/systemd-resolved request socket. Prevent search-suffix
  // expansion and keep both Chromium and libc resolution on the TAP.
  if (access("/run/nscd", F_OK) == 0 &&
      mount("tmpfs", "/run/nscd", "tmpfs", kSafe, "size=4096,mode=000") != 0) return false;
  if (mount("tmpfs", kStaging, "tmpfs", kSafe, "size=65536,nr_inodes=8,mode=0700") ||
      mkdir(kResolverRoot, 0700)) return false;
  for (const auto& file : kResolverFiles) {
    if (!file.Stage()) return false;
  }
  if (mount(nullptr, kStaging, nullptr, MS_REMOUNT | MS_RDONLY | kSafe, nullptr)) return false;
  for (const auto& file : kResolverFiles) {
    if (!file.Bind()) return false;
  }
  return umount2(kStaging, 0) == 0;
}

bool PrivateScratch(const std::string& user, const std::string& group) {
  // ProcessSingleton requires a filesystem socket below TMPDIR. An
  // application path with two UUIDs exceeds sockaddr_un::sun_path. Only
  // the engine's private mount namespace can resolve this short name.
  std::string options = "mode=0700,uid=" + user + ",gid=" + group;
  constexpr char path[] = "/dev/shm/tao";
  return !mount("tmpfs", kStaging, "tmpfs", kSafe, options.c_str()) &&
         !mkdir(path, 0700) && !setenv("TMPDIR", path, 1);
}

bool Flags(int sock, ifreq& dev) {
  if (ioctl(sock, SIOCGIFFLAGS, &dev)) return false;
  dev.ifr_flags |= IFF_UP;
  return ioctl(sock, SIOCSIFFLAGS, &dev) == 0;
}
bool Address(sockaddr& value, const char* text) {
  auto* address = reinterpret_cast<sockaddr_in*>(&value);
  address->sin_family = AF_INET;
  return inet_pton(AF_INET, text, &address->sin_addr) == 1;
}

template <typename Request>
bool CreateExclusive(Request& request) {
  request.header.nlmsg_len = sizeof(request);
  request.header.nlmsg_flags = NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL;
  const int netlink = socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE);
  if (netlink < 0) return false;
  struct {
    nlmsghdr header;
    nlmsgerr response;
    char extra[sizeof(request)];
  } ack{};
  pollfd ready{netlink, POLLIN, 0};
  constexpr auto minimum = static_cast<ssize_t>(NLMSG_LENGTH(sizeof(nlmsgerr)));
  bool created = send(netlink, &request, sizeof(request), 0) == sizeof(request) &&
                 poll(&ready, 1, 1000) == 1 && (ready.revents & POLLIN) &&
                 recv(netlink, &ack, sizeof(ack), 0) >= minimum &&
                 ack.header.nlmsg_type == NLMSG_ERROR && ack.response.error == 0 &&
                 ack.response.msg.nlmsg_type == request.header.nlmsg_type;
  return !close(netlink) && created;
}

#ifdef TAO_LINUX_NAMESPACE_SDK
// Chromium monitors links in the browser's namespace, while its actual
// network service has a different one. A dummy /32 mirrors the service's
// local address for navigator.onLine. It has no peer, TAP or gateway and
// cannot carry packets to the host or to the service.
bool BrowserLink() {
  constexpr char name[] = "taostate";
  constexpr char type[] = "dummy";
  struct {
    nlmsghdr header;
    ifinfomsg device;
    rtattr name_attr;
    char ifname[RTA_ALIGN(sizeof(name))];
    rtattr info_attr;
    rtattr kind_attr;
    char kind[RTA_ALIGN(sizeof(type))];
  } request{};
  request.header.nlmsg_type = RTM_NEWLINK;
  request.name_attr = {RTA_LENGTH(sizeof(name)), IFLA_IFNAME};
  request.info_attr = {RTA_LENGTH(RTA_SPACE(sizeof(type))), IFLA_LINKINFO};
  request.kind_attr = {RTA_LENGTH(sizeof(type)), IFLA_INFO_KIND};
  std::memcpy(request.ifname, name, sizeof(name));
  std::memcpy(request.kind, type, sizeof(type));

  if (!CreateExclusive(request)) return false;

  const int sock = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
  if (sock < 0) return false;
  ifreq dev{};
  std::memcpy(dev.ifr_name, name, sizeof(name));
  const bool up = Address(dev.ifr_addr, "10.0.2.15") && !ioctl(sock, SIOCSIFADDR, &dev) &&
                  Address(dev.ifr_netmask, "255.255.255.255") &&
                  !ioctl(sock, SIOCSIFNETMASK, &dev) && Flags(sock, dev);
  return close(sock) == 0 && up;
}
#endif

bool Transfer(int control, int tap, char tag) {
  struct iovec io{&tag, 1};
  alignas(cmsghdr) std::array<unsigned char, CMSG_SPACE(sizeof(tap))> buffer{};
  msghdr message{};
  message.msg_iov = &io;
  message.msg_iovlen = 1;
  message.msg_control = buffer.data();
  message.msg_controllen = buffer.size();
  auto* header = CMSG_FIRSTHDR(&message);
  header->cmsg_level = SOL_SOCKET;
  header->cmsg_type = SCM_RIGHTS;
  header->cmsg_len = CMSG_LEN(sizeof(tap));
  std::memcpy(CMSG_DATA(header), &tap, sizeof(tap));
  return sendmsg(control, &message, MSG_NOSIGNAL) == 1;
}

}  // namespace

#ifdef TAO_LINUX_NAMESPACE_SDK
// The SDK's network broker can read private shared memory, but Landlock
// denies the inherited /etc bind mounts. Missing even /etc/hosts makes
// Chromium discard its entire DNS config and try the isolated browser's
// system resolver instead. Give only the network service a sealed /etc
// with three fixed symlinks. Their targets live on a separate read-only
// mount in this service's private scratch. No host files, writable aliases
// or additional broker privileges are involved.
bool ConfigureServiceResolver() {
  constexpr char options[] = "size=65536,nr_inodes=8,mode=0700";
  if (mount(nullptr, "/", nullptr, MS_REC | MS_PRIVATE, nullptr) ||
      mount("tmpfs", kStaging, "tmpfs", kSafe, "mode=0700") ||
      mkdir("/dev/shm/tao", 0700) || mkdir(kResolverRoot, 0700) ||
      mount("tmpfs", kResolverRoot, "tmpfs", kSafe, options) ||
      mount("tmpfs", "/etc", "tmpfs", kSafe, options)) return false;
  for (const auto& file : kResolverFiles) {
    if (!file.Stage() || symlink(file.path, file.destination)) return false;
  }
  constexpr auto seal = MS_REMOUNT | MS_RDONLY | kSafe;
  if (mount(nullptr, kResolverRoot, nullptr, seal, nullptr) ||
      mount(nullptr, "/etc", nullptr, seal, nullptr)) return false;
  for (const auto& file : kResolverFiles) {
    if (!file.Verify()) return false;
  }
  return true;
}
#endif

// Both SDKs attach the same isolated TAP to the existing policy gateway.
// The gateway remains sealed until the browser has passed its census.
// If router discovery starts then, new guest addresses invalidate active
// Chromium DNS requests and the first navigation. Install the isolated
// TAP's single, deterministic address and default gateway before CEF starts.
bool PrepareLink(bool ipv4_only, bool& ipv6) {
  constexpr char setting[] = "/proc/sys/net/ipv6/conf/tao0/disable_ipv6";
  const int fd = open(setting, O_RDONLY | O_CLOEXEC | O_NOFOLLOW);
  if (fd < 0) return errno == ENOENT;
  char disabled = 0;
  const auto count = read(fd, &disabled, 1);
  if (close(fd) || count != 1 || (disabled != '0' && disabled != '1')) return false;
  if (disabled == '1') return true;
  // This is the new tao0 inside our private network namespace. Its only
  // peer is the signed gateway. No host interface or shared link changes.
  // Keep the relay control and the diagnostic comparison IPv4-only.
  ipv6 = !ipv4_only;
  return Put("/proc/sys/net/ipv6/conf/tao0/addr_gen_mode", "1\n") &&
         Put("/proc/sys/net/ipv6/conf/tao0/accept_ra", "0\n") &&
         (!ipv6 || Put("/proc/sys/net/ipv6/conf/tao0/accept_dad", "0\n"));
}

bool ConfigureIpv6(int sock, ifreq& dev) {
  if (ioctl(sock, SIOCGIFINDEX, &dev)) return false;
  // SIOCSIFADDR can leave an IPv6 address tentative until the DAD worker
  // runs even with accept_dad=0. The first route lookup then selects ::1.
  // Only this private TAP and our gateway share the link. Mark this one
  // fixed guest address ready at insertion, before publishing the route.
  struct {
    nlmsghdr header;
    ifaddrmsg address;
    rtattr local;
    in6_addr value;
  } request{};
  request.header.nlmsg_type = RTM_NEWADDR;
  request.address.ifa_family = AF_INET6;
  request.address.ifa_index = dev.ifr_ifindex;
  request.address.ifa_prefixlen = 64;
  request.address.ifa_flags = IFA_F_NODAD;
  request.local = {RTA_LENGTH(sizeof(in6_addr)), IFA_LOCAL};
  if (inet_pton(AF_INET6, "fd00::f", &request.value) != 1 || !CreateExclusive(request))
    return false;
  const int channel = socket(AF_INET6, SOCK_DGRAM | SOCK_CLOEXEC, 0);
  if (channel < 0) return false;
  in6_rtmsg route{};
  route.rtmsg_ifindex = dev.ifr_ifindex;
  route.rtmsg_flags = RTF_UP | RTF_GATEWAY;
  route.rtmsg_metric = 1024;
  const bool ok = inet_pton(AF_INET6, "fd00::2", &route.rtmsg_gateway) == 1 &&
      ioctl(channel, SIOCADDRT, &route) == 0;
  return close(channel) == 0 && ok;
}

bool ConfigureNetwork(int control, bool ipv4_only) {
  int tap = open("/dev/net/tun", O_CLOEXEC | O_RDWR | O_NONBLOCK | O_NOFOLLOW);
  int sock = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
  if (tap < 0 || sock < 0) return false;
  ifreq dev{};
  std::memcpy(dev.ifr_name, "tao0", 5);
  dev.ifr_flags = IFF_TAP | IFF_NO_PI;
  ifreq local{};
  std::memcpy(local.ifr_name, "lo", 3);
  rtentry route{};
  route.rt_flags = RTF_UP | RTF_GATEWAY;
  bool ipv6 = false;
  bool ok = ioctl(tap, TUNSETIFF, &dev) == 0 && Flags(sock, local) &&
      PrepareLink(ipv4_only, ipv6) &&
      Address(dev.ifr_addr, "10.0.2.15") && ioctl(sock, SIOCSIFADDR, &dev) == 0 &&
      Address(dev.ifr_netmask, "255.255.255.0") && ioctl(sock, SIOCSIFNETMASK, &dev) == 0 &&
      Flags(sock, dev) && Address(route.rt_dst, "0.0.0.0") &&
      Address(route.rt_genmask, "0.0.0.0") && Address(route.rt_gateway, "10.0.2.2") &&
      ioctl(sock, SIOCADDRT, &route) == 0 &&
      (!ipv6 || ConfigureIpv6(sock, dev)) &&
      Transfer(control, tap, 'T');
  return close(tap) == 0 && close(sock) == 0 && ok;
}

bool DropPrivileges() {
  __user_cap_header_struct header{_LINUX_CAPABILITY_VERSION_3, 0};
  __user_cap_data_struct sets[_LINUX_CAPABILITY_U32S_3]{};
  // Each new user namespace starts with a new bounding set. Consume
  // CAP_SETPCAP while it is still available, then clear all active sets.
  __user_cap_data_struct before[_LINUX_CAPABILITY_U32S_3]{};
  if (syscall(SYS_capget, &header, before)) return false;
  if (before[0].effective & (1U << CAP_SETPCAP)) {
    for (int capability = 0; capability < 64; ++capability) {
      int bit = prctl(PR_CAPBSET_READ, capability, 0, 0, 0);
      if (bit == -1 && errno == EINVAL && capability > CAP_SYS_ADMIN) break;
      if (bit < 0 || (bit && prctl(PR_CAPBSET_DROP, capability, 0, 0, 0))) return false;
    }
  }
  if (syscall(SYS_capset, &header, sets) || syscall(SYS_capget, &header, sets)) return false;
  for (const auto& set : sets) {
    if (set.inheritable || set.permitted || set.effective) return false;
  }
  return getuid() && getgid() && prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) == 1;
}

namespace {
bool NoOrphan(int parent) {
  pollfd descriptor{parent, POLLIN, 0};
  return prctl(PR_SET_PDEATHSIG, SIGKILL) == 0 && poll(&descriptor, 1, 0) == 0 && !close(parent);
}

#ifdef TAO_QA_REAP_EVIDENCE
// Failure-only comparison evidence. Never infer a role from a reparented PID.
// The supervisor discards these hints unless the guard actually exits 105.
void ReapFailure(int status, bool mismatch) {
  const char* line = mismatch ? "tao-reap:mismatch\n"
      : WIFEXITED(status) && WEXITSTATUS(status) == 1 ? "tao-reap:one\n"
      : WIFEXITED(status) ? "tao-reap:nonzero\n"
      : WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL ? "tao-reap:sigkill\n"
      : WIFSIGNALED(status) && WTERMSIG(status) == SIGTERM ? "tao-reap:sigterm\n"
      : WIFSIGNALED(status) && WTERMSIG(status) == SIGPIPE ? "tao-reap:sigpipe\n"
      : WIFSIGNALED(status) && WTERMSIG(status) == SIGSYS ? "tao-reap:sigsys\n"
      : WIFSIGNALED(status) && WTERMSIG(status) == SIGSEGV ? "tao-reap:sigsegv\n"
      : WIFSIGNALED(status) && WTERMSIG(status) == SIGABRT ? "tao-reap:sigabrt\n"
      : WIFSIGNALED(status) && WTERMSIG(status) == SIGTRAP ? "tao-reap:sigtrap\n"
      : "tao-reap:signal\n";
  pollfd pipe{STDERR_FILENO, POLLOUT, 0};
  if (poll(&pipe, 1, 0) == 1 && pipe.revents == POLLOUT &&
      signal(SIGPIPE, SIG_IGN) != SIG_ERR) {
    const auto ignored = write(STDERR_FILENO, line, std::strlen(line));
    (void)ignored;
  }
}
#endif

#ifdef TAO_LINUX_NAMESPACE_SDK
[[noreturn]] void Wait(int control, pid_t child, bool init, [[maybe_unused]] int retirement = -1, bool drain = false) {
#else
[[noreturn]] void Wait(int control, pid_t child, bool init, int retirement = -1) {
#endif
  if (!DropPrivileges()) _exit(103);
  close(control);
  close(STDIN_FILENO);
  close(STDOUT_FILENO);
  int status = 0;
#ifdef TAO_LINUX_RELEASE_RELAY
  StockRetirement witness(retirement);
#endif
  for (;;) {
    pid_t next = init ? -1 : child;
#ifdef TAO_LINUX_RELEASE_RELAY
    if (retirement >= 0) {
      siginfo_t info{};
      if (waitid(P_ALL, 0, &info, WEXITED | WNOWAIT)) {
        if (errno == EINTR) continue;
        if (!child && errno == ECHILD) _exit(0);
        _exit(104);
      }
      if (info.si_pid <= 0) _exit(104);
      next = info.si_pid;
      // Chromium exits its stock syscall brokers with status 1 at EOF.
      // No other exit is exempt. Verify the exact task before reaping.
      if (next != child && witness.Broker(info)) {
        pid_t result;
        do {
          result = waitpid(next, &status, 0);
        } while (result < 0 && errno == EINTR);
        if (result != next || !WIFEXITED(status) || WEXITSTATUS(status) != 1) {
#ifdef TAO_QA_REAP_EVIDENCE
          ReapFailure(status, true);
#endif
          _exit(105);
        }
        continue;
      }
    }
#endif
    pid_t result = waitpid(next, &status, 0);
    if (result == -1 && errno == EINTR) continue;
#ifdef TAO_LINUX_RELEASE_RELAY
    // A stock zygote or GPU worker can outlive the browser. Reap every
    // adopted task before returning success. The host's original shutdown
    // deadline still applies and the broker exception still requires pidfds.
    if (init && retirement >= 0 && result == child && WIFEXITED(status) && !WEXITSTATUS(status)) {
      child = 0;
      continue;
    }
#endif
#ifdef TAO_LINUX_NAMESPACE_SDK
    // An orderly browser can exit just before PID 1 receives an adopted
    // worker. Require every outstanding wait status, including failures.
    if (drain && init && result == child && WIFEXITED(status) && !WEXITSTATUS(status)) {
      child = 0;
      continue;
    }
    if (!child && result == -1 && errno == ECHILD) _exit(0);
#endif
    if (result == child) break;
    if (result == -1) _exit(104);
    // No unsupervised child with an abnormal status is a clean receipt.
    if (!WIFEXITED(status) || WEXITSTATUS(status)) {
#ifdef TAO_QA_REAP_EVIDENCE
      ReapFailure(status, false);
#endif
      _exit(105);
    }
  }
  if (WIFEXITED(status)) _exit(WEXITSTATUS(status));
  _exit(106);
}
}  // namespace

bool Enter(int control, bool diagnostic, [[maybe_unused]] bool restricted) {
  // Even the explicit diagnostic keeps the outer non-root, PID, mount
  // and network boundaries. Its CEF children are direct exec descendants.
  struct stat record{};
  if (fstat(203, &record) || !S_ISREG(record.st_mode) || record.st_nlink != 1 ||
      fcntl(203, F_SETFD, FD_CLOEXEC)) return false;
  const auto uid = getuid();
  const auto gid = getgid();
  const auto owner = getppid();
  if (!uid || !gid || uid != geteuid() || gid != getegid() || owner <= 1 ||
      prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) || prctl(PR_SET_PDEATHSIG, SIGKILL) ||
      getppid() != owner) return false;
  std::string u = std::to_string(uid), g = std::to_string(gid);
  if (unshare(CLONE_NEWUSER) || !Put("/proc/self/setgroups", "deny") ||
      !Put("/proc/self/uid_map", u + " " + u + " 1\n") ||
      !Put("/proc/self/gid_map", g + " " + g + " 1\n") || getuid() != uid || getgid() != gid ||
      prctl(PR_SET_PDEATHSIG, SIGKILL) || getppid() != owner ||
      unshare(CLONE_NEWNS | CLONE_NEWNET | CLONE_NEWIPC | CLONE_NEWUTS | CLONE_NEWPID) ||
      mount(nullptr, "/", nullptr, MS_REC | MS_PRIVATE, nullptr) ||
      !PrivateResolver() || !PrivateScratch(u, g)) return false;
#ifdef TAO_LINUX_NAMESPACE_SDK
  if (!diagnostic) {
    // Only the actual sandboxed NetworkService owns an Internet interface.
    if (!BrowserLink()) return false;
    int gate = NamespaceListener();
    if (gate < 0 || !Transfer(control, gate, 'L') || close(gate)) return false;
  } else if (!ConfigureNetwork(control, /*ipv4_only=*/true)) {
    return false;
  }
#else
  if (!ConfigureNetwork(control, restricted)) return false;
#endif
  int parent = static_cast<int>(syscall(SYS_pidfd_open, getpid(), 0));
  if (parent < 0) return false;
  pid_t child = fork();
  if (child < 0) return false;
  if (child) Wait(control, child, false);
  if (!NoOrphan(parent) || getpid() != 1 ||
      mount("proc", "/proc", "proc", MS_NOSUID | MS_NODEV | MS_NOEXEC, nullptr) ||
      !DropPrivileges()) _exit(107);
  // PID 1 reaps adopted children. Exiting this process tears down the
  // kernel PID namespace, including helpers that have left the group.
  parent = static_cast<int>(syscall(SYS_pidfd_open, getpid(), 0));
  if (parent < 0) _exit(108);
  int retirement = -1;
#ifdef TAO_LINUX_RELEASE_RELAY
  if (!diagnostic) {
    int pair[2];
    if (socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC | SOCK_NONBLOCK, 0, pair) ||
        !Transfer(control, pair[0], 'P') || close(pair[0])) _exit(110);
    retirement = pair[1];
  }
#endif
  child = fork();
  if (child < 0) _exit(109);
#ifdef TAO_LINUX_NAMESPACE_SDK
  if (child) Wait(control, child, true, retirement, !diagnostic);
#else
  if (child) Wait(control, child, true, retirement);
#endif
  if (retirement >= 0 && close(retirement)) _exit(111);
  return close(203) == 0 && NoOrphan(parent) && getppid() == 1 && getpid() == 2 && DropPrivileges();
}

bool CheckChild(int argc, char** argv) {
  if (argc < 2 || !DropPrivileges()) return false;
  // No browser entry is reachable through this branch. The authenticated
  // parent makes the mode decision and independently audits each process.
  std::string_view role;
  bool diagnostic = false, direct_exec = false;
  for (int i = 1; i < argc; ++i) {
    const std::string_view option(argv[i]);
    if (option == "--no-sandbox" && !diagnostic) diagnostic = true;
    else if (option.starts_with("--no-sandbox")) return false;
    if (option == "--no-zygote" && !direct_exec) direct_exec = true;
    else if (option.starts_with("--no-zygote")) return false;
    if (option.starts_with("--type=")) {
      if (!role.empty()) return false;
      role = option.substr(7);
    }
    for (const auto* prefix : {"--remote-debugging", "--disable-web-security",
         "--disable-gpu-sandbox", "--no-zygote-sandbox", "--disable-namespace-sandbox",
         "--disable-seccomp-filter-sandbox", "--single-process", "--in-process-gpu",
         "--enable-media-stream", "--ignore-certificate-errors"}) {
      if (option.starts_with(prefix)) return false;
    }
  }
  if (diagnostic) {
    return getpid() > 2 && getppid() == 2 &&
           (role == "gpu-process" || role == "utility" || role == "renderer");
  }
  if (direct_exec) return false;
#ifdef TAO_LINUX_NAMESPACE_SDK
  if (role == "zygote") return NamespaceZygote() && fork_policy::install();
  return NamespaceService(argc, argv);
#else
  // A sandboxed Linux zygote is init inside its own PID namespace.
  // Other children must belong to an existing launcher.
  if (role == "zygote")
    return getpid() == 1 && getppid() == 0 && fork_policy::install();
  if (getpid() <= 2 || getppid() <= 1) return false;
  return role == "gpu-process" || role == "utility" || role == "renderer";
#endif
}
}  // namespace tao_browser::linux_host
