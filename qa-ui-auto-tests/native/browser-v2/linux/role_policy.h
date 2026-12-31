// Linux QA only. A single generation is mounted read-only for one launch.
// Do not apply this policy to a live, replaceable application installation.
#pragma once

#include "channel.h"

#include <cstdint>
#include <sys/stat.h>
#include <sys/statvfs.h>

namespace qa::roles {
constexpr char kOnlySandboxedZygote[] = "no-unsandboxed-zygote";

// Never forward an explicit sandbox exclusion to cef_execute_process.
// --no-unsandboxed-zygote only suppresses the additional unprotected
// process. --no-zygote would also remove Chromium's namespace sandbox.
constexpr std::array<std::string_view, 28> kForbidden = {
    "allow-sandbox-debugging", "gpu-sandbox-allow-sysv-shm", "disable-landlock-sandbox",
    "no-sandbox", "no-zygote", "no-zygote-sandbox", "disable-gpu-sandbox",
    "disable-namespace-sandbox", "disable-seccomp-filter-sandbox", "disable-setuid-sandbox",
    "single-process", "disable-web-security", "remote-debugging-port", "remote-debugging-pipe",
    "in-process-gpu", "disable-gpu", "gpu-launcher", "utility-cmd-prefix",
    "renderer-cmd-prefix", "zygote-cmd-prefix",
    "enable-unsafe-swiftshader", "enable-unsafe-webgpu", "enable-webgpu-developer-features",
    "ignore-gpu-blocklist", "disable-domain-blocking-for-3d-apis", "enable-webgl-draft-extensions",
    "enable-experimental-web-platform-features", "use-webgpu-adapter",
};

inline bool allowed_argument(std::string_view arg) {
  if (!arg.starts_with('-')) return true;
  arg.remove_prefix(arg.starts_with("--") ? 2 : 1);
  const auto name = arg.substr(0, arg.find('='));
  if (name.empty() || name.starts_with("remote-debugging") || name.starts_with("no-sandbox") ||
      name.starts_with("disable-seccomp-filter-sandbox") || name.starts_with("disable-gpu-sandbox") ||
      name.starts_with("single-process") ||
      std::find(kForbidden.begin(), kForbidden.end(), name) != kForbidden.end()) return false;
  if (name == kOnlySandboxedZygote) return arg == name;
  if (name == "use-gl") return arg == "use-gl=angle";
  if (name == "use-angle") return arg == "use-angle=swiftshader";
  if (name == "enable-features" && arg.find("WebGPUService") != arg.npos) return false;
  if (name == "gpu-sandbox-failures-fatal") return arg == "gpu-sandbox-failures-fatal=yes";
  if (name == "gpu-sandbox-start-early") return arg == name;
  if (name == "service-sandbox-type") {
    return arg != "service-sandbox-type=none" && arg.size() > name.size() + 1;
  }
  return true;
}

// st_dev and st_ino cannot distinguish a second bind of the same file.
// Require the kernel's mount identity, never a path inferred from mountinfo.
inline std::uint64_t mount_id(int fd) {
  struct statx info{};
  if (statx(fd, "", AT_EMPTY_PATH | AT_NO_AUTOMOUNT, STATX_MNT_ID, &info) != 0 ||
      !(info.stx_mask & STATX_MNT_ID)) return 0;
  return info.stx_mnt_id;
}

inline bool sealed_file(int fd, std::uint64_t root_mount, const struct stat& directory, mode_t mode,
                        const struct stat* current) {
  struct stat info{};
  struct statvfs mount{};
  return fstat(fd, &info) == 0 && S_ISREG(info.st_mode) && info.st_nlink == 1 &&
         info.st_uid == getuid() && info.st_dev == directory.st_dev && mount_id(fd) == root_mount &&
         (info.st_mode & 07777) == mode && fstatvfs(fd, &mount) == 0 &&
         (mount.f_flag & (ST_RDONLY | ST_NOEXEC)) == ST_RDONLY &&
         (!current || (current->st_dev == info.st_dev && current->st_ino == info.st_ino));
}

inline bool check_installation(int root, bool supervisor) {
  struct stat directory{}, current{};
  struct statvfs mount{};
  const auto root_mount = mount_id(root);
  if (!root_mount || fstat(root, &directory) || !S_ISDIR(directory.st_mode) ||
      directory.st_uid != getuid() || (directory.st_mode & 07777) != 0700 ||
      fstatvfs(root, &mount) || (mount.f_flag & (ST_RDONLY | ST_NOEXEC)) != ST_RDONLY ||
      stat("/proc/self/exe", &current) != 0) return false;

  // The controller checks the signed tree before and after the run. Open all
  // six names relative to this one directory, without following symlinks.
  // The supervisor only checks metadata. It never loads the CEF library.
  auto image = [&](const char* name, mode_t mode, bool running) {
    const int fd = openat(root, name, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return false;
    const bool ok = sealed_file(fd, root_mount, directory, mode, running ? &current : nullptr);
    return close(fd) == 0 && ok;
  };
  return image("taomni_cef_host_qa", 0500, supervisor) &&
         image("taomni_cef_qa", 0500, !supervisor) && image("libcef.so", 0400, false) &&
         image("libvulkan.so.1", 0400, false) && image("libvk_swiftshader.so", 0400, false) &&
         image("vk_swiftshader_icd.json", 0400, false);
}

inline bool installed_images(std::string_view entry = kClient) {
  if (entry != kHost && entry != kClient) return false;
  const int root = open("/opt/taomni-cef-qa", O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW);
  if (root < 0) return false;
  const bool ok = check_installation(root, entry == kHost);
  return close(root) == 0 && ok;
}
// The harness may bind the SAME signed, non-executable manifest once more,
// read-only, in the private blank-only display test. Contents are never read.
// This is only a scope restriction. A separate authenticated challenge is
// required in the browser. A normal session must never see this mount.
enum class DisplayScope { Ordinary, DirectBlank, HostedBlank };

inline bool display_marker(const char* marker) {
  constexpr char origin[] = "/opt/taomni-cef-qa/vk_swiftshader_icd.json";
  int fd = open(marker, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
  if (fd < 0) {
    check(errno == ENOENT);
    return false;
  }
  const int source = open(origin, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK);
  struct stat file{}, original{};
  struct statvfs mount{};
  const auto marker_mount = mount_id(fd);
  const auto source_mount = source >= 0 ? mount_id(source) : 0;
  const bool valid = marker_mount && source_mount && marker_mount != source_mount &&
      fstat(fd, &file) == 0 && fstat(source, &original) == 0 &&
      S_ISREG(file.st_mode) && file.st_nlink == 1 && file.st_uid == getuid() &&
      (file.st_mode & 07777) == 0400 && file.st_dev == original.st_dev &&
      file.st_ino == original.st_ino && fstatvfs(fd, &mount) == 0 &&
      (mount.f_flag & ST_RDONLY);
  const bool closed = source >= 0 && close(source) == 0;
  check(close(fd) == 0 && closed && valid);
  return true;
}

inline DisplayScope display_scope() {
  const bool direct = display_marker("/opt/taomni-display-blank");
  const bool hosted = display_marker("/opt/taomni-host-display-blank");
  check(!direct || !hosted);
  return hosted ? DisplayScope::HostedBlank :
         direct ? DisplayScope::DirectBlank : DisplayScope::Ordinary;
}

inline bool parent_is_host() {
  const auto parent = getppid();
  if (parent <= 1) return false;
  const auto entry = "/proc/" + std::to_string(parent) + "/exe";
  struct stat running{}, expected{};
  return stat(entry.c_str(), &running) == 0 && stat(kHost, &expected) == 0 &&
         running.st_dev == expected.st_dev && running.st_ino == expected.st_ino &&
         getppid() == parent;
}
}  // namespace qa::roles
