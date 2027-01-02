// Exercise the stock reaper without a page or any network access. An
// unregistered status-one child can never supply a broker retirement.
#include "linux/isolation.cc"

int main(int argc, char** argv) {
  int channel[2];
  if (argc != 2 || getuid() == 0 || prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) ||
      socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, channel)) return 80;
  const pid_t browser = fork();
  if (browser < 0) return 81;
  if (!browser) {
    const pid_t parent = getppid();
    if (parent == 1 || prctl(PR_SET_PDEATHSIG, SIGKILL) || getppid() != parent) return 82;
    alarm(4);
    for (;;) pause();
  }
  const pid_t unknown = fork();
  if (unknown < 0) return 83;
  if (!unknown) _exit(std::string_view(argv[1]) == "one" ? 1 : 43);
  tao_browser::linux_host::Wait(-1, browser, true, channel[0]);
}
