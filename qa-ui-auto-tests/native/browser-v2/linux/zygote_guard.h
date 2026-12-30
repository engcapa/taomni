// Supplemental Linux x86-64 restrictions for the QA generic zygote.
// This process must still establish Chromium's own namespace sandbox and
// its descendants must still enable the appropriate Chromium filters.
// Never count this extra layer as a Chromium filter or capability drop.
#pragma once

#include <array>
#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

#if !defined(__x86_64__) || defined(__ILP32__)
#error "The QA zygote policy is only reviewed for the Linux x86-64 ABI"
#endif

namespace qa::zygote {

// Chromium 5ff9b21a uses a new user namespace, a one-time chroot, and
// clone(CLONE_NEWPID) in this role. Do not replace that work or interfere
// with the kernel's ability to install more restrictive child filters.
// Restrict administration of mounts, kernel modules, host settings,
// cross-process access and creation of non-Unix sockets. This is not a
// general sandbox: new syscalls still require a policy review.
constexpr std::uint32_t kDenied[] = {
    SYS_mount, SYS_umount2, SYS_pivot_root, SYS_open_tree, SYS_move_mount,
    SYS_fsopen, SYS_fsconfig, SYS_fsmount, SYS_fspick, SYS_mount_setattr,
    SYS_setns, SYS_sethostname, SYS_setdomainname, SYS_acct, SYS_syslog,
    SYS_init_module, SYS_finit_module, SYS_delete_module, SYS_kexec_load,
    SYS_kexec_file_load, SYS_reboot, SYS_swapon, SYS_swapoff, SYS_quotactl,
    SYS_iopl, SYS_ioperm, SYS_ptrace, SYS_process_vm_readv,
    SYS_process_vm_writev, SYS_pidfd_getfd, SYS_perf_event_open, SYS_bpf,
    SYS_open_by_handle_at, SYS_io_uring_setup, SYS_io_uring_enter,
    SYS_io_uring_register, SYS_userfaultfd, SYS_add_key, SYS_request_key,
    SYS_keyctl,
};

constexpr auto rules() {
  constexpr auto deny = SECCOMP_RET_ERRNO | EPERM;
  std::array<sock_filter, 12 + 2 * std::size(kDenied)> program{};
  std::size_t at = 0;
  program[at++] = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, arch));
  program[at++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 1, 0);
  program[at++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS);
  program[at++] = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr));
  program[at++] = BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, 0x40000000U, 0, 1);
  program[at++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS);
  for (auto syscall_number : kDenied) {
    program[at++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, syscall_number, 0, 1);
    program[at++] = BPF_STMT(BPF_RET | BPF_K, deny);
  }
  program[at++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_socket, 1, 0);
  program[at++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_socketpair, 0, 3);
  program[at++] = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args));
  program[at++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AF_UNIX, 1, 0);
  program[at++] = BPF_STMT(BPF_RET | BPF_K, deny);
  program[at++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW);
  if (at != program.size()) throw "uninitialized zygote policy";
  return program;
}

inline bool install() {
  if (getuid() == 0 || getgid() == 0 || prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1) return false;
  constexpr auto policy = rules();
  auto instructions = policy;
  sock_fprog program{static_cast<unsigned short>(instructions.size()), instructions.data()};
  return syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &program) == 0 &&
         prctl(PR_GET_SECCOMP, 0, 0, 0, 0) == SECCOMP_MODE_FILTER;
}
}  // namespace qa::zygote
