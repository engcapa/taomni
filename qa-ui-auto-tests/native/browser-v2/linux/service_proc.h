// Only for the signed Linux fixed blank QA client. A normal fork into a
// reserved PID namespace retains the parent's procfs PID numbering. Chromium
// verifies /proc/self/task/<tid> during GPU startup using its local TIDs.
// Create all four service namespaces together, leaving the wait-only guard
// unprivileged. The inner task can mount only during its pre-CEF setup.
#pragma once

#include "direct_service.h"

#include <csignal>
#include <sys/mount.h>
#include <sys/statvfs.h>

namespace qa::scope {
inline pid_t clone_service() {
  // Single-threaded, fork semantics, separate address space and file table.
  constexpr int flags = CLONE_NEWUSER | CLONE_NEWNET | CLONE_NEWPID | CLONE_NEWNS | SIGCHLD;
  return static_cast<pid_t>(syscall(SYS_clone, flags, nullptr, nullptr, nullptr, 0));
}

inline bool local_proc(uid_t uid, gid_t gid) {
  if (!uid || !gid || getpid() != 1 || getppid() != 0 ||
      !roles::map_file("/proc/self/setgroups", "deny\n") ||
      !roles::map_file("/proc/self/uid_map", roles::identity_mapping(uid)) ||
      !roles::map_file("/proc/self/gid_map", roles::identity_mapping(gid))) return false;
  constexpr unsigned long flags = MS_RDONLY | MS_NOSUID | MS_NOEXEC | MS_NODEV;
  const bool installed = mount(nullptr, "/", nullptr, MS_REC | MS_PRIVATE, nullptr) == 0 &&
                         mount("proc", "/proc", "proc", flags, nullptr) == 0;
  __user_cap_header_struct version{_LINUX_CAPABILITY_VERSION_3, 0};
  __user_cap_data_struct empty[_LINUX_CAPABILITY_U32S_3]{};
  if (syscall(SYS_capset, &version, empty) != 0 || !installed || !roles::unprivileged()) return false;
  char self[8]{};
  struct statvfs info{};
  return getuid() == uid && geteuid() == uid && getgid() == gid && getegid() == gid &&
         readlink("/proc/self", self, sizeof(self)) == 1 && self[0] == '1' &&
         statvfs("/proc", &info) == 0 && (info.f_flag & flags) == flags && roles::single_thread();
}
}  // namespace qa::scope
