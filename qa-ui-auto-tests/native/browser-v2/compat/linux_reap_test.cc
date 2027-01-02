// Exercise the stock reaper without a page or any network access. An
// unregistered status-one child can never supply a broker retirement.
#include "linux/isolation.cc"

// Feed the real SCM_RIGHTS protocol with a pair of owned process handles.
// Status one is special only for these exact children. No browser or IPC
// client is used to supply the handles in the application.
int Brokers(std::string_view trial, int channel[2]) {
  int gate[2];
  if (pipe2(gate, O_CLOEXEC)) return 90;
  const pid_t browser = fork();
  if (browser < 0) return 91;
  if (!browser) {
    close(gate[1]);
    char token = 0;
    _exit(read(gate[0], &token, 1) == 1 && token == 'B' ? 0 : 91);
  }
  const int original = static_cast<int>(syscall(SYS_pidfd_open, browser, 0));
  if (original < 0) return 92;
  int fds[2]{};
  const bool outsider = trial == "broker-extra";
  for (int i = 0; i < (outsider ? 3 : 2); ++i) {
    const pid_t broker = fork();
    if (broker < 0) return 93;
    if (!broker) {
      close(gate[1]);
      pollfd done{original, POLLIN, 0};
      if (poll(&done, 1, 2000) != 1 || !(done.revents & POLLIN)) _exit(94);
      usleep(15000 * (i + 1));
      if (i == 1 && trial == "broker-sigterm") {
        signal(SIGTERM, SIG_DFL);
        raise(SIGTERM);
        _exit(95);
      }
      _exit(i == 1 && trial == "broker-nonzero" ? 43 : 1);
    }
    if (i < 2) {
      fds[i] = static_cast<int>(syscall(SYS_pidfd_open, broker, 0));
      if (fds[i] < 0) return 96;
    }
  }
  char tag = 'F';
  iovec vec{&tag, 1};
  alignas(cmsghdr) unsigned char bytes[CMSG_SPACE(sizeof(fds))]{};
  msghdr msg{};
  msg.msg_iov = &vec;
  msg.msg_iovlen = 1;
  msg.msg_control = bytes;
  msg.msg_controllen = sizeof(bytes);
  auto* hdr = CMSG_FIRSTHDR(&msg);
  if (!hdr) return 97;
  hdr->cmsg_level = SOL_SOCKET;
  hdr->cmsg_type = SCM_RIGHTS;
  hdr->cmsg_len = CMSG_LEN(sizeof(fds));
  std::memcpy(CMSG_DATA(hdr), fds, sizeof(fds));
  if (sendmsg(channel[1], &msg, 0) != 1 || write(gate[1], "B", 1) != 1) return 98;
  close(channel[1]);
  close(fds[0]);
  close(fds[1]);
  close(original);
  close(gate[0]);
  close(gate[1]);
  tao_browser::linux_host::Wait(-1, browser, true, channel[0]);
}

int main(int argc, char** argv) {
  int channel[2];
  if (argc != 2 || getuid() == 0 || prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) ||
      socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, channel)) return 80;
  const std::string_view trial(argv[1]);
  if (trial.starts_with("broker-")) return Brokers(trial, channel);
  const bool late = trial.starts_with("late-");
  if (late && prctl(PR_SET_CHILD_SUBREAPER, 1)) return 84;
  const pid_t browser = fork();
  if (browser < 0) return 81;
  if (!browser) {
    if (late) {
      // The adopted grandchild can only finish after the clean browser
      // exit. A guard returning on the first zero would lose its status.
      const int original = static_cast<int>(syscall(SYS_pidfd_open, getpid(), 0));
      if (original < 0) return 85;
      const pid_t worker = fork();
      if (worker < 0) return 86;
      if (worker) _exit(0);
      pollfd done{original, POLLIN, 0};
      if (poll(&done, 1, 2000) != 1 || !(done.revents & POLLIN)) _exit(87);
      usleep(15000);
      if (trial == "late-zero") _exit(0);
      if (trial == "late-one") _exit(1);
      if (trial == "late-nonzero") _exit(43);
      const int sig = trial == "late-sigterm" ? SIGTERM : trial == "late-sigpipe" ? SIGPIPE :
                      trial == "late-sigkill" ? SIGKILL : SIGUSR1;
      if (sig != SIGKILL && signal(sig, SIG_DFL) == SIG_ERR) _exit(88);
      raise(sig);
      _exit(89);
    }
    const pid_t parent = getppid();
    if (parent == 1 || prctl(PR_SET_PDEATHSIG, SIGKILL) || getppid() != parent) return 82;
    alarm(4);
    for (;;) pause();
  }
  if (late) tao_browser::linux_host::Wait(-1, browser, true, channel[0]);
  const pid_t unknown = fork();
  if (unknown < 0) return 83;
  if (!unknown) _exit(std::string_view(argv[1]) == "one" ? 1 : 43);
  tao_browser::linux_host::Wait(-1, browser, true, channel[0]);
}
