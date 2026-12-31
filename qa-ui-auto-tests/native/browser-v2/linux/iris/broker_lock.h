// Restrict only the broker forked by a private Iris QA service. The
// service filter and Chromium's own policy remain independently mandatory.
#pragma once

#include "../zygote_guard.h"

#include <fcntl.h>
#include <linux/landlock.h>
#include <linux/openat2.h>
#include <pthread.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>

namespace qa::iris::broker {

// No allocation, file I/O through stdio or locks in the child of fork().
inline bool allow_beneath(int rules, const char* path, __u64 access) {
  const open_how strict{O_PATH | O_DIRECTORY | O_CLOEXEC, 0, RESOLVE_NO_SYMLINKS};
  const int fd = syscall(SYS_openat2, AT_FDCWD, path, &strict, sizeof(strict));
  if (fd < 0) return false;
  const landlock_path_beneath_attr attr{access, fd};
  const auto rc = syscall(SYS_landlock_add_rule, rules, LANDLOCK_RULE_PATH_BENEATH, &attr, 0);
  return close(fd) == 0 && rc == 0;
}

template <bool network>
inline bool restrict_paths() {
  // Use the fixed ABI 3 structure prefix. Deny all filesystem operations
  // covered by that ABI, except procfs inspection and temporary shared
  // memory. Only the network broker gets two disposable HTTP cache
  // directories. No parent, cookies, database, shader or other profile files.
  constexpr __u64 read = LANDLOCK_ACCESS_FS_READ_DIR | LANDLOCK_ACCESS_FS_READ_FILE;
  constexpr __u64 shared = read | LANDLOCK_ACCESS_FS_WRITE_FILE | LANDLOCK_ACCESS_FS_MAKE_REG |
                           LANDLOCK_ACCESS_FS_REMOVE_FILE | LANDLOCK_ACCESS_FS_TRUNCATE;
  constexpr __u64 rights = (LANDLOCK_ACCESS_FS_TRUNCATE << 1) - 1;
  const int rules = syscall(SYS_landlock_create_ruleset, &rights, sizeof(rights), 0);
  if (rules < 0) return false;
  constexpr __u64 cache = shared | LANDLOCK_ACCESS_FS_MAKE_DIR | LANDLOCK_ACCESS_FS_REMOVE_DIR;
  const bool ok = (!network ||
                   (allow_beneath(rules, "/work/profile/Default/Cache/Cache_Data", cache) &&
                    allow_beneath(rules, "/work/profile/Default/Shared Dictionary/cache", cache))) &&
                  allow_beneath(rules, "/proc", read) &&
                  allow_beneath(rules, "/dev/shm", shared) &&
                  syscall(SYS_landlock_restrict_self, rules, 0) == 0;
  return close(rules) == 0 && ok;
}

constexpr auto rules() {
  constexpr unsigned forbidden[] = {
      SYS_fork, SYS_vfork, SYS_clone, SYS_clone3, SYS_unshare, SYS_setns,
      SYS_execve, SYS_execveat, SYS_ptrace, SYS_pidfd_getfd, SYS_process_vm_readv,
      SYS_process_vm_writev, SYS_kill, SYS_tkill, SYS_tgkill, SYS_pidfd_send_signal,
      SYS_rt_sigqueueinfo, SYS_rt_tgsigqueueinfo, SYS_capset, SYS_chroot,
  };
  std::array<sock_filter, 7 + 2 * std::size(forbidden)> code{};
  size_t index = 0;
  code[index++] = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, arch));
  code[index++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AUDIT_ARCH_X86_64, 1, 0);
  code[index++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS);
  code[index++] = BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr));
  code[index++] = BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, 0x40000000U, 0, 1);
  code[index++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS);
  for (auto number : forbidden) {
    code[index++] = BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, number, 0, 1);
    code[index++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EPERM);
  }
  code[index++] = BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW);
  return code;
}

template <bool network>
inline void confine() {
  const int saved = errno;
  if (getpid() <= 1 || getppid() != 1 || prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1 ||
      prctl(PR_GET_SECCOMP, 0, 0, 0, 0) != SECCOMP_MODE_FILTER) _exit(134);
  // This bounded QA service has no legitimate high-numbered broker
  // descriptors. Landlock does not revoke a previously opened device.
  constexpr unsigned limit = 4096;
  if (syscall(SYS_close_range, limit, ~0U, 0U) != 0) _exit(135);
  for (unsigned fd = 0; fd < limit; ++fd) {
    struct stat info{};
    if (fstat(fd, &info)) {
      if (errno != EBADF) _exit(134);
      continue;
    }
    if (S_ISCHR(info.st_mode) && major(info.st_rdev) == 226 && close(fd)) _exit(135);
  }
  if (!restrict_paths<network>()) _exit(136);
  static constinit auto policy = rules();
  sock_fprog program{static_cast<unsigned short>(policy.size()), policy.data()};
  if (syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &program) != 0)
    _exit(137);
  errno = saved;
}

inline bool arm(bool network) {
  return getpid() == 1 && getppid() == 0 && getuid() && getgid() &&
         syscall(SYS_landlock_create_ruleset, nullptr, 0, LANDLOCK_CREATE_RULESET_VERSION) >= 3 &&
         pthread_atfork(nullptr, nullptr, network ? confine<true> : confine<false>) == 0;
}
}  // namespace qa::iris::broker
