// Additional Linux x86-64 and AArch64 restrictions on the already-executing OSR
// zygote. They do not replace any Chromium setup or retire a capability.
#pragma once

#include "zygote_guard.h"

#include <algorithm>
#include <csignal>
#include <linux/sched.h>

namespace tao_browser::linux_host::fork_policy {
// Chromium 5ff9b21a enters a nested user namespace with unshare(NEWUSER)
// and forks each renderer with clone(NEWPID | SIGCHLD). Its existing
// outer user/network/PID namespaces predate the zygote entry point.
// Do not grant a general right to create or join other namespace types.
constexpr uint32_t kNamespaces = CLONE_NEWNS | CLONE_NEWCGROUP | CLONE_NEWUTS |
                                 CLONE_NEWIPC | CLONE_NEWUSER | CLONE_NEWPID |
                                 CLONE_NEWNET | CLONE_NEWTIME;

// Inner GPU/Network services have already received their private namespaces.
// Unlike the zygote, neither they nor their brokers may create more.
enum class Scope { Zygote, Service };

template <Scope scope = Scope::Zygote>
constexpr auto rules() {
  constexpr auto inherited = zygote::rules();
  static_assert(inherited.back().code == (BPF_RET | BPF_K) &&
                inherited.back().k == SECCOMP_RET_ALLOW);
  constexpr uint32_t deny = SECCOMP_RET_ERRNO | EPERM;
  constexpr uint32_t allow = SECCOMP_RET_ALLOW;
  // Classic BPF cannot inspect a clone_args pointer. Decline that ABI
  // as unavailable so libc can use the filtered clone ABI for threads.
#ifdef TAO_LINUX_NAMESPACE_SDK
  // The signed protected variant creates each zygote child in a new
  // network, user and PID namespace with one exact fork. It never uses
  // a separate unshare() or an already privileged zygote.
  constexpr auto clone_child = CLONE_NEWPID | CLONE_NEWUSER | CLONE_NEWNET | SIGCHLD;
  constexpr bool split = false;
#else
  constexpr auto clone_child = CLONE_NEWPID | SIGCHLD;
  constexpr bool split = true;
#endif
  constexpr sock_filter tail[] = {
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_execve, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_execveat, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_clone3, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | ENOSYS),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_unshare, 0, 6),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args) + 4),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 0, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, CLONE_NEWUSER, split && scope == Scope::Zygote ? 8 : 0, 0),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_clone, 0, 6),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args) + 4),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, 0, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, clone_child, scope == Scope::Zygote ? 1 : 2, 0),
      BPF_JUMP(BPF_JMP | BPF_JSET | BPF_K, kNamespaces, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, allow),
      BPF_STMT(BPF_RET | BPF_K, deny),
  };
  // Preserve the entire existing policy, including its architecture
  // checks and errno decisions. Only replace the last ALLOW with the
  // tighter decision tree. Keep one supplemental filter in the ledger.
  std::array<sock_filter, inherited.size() - 1 + std::size(tail)> result{};
  auto next = std::copy(inherited.begin(), inherited.end() - 1, result.begin());
  std::copy(std::begin(tail), std::end(tail), next);
  return result;
}

template <Scope scope = Scope::Zygote>
inline bool install() {
  if (getuid() == 0 || getgid() == 0 || prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1) return false;
  constexpr auto filter = rules<scope>();
  auto instructions = filter;
  sock_fprog program{static_cast<unsigned short>(instructions.size()), instructions.data()};
  return syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &program) == 0 &&
         prctl(PR_GET_SECCOMP, 0, 0, 0, 0) == SECCOMP_MODE_FILTER;
}
}  // namespace tao_browser::linux_host::fork_policy
