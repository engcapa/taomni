// Exercise the actual Linux comparison's guardian and PID 1 wait paths.
// Runs only under a disposable user/PID/mount namespace. No CEF or network.
#include "linux/namespace_entry.cc"
#include "linux/isolation.cc"

#include <sys/resource.h>

namespace {
using namespace tao_browser::linux_host;

int FilterChecks() {
  for (int attempt = 0; attempt != 9; ++attempt) {
    const pid_t probe = fork();
    if (probe < 0) return 81;
    if (!probe) {
      const pid_t self = getpid();
      if (!service::filter(self, attempt < 7)) _exit(82);
      siginfo_t info{};
      switch (attempt) {
        case 0: syscall(SYS_getpid); break;
        case 1: syscall(SYS_wait4, self, nullptr, 0, nullptr); break;
        case 2: syscall(SYS_waitid, P_PID, self, &info, WEXITED | WNOWAIT, nullptr); break;
        case 3: syscall(SYS_waitid, P_PIDFD, 4, &info, WEXITED | WNOWAIT, nullptr); break;
        case 4: syscall(SYS_waitid, P_PIDFD, 3, &info, WEXITED, nullptr); break;
        case 5: syscall(SYS_write, 1, "x", 1); break;
        case 6: syscall(SYS_write, service::kStart, "xx", 2); break;
        case 7: syscall(SYS_wait4, 0, nullptr, 0, nullptr); break;
        case 8: syscall(SYS_waitid, P_PIDFD, 3, &info, WEXITED | WNOWAIT, nullptr); break;
      }
      _exit(83);
    }
    int status = 0;
    if (waitpid(probe, &status, 0) != probe || !WIFSIGNALED(status) ||
        WTERMSIG(status) != SIGSYS) return 84;
  }
  return 0;
}

int Service(std::string_view trial, int notify, int release) {
  int ready[2];
  const int browser = static_cast<int>(syscall(SYS_pidfd_open, 2, 0));
  const int guard = static_cast<int>(syscall(SYS_pidfd_open, getpid(), 0));
  if (browser < 0 || guard < 0 || pipe(ready)) return 85;
  const auto worker = fork();
  if (worker < 0) return 86;
  if (worker > 0) WaitOnly(worker, ready[1], browser, trial != "network");

  // Let the browser send TERM while the worker demonstrably still exists.
  char ack = 0;
  sigset_t mask;
  if (!Bound(guard) || close(ready[1]) || read(ready[0], &ack, 1) != 1 || ack != 'R' ||
      sigprocmask(SIG_SETMASK, nullptr, &mask) || sigismember(&mask, SIGTERM) ||
      write(notify, &ack, 1) != 1 || read(release, &ack, 1) != 1) return 87;
  if (trial == "kill") raise(SIGKILL);
  if (trial == "signal") raise(SIGTERM);
  return trial == "nonzero" ? 43 : 0;
}

int Browser(std::string_view trial) {
  int gate[2], release[2];
  if (getpid() != 2 || pipe(gate) || pipe(release)) return 88;
  if (trial == "late" || trial == "late-one") {
    // The browser's clean exit must not hide a later adopted failure.
    pollfd owner{static_cast<int>(syscall(SYS_pidfd_open, 2, 0)), POLLIN, 0};
    const pid_t late = fork();
    if (owner.fd < 0 || late < 0) return 97;
    if (late > 0) return 0;
    // Status 1 alone never proves the adopted process was an audited broker.
    if (poll(&owner, 1, 1000) != 1 || !(owner.revents & POLLIN)) return 0;
    return trial == "late-one" ? 1 : 43;
  }
  const auto guard = fork();
  if (guard < 0) return 89;
  if (!guard) return Service(trial, gate[1], release[0]);

  char ack = 0;
  if (close(gate[1]) || read(gate[0], &ack, 1) != 1 || ack != 'R') return 90;
  if (trial == "parent") raise(SIGKILL);
  if (trial != "network" && kill(guard, SIGTERM)) return 91;
  if (trial == "timeout") {
    // The child cannot return from the gate. Escalation must still work.
    if (kill(guard, SIGKILL)) return 92;
  } else if (write(release[1], &ack, 1) != 1) {
    return 93;
  }
  int status = 0;
  if (waitpid(guard, &status, 0) != guard) return 94;
  if (trial == "network" || trial == "natural") return status == 0 ? 0 : 95;
  // Chromium can consume the guardian's status. The real worker must
  // nevertheless be rejected by PID 1, without relying on a forwarded code.
  for (;;) pause();
}
}  // namespace

int main(int argc, char** argv) {
  rlimit off{};
  if (argc != 2 || getpid() != 1 || getuid() == 0 || setrlimit(RLIMIT_CORE, &off) ||
      prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) || !sandbox::taomni::DropCapabilities())
    return 80;
  if (std::string_view(argv[1]) == "filter") return FilterChecks();
  const pid_t browser = fork();
  if (browser < 0) return 96;
  if (!browser) return Browser(argv[1]);
  tao_browser::linux_host::Wait(-1, browser, true, -1, true);
}
