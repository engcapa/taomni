// Inert process. Exercise only private Unix descriptors and the creation
// (never binding or connecting) of an IPv4 socket. No CEF images loaded.
#include "zygote_guard.h"

#include <cassert>
#include <cstdio>
#include <fstream>
#include <string>
#include <sys/wait.h>

int count_filters() {
  std::ifstream input("/proc/self/status");
  std::string line;
  while (std::getline(input, line)) {
    if (line.starts_with("Seccomp_filters:")) return std::stoi(line.substr(16));
  }
  return -1;
}

void verify(int expected) {
  assert(count_filters() == expected);
  int channel[2];
  assert(socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, channel) == 0);
  assert(close(channel[0]) == 0 && close(channel[1]) == 0);
  assert(socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0) == -1 && errno == EPERM);
}

int main() {
  assert(getuid() != 0 && getgid() != 0);
  int before = count_filters();
  assert(before >= 0);
  const int probe = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
  assert(probe >= 0 && close(probe) == 0);
  assert(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0);
  assert(qa::zygote::install());
  verify(before + 1);
  const auto pid = fork();
  assert(pid >= 0);
  if (!pid) {
    verify(before + 1);
    _exit(0);
  }
  int status = -1;
  assert(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
  std::puts("separate filter inherited");
}
