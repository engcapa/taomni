// First Linux layout: the authenticated small host has no dependency on CEF.
#include "channel.h"
#include "control_order.h"
#include "role_policy.h"

#include <sys/wait.h>

#include <chrono>
#include <cstdio>

namespace {
using Clock = std::chrono::steady_clock;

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

  void wait_clean() {
    auto limit = Clock::now() + std::chrono::seconds(10);
    while (Clock::now() < limit) {
      int status = 0;
      auto result = waitpid(pid_, &status, WNOHANG);
      if (result == pid_) {
        pid_ = -1;
        qa::check(WIFEXITED(status) && WEXITSTATUS(status) == 0);
        return;
      }
      qa::check(result == 0 || errno == EINTR);
      usleep(10000);
    }
    qa::check(false);
  }

 private:
  int fd_ = -1;
  pid_t pid_ = -1;
};

void run() {
  int control = qa::inherited_socket(qa::kHost);
  qa::Channel owner(control, getppid());
  qa::check(!owner.connect_to_owner("host"));
  qa::check(qa::roles::installed_images(qa::kHost) && !qa::roles::display_probe_mount());
  Child child;
  auto client = child.connect();
  client.accept_client();
  owner.send("engine");
  auto until = Clock::now() + std::chrono::milliseconds(qa::kIdleMs);
  qa::ControlOrder order;
  while (Clock::now() < until) {
    if (!order.closing() && owner.readable(10)) {
      auto command = owner.receive(0);
      qa::check(order.command(command));
      until = Clock::now() + std::chrono::milliseconds(qa::kIdleMs);
      client.send(command);
    }
    if (!client.readable(10)) continue;
    auto event = client.receive(0);
    qa::check(order.event(event));
    if (order.stopped()) {
      child.wait_clean();
      owner.send(event);
      return;
    }
    owner.send(event);
  }
  qa::check(false);
}
}  // namespace

int main(int argc, char**) {
  try {
    qa::check(argc == 1 && qa::roles::installed_images(qa::kHost) && !qa::roles::display_probe_mount());
    run();
    return 0;
  } catch (...) {
    std::fputs("CEF QA supervisor refused the session\n", stderr);
    return 120;
  }
}
