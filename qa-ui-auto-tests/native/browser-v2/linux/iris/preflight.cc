// No CEF, draw calls or contexts. Do not count this as GPU workload.
#include "../direct_service.h"
#include "../../windowless/fork_policy.h"

#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <cstdio>
#include <sys/sysmacros.h>

int main(int argc, char**) {
  using namespace qa;
  using namespace windowless::fork_policy;
  if (argc != 1 || getpid() != 1 || getppid() != 0 || !roles::unprivileged() ||
      !roles::single_thread() || !install<Scope::Service>()) return 10;
  auto display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
  if (display == EGL_NO_DISPLAY || !eglInitialize(display, nullptr, nullptr)) return 11;
  auto function = reinterpret_cast<PFNEGLGETDISPLAYDRIVERNAMEPROC>(eglGetProcAddress("eglGetDisplayDriverName"));
  auto name = function ? function(display) : nullptr;
  if (!name || std::string_view(name) != "iris" || eglGetCurrentContext() != EGL_NO_CONTEXT) return 12;
  bool found = false;
  for (int i = 0; i < 4096; ++i) {
    struct stat handle{};
    if (fstat(i, &handle)) {
      if (errno != EBADF) return 13;
      continue;
    }
    if (S_ISCHR(handle.st_mode) && major(handle.st_rdev) == 226) {
      if (minor(handle.st_rdev) != 128) return 14;
      found = true;
    }
  }
  if (!found || !roles::unprivileged()) return 15;
  const bool single = roles::single_thread();
  if (eglTerminate(display) != EGL_TRUE) return 16;
  if (!single) {
    puts("iris renderD128 extra-threads");
    return 17;
  }
  puts("iris renderD128 single-thread");
}
