// No CEF, URL, external command or user-supplied arguments. This inert
// executable is mounted at the signed client's path in a throwaway box.
#include "service_guard.h"
#ifdef TAO_LINUX_IRIS
#include <thread>
#endif

namespace {
void insist(bool ok) {
  if (!ok) _exit(123);
}

void policy() {
  // Verify default-deny on unrelated benign calls, including a wrong
  // wait target or attempting to write to a different descriptor.
  for (int check = 0; check < 4; ++check) {
    auto child = fork();
    insist(child >= 0);
    if (!child) {
      const auto pid = getpid();
      insist(qa::scope::filter(pid));
      if (check == 0) syscall(SYS_getpid);
      if (check == 1) syscall(SYS_wait4, 0, nullptr, 0, nullptr);
      if (check == 2) syscall(SYS_write, 1, "x", 1);
      if (check == 3) syscall(SYS_write, qa::scope::kStart, "xx", 2);
      _exit(123);
    }
    int status = 0;
    insist(waitpid(child, &status, 0) == child && WIFSIGNALED(status) && WTERMSIG(status) == SIGSYS);
  }
}

[[noreturn]] void service() {
  insist(qa::scope::service());
  int sig = 0;
  insist(getpid() == 1 && getppid() == 0 &&
         prctl(PR_GET_PDEATHSIG, &sig, 0, 0, 0) == 0 && sig == SIGKILL &&
         qa::roles::unprivileged() && qa::roles::single_thread());
#ifdef TAO_LINUX_IRIS
  // A joined thread is not proof its local /proc entry has disappeared.
  // First prove the entry was addressable using the thread's own TID.
  std::string task;
  std::thread transient([&] {
    task = "/proc/self/task/" + std::to_string(syscall(SYS_gettid));
    struct stat self{}, local{};
    insist(stat("/proc/thread-self", &self) == 0 && stat(task.c_str(), &local) == 0 &&
           self.st_dev == local.st_dev && self.st_ino == local.st_ino);
  });
  transient.join();
  for (int i = 0; i < 100 && access(task.c_str(), F_OK) == 0; ++i) usleep(1000);
  insist(access(task.c_str(), F_OK) == -1 && errno == ENOENT && qa::roles::single_thread());
#endif
  insist(send(0, "I", 1, MSG_NOSIGNAL) == 1);
  char reply[2]{};
  insist(recv(0, reply, sizeof(reply), 0) == 1 && reply[0] == 'Q');
  _exit(61);
}
}  // namespace

int main(int argc, char**) {
  insist(argc == 1 && qa::roles::unprivileged() && qa::roles::single_thread());
  policy();
  const auto pid = fork();
  insist(pid >= 0);
  if (!pid) service();
  insist(close(0) == 0);
  int status = 0;
  insist(waitpid(pid, &status, 0) == pid);
  if (WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL) _exit(99);
  insist(WIFEXITED(status));
  _exit(WEXITSTATUS(status));
}
