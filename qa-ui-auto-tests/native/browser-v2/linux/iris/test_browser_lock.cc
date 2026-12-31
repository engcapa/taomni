// Test TSYNC on a live thread and inheritance in a newly created thread.
#include "browser_lock.h"

#include <cassert>
#include <latch>
#include <thread>

static void restricted() {
  assert(prctl(PR_GET_SECCOMP, 0, 0, 0, 0) == SECCOMP_MODE_FILTER);
  assert(socket(AF_INET, SOCK_STREAM, 0) == -1 && errno == EPERM);
  assert(socket(AF_INET6, SOCK_DGRAM, 0) == -1 && errno == EPERM);
  constexpr int kind = SOCK_RAW | SOCK_NONBLOCK | SOCK_CLOEXEC;
  assert(socket(AF_NETLINK, kind, NETLINK_ROUTE) == -1 && errno == EPERM);
  assert(socket(AF_NETLINK, SOCK_RAW, NETLINK_KOBJECT_UEVENT) == -1 && errno == EPERM);
  const int monitor = socket(AF_NETLINK, kind, NETLINK_KOBJECT_UEVENT);
  assert(monitor >= 0 && close(monitor) == 0);
  assert(syscall(SYS_fork) == -1 && errno == EPERM);
  assert(syscall(SYS_clone, SIGCHLD, nullptr, nullptr, nullptr, 0) == -1 && errno == EPERM);
  assert(syscall(SYS_clone, CLONE_NEWPID | SIGCHLD, nullptr, nullptr, nullptr, 0) == -1 && errno == EPERM);
  assert(syscall(SYS_clone3, nullptr, 0) == -1 && errno == ENOSYS);
  assert(syscall(SYS_unshare, CLONE_NEWUSER) == -1 && errno == EPERM);
  assert(syscall(SYS_setns, -1, 0) == -1 && errno == EPERM);
  assert(syscall(SYS_execve, nullptr, nullptr, nullptr) == -1 && errno == EPERM);
  assert(syscall(SYS_execveat, -1, nullptr, nullptr, nullptr, 0) == -1 && errno == EPERM);
  assert(syscall(SYS_capset, nullptr, nullptr) == -1 && errno == EPERM);
  int pair[2]{};
  assert(!socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair));
  assert(!close(pair[0]) && !close(pair[1]));
}

int main() {
  assert(getuid() && getgid() && getppid() == 1);
  std::latch ready{1}, installed{1};
  std::thread existing([&] {
    ready.count_down();
    installed.wait();
    restricted();
  });
  ready.wait();
  assert(qa::iris::browser::lock());
  installed.count_down();
  restricted();
  std::thread created(restricted);
  created.join();
  existing.join();
}
