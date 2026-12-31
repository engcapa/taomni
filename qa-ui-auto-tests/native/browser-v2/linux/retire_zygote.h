// Only for the signed, fixed about:blank process set. A retired zygote
// can reap its existing children, but can never launch a new renderer.
#pragma once

#include "zygote_guard.h"

#include <csignal>
#include <linux/capability.h>

namespace qa::retire {
// Linux x86-64 real-time signal. Do not replace a library's existing handler.
constexpr int kSignal = 61;

// Independent terminal policy, applied after Chromium has created the
// renderer PID namespaces. It isn't a Chromium-installed filter.
constexpr auto reaper_rules() {
  constexpr uint32_t allowed[] = {
      SYS_exit, SYS_exit_group, SYS_rt_sigreturn, SYS_rt_sigprocmask,
      SYS_waitid, SYS_wait4, SYS_poll, SYS_ppoll, SYS_restart_syscall,
      SYS_getpid, SYS_gettid, SYS_getppid, SYS_getuid, SYS_getgid,
      SYS_geteuid, SYS_getegid, SYS_clock_gettime, SYS_futex, SYS_sched_yield,
      SYS_read, SYS_write, SYS_writev, SYS_close, SYS_recvmsg, SYS_sendmsg,
      SYS_recvfrom, SYS_sendto, SYS_fcntl, SYS_kill, SYS_tgkill,
      SYS_brk, SYS_munmap, SYS_madvise, SYS_capget,
  };
  std::array<sock_filter, 5 + 2 * std::size(allowed)> rules{};
  size_t i = 0;
  rules[i++] = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, arch));
  rules[i++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 1, 0);
  rules[i++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS);
  rules[i++] = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr));
  for (const auto nr : allowed) {
    rules[i++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, nr, 0, 1);
    rules[i++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW);
  }
  rules[i++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EPERM);
  return rules;
}

// No allocation, logging, locks, command payload or descriptors. An outer
// caller can only ask us to give up rights. The observer checks both the
// kernel capability sets and the new filter on the original live tasks.
inline void seal(int number, siginfo_t* sender, void*) {
  const int saved = errno;
  if (number != kSignal || !sender || sender->si_pid != 0 || sender->si_code != SI_USER) return;
  __user_cap_header_struct version{_LINUX_CAPABILITY_VERSION_3, 0};
  __user_cap_data_struct sets[_LINUX_CAPABILITY_U32S_3]{};
  if (syscall(SYS_capset, &version, sets) != 0 ||
      syscall(SYS_capget, &version, sets) != 0) _exit(131);
  for (const auto& set : sets) {
    if (set.effective || set.permitted || set.inheritable) _exit(132);
  }
  static constinit auto code = reaper_rules();
  sock_fprog filter{static_cast<unsigned short>(code.size()), code.data()};
  if (syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &filter) != 0)
    _exit(133);
  errno = saved;
}

inline bool arm() {
  struct sigaction old{}, action{};
  action.sa_sigaction = seal;
  action.sa_flags = SA_RESTART | SA_SIGINFO | SA_RESETHAND;
  return kSignal >= SIGRTMIN && kSignal <= SIGRTMAX &&
         prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) == 1 &&
         sigaction(kSignal, nullptr, &old) == 0 && old.sa_handler == SIG_DFL &&
         sigfillset(&action.sa_mask) == 0 && sigaction(kSignal, &action, nullptr) == 0;
}
}  // namespace qa::retire
