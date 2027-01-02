// Linux x86-64 namespace service launcher. A pre-CEF parent keeps one pidfd and can wait
// only for its own new PID namespace's init. No general launch interface.
#pragma once

#include <cstddef>
#include <cstdint>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#if !defined(__x86_64__) || defined(__ILP32__)
#error "The service guard requires the Linux x86-64 ABI"
#endif

namespace tao_browser::linux_host::service {
constexpr int kProcess = 3;
constexpr int kStart = 4;

// Acknowledge a single byte on an anonymous pipe after the filter is
// installed. close(4) makes this permission permanently unusable. No
// syscall in this list can subsequently create or obtain a descriptor.
inline bool filter(pid_t child, bool gpu) {
  if (child <= 1 || prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1) return false;
  constexpr auto kill = SECCOMP_RET_KILL_PROCESS;
  constexpr auto allow = SECCOMP_RET_ALLOW;
  // For the GPU, wait only for the pidfd retained in slot 3. Never
  // consume its exit status here. The namespace init must reap it.
  const auto operation = static_cast<std::uint32_t>(gpu ? SYS_waitid : SYS_wait4);
  const auto target = static_cast<std::uint32_t>(gpu ? static_cast<int>(P_PIDFD) : child);
  sock_filter rules[] = {
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, arch)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, kill),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_exit_group, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, allow),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, operation, 0, 8),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[0])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, target, static_cast<std::uint8_t>(gpu ? 0 : 4), 5),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[1])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, kProcess, 0, 3),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[3])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, WEXITED | WNOWAIT, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, allow),
      BPF_STMT(BPF_RET | BPF_K, kill),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_close, 5, 0),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_write, 0, 7),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[2]) + 4),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 0, 0, 5),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[2])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 1, 0, 3),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[0])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, kStart, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, allow),
      BPF_STMT(BPF_RET | BPF_K, kill),
  };
  sock_fprog program{static_cast<unsigned short>(sizeof(rules) / sizeof(*rules)), rules};
  return syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &program) == 0;
}
}  // namespace tao_browser::linux_host::service
