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
  // covered by that ABI, except temporary shared memory and directory
  // enumeration of this service's read-only procfs for sandbox startup.
  // Only the network broker gets two disposable HTTP cache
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
                  allow_beneath(rules, "/proc", LANDLOCK_ACCESS_FS_READ_DIR) &&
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
      SYS_socket, SYS_socketpair, SYS_connect, SYS_bind, SYS_listen, SYS_accept, SYS_accept4,
      SYS_inotify_init, SYS_inotify_init1, SYS_inotify_add_watch, SYS_fanotify_init,
      // Landlock ABI 3 does not mediate metadata changes.
      SYS_chmod, SYS_fchmod, SYS_fchmodat, SYS_fchmodat2, SYS_chown, SYS_lchown, SYS_fchown,
      SYS_fchownat, SYS_utime, SYS_utimes, SYS_futimesat, SYS_utimensat, SYS_setxattr,
      SYS_lsetxattr, SYS_fsetxattr, SYS_removexattr, SYS_lremovexattr, SYS_fremovexattr,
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

// Chromium creates an unnamed SOCK_SEQPACKET pair immediately before
// fork. Both ends must survive until Chromium closes its own writer.
// Do not leave a writable log, procfs handle or a second IPC channel.
inline bool broker_end(int fd) {
  int type = 0;
  socklen_t size = sizeof(type);
  if (getsockopt(fd, SOL_SOCKET, SO_TYPE, &type, &size) || size != sizeof(type) ||
      type != SOCK_SEQPACKET) return false;
  sockaddr_storage address{};
  size = sizeof(address);
  if (getsockname(fd, reinterpret_cast<sockaddr*>(&address), &size) ||
      size != sizeof(sa_family_t) || address.ss_family != AF_UNIX) return false;
  size = sizeof(address);
  if (getpeername(fd, reinterpret_cast<sockaddr*>(&address), &size) ||
      size != sizeof(sa_family_t) || address.ss_family != AF_UNIX) return false;
  ucred peer{};
  size = sizeof(peer);
  return !getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &size) && size == sizeof(peer) &&
         peer.pid == 1 && peer.uid == getuid() && peer.gid == getgid();
}

inline bool limit_descriptors() {
  constexpr int limit = 4096;
  if (syscall(SYS_close_range, limit, ~0U, 0U)) return false;
  // Keep stdio slots occupied to prevent reuse by a brokered file.
  const int sink = open("/dev/null", O_RDWR | O_NOFOLLOW | O_CLOEXEC);
  struct stat info{};
  if (sink < 3 || fstat(sink, &info) || !S_ISCHR(info.st_mode) || info.st_rdev != makedev(1, 3))
    return false;
  for (int fd = 0; fd < 3; ++fd) {
    if (dup3(sink, fd, O_CLOEXEC) != fd) return false;
  }
  // Chromium tracks its ScopedFD numbers across fork. Reusing one for a
  // broker request aborts the process. Revoke the underlying object while
  // reserving its slot with a harmless descriptor until Chromium closes it.
  int ends = 0;
  for (int fd = 3; fd < limit; ++fd) {
    if (fstat(fd, &info)) {
      if (errno != EBADF) return false;
    } else if (S_ISCHR(info.st_mode) && major(info.st_rdev) == 226) {
      if (close(fd)) return false;
    } else if (S_ISSOCK(info.st_mode) && broker_end(fd)) {
      ++ends;
    } else if (fd != sink && dup3(sink, fd, O_CLOEXEC) != fd) {
      return false;
    }
  }
  return !close(sink) && ends == 2;
}

template <bool network>
inline void confine() {
  const int saved = errno;
  if (getpid() <= 1 || getppid() != 1 || prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1 ||
      prctl(PR_GET_SECCOMP, 0, 0, 0, 0) != SECCOMP_MODE_FILTER) _exit(134);
  if (!limit_descriptors()) _exit(135);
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
