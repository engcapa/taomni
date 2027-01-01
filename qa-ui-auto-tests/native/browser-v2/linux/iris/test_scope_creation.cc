// Inert kernel controls for the pinned Linux launch order. No CEF,
// production profile, render node or desktop is visible in this box.
#include "../service_proc.h"
#include "../../windowless/fork_policy.h"

#include <array>
#include <cstdio>
#include <sys/wait.h>

namespace {
void check(bool ok, int code) {
  if (!ok) _exit(code);
}

using Group = std::array<ino_t, 3>;

Group namespaces() {
  Group result{};
  size_t i = 0;
  for (auto file : {"/proc/self/ns/pid", "/proc/self/ns/user", "/proc/self/ns/net"}) {
    struct stat info{};
    check(stat(file, &info) == 0 && info.st_ino, 11);
    result[i++] = info.st_ino;
  }
  return result;
}

void reap(pid_t pid) {
  int status{};
  check(pid > 0 && waitpid(pid, &status, 0) == pid && WIFEXITED(status), 12);
  check(WEXITSTATUS(status) == 0, WEXITSTATUS(status));
}

void must_deny(pid_t pid, int code) {
  if (pid == 0) _exit(13);
  if (pid > 0) {
    int status{};
    waitpid(pid, &status, 0);
    _exit(code);
  }
  check(pid == -1 && errno == EPERM, code);
}

void pid_only(int code) {
  // The exact flags used by Chromium's ForkInNewPidNamespace.
  must_deny(syscall(SYS_clone, CLONE_NEWPID | SIGCHLD, nullptr, nullptr, nullptr, 0), code);
}

void check_service(const Group& outer, uid_t uid, gid_t gid) {
  using namespace qa::windowless::fork_policy;
  check(qa::scope::local_proc(uid, gid), 20);
  const auto inner = namespaces();
  for (size_t i = 0; i < outer.size(); ++i) check(outer[i] != inner[i], 21);
  check(install<Scope::Service>(), 22);
  must_deny(qa::scope::clone_service(), 23);
  check(unshare(CLONE_NEWUSER | CLONE_NEWNET | CLONE_NEWPID) == -1 && errno == EPERM, 24);
  const auto child = fork();
  if (!child) {
    check(getppid() == 1 && getpid() > 1 && qa::roles::unprivileged(), 25);
    check(namespaces() == inner, 26);
    _exit(0);
  }
  reap(child);
  check(namespaces() == inner && qa::roles::unprivileged(), 27);
}
}  // namespace

int main() {
  const auto uid = getuid();
  const auto gid = getgid();
  check(uid && gid && getpid() == 1 && getppid() == 0 && qa::roles::single_thread() &&
            qa::roles::unprivileged(), 10);
  const auto outer = namespaces();
  pid_only(14);
  const pid_t service = qa::scope::clone_service();
  if (!service) {
    check_service(outer, uid, gid);
    _exit(0);
  }
  reap(service);
  check(qa::windowless::fork_policy::install(), 15);
  pid_only(16);
  check(qa::roles::unprivileged() && namespaces() == outer, 17);
  puts("zygote without capabilities: CLONE_NEWPID denied EPERM before and after entry filter");
  puts("service: private PID, user and network groups at birth, no capabilities at entry");
  puts("broker fork: all three groups shared, new namespace clone and unshare both denied EPERM");
}
