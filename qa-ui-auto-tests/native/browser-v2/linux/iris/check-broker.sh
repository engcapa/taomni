#!/bin/bash
# Run the real fork callback in two throwaway, non-root PID boxes.
set -euo pipefail
umask 077
test "$(id -u)" -gt 0
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
trap 'rm -rf -- "$root"' EXIT
g++ -std=c++20 -Wall -Wextra -Werror -O2 -pthread "$here/test_broker_lock.cc" -o "$root/check"
# Reserve a high-numbered duplicate only inside this disposable test.
if (( $(ulimit -Sn) < 4097 )); then ulimit -Sn 4097; fi
for role in gpu network; do
  profile="$root/$role/profile/Default"
  mkdir -p "$profile/Cache/Cache_Data" "$profile/Shared Dictionary/cache"
  touch "$profile/Cookies"
  args=()
  if test "$role" = network; then args+=(network); fi
  bwrap --unshare-all --as-pid-1 --new-session --die-with-parent --clearenv --cap-drop ALL \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
    --proc /proc --dev /dev --tmpfs /tmp --dev-bind /dev/dri/renderD128 /dev/dri/renderD128 \
    --bind "$root/$role" /work --ro-bind "$root/check" /check /check "${args[@]}"
  echo "$role broker denied inherited resources, procfs files, metadata changes, new sockets, forks and signals"
done
