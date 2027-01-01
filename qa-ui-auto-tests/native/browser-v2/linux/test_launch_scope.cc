// Linux QA only. The inert parent never accepts a program or enters CEF.
// Compare namespaces created with a process against a late unshare in it.
#include "direct_service.h"

namespace {
using namespace qa::roles;
constexpr char kImage[] = "/probe/scope-control";
constexpr int kScopes = CLONE_NEWUSER | CLONE_NEWNET | CLONE_NEWPID;
struct Child {
  uid_t uid;
  gid_t gid;
  int parent;
  bool late;
  bool lose_before_guard;
};

void require(bool ok) {
  if (!ok) _exit(111);
}

void notify(char kind) {
  require(send(STDIN_FILENO, &kind, 1, MSG_NOSIGNAL) == 1);
}

bool child_view(bool late) {
  return late ? getpid() > 1 && getppid() > 1 : getpid() == 1 && getppid() == 0;
}

int enter(void* arg) {
  const auto child = *static_cast<const Child*>(arg);
  if (child.late) require(unshare(kScopes) == 0);
  require(child_view(child.late));
  require(map_file("/proc/self/setgroups", "deny\n") &&
          map_file("/proc/self/uid_map", identity_mapping(child.uid)) &&
          map_file("/proc/self/gid_map", identity_mapping(child.gid)));
  __user_cap_header_struct header{_LINUX_CAPABILITY_VERSION_3, 0};
  __user_cap_data_struct empty[_LINUX_CAPABILITY_U32S_3]{};
  require(syscall(SYS_capset, &header, empty) == 0 && unprivileged());
  require(getuid() == child.uid && geteuid() == child.uid &&
          getgid() == child.gid && getegid() == child.gid);

  // getppid() cannot close the pre-registration race in a new PID namespace.
  // Use the original owner's pidfd only until exec. It is never an IPC endpoint.
  pollfd owner{child.parent, POLLIN, 0};
  if (child.lose_before_guard) {
    notify(child.late ? 'L' : 'E');
    // Force the owner to die before the registration, with our guard unset.
    require(poll(&owner, 1, 10000) == 1 && (owner.revents & POLLIN));
  }
  require(prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) == 0);
  const int ready = poll(&owner, 1, 0);
  if (ready == 1 && (owner.revents & POLLIN)) _exit(113);
  require(ready == 0 && !child.lose_before_guard);
  require(close(child.parent) == 0);
  execl(kImage, kImage, child.late ? "late" : "early", nullptr);
  return 112;
}

[[noreturn]] void observe(std::string_view mode) {
  int guard = 0;
  require((mode == "late" || mode == "early") && child_view(mode == "late"));
  require(prctl(PR_GET_PDEATHSIG, &guard, 0, 0, 0) == 0 && guard == SIGKILL);
  notify(mode == "late" ? 'L' : 'E');
  // Neither socket EOF nor a command can release this process. The external
  // observer must reap it with SIGKILL after the namespace parent exits.
  for (;;) pause();
}

void launch(bool lose_before_guard) {
  const int parent = syscall(SYS_pidfd_open, getpid(), 0);
  require(parent >= 3);
  alignas(16) std::array<unsigned char, 128 * 1024> stack{};
  for (bool late : {false, false, true}) {
    Child child{getuid(), getgid(), parent, late, lose_before_guard};
    // No shared address space. Each child gets its own copy of the stack.
    require(clone(enter, stack.data() + stack.size(), (late ? 0 : kScopes) | SIGCHLD,
                  &child) > 1);
  }
  require(close(parent) == 0);
  notify('P');
  char message[2]{};
  require(recv(STDIN_FILENO, message, sizeof(message), 0) == 1 && message[0] == 'Q');
}
}  // namespace

int main(int argc, char** argv) {
  std::array<char, 128> path{};
  const auto size = readlink("/proc/self/exe", path.data(), path.size());
  require(size > 0 && std::string_view(path.data(), size) == kImage);
  require(access("/workspace", F_OK) != 0 && access("/opt/taomni-cef-qa", F_OK) != 0);
  require(getuid() && getgid() && geteuid() == getuid() && getegid() == getgid() &&
          single_thread() && unprivileged());
  const bool early_loss = argc == 2 && std::string_view(argv[1]) == "before-guard";
  if (argc == 2 && !early_loss) observe(argv[1]);
  require((argc == 1 || early_loss) && getppid() > 1);
  launch(early_loss);
}
