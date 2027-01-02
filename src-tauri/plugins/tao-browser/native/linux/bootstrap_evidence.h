// Only the Linux failure-probe comparison reports these fixed markers.
// The host discards them outside a failed pre-admission bootstrap. A line
// on shared stderr is never evidence of a child's role or authority.
#pragma once

#if defined(__linux__) && defined(TAO_QA_FAILURE_PROBES) && !defined(TAO_POSIX_RELEASE)
#include <cerrno>
#include <poll.h>
#include <unistd.h>

namespace tao_browser::linux_host {
template <size_t N>
inline void BootstrapMarker(const char (&line)[N]) {
  static_assert(N < 64);
  const int saved = errno;
  pollfd pipe{STDERR_FILENO, POLLOUT, 0};
  if (poll(&pipe, 1, 0) == 1 && pipe.revents == POLLOUT) {
    const auto ignored = write(STDERR_FILENO, line, N - 1);
    (void)ignored;
  }
  errno = saved;
}
}  // namespace tao_browser::linux_host

// Require a string literal. Do not forward CEF text, preferences or paths.
#define TAO_BOOTSTRAP_MARK(name) ::tao_browser::linux_host::BootstrapMarker("tao-boot-" name "\n")
#else
#define TAO_BOOTSTRAP_MARK(name) ((void)0)
#endif
