// An inert clone in each role. Only the installed inode may identify itself.
#include "role_policy.h"

#include <cstdio>

int main() {
  const bool client = qa::roles::installed_images();
  const bool host = qa::roles::installed_images(qa::kHost);
  if ((client && host) || qa::roles::installed_images("unknown")) return 1;
  try {
    auto scope = qa::roles::display_scope();
    if (scope == qa::roles::DisplayScope::DirectBlank)
      return std::puts(client ? "display" : "denied") < 0;
    if (scope == qa::roles::DisplayScope::HostedBlank)
      return std::puts((client || host) ? "hosted" : "denied") < 0;
  } catch (const std::runtime_error&) {
    return std::puts("denied") < 0;
  }
  return std::puts(client ? "client" : host ? "supervisor" : "denied") < 0;
}
