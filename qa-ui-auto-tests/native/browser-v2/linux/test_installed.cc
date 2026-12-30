// An inert clone in each role. Only the installed inode may identify itself.
#include "role_policy.h"

#include <cstdio>

int main() {
  const bool client = qa::roles::installed_images();
  const bool host = qa::roles::installed_images(qa::kHost);
  if ((client && host) || qa::roles::installed_images("unknown")) return 1;
  return std::puts(client ? "client" : host ? "supervisor" : "denied") < 0;
}
