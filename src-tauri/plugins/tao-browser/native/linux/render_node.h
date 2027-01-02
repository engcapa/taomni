#pragma once

#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>

#include <string>

namespace tao_browser::linux_host {

// Enter maps only the caller's non-root UID. A root-owned DRM node will
// therefore have an unmapped owner on the inside. Authenticate its owner
// on the outside, then recheck the same object with sandbox credentials.
// No descriptor is held across Enter, and no ID comes from the renderer.
class RenderNode {
 public:
  static RenderNode Capture() {
    for (unsigned index = 128; index < 192; ++index) {
      const auto path = Path(index);
      struct stat node{};
      if (!lstat(path.c_str(), &node) && Trusted(index, node) &&
          !access(path.c_str(), R_OK | W_OK))
        return {index, node};
    }
    return {};
  }

  bool Available() const {
    if (!index_) return false;
    const auto path = Path(index_);
    struct stat node{};
    return !lstat(path.c_str(), &node) && Same(index_, saved_, node) &&
           !access(path.c_str(), R_OK | W_OK);
  }

  static bool Trusted(unsigned index, const struct stat& node) {
    return index >= 128 && index < 192 && S_ISCHR(node.st_mode) && node.st_uid == 0 &&
           major(node.st_rdev) == 226 && minor(node.st_rdev) == index;
  }

  static bool Same(unsigned index, const struct stat& saved, const struct stat& node) {
    return Trusted(index, saved) && saved.st_dev == node.st_dev && saved.st_ino == node.st_ino &&
           saved.st_rdev == node.st_rdev && saved.st_mode == node.st_mode &&
           saved.st_ctim.tv_sec == node.st_ctim.tv_sec && saved.st_ctim.tv_nsec == node.st_ctim.tv_nsec;
  }

  RenderNode() = default;

 private:
  RenderNode(unsigned index, const struct stat& node) : index_(index), saved_(node) {}
  static std::string Path(unsigned index) { return "/dev/dri/renderD" + std::to_string(index); }

  unsigned index_ = 0;
  struct stat saved_{};
};

}  // namespace tao_browser::linux_host
