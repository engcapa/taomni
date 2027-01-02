#pragma once

#include "render_node.h"

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GL/gl.h>
#include <dirent.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <poll.h>
#include <signal.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/wait.h>

#include <cerrno>
#include <chrono>
#include <climits>
#include <cstddef>
#include <cstdlib>
#include <string_view>

namespace tao_browser::linux_host {
namespace egl_probe {

using Clock = std::chrono::steady_clock;
enum class Result : int { Hardware = 61, Unsupported, NeedsWorkers, Timeout, Failed };

inline bool SingleThread() {
  auto* tasks = opendir("/proc/self/task");
  if (!tasks) return false;
  unsigned count = 0;
  errno = 0;
  while (auto* entry = readdir(tasks)) {
    if (entry->d_name[0] != '.') ++count;
  }
  bool ok = !errno && count == 1;
  return !closedir(tasks) && ok;
}

// The Chromium GPU sandbox must still be installable after EGL setup. Even
// a short-lived worker is a negative result. Trap the attempt in this one
// disposable child instead of racing /proc or letting a helper escape.
constexpr unsigned kWorker = 0x41;
inline void Trap(int signal, siginfo_t* info, void*) {
  if (signal == SIGSYS && info && info->si_code == 1 /* SYS_SECCOMP */ &&
      info->si_errno == kWorker)
    _exit(static_cast<int>(Result::NeedsWorkers));
  _exit(static_cast<int>(Result::Failed));
}

inline bool NoHelpers() {
  struct sigaction action{};
  action.sa_sigaction = Trap;
  action.sa_flags = SA_SIGINFO;
  sigset_t signals;
  if (sigemptyset(&signals) || sigaddset(&signals, SIGSYS) ||
      sigaction(SIGSYS, &action, nullptr) || sigprocmask(SIG_UNBLOCK, &signals, nullptr)) return false;
#if defined(__x86_64__) && !defined(__ILP32__)
  constexpr auto arch = AUDIT_ARCH_X86_64;
#elif defined(__aarch64__) && !defined(__ILP32__)
  constexpr auto arch = AUDIT_ARCH_AARCH64;
#else
#error "Unsupported stock Linux ABI"
#endif
  constexpr auto trap = SECCOMP_RET_TRAP | kWorker;
  constexpr auto deny = SECCOMP_RET_ERRNO | EPERM;
  sock_filter rules[] = {
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, arch)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, arch, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr)),
      BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, 0x40000000, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_clone, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, trap),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_clone3, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, trap),
#ifdef SYS_fork
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_fork, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, trap),
#endif
#ifdef SYS_vfork
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_vfork, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, trap),
#endif
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_execve, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_execveat, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_socket, 0, 3),
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, args[0])),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, AF_UNIX, 1, 0),
      BPF_STMT(BPF_RET | BPF_K, deny),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
  };
  sock_fprog filter{static_cast<unsigned short>(sizeof(rules) / sizeof(rules[0])), rules};
  return !prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &filter);
}

inline std::string Environment(const char* name) {
  const auto* value = getenv(name);
  return value ? value : "";
}

inline bool Isolate(pid_t parent) {
  if (prctl(PR_SET_PDEATHSIG, SIGKILL) || getppid() != parent ||
      prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1 || prctl(PR_SET_DUMPABLE, 0) ||
      syscall(SYS_close_range, 0U, UINT_MAX, 0U) || chdir("/") || !NoHelpers()) return false;
  // Do not let library diagnostics write into a newly opened display socket.
  for (int fd = 0; fd != 3; ++fd)
    if (open("/dev/null", O_RDWR | O_CLOEXEC | O_NOFOLLOW) != fd) return false;
  const auto backend = Environment("GDK_BACKEND");
  const bool x = backend == "x11";
  if (!x && backend != "wayland") return false;
  const char* display = x ? "DISPLAY" : "WAYLAND_DISPLAY";
  const char* support = x ? "XAUTHORITY" : "XDG_RUNTIME_DIR";
  const auto name = Environment(display);
  const auto path = Environment(support);
  if (name.empty() || (x && name[0] != ':') || (!x && path.empty()) ||
      clearenv() || setenv("HOME", "/dev/null", 1) || setenv(display, name.c_str(), 1) ||
      (!path.empty() && setenv(support, path.c_str(), 1))) return false;
  return true;
}

// CMake already binds libEGL.so.1 and libGL.so.1. Do not look up a driver
// by filename, load the packaged ANGLE library or honor user loader paths.
inline bool SystemLibrary(const void* symbol, const char* soname) {
  Dl_info owner{};
  if (!dladdr(symbol, &owner) || !owner.dli_fname) return false;
  const std::string_view name(owner.dli_fname);
  const auto slash = name.rfind('/');
  if (slash == name.npos || name.substr(slash + 1) != soname) return false;
  const auto directory = name.substr(0, slash);
  return directory == "/lib" || directory == "/usr/lib" ||
         directory == "/lib64" || directory == "/usr/lib64" ||
         directory == "/lib/x86_64-linux-gnu" || directory == "/usr/lib/x86_64-linux-gnu" ||
         directory == "/lib/aarch64-linux-gnu" || directory == "/usr/lib/aarch64-linux-gnu";
}

inline bool Hardware(const RenderNode& node) {
  if (!SystemLibrary(reinterpret_cast<const void*>(&eglGetPlatformDisplay), "libEGL.so.1") ||
      !SystemLibrary(reinterpret_cast<const void*>(&glGetString), "libGL.so.1")) return false;
  const auto platform = getenv("DISPLAY") ? EGL_PLATFORM_X11_KHR : EGL_PLATFORM_WAYLAND_KHR;
  const auto display = eglGetPlatformDisplay(platform, nullptr, nullptr);
  if (!display || !eglInitialize(display, nullptr, nullptr)) return false;
  const auto query = reinterpret_cast<PFNEGLQUERYDISPLAYATTRIBEXTPROC>(
      eglGetProcAddress("eglQueryDisplayAttribEXT"));
  const auto device = reinterpret_cast<PFNEGLQUERYDEVICESTRINGEXTPROC>(
      eglGetProcAddress("eglQueryDeviceStringEXT"));
  EGLAttrib handle = 0;
  if (!query || !device || !query(display, EGL_DEVICE_EXT, &handle) || !handle ||
      !node.Matches(device(reinterpret_cast<EGLDeviceEXT>(handle), EGL_DRM_RENDER_NODE_FILE_EXT)))
    return false;
  EGLConfig config{};
  EGLint count = 0;
  const EGLint attributes[]{EGL_RENDERABLE_TYPE, EGL_OPENGL_BIT, EGL_NONE};
  if (!eglBindAPI(EGL_OPENGL_API) ||
      !eglChooseConfig(display, attributes, &config, 1, &count) || count != 1) return false;
  const auto context = eglCreateContext(display, config, EGL_NO_CONTEXT, nullptr);
  if (!context || !eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, context)) return false;
  const auto* gl = reinterpret_cast<const char*>(glGetString(GL_RENDERER));
  if (!gl || !*gl) return false;
  std::string renderer(gl);
  for (auto& c : renderer) if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
  for (const auto* software : {"llvmpipe", "softpipe", "swrast", "swiftshader", "software"})
    if (renderer.find(software) != std::string::npos) return false;
  return SingleThread() && node.Available();
}

enum class Wait { Done, Expired, Error };
inline Wait Reap(pid_t child, Clock::time_point deadline, int& status) {
  for (;;) {
    const auto reaped = waitpid(child, &status, WNOHANG);
    if (reaped == child) return Wait::Done;
    if (reaped < 0 && errno != EINTR) return Wait::Error;
    const auto left = std::chrono::ceil<std::chrono::milliseconds>(deadline - Clock::now());
    if (left.count() <= 0) return Wait::Expired;
    poll(nullptr, 0, left.count() > 5 ? 5 : static_cast<int>(left.count()));
  }
}

template <typename Probe>
Result Run(Probe probe, std::chrono::milliseconds timeout) {
  struct sigaction action{};
  if (!SingleThread() || sigaction(SIGCHLD, nullptr, &action) ||
      action.sa_handler != SIG_DFL || (action.sa_flags & SA_NOCLDWAIT)) return Result::Unsupported;
  const auto deadline = Clock::now() + timeout;
  const auto parent = getpid();
  const auto child = fork();
  if (child < 0) return Result::Unsupported;
  if (!child) {
    const bool usable = Isolate(parent) && probe();
    _exit(static_cast<int>(usable ? Result::Hardware : Result::Unsupported));
  }
  int status = 0;
  const auto wait = Reap(child, deadline, status);
  if (wait == Wait::Error) return Result::Failed;
  if (wait == Wait::Expired) {
    // The single-threaded parent has no competing reaper and SIGCHLD is
    // waitable. The direct child's PID cannot be reused before our waitpid.
    const int fd = static_cast<int>(syscall(SYS_pidfd_open, child, 0));
    bool sent = fd >= 0 && (!syscall(SYS_pidfd_send_signal, fd, SIGKILL, nullptr, 0) || errno == ESRCH);
    if (!sent) kill(child, SIGKILL);
    if (fd >= 0 && close(fd)) sent = false;
    if (Reap(child, Clock::now() + std::chrono::milliseconds(500), status) != Wait::Done || !sent)
      return Result::Failed;
    if (WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL) return Result::Timeout;
  }
  // pthread_create can block SIGSYS around clone3. The kernel then kills
  // the task synchronously instead of running Trap. Only worker syscalls
  // in this probe's filter emit SIGSYS. All other signals fail closed.
  if (WIFSIGNALED(status) && WTERMSIG(status) == SIGSYS) return Result::NeedsWorkers;
  if (!WIFEXITED(status)) return Result::Failed;
  const auto result = static_cast<Result>(WEXITSTATUS(status));
  if (result != Result::Hardware && result != Result::Unsupported && result != Result::NeedsWorkers)
    return Result::Failed;
  return wait == Wait::Expired || Clock::now() >= deadline ? Result::Timeout : result;
}
// Some Mesa drivers only need workers for optional asynchronous queues.
// A driver that always starts a compiler thread must still use the 2D path.
// Do not set a driver, override a blocklist or change the GPU sandbox.
inline bool SynchronousMesa() {
  return !setenv("MESA_SHADER_CACHE_DISABLE", "true", 1) &&
         !setenv("mesa_glthread", "false", 1) &&
         !setenv("GALLIUM_THREAD", "0", 1);
}

template <typename Probe>
Result SelectDesktopGL(Probe probe, std::chrono::milliseconds budget) {
  const auto deadline = Clock::now() + budget;
  const auto normal = Run(probe, budget);
  if (normal != Result::NeedsWorkers) return normal;
  // A fresh child must independently pass every hardware and process check
  // within the original deadline. Never carry an EGL context into CEF.
  const auto left = std::chrono::floor<std::chrono::milliseconds>(deadline - Clock::now());
  if (left.count() <= 0) return Result::Timeout;
  const auto retry = Run([&] { return SynchronousMesa() && probe(); }, left);
  if (retry != Result::Hardware) return retry;
  // Run cleared the child's environment. Apply exactly the same constants
  // to the single-threaded engine before it launches the GPU process.
  return SynchronousMesa() ? Result::Hardware : Result::Failed;
}
}  // namespace egl_probe

inline bool CheckDesktopGL(const RenderNode& node, bool& enabled) {
  enabled = false;
  if (!node.Available()) return true;
  using namespace egl_probe;
  const auto result = SelectDesktopGL([&] { return Hardware(node); }, std::chrono::milliseconds(1500));
  enabled = result == Result::Hardware && node.Available();
  return result != Result::Failed;
}
}  // namespace tao_browser::linux_host
