#include "isolation.h"
#include "fork_policy.h"
#ifdef TAO_LINUX_NAMESPACE_SDK
#include "namespace_entry.h"
#endif

#include <arpa/inet.h>
#include <fcntl.h>
#include <linux/capability.h>
#include <linux/if_tun.h>
#include <net/if.h>
#include <net/route.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#include <array>
#include <cerrno>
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

bool File(const char* name, const char* value) {
  int fd = memfd_create("tao-resolver", MFD_CLOEXEC | MFD_ALLOW_SEALING);
  if (fd < 0) return false;
  std::string path = "/proc/self/fd/" + std::to_string(fd);
  bool ok = write(fd, value, strlen(value)) == static_cast<ssize_t>(strlen(value)) &&
      fchmod(fd, 0444) == 0 &&
      fcntl(fd, F_ADD_SEALS, F_SEAL_SEAL | F_SEAL_GROW | F_SEAL_SHRINK | F_SEAL_WRITE) == 0 &&
      mount(path.c_str(), name, nullptr, MS_BIND, nullptr) == 0 &&
      mount(nullptr, name, nullptr, MS_BIND | MS_REMOUNT | MS_RDONLY | MS_NOSUID | MS_NODEV |
            MS_NOEXEC, nullptr) == 0;
  return close(fd) == 0 && ok;
}

bool PrivateResolver() {
  // No host nscd/systemd-resolved request socket. Prevent search-suffix
  // expansion and keep both Chromium and libc resolution on the TAP.
  if (access("/run/nscd", F_OK) == 0 &&
      mount("tmpfs", "/run/nscd", "tmpfs", MS_NOSUID | MS_NODEV | MS_NOEXEC,
            "size=4096,mode=000") != 0) return false;
  return File("/etc/resolv.conf", "nameserver 10.0.2.3\noptions ndots:1 attempts:2 timeout:2\n") &&
      File("/etc/nsswitch.conf", "passwd: files\ngroup: files\nhosts: files dns\nservices: files\n"
           "protocols: files\nnetworks: files\n") &&
      File("/etc/hosts", "127.0.0.1 localhost\n::1 localhost\n");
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

bool ConfigureNetwork(int control) {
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
  bool ok = ioctl(tap, TUNSETIFF, &dev) == 0 && Flags(sock, local) &&
      Address(dev.ifr_addr, "10.0.2.15") && ioctl(sock, SIOCSIFADDR, &dev) == 0 &&
      Address(dev.ifr_netmask, "255.255.255.0") && ioctl(sock, SIOCSIFNETMASK, &dev) == 0 &&
      Flags(sock, dev) && Address(route.rt_dst, "0.0.0.0") &&
      Address(route.rt_genmask, "0.0.0.0") && Address(route.rt_gateway, "10.0.2.2") &&
      ioctl(sock, SIOCADDRT, &route) == 0 && Transfer(control, tap, 'T');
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

[[noreturn]] void Wait(int control, pid_t child, bool init) {
  if (!DropPrivileges()) _exit(103);
  close(control);
  close(STDIN_FILENO);
  close(STDOUT_FILENO);
  int status = 0;
  for (;;) {
    pid_t result = waitpid(init ? -1 : child, &status, 0);
    if (result == -1 && errno == EINTR) continue;
    if (result == child) break;
    if (result == -1) _exit(104);
    // No unsupervised child with an abnormal status is a clean receipt.
    if (!WIFEXITED(status) || WEXITSTATUS(status)) _exit(105);
  }
  if (WIFEXITED(status)) _exit(WEXITSTATUS(status));
  _exit(106);
}
}  // namespace

bool Enter(int control, bool diagnostic) {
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
      !PrivateResolver()) return false;
#ifdef TAO_LINUX_NAMESPACE_SDK
  if (!diagnostic) {
    // Only the actual sandboxed NetworkService owns an Internet interface.
    int gate = NamespaceListener();
    if (gate < 0 || !Transfer(control, gate, 'L') || close(gate)) return false;
  } else if (!ConfigureNetwork(control)) {
    return false;
  }
#else
  (void)diagnostic;
  if (!ConfigureNetwork(control)) return false;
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
  child = fork();
  if (child < 0) _exit(109);
  if (child) Wait(control, child, true);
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
