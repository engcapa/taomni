// Inert fork/reap control. Run only in the non-root bwrap QA namespace.
#include "retire_zygote.h"
#include "../windowless/fork_policy.h"

#include <cassert>
#include <cstring>
#include <fcntl.h>
#include <sched.h>
#include <sys/wait.h>

int main() {
  char path[1024]{};
  assert(getuid() != 0 && getgid() != 0 && getppid() == 1);
  assert(readlink("/proc/1/exe", path, sizeof(path)) > 0 && std::strstr(path, "/bwrap"));
  assert(qa::windowless::fork_policy::install());
  assert(qa::retire::arm() && !qa::retire::arm());
  // Represent the zygote's inner worker. It must still be able to
  // create a new PID namespace before, and reap a child after, sealing.
  assert(unshare(CLONE_NEWUSER) == 0);
  pid_t child = syscall(SYS_clone, CLONE_NEWPID | SIGCHLD, nullptr, nullptr, nullptr, 0);
  if (!child) _exit(getpid() == 1 ? 0 : 1);
  assert(child > 0);
  siginfo_t outer{};
  outer.si_code = SI_USER;
  qa::retire::seal(qa::retire::kSignal, &outer, nullptr);
  __user_cap_header_struct header{_LINUX_CAPABILITY_VERSION_3, 0};
  __user_cap_data_struct caps[_LINUX_CAPABILITY_U32S_3]{};
  assert(syscall(SYS_capget, &header, caps) == 0);
  for (const auto& set : caps) assert(!set.effective && !set.permitted && !set.inheritable);
  assert(syscall(SYS_capset, &header, caps) == -1 && errno == EPERM);
  assert(syscall(SYS_unshare, CLONE_NEWUSER) == -1 && errno == EPERM);
  assert(syscall(SYS_fork) == -1 && errno == EPERM);
  assert(syscall(SYS_clone, CLONE_NEWPID | SIGCHLD, nullptr, nullptr, nullptr, 0) == -1 && errno == EPERM);
  assert(open("/dev/null", O_RDONLY) == -1 && errno == EPERM);
  assert(socket(AF_UNIX, SOCK_STREAM, 0) == -1 && errno == EPERM);
  int status = -1;
  assert(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0);
  _exit(0);
}
