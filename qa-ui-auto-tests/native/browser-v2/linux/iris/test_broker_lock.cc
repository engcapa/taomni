// No CEF or display. Use bwrap with --unshare-all --as-pid-1 and the QA render node.
#include "broker_lock.h"
#include "../../windowless/fork_policy.h"

#include <sys/wait.h>

static void require(bool condition, int reason) {
  if (!condition) _exit(reason);
}

int main(int argc, char**) {
  const bool network = argc == 2;
  require(getuid() && getgid() && getpid() == 1 && getppid() == 0, 10);
  const char* node = "/dev/dri/renderD128";
  const int device = open(node, O_RDWR | O_CLOEXEC | O_NOFOLLOW);
  struct stat info{};
  require(device >= 0 && !fstat(device, &info) && S_ISCHR(info.st_mode) &&
          major(info.st_rdev) == 226 && minor(info.st_rdev) == 128, 11);
  const int high = fcntl(device, F_DUPFD_CLOEXEC, 4096);
  require(high >= 4096, 34);
  const int profile = open("/tmp/private", O_CREAT | O_EXCL | O_WRONLY, 0600);
  require(profile >= 0 && !close(profile), 12);
  int pipe[2]{};
  require(!socketpair(AF_UNIX, SOCK_SEQPACKET, 0, pipe), 13);
  using namespace qa::windowless::fork_policy;
  require(install<Scope::Service>() && qa::iris::broker::arm(network), 14);
  const auto pid = fork();
  require(pid >= 0, 15);
  if (!pid) {
    require(fcntl(device, F_GETFD) == -1 && errno == EBADF, 20);
    require(fcntl(high, F_GETFD) == -1 && errno == EBADF, 35);
    require(open(node, O_RDWR) == -1 && errno == EACCES, 21);
    require(open("/tmp/private", O_RDONLY) == -1 && errno == EACCES, 22);
    require(open("/tmp/write", O_CREAT | O_WRONLY, 0600) == -1 && errno == EACCES, 23);
    require(open("/work/profile/Default/Cookies", O_RDONLY) == -1 && errno == EACCES, 31);
    for (const char* path : {"/work/profile/Default/Cache/Cache_Data/check",
                             "/work/profile/Default/Shared Dictionary/cache/check"}) {
      const int cache = open(path, O_CREAT | O_EXCL | O_WRONLY, 0600);
      if (network) require(cache >= 0 && !close(cache) && !unlink(path), 32);
      else require(cache == -1 && errno == EACCES, 33);
    }
    require(syscall(SYS_fork) == -1 && errno == EPERM, 24);
    require(syscall(SYS_clone, SIGCHLD, nullptr, nullptr, nullptr, 0) == -1 && errno == EPERM, 25);
    require(syscall(SYS_kill, 1, 0) == -1 && errno == EPERM, 26);
    require(syscall(SYS_unshare, CLONE_NEWUSER) == -1 && errno == EPERM, 27);
    require(socket(AF_INET, SOCK_STREAM, 0) == -1 && errno == EPERM, 28);
    const int shared = open("/dev/shm/qa", O_CREAT | O_RDWR | O_EXCL, 0600);
    require(shared >= 0 && !unlink("/dev/shm/qa") && !close(shared), 29);
    require(write(pipe[1], "Y", 1) == 1, 30);
    _exit(0);
  }
  int status = 0;
  require(waitpid(pid, &status, 0) == pid && WIFEXITED(status), 40);
  if (WEXITSTATUS(status)) return WEXITSTATUS(status);
  char reply = 0;
  require(read(pipe[0], &reply, 1) == 1 && reply == 'Y', 41);
  require(!fstat(device, &info) && !fstat(high, &info) && open("/tmp/private", O_RDONLY) >= 0, 42);
  require(syscall(SYS_unshare, CLONE_NEWUSER) == -1 && errno == EPERM, 43);
}
