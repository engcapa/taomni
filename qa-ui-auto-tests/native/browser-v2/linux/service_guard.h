// Linux x86-64 QA only, before any CEF API is called. The signed
// executable itself remains the browser's direct child. It is a
// wait-only guardian; the actual utility is its sole inner PID 1.
// Never use either process as a substitute for the other's identity.
#pragma once

#include "direct_service.h"
#include "service_filter.h"
#ifdef TAO_LINUX_IRIS
#include "service_proc.h"
#endif

#include <climits>
#include <sys/wait.h>

namespace qa::scope {
constexpr char kReady = 'R';
constexpr char kName[] = "tao-pid-guard";

inline bool alive(int pidfd) {
  pollfd item{pidfd, POLLIN, 0};
  return poll(&item, 1, 0) == 0;
}

inline bool guarded(int pidfd) {
  int value = 0;
  return prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) == 0 &&
         prctl(PR_GET_PDEATHSIG, &value, 0, 0, 0) == 0 && value == SIGKILL && alive(pidfd);
}

[[noreturn]] inline void supervise(pid_t child, int barrier, pid_t original, int parent_fd) {
  // Avoid collisions with Chromium's inherited descriptor numbers.
  const int handle = syscall(SYS_pidfd_open, child, 0);
  const int copy = fcntl(barrier, F_DUPFD_CLOEXEC, kStart + 1);
  if (handle < 0 || copy < 0 || !alive(parent_fd) || getppid() != original ||
      (handle != kProcess && dup3(handle, kProcess, O_CLOEXEC) != kProcess) ||
      dup3(copy, kStart, O_CLOEXEC) != kStart ||
      syscall(SYS_close_range, 0U, 2U, 0U) != 0 ||
      syscall(SYS_close_range, kStart + 1U, UINT_MAX, 0U) != 0 ||
      prctl(PR_SET_NAME, kName, 0, 0, 0) != 0 || !roles::unprivileged() ||
      original != getppid() || !roles::single_thread() || !filter(child)) _exit(121);
  if (syscall(SYS_write, kStart, &kReady, 1) != 1 || syscall(SYS_close, kStart) != 0) _exit(121);
  int status = 0;
  long result;
  do {
    result = syscall(SYS_wait4, child, &status, 0, nullptr);
  } while (result < 0 && errno == EINTR);
  if (result != child) _exit(122);
  if (WIFEXITED(status)) _exit(WEXITSTATUS(status));
  if (WIFSIGNALED(status)) _exit(128 + WTERMSIG(status));
  _exit(122);
}

inline bool inner(int owner, int barrier, uid_t uid, gid_t gid) {
  // getppid() in a new namespace is 0. Bind to the actual parent held
  // before the fork, including loss during setup. Do not pass any new
  // descriptor or control variable to CEF.
  if (getpid() != 1 || getppid() != 0 || !guarded(owner)) return false;
  char token = 0;
  pollfd message{barrier, POLLIN, 0};
  if (poll(&message, 1, 2000) != 1 || !(message.revents & POLLIN) ||
      read(barrier, &token, 1) != 1 || token != kReady || close(barrier) != 0 ||
      !alive(owner)) return false;
  // Separate the service network and user mapping even from the guard.
#ifdef TAO_LINUX_IRIS
  if (!local_proc(uid, gid) || !guarded(owner)) return false;
#else
  if (!roles::enter_private_scope(uid, gid, false) || !guarded(owner)) return false;
#endif
  return close(owner) == 0 && getpid() == 1 && getppid() == 0 && roles::single_thread();
}

inline bool service() {
  const auto original = getppid();
  const auto uid = getuid();
  const auto gid = getgid();
  // Pin and check the browser image before entering a user namespace.
  // The kernel deliberately denies re-opening an outer process's image
  // from there. Check that same live pidfd on both sides of the fork.
  if (!roles::same_parent(original)) return false;
  const int parent_fd = syscall(SYS_pidfd_open, original, 0);
#ifdef TAO_LINUX_IRIS
  constexpr bool reserve_pid = false;
#else
  constexpr bool reserve_pid = true;
#endif
  if (parent_fd < 0 || !roles::isolate_service(reserve_pid) || !guarded(parent_fd) ||
      original != getppid()) return false;
  const int owner = syscall(SYS_pidfd_open, getpid(), 0);
  int start[2];
  if (owner < 0 || pipe2(start, O_CLOEXEC) != 0) return false;
  // No parent or child enters CEF with an unproved parent or privileges.
#ifdef TAO_LINUX_IRIS
  const pid_t child = clone_service();
#else
  const pid_t child = fork();
#endif
  if (child < 0) return false;
  if (child > 0) supervise(child, start[1], original, parent_fd);
  return alive(parent_fd) && close(parent_fd) == 0 && close(start[1]) == 0 &&
         inner(owner, start[0], uid, gid);
}
}  // namespace qa::scope
