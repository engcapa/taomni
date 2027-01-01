// Inert test. Only run inside the private, non-root Linux QA namespace.
// No CEF, desktop, network peers, external commands or filesystem writes.
#include "fork_policy.h"

#include <cassert>
#include <cerrno>
#include <cstdlib>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <fstream>
#include <string>
#include <thread>
#include <sys/wait.h>

namespace {
int filters() {
  std::ifstream input("/proc/self/status");
  std::string line;
  while (std::getline(input, line)) {
    if (line.starts_with("Seccomp_filters:")) return std::stoi(line.substr(16));
  }
  return -1;
}

void check(int expected) {
  assert(filters() == expected);
  int sockets[2];
  assert(socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, sockets) == 0);
  assert(close(sockets[0]) == 0 && close(sockets[1]) == 0);
  assert(socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0) == -1 && errno == EPERM);
  // Even a nonexistent image must be refused before resolving the path.
  assert(syscall(SYS_execve, "/absent", nullptr, nullptr) == -1 && errno == EPERM);
  assert(syscall(SYS_execveat, AT_FDCWD, "/absent", nullptr, nullptr, 0) == -1 && errno == EPERM);
  assert(syscall(SYS_clone3, nullptr, 0) == -1 && errno == ENOSYS);
  // Plain unshare(0) is usually a no-op. The policy must refuse even
  // this, as well as combinations the zygote never needs.
  for (unsigned long flags : {0UL, 1UL << 32, 1UL * CLONE_NEWPID,
                              1UL * (CLONE_NEWUSER | CLONE_NEWNET)}) {
    assert(syscall(SYS_unshare, flags) == -1 && errno == EPERM);
  }
}

void finish(pid_t child) {
  int status = 0;
  assert(child > 0 && waitpid(child, &status, 0) == child);
  assert(WIFEXITED(status) && WEXITSTATUS(status) == 0);
}
}  // namespace

int main() {
  using namespace qa::windowless::fork_policy;
  char path[1024] = {};
  const auto size = readlink("/proc/1/exe", path, sizeof(path));
  assert(size > 0 && size < static_cast<ssize_t>(sizeof(path)));
  assert(std::string(path).ends_with("/bwrap") && getppid() == 1);
  assert(getuid() != 0 && getgid() != 0 && prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) == 1);
  const int before = filters();
  assert(before >= 0 && syscall(SYS_unshare, 0) == 0);
  auto service = fork();
  if (service == 0) {
    assert(install<Scope::Service>());
    check(before + 1);
    std::thread(check, before + 1).join();
    assert(syscall(SYS_unshare, CLONE_NEWUSER) == -1 && errno == EPERM);
    auto inner = syscall(SYS_clone, CLONE_NEWPID | SIGCHLD, nullptr, nullptr, nullptr, 0);
    if (inner == 0) _exit(1);
    assert(inner == -1 && errno == EPERM);
    auto broker = fork();
    if (broker == 0) {
      check(before + 1);
      assert(syscall(SYS_unshare, CLONE_NEWUSER) == -1 && errno == EPERM);
      _exit(0);
    }
    finish(broker);
    _exit(0);
  }
  finish(service);
  assert(install());
  check(before + 1);
  std::thread(check, before + 1).join();
  const auto pid = fork();
  assert(pid >= 0);
  if (!pid) {
    check(before + 1);
    // No mapping, data, filesystem or other processes enter this
    // disposable namespace. Match the upstream two syscall shapes.
    assert(syscall(SYS_unshare, CLONE_NEWUSER) == 0);
    for (int extra : {CLONE_NEWNET, CLONE_NEWUSER, CLONE_NEWNS, CLONE_NEWIPC, CLONE_NEWUTS,
                      CLONE_NEWCGROUP, CLONE_NEWPID | CLONE_NEWNET}) {
      auto result = syscall(SYS_clone, extra | SIGCHLD, nullptr, nullptr, nullptr, 0);
      if (result == 0) _exit(1);
      assert(result == -1 && errno == EPERM);
    }
    auto inner = syscall(SYS_clone, CLONE_NEWPID | SIGCHLD, nullptr, nullptr, nullptr, 0);
    if (inner == 0) _exit(getpid() == 1 && getppid() == 0 ? 0 : 1);
    finish(inner);
    _exit(0);
  }
  finish(pid);
  std::puts("OSR namespace restrictions and independent PID init confirmed");
}
