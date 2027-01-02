// Supplemental Linux x86-64 and AArch64 restrictions for installed zygotes.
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

namespace tao_browser::linux_host::zygote {

// Both filters read the low word of 64-bit seccomp arguments first.
// Reject other ABIs, including x32, compat and big-endian ARM.
#if defined(__ILP32__) || __BYTE_ORDER__ != __ORDER_LITTLE_ENDIAN__
#error "The installed zygote policy requires little-endian LP64"
#elif defined(__x86_64__)
constexpr std::uint32_t kAuditArch = AUDIT_ARCH_X86_64;
#elif defined(__aarch64__)
constexpr std::uint32_t kAuditArch = AUDIT_ARCH_AARCH64;
#else
#error "Unsupported zygote architecture"
#endif
static_assert(sizeof(void*) == 8 && sizeof(long) == 8);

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
#if defined(__x86_64__)
    SYS_iopl, SYS_ioperm,  // x86 I/O port access. No corresponding ARM system calls.
#endif
    SYS_ptrace, SYS_process_vm_readv,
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
  program[at++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, kAuditArch, 1, 0);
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
  if (at != program.size()) __builtin_trap();
  return program;
}

}  // namespace tao_browser::linux_host::zygote
