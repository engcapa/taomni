// Extra isolation for directly exec'd children of the signed offline QA
// browser. Chromium must still establish its own per-role seccomp filter.
#pragma once

#include "role_policy.h"

#include <dirent.h>
#include <linux/capability.h>
#include <sched.h>
#include <sys/syscall.h>

namespace qa::roles {
enum class Entry { Browser, Zygote, Gpu, Network, DisplayProbe, Denied };

inline Entry entry(int argc, const char* const argv[], bool display = false) {
  if (argc == 1) return Entry::Browser;
  std::string_view type, utility, sandbox, gl, angle, fatal;
  for (int i = 1; i < argc; ++i) {
    const std::string_view arg(argv[i]);
    // Chromium also copies kUseGL onto utility command lines. Parse it
    // only under the mounted diagnostic scope and bind it to a role below.
    if (display && arg == "--use-gl=disabled") {
      if (!gl.empty()) return Entry::Denied;
      gl = "disabled";
      continue;
    }
    if (!allowed_argument(arg) || (display && (arg == "--gpu-sandbox-start-early" ||
                                               arg == "-gpu-sandbox-start-early"))) return Entry::Denied;
    const auto split = arg.find('=');
    const auto key = arg.substr(0, split);
    std::string_view* field = nullptr;
    if (key == "--type") field = &type;
    else if (key == "--utility-sub-type") field = &utility;
    else if (key == "--service-sandbox-type") field = &sandbox;
    else if (key == "--use-gl") field = &gl;
    else if (key == "--use-angle") field = &angle;
    else if (key == "--gpu-sandbox-failures-fatal") field = &fatal;
    else if (key == "-gpu-sandbox-failures-fatal" || key == "-type" || key == "-utility-sub-type" || key == "-use-gl" ||
             key == "-service-sandbox-type" || key == "-use-angle") return Entry::Denied;
    if (!field) continue;
    if (!field->empty() || split == arg.npos || split + 1 == arg.size()) return Entry::Denied;
    *field = arg.substr(split + 1);
  }
  const bool network = type == "utility" && utility == "network.mojom.NetworkService" &&
                       sandbox == "network";
  if (display && (network || type == "gpu-process" || !gl.empty() || !angle.empty())) {
    if (gl != "disabled" || !angle.empty()) return Entry::Denied;
    // Chromium 5ff9b21a, UtilityProcessHost copies kUseGL. Only the exact
    // NetworkService with its network sandbox may inherit the display
    // comparison. It must not inherit a GPU sandbox switch. It still enters
    // isolate_service() and the normal Chromium network service sandbox.
    if (network && fatal.empty()) return Entry::Network;
    if (type == "gpu-process" && fatal == "yes" && utility.empty() && sandbox.empty())
      return Entry::DisplayProbe;
    return Entry::Denied;
  }
  if (network) return Entry::Network;
  if (!utility.empty() || !sandbox.empty()) return Entry::Denied;
  if (type == "zygote") return Entry::Zygote;
  if (type == "gpu-process" && gl == "angle" && angle == "swiftshader" &&
      fatal == "yes") return Entry::Gpu;
  // Renderers and storage must start via the protected generic zygote.
  return Entry::Denied;
}

inline bool single_thread() {
  auto* tasks = opendir("/proc/self/task");
  if (!tasks) return false;
  unsigned count = 0;
  errno = 0;
  while (auto* task = readdir(tasks)) {
    if (task->d_name[0] != '.') ++count;
  }
  const bool ok = count == 1 && errno == 0;
  return closedir(tasks) == 0 && ok;
}

inline bool unprivileged() {
  __user_cap_header_struct version{_LINUX_CAPABILITY_VERSION_3, 0};
  __user_cap_data_struct sets[_LINUX_CAPABILITY_U32S_3]{};
  if (syscall(SYS_capget, &version, sets) != 0) return false;
  for (const auto& caps : sets) {
    if (caps.effective || caps.inheritable || caps.permitted) return false;
  }
  return prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) == 1;
}

inline bool map_file(const char* file, std::string_view value) {
  const int fd = open(file, O_WRONLY | O_CLOEXEC | O_NOFOLLOW);
  if (fd < 0) return false;
  const auto count = write(fd, value.data(), value.size());
  return close(fd) == 0 && count == ssize_t(value.size());
}

inline std::string identity_mapping(unsigned id) {
  const auto value = std::to_string(id);
  return value + " " + value + " 1\n";
}

inline bool same_parent(pid_t pid) {
  if (pid <= 1 || pid != getppid()) return false;
  const auto path = "/proc/" + std::to_string(pid) + "/exe";
  struct stat parent{}, client{};
  return stat(path.c_str(), &parent) == 0 && stat(kClient, &client) == 0 &&
         parent.st_dev == client.st_dev && parent.st_ino == client.st_ino &&
         pid == getppid();
}

// The isolated desktop comparison can reserve a new PID namespace
// for exactly one subsequent child. The current process never counts
// as a member of such a namespace.
inline bool enter_private_scope(uid_t uid, gid_t gid, bool reserve_pid) {
  if (!uid || !gid || uid != getuid() || gid != getgid() ||
      uid != geteuid() || gid != getegid() || !unprivileged() || !single_thread()) return false;
  const auto uid_map = identity_mapping(uid);
  const auto gid_map = identity_mapping(gid);

  if (unshare(CLONE_NEWUSER | CLONE_NEWNET | (reserve_pid ? CLONE_NEWPID : 0)) != 0 ||
      !map_file("/proc/self/setgroups", "deny\n") ||
      !map_file("/proc/self/uid_map", uid_map) ||
      !map_file("/proc/self/gid_map", gid_map)) return false;
  __user_cap_header_struct version{_LINUX_CAPABILITY_VERSION_3, 0};
  __user_cap_data_struct empty[_LINUX_CAPABILITY_U32S_3]{};
  if (syscall(SYS_capset, &version, empty) != 0 || !unprivileged()) return false;
  return uid == getuid() && uid == geteuid() && gid == getgid() && gid == getegid();
}

// A private user namespace holds only the caller's own non-root identity.
// Its new network namespace has no host interfaces. No mount, routes,
// device setup, re-parenting or persistent user/group changes are needed.
// All failures after unshare terminate this child before entering CEF.
inline bool isolate_service(bool reserve_pid = false) {
  const auto uid = getuid();
  const auto gid = getgid();
  const auto parent = getppid();
  int death_signal = 0;
  if (!uid || !gid || uid != geteuid() || gid != getegid() ||
      !same_parent(parent) || !single_thread() || !unprivileged() ||
      prctl(PR_GET_PDEATHSIG, &death_signal, 0, 0, 0) != 0) return false;
  if (!enter_private_scope(uid, gid, reserve_pid)) return false;
  if (death_signal && prctl(PR_SET_PDEATHSIG, death_signal, 0, 0, 0) != 0) return false;
  return uid == getuid() && uid == geteuid() && gid == getgid() && gid == getegid() &&
         parent == getppid() && single_thread();
}
}  // namespace qa::roles
