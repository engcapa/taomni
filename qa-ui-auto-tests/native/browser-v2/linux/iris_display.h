// Isolated x86_64 blank QA only. The GPU service has already lost its
// capabilities, entered private namespaces and installed the service filter.
#pragma once

#include "direct_service.h"
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <pthread.h>
#include <sched.h>
#include <sys/sysmacros.h>

namespace qa::iris {
// Chromium forks a broker before entering its own GPU policy. Mesa's
// open render handles (and Chromium's separate monitor) must stay in the
// GPU process. Do not touch its IPC channels or open anything here.
inline void drop_devices() {
  const int saved = errno;
  for (int fd = 0; fd < 4096; ++fd) {
    struct stat info{};
    if (fstat(fd, &info)) {
      if (errno != EBADF) _exit(134);
      continue;
    }
    if (S_ISCHR(info.st_mode) && major(info.st_rdev) == 226 && close(fd)) _exit(135);
  }
  errno = saved;
}

// Keep short-lived startup threads on the GPU leader's CPU. In particular,
// a thread being joined cannot still be tearing down its /proc task on
// another core when Chromium checks for a single-threaded process.
// Preserve Chromium's watchdog, early sandbox and fatal-on-failure switch.
inline bool serial_startup() {
  cpu_set_t allowed{}, selected{};
  if (sched_getaffinity(0, sizeof(allowed), &allowed) != 0) return false;
  for (int cpu = 0; cpu < CPU_SETSIZE; ++cpu) {
    if (!CPU_ISSET(cpu, &allowed)) continue;
    CPU_SET(cpu, &selected);
    return sched_setaffinity(0, sizeof(selected), &selected) == 0;
  }
  return false;
}

inline bool prepare() {
  auto matches = [](const char* name, std::string_view value) {
    const char* current = getenv(name);
    return current && current == value;
  };
  if (!roles::single_thread() || !roles::unprivileged() || getpid() != 1 || !serial_startup() ||
      !matches("EGL_PLATFORM", "surfaceless") ||
      !matches("__EGL_VENDOR_LIBRARY_FILENAMES", "/opt/iris/mesa.json") ||
      !matches("MESA_SHADER_CACHE_DISABLE", "true") ||
      !matches("MESA_LOADER_DRIVER_OVERRIDE", "iris") || getenv("LIBGL_ALWAYS_SOFTWARE")) return false;
  // Initialize only the surfaceless display. No client GL context, shader
  // submission or frame here. CEF still requires its early GPU sandbox.
  const auto display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
  if (display == EGL_NO_DISPLAY || !eglInitialize(display, nullptr, nullptr)) return false;
  const auto driver = reinterpret_cast<PFNEGLGETDISPLAYDRIVERNAMEPROC>(eglGetProcAddress("eglGetDisplayDriverName"));
  const auto name = driver ? driver(display) : nullptr;
  return name && std::string_view(name) == "iris" && eglGetCurrentContext() == EGL_NO_CONTEXT &&
         roles::single_thread() && roles::unprivileged() && pthread_atfork(nullptr, nullptr, drop_devices) == 0;
}
}  // namespace qa::iris
