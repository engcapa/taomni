#include "linux/render_node.h"

#include <sched.h>

#include <cassert>
#include <fstream>
#include <string_view>

using tao_browser::linux_host::RenderNode;

namespace {
void CheckIdentity(bool expected) {
  struct stat host{};
  host.st_mode = S_IFCHR | 0660;
  host.st_dev = 6;
  host.st_ino = 859;
  host.st_rdev = makedev(226, 128);
  assert(RenderNode::Trusted(128, host));
  auto mapped = host;
  mapped.st_uid = mapped.st_gid = 65534;
  assert(RenderNode::Trusted(128, mapped) == expected);
  auto untrusted = mapped;
  untrusted.st_uid = 1000;
  assert(!RenderNode::Trusted(128, untrusted));
  assert(RenderNode::Same(128, host, mapped));
  assert(RenderNode::Same(128, mapped, host) == expected);
  assert(!RenderNode::Same(129, host, mapped));
  for (int n = 0; n < 7; ++n) {
    auto other = mapped;
    switch (n) {
      case 0: ++other.st_ino; break;
      case 1: ++other.st_dev; break;
      case 2: other.st_rdev = makedev(226, 129); break;
      case 3: other.st_mode = S_IFLNK | 0777; break;
      case 4: ++other.st_ctim.tv_nsec; break;
      case 5: ++other.st_ctim.tv_sec; break;
      case 6: other.st_mode = S_IFCHR | 0666; break;
    }
    assert(!RenderNode::Same(128, host, other));
    assert(!RenderNode::Trusted(128, other));
  }
  host.st_mode = S_IFREG | 0660;
  assert(!RenderNode::Trusted(128, host));
  host.st_mode = S_IFLNK | 0777;
  assert(!RenderNode::Trusted(128, host));
  host.st_mode = S_IFCHR | 0660;
  host.st_rdev = makedev(226, 192);
  assert(!RenderNode::Trusted(192, host));
  host.st_rdev = makedev(226, 0);
  assert(!RenderNode::Trusted(0, host));
  host.st_rdev = makedev(1, 128);
  assert(!RenderNode::Trusted(128, host));
  assert(!RenderNode{}.Available());
}

void Map(const char* path, const std::string& value) {
  std::ofstream stream(path);
  stream << value;
  stream.close();
  assert(stream.good());
}

// Opt in only on the local graphics test host with unprivileged user
// namespaces and a real, readable render node. No DRM device is opened.
void MapCurrentUser() {
  assert(getuid() != 0 && getgid() != 0);
  auto user = std::to_string(getuid());
  auto group = std::to_string(getgid());
  assert(!unshare(CLONE_NEWUSER));
  Map("/proc/self/setgroups", "deny");
  Map("/proc/self/uid_map", user + " " + user + " 1\n");
  Map("/proc/self/gid_map", group + " " + group + " 1\n");
}

void CheckMapping(bool signed_lab) {
  const auto original = RenderNode::Capture();
  assert(original.Available());
  MapCurrentUser();  // Outer QA network lab.
  assert(original.Available());
  const auto in_lab = RenderNode::Capture();
  assert(in_lab.Available() == signed_lab);
  MapCurrentUser();  // Inner browser user namespace.
  assert(original.Available());
  assert(in_lab.Available() == signed_lab);
  assert(RenderNode::Capture().Available() == signed_lab);
}
}  // namespace

int main(int argc, char** argv) {
  if (argc > 2) return 2;
  const std::string_view mode = argc == 2 ? argv[1] : "";
  CheckIdentity(mode == "--synthetic-proof");
  if (mode == "--namespace" || mode == "--namespace-proof")
    CheckMapping(mode == "--namespace-proof");
  else if (!mode.empty() && mode != "--synthetic-proof") return 2;
}
