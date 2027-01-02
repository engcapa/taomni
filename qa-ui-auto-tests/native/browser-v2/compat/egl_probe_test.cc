#include "linux/egl_probe.h"
#include "linux/isolation.h"

#include <cassert>
#include <cstdio>
#include <thread>

namespace {
using namespace tao_browser::linux_host;
using namespace tao_browser::linux_host::egl_probe;
using namespace std::chrono_literals;

void Reaped() {
  int status = 0;
  assert(waitpid(-1, &status, WNOHANG) == -1 && errno == ECHILD);
}

bool Synchronous() {
  return Environment("MESA_SHADER_CACHE_DISABLE") == "true" &&
         Environment("mesa_glthread") == "false" && Environment("GALLIUM_THREAD") == "0";
}

void CheckMesaSelection() {
  assert(!setenv("MESA_SHADER_CACHE_DISABLE", "untrusted", 1));
  assert(!setenv("mesa_glthread", "untrusted", 1));
  assert(!setenv("GALLIUM_THREAD", "untrusted", 1));
  const auto clean = [] {
    return !getenv("MESA_SHADER_CACHE_DISABLE") && !getenv("mesa_glthread") &&
           !getenv("GALLIUM_THREAD");
  };
  assert(SelectDesktopGL(clean, 1000ms) == Result::Hardware);
  assert(SelectDesktopGL(Synchronous, 1000ms) == Result::Unsupported);
  assert(SelectDesktopGL([] {
    if (!Synchronous()) raise(SIGKILL);
    return true;
  }, 1000ms) == Result::Failed);
  assert(SelectDesktopGL([] {
    std::thread required([] {});
    required.join();
    return true;
  }, 1000ms) == Result::NeedsWorkers);
  assert(SelectDesktopGL([] {
    if (Synchronous()) pause();
    std::thread optional([] {});
    optional.join();
    return true;
  }, 120ms) == Result::Timeout);
  assert(Environment("MESA_SHADER_CACHE_DISABLE") == "untrusted");
  assert(Environment("mesa_glthread") == "untrusted");
  assert(Environment("GALLIUM_THREAD") == "untrusted");
  assert(SelectDesktopGL([] {
    if (!Synchronous()) {
      std::thread optional([] {});
      optional.join();
      return false;
    }
    return SingleThread() && !getenv("LIBGL_DRIVERS_PATH") &&
           prctl(PR_GET_SECCOMP) == SECCOMP_MODE_FILTER &&
           socket(AF_INET, SOCK_STREAM, 0) < 0 && errno == EPERM;
  }, 1000ms) == Result::Hardware);
  assert(Synchronous());
  Reaped();
}

void CheckChildBoundary() {
  assert(!prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0));
  assert(!setenv("GDK_BACKEND", "x11", 1));
  assert(!setenv("DISPLAY", ":615", 1));
  assert(!setenv("HOME", "/private/profile", 1));
  assert(!setenv("TMPDIR", "/private/profile/temp", 1));
  assert(!setenv("__EGL_VENDOR_LIBRARY_FILENAMES", "/private/vendor.json", 1));
  assert(!setenv("LIBGL_DRIVERS_PATH", "/private/drivers", 1));
  assert(!setenv("DBUS_SESSION_BUS_ADDRESS", "not-for-the-driver", 1));
  int streams[2];
  assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, streams));
  const int high = fcntl(streams[0], F_DUPFD_CLOEXEC, 501);
  assert(high >= 501);
  assert(Run([&] {
    for (int fd : {streams[0], streams[1], high})
      if (fcntl(fd, F_GETFD) != -1 || errno != EBADF) return false;
    char cwd[32];
    if (!getcwd(cwd, sizeof(cwd)) || std::string_view(cwd) != "/" ||
        Environment("HOME") != "/dev/null" || Environment("DISPLAY") != ":615" ||
        getenv("TMPDIR") || getenv("DBUS_SESSION_BUS_ADDRESS") ||
        getenv("__EGL_VENDOR_LIBRARY_FILENAMES") || getenv("LIBGL_DRIVERS_PATH") ||
        prctl(PR_GET_DUMPABLE) != 0 || prctl(PR_GET_SECCOMP) != SECCOMP_MODE_FILTER) return false;
    if (socket(AF_INET, SOCK_STREAM, 0) >= 0 || errno != EPERM) return false;
    return SingleThread();
  }, 1000ms) == Result::Hardware);
  assert(Environment("HOME") == "/private/profile");
  assert(write(high, "!", 1) == 1);
  char byte = 0;
  assert(read(streams[1], &byte, 1) == 1 && byte == '!');
  assert(!close(streams[0]) && !close(streams[1]) && !close(high));
  Reaped();
  assert(Run([] { return false; }, 1000ms) == Result::Unsupported);
  assert(Run([] { std::thread helper([] {}); helper.join(); return true; }, 1000ms)
         == Result::NeedsWorkers);
  Reaped();
  assert(Run([] { if (!fork()) _exit(111); return true; }, 1000ms) == Result::NeedsWorkers);
  Reaped();
  assert(Run([]() -> bool { _exit(0); }, 1000ms) == Result::Failed);
  assert(Run([] { raise(SIGSYS); return false; }, 1000ms) == Result::Failed);
  assert(Run([] { raise(SIGKILL); return true; }, 1000ms) == Result::Failed);
  Reaped();
  const auto started = Clock::now();
  assert(Run([] { pause(); return true; }, 80ms) == Result::Timeout);
  assert(Clock::now() - started < 1000ms);
  Reaped();
  bool enabled = true;
  assert(CheckDesktopGL(RenderNode{}, enabled) && !enabled);
  assert(!RenderNode{}.Matches("/dev/dri/renderD128"));
}

// Exercise the actual Enter, PID 1 and credential drop. The host never
// forwards frames on the TAP. Closing it after the test releases both
// queued descriptors, without creating a gateway or an application profile.
void CheckDisplay(std::string_view expected) {
  const auto node = RenderNode::Capture();
  assert(node.Available());
  assert(!node.Matches(nullptr) && !node.Matches("/dev/null"));
  int streams[2];
  assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, streams));
  const int lock = open("probe.lock", O_CREAT | O_EXCL | O_NOFOLLOW | O_RDWR, 0600);
  assert(lock >= 0);
  const auto child = fork();
  assert(child >= 0);
  if (!child) {
    assert(!close(streams[0]) && dup2(lock, 203) == 203 && !close(lock));
    assert(Enter(streams[1], false, false));
    assert(getpid() == 2 && getppid() == 1 && node.Available());
    const auto result = SelectDesktopGL([&] { return Hardware(node); }, 1500ms);
    dprintf(STDERR_FILENO, "EGL under Enter: %d\n", static_cast<int>(result));
    if (expected == "--workers") assert(result == Result::NeedsWorkers);
    if (expected == "--software") assert(result == Result::Unsupported || result == Result::NeedsWorkers);
    if (expected == "--hardware") assert(result == Result::Hardware);
    bool enabled = true;
    assert(CheckDesktopGL(node, enabled));
    assert(enabled == (expected == "--hardware"));
    Reaped();
    _exit(0);
  }
  assert(!close(lock) && !close(streams[1]));
  int status = 0;
  assert(waitpid(child, &status, 0) == child);
  assert(!close(streams[0]) && !unlink("probe.lock"));
  assert(WIFEXITED(status) && WEXITSTATUS(status) == 0);
  Reaped();
}
}  // namespace

int main(int argc, char** argv) {
  if (argc == 1) {
    CheckChildBoundary();
    CheckMesaSelection();
  }
  else if (argc == 2 && (std::string_view(argv[1]) == "--workers" ||
                         std::string_view(argv[1]) == "--software" ||
                         std::string_view(argv[1]) == "--hardware")) CheckDisplay(argv[1]);
  else return 2;
}
