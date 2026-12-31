// The host owns and reaps exactly the process it spawned.
#pragma once

#include "channel.h"

#include <sys/wait.h>

#include <chrono>

namespace qa {
class Child {
 public:
  Child() {
    int pair[2];
    qa::check(socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, pair) == 0);
    qa::arm(pair[0]);
    qa::arm(pair[1]);
    auto parent = getpid();
    pid_ = fork();
    qa::check(pid_ >= 0);
    if (pid_ == 0) {
      close(pair[0]);
      // The first control socket is CLOEXEC. The client receives its own endpoint only.
      if (parent != getppid() || prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) < 0 ||
          parent != getppid() ||
          fcntl(pair[1], F_SETFD, 0) < 0 ||
          setenv(qa::kControl, std::to_string(pair[1]).c_str(), 1) < 0) {
        _exit(121);
      }
      execl(qa::kClient, qa::kClient, nullptr);
      _exit(122);
    }
    close(pair[1]);
    fd_ = pair[0];
  }

  Child(const Child&) = delete;
  Child& operator=(const Child&) = delete;

  ~Child() {
    if (pid_ > 0) {
      kill(pid_, SIGKILL);
      int status;
      while (waitpid(pid_, &status, 0) < 0 && errno == EINTR) {}
    }
  }

  qa::Channel connect() const { return qa::Channel(fd_, pid_); }

  int wait_exit() {
    if (pid_ <= 0) return -1;
    auto limit = std::chrono::steady_clock::now() + std::chrono::seconds(10);
    while (std::chrono::steady_clock::now() < limit) {
      int status = 0;
      auto result = waitpid(pid_, &status, WNOHANG);
      if (result == pid_) {
        pid_ = -1;
        return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
      }
      qa::check(result == 0 || errno == EINTR);
      usleep(10000);
    }
    return -1;
  }

 private:
  int fd_ = -1;
  pid_t pid_ = -1;
};
}  // namespace qa
