#pragma once

#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>

#include <string>

#if defined(TAO_QA_DRM_PROOF) && (!defined(TAO_LINUX_STOCK_COMPARISON) || defined(TAO_POSIX_RELEASE))
#error "DRM ownership snapshots require the local stock comparison"
#endif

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

  bool Matches(const char* path) const {
    return path && index_ && Path(index_) == path && Available();
  }

  static bool Trusted(unsigned index, const struct stat& node) {
    if (index < 128 || index >= 192 || !S_ISCHR(node.st_mode) ||
        major(node.st_rdev) != 226 || minor(node.st_rdev) != index) return false;
    if (!node.st_uid) return true;
#ifdef TAO_QA_DRM_PROOF
    // The additional network lab user namespace hides host ownership even
    // before Enter. The signed local comparison pins the root-owned object
    // observed outside that lab. An overflow UID alone proves nothing.
    if (node.st_uid != 65534 || !node.st_ino || node.st_ctim.tv_sec < 0 ||
        node.st_ctim.tv_nsec < 0 || node.st_ctim.tv_nsec >= 1000000000L) return false;
    const auto key = std::to_string(node.st_dev) + ":" + std::to_string(node.st_ino) + ":" +
                     std::to_string(node.st_rdev) + ":" + std::to_string(node.st_mode) + ":" +
                     std::to_string(node.st_ctim.tv_sec * 1000000000ULL + node.st_ctim.tv_nsec);
    return key == TAO_QA_DRM_PROOF;
#else
    return false;
#endif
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
