// Linux x86-64, fixed about:blank only. Once all expected children exist,
// restrict the whole browser thread group before enabling external frames.
#pragma once

#include "../../windowless/fork_policy.h"

#include <linux/netlink.h>

namespace qa::iris::browser {
constexpr auto rules() {
  constexpr auto base = zygote::rules();
  static_assert(base.back().code == (BPF_RET | BPF_K) && base.back().k == SECCOMP_RET_ALLOW);
  constexpr auto deny = SECCOMP_RET_ERRNO | EPERM;
  constexpr unsigned forbidden[] = {
      SYS_fork, SYS_vfork, SYS_unshare, SYS_execve, SYS_execveat, SYS_capset, SYS_chroot,
  };
  // This fixed glibc build creates pthreads with exactly this legacy mask.
  // clone3 uses an indirect argument, so require the inspectable libc path.
  constexpr unsigned thread = CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND |
                              CLONE_THREAD | CLONE_SYSVSEM | CLONE_SETTLS |
                              CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID;
  static_assert((thread & windowless::fork_policy::kNamespaces) == 0);
  constexpr sock_filter clone[] = {
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_clone3, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | ENOSYS),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_clone, 0, 6),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args) + 4),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 0, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, thread, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
  };
  // Only the browser initializes a deferred udev monitor. In this
  // private network namespace permit its exact socket type. All other
  // operations still go through the architecture and service checks.
  constexpr sock_filter monitor[] = {
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, arch)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 0, 9),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_socket, 0, 7),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[0])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AF_NETLINK, 0, 5),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[1])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SOCK_RAW | SOCK_NONBLOCK | SOCK_CLOEXEC, 0, 3),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[2])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, NETLINK_KOBJECT_UEVENT, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
  };
  constexpr auto length = std::size(monitor) + base.size() + 2 * std::size(forbidden) + std::size(clone);
  std::array<sock_filter, length> code{};
  auto start = std::copy(std::begin(monitor), std::end(monitor), code.begin());
  auto out = std::copy(base.begin(), base.end() - 1, start);
  *out++ = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr));
  for (const auto nr : forbidden) {
    *out++ = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, nr, 0, 1);
    *out++ = BPF_STMT(BPF_RET | BPF_K, deny);
  }
  std::copy(std::begin(clone), std::end(clone), out);
  return code;
}

inline bool lock() {
  if (!getuid() || !getgid() || prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1) return false;
  constexpr auto policy = rules();
  auto code = policy;
  sock_fprog program{static_cast<unsigned short>(code.size()), code.data()};
  return syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &program) == 0 &&
         prctl(PR_GET_SECCOMP, 0, 0, 0, 0) == SECCOMP_MODE_FILTER;
}
}  // namespace qa::iris::browser
