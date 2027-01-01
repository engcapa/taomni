#!/bin/bash
# Test the launch constraints without exposing a CEF image or a GPU.
set -euo pipefail
umask 077
test "$(id -u)" -gt 0
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
g++ -std=c++20 -Wall -Wextra -Werror -O2 -pthread "$here/test_scope_creation.cc" -o "$root/check"
timeout 20 bwrap --unshare-all --as-pid-1 --new-session --die-with-parent --clearenv --cap-drop ALL \
  --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
  --proc /proc --dev /dev --tmpfs /tmp --ro-bind "$root/check" /check /check
