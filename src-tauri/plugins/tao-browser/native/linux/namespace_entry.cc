// Adapted from the V2 wait-only Linux service controls. This entry also
// binds the pre-exec mapper and the real NetworkService TAP to the host.
#include "namespace_entry.h"
#include "isolation.h"
#include "service_filter.h"
#include "../child_policy.h"

#include <climits>
#include <csignal>
#include <cstring>
#include <dirent.h>
#include <fcntl.h>
#include <poll.h>
#include <sched.h>
#include <sys/mount.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <sys/un.h>
#include <sys/wait.h>

#include "taomni_service_linux.h"

namespace tao_browser::linux_host {
namespace {
namespace policy = sandbox::taomni;

// Abstract UNIX names are scoped to the browser's private network
// namespace. Only the declared, separately identified service connects.
// The host validates kernel credentials, parentage and the TAP itself.
constexpr char kGateway[] = "\0tao-browser-network-v3";
constexpr socklen_t kLength = offsetof(sockaddr_un, sun_path) + sizeof(kGateway) - 1;
sockaddr_un Address() {
  sockaddr_un address{};
  address.sun_family = AF_UNIX;
  std::memcpy(address.sun_path, kGateway, sizeof(kGateway) - 1);
  return address;
}

bool Single() {
  auto* tasks = opendir("/proc/self/task");
  if (!tasks) return false;
  unsigned count = 0;
  errno = 0;
  while (auto* task = readdir(tasks)) {
    if (task->d_name[0] != '.') ++count;
  }
  const bool ok = count == 1 && errno == 0;
  return closedir(tasks) == 0 && ok;
}

// Chromium may close stdout before exec. The SDK mapper needs its
// request socket above fd 1 before it replaces stdin and stdout with its
// one-use channels. Reserve any holes before allocating pidfds or pipes.
bool ReserveStandardDescriptors() {
  for (int slot = STDIN_FILENO; slot <= STDERR_FILENO; ++slot) {
    if (fcntl(slot, F_GETFD) >= 0) continue;
    if (errno != EBADF) return false;
    const int access = slot == STDIN_FILENO ? O_RDONLY : O_WRONLY;
    struct stat info{};
    int fd = open("/dev/null", access | O_CLOEXEC | O_NOFOLLOW | O_NOCTTY | O_NONBLOCK);
    if (fd != slot || fstat(fd, &info) || !S_ISCHR(info.st_mode) ||
        info.st_rdev != makedev(1, 3)) return false;
  }
  return true;
}

bool Bound(int pidfd) {
  int signal = 0;
  pollfd descriptor{pidfd, POLLIN, 0};
  return pidfd >= 0 && prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) == 0 &&
         prctl(PR_GET_PDEATHSIG, &signal, 0, 0, 0) == 0 && signal == SIGKILL &&
         poll(&descriptor, 1, 0) == 0;
}

bool Map(int proc, uid_t uid, gid_t gid) {
  return policy::WriteMap(proc, "self/setgroups", "deny\n", 5) &&
         policy::MapId(proc, "self/uid_map", uid) && policy::MapId(proc, "self/gid_map", gid) &&
         getuid() == uid && geteuid() == uid && getgid() == gid && getegid() == gid;
}

// The guardian cannot create descriptors or handle commands. Keep only
// a kernel reference to this one child, and the one-shot ready pipe.
[[noreturn]] void WaitOnly(pid_t child, int barrier, int browser, bool gpu) {
  using namespace service;
  // Only this wait-only process receives Chromium's routine SIGTERM.
  // Killing it would trigger PDEATHSIG(SIGKILL) on a GPU still draining
  // its Mojo channel. Block TERM here after clone, not in the GPU itself.
  // The browser-death and timeout paths both use unmaskable SIGKILL.
  sigset_t blocked;
  if (gpu && (sigemptyset(&blocked) || sigaddset(&blocked, SIGTERM) ||
              sigprocmask(SIG_BLOCK, &blocked, nullptr))) _exit(121);
  int fd = static_cast<int>(syscall(SYS_pidfd_open, child, 0));
  int copy = fcntl(barrier, F_DUPFD_CLOEXEC, kStart + 1);
  if (fd < 0 || copy < 0 || !Bound(browser) || getppid() != 2 ||
      (fd != kProcess && dup3(fd, kProcess, O_CLOEXEC) != kProcess) ||
      dup3(copy, kStart, O_CLOEXEC) != kStart ||
      syscall(SYS_close_range, 0U, 2U, 0U) ||
      syscall(SYS_close_range, kStart + 1U, UINT_MAX, 0U) ||
      prctl(PR_SET_NAME, "tao-pid-guard", 0, 0, 0) || !policy::NoCapabilities() ||
      getppid() != 2 || !Single() || !filter(child, gpu)) _exit(121);
  if (syscall(SYS_write, kStart, "R", 1) != 1 || syscall(SYS_close, kStart)) _exit(122);
  if (gpu) {
    // Leave this exact worker for the namespace init. Chromium may reap
    // the guard itself without relaying a failing exit to its parent.
    siginfo_t info{};
    long result;
    do {
      result = syscall(SYS_waitid, P_PIDFD, kProcess, &info, WEXITED | WNOWAIT, nullptr);
    } while (result < 0 && errno == EINTR);
    if (result || info.si_pid != child || info.si_code != CLD_EXITED) _exit(123);
    _exit(info.si_status);
  }
  int status = 0;
  long pid;
  do {
    pid = syscall(SYS_wait4, child, &status, 0, nullptr);
  } while (pid < 0 && errno == EINTR);
  if (pid != child || !WIFEXITED(status)) _exit(123);
  _exit(WEXITSTATUS(status));
}

bool Isolate(int owner, int barrier, int proc, int channel, uid_t uid, gid_t gid) {
  char token = 0;
  pollfd ready{barrier, POLLIN, 0};
  if (getpid() != 1 || getppid() != 0 || !Bound(owner) ||
      poll(&ready, 1, 2000) != 1 || !(ready.revents & POLLIN) ||
      read(barrier, &token, 1) != 1 || token != 'R' || close(barrier) ||
      !Map(proc, uid, gid) || close(proc) || !Bound(owner)) return false;
  if (channel >= 0) {
    // Connect from the new PID 1, using a socket opened in the browser
    // namespace. The connection's peer PID is the service, never its guard.
    const auto address = Address();
    if (connect(channel, reinterpret_cast<const sockaddr*>(&address), kLength) ||
        !ConfigureServiceResolver() || !ConfigureNetwork(channel, /*ipv4_only=*/false) ||
        close(channel)) return false;
  }
  // The SDK mapper gets a one-time, credentials-only channel and exits
  // before the broker accepts requests. Install read-only private procfs
  // and permanently retire all privilege sets before entering Chromium.
  constexpr unsigned long flags = MS_RDONLY | MS_NOSUID | MS_NOEXEC | MS_NODEV;
  struct statvfs fs{};
  char self[8]{};
  return policy::PrepareMapper(uid, gid) &&
         !mount(nullptr, "/", nullptr, MS_REC | MS_PRIVATE, nullptr) &&
         !mount("proc", "/proc", "proc", flags, nullptr) && policy::DropCapabilities() &&
         readlink("/proc/self", self, sizeof(self)) == 1 && self[0] == '1' &&
         !statvfs("/proc", &fs) && (fs.f_flag & flags) == flags && Single() &&
         Bound(owner) && close(owner) == 0 && policy::StartupEvidence('P') &&
         policy::StartupEvidence('E');
}

Role ExpectedRole(int argc, char** argv) {
  std::string_view type, utility, sandbox, gl, angle, fatal;
  for (int i = 1; i < argc; ++i) {
    std::string_view arg(argv[i]);
    const auto pos = arg.find('=');
    const auto key = arg.substr(0, pos);
    std::string_view* field = nullptr;
    if (key == "--type") field = &type;
    else if (key == "--utility-sub-type") field = &utility;
    else if (key == "--service-sandbox-type") field = &sandbox;
    else if (key == "--use-gl") field = &gl;
    else if (key == "--use-angle") field = &angle;
    else if (key == "--gpu-sandbox-failures-fatal") field = &fatal;
    else if (key == "--gpu-sandbox-start-early" || key == "--disable-gpu" ||
             key == "--single-process" || key == "--") return Role::Refused;
    if (!field) continue;
    if (!field->empty() || pos == arg.npos || pos + 1 == arg.size()) return Role::Refused;
    *field = arg.substr(pos + 1);
  }
  auto role = ChildRole(type, utility, sandbox);
#ifdef TAO_LINUX_IRIS
  if (gl != "angle" || angle != "gl-egl") return Role::Refused;
#else
  if (gl != "disabled" || !angle.empty()) return Role::Refused;
#endif
  if ((role == Role::Network && fatal.empty()) || (role == Role::Gpu && fatal == "yes"))
    return role;
  return Role::Refused;
}
}  // namespace

int NamespaceListener() {
  const auto address = Address();
  int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
  if (fd < 0 || bind(fd, reinterpret_cast<const sockaddr*>(&address), kLength) ||
      listen(fd, 1)) return -1;
  return fd;
}

bool NamespaceZygote() {
  struct stat info{};
  return getpid() == 1 && getppid() == 0 && policy::NoCapabilities() &&
         !fstat(policy::kSealRequest, &info) && S_ISFIFO(info.st_mode) &&
         !fcntl(policy::kSealRequest, F_SETFD, FD_CLOEXEC) &&
         policy::StartupEvidence('E');
}

bool NamespaceService(int argc, char** argv) {
  const auto role = ExpectedRole(argc, argv);
  struct stat self{}, browser{};
  if (role == Role::Refused || getpid() <= 2 || getppid() != 2 ||
      !Single() || !policy::NoCapabilities() || !ReserveStandardDescriptors() ||
      stat("/proc/2/exe", &browser) ||
      stat("/proc/self/exe", &self) || self.st_dev != browser.st_dev ||
      self.st_ino != browser.st_ino) return false;
  const auto uid = getuid();
  const auto gid = getgid();
  int parent = static_cast<int>(syscall(SYS_pidfd_open, 2, 0));
  int proc = open("/proc", O_DIRECTORY | O_CLOEXEC | O_RDONLY | O_NOFOLLOW);
  int channel = -1;
  if (role == Role::Network) {
    channel = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (channel < 0) return false;
  }
  if (proc < 0 || !Bound(parent) || unshare(CLONE_NEWUSER | CLONE_NEWNET) ||
      !Map(proc, uid, gid) || !policy::DropCapabilities() ||
      !Bound(parent) || getppid() != 2) return false;
  int owner = static_cast<int>(syscall(SYS_pidfd_open, getpid(), 0));
  int start[2];
  if (owner < 0 || pipe2(start, O_CLOEXEC)) return false;
  const auto child = static_cast<pid_t>(syscall(
      SYS_clone, policy::kChildFlags | CLONE_NEWNS, nullptr, nullptr, nullptr, 0));
  if (child < 0) return false;
  if (child > 0) WaitOnly(child, start[1], parent, role == Role::Gpu);
  return close(start[1]) == 0 && close(parent) == 0 &&
         Isolate(owner, start[0], proc, channel, uid, gid);
}
}  // namespace tao_browser::linux_host
