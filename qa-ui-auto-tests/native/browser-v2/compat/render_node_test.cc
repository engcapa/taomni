#include "linux/render_node.h"

#include <sched.h>

#include <cassert>
#include <fstream>
#include <string_view>

using tao_browser::linux_host::RenderNode;

namespace {
void CheckIdentity() {
  struct stat host{};
  host.st_mode = S_IFCHR | 0660;
  host.st_dev = 6;
  host.st_ino = 859;
  host.st_rdev = makedev(226, 128);
  assert(RenderNode::Trusted(128, host));
  auto mapped = host;
  mapped.st_uid = mapped.st_gid = 65534;
  assert(!RenderNode::Trusted(128, mapped));
  assert(RenderNode::Same(128, host, mapped));
  assert(!RenderNode::Same(128, mapped, host));
  assert(!RenderNode::Same(129, host, mapped));
  for (int n = 0; n < 6; ++n) {
    auto other = mapped;
    switch (n) {
      case 0: ++other.st_ino; break;
      case 1: ++other.st_dev; break;
      case 2: other.st_rdev = makedev(226, 129); break;
      case 3: other.st_mode = S_IFLNK | 0777; break;
      case 4: ++other.st_ctim.tv_nsec; break;
      case 5: ++other.st_ctim.tv_sec; break;
    }
    assert(!RenderNode::Same(128, host, other));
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
void CheckMapping() {
  assert(getuid() != 0 && getgid() != 0);
  auto node = RenderNode::Capture();
  assert(node.Available());
  auto user = std::to_string(getuid());
  auto group = std::to_string(getgid());
  assert(!unshare(CLONE_NEWUSER));
  Map("/proc/self/setgroups", "deny");
  Map("/proc/self/uid_map", user + " " + user + " 1\n");
  Map("/proc/self/gid_map", group + " " + group + " 1\n");
  assert(!RenderNode::Capture().Available());
  assert(node.Available());
}
}  // namespace

int main(int argc, char** argv) {
  CheckIdentity();
  if (argc == 2 && std::string_view(argv[1]) == "--namespace") CheckMapping();
  else if (argc != 1) return 2;
}
