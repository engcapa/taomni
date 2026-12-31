#!/usr/bin/env bash
# Linux x86-64 only. Run as a non-root user from the repository root.
# Keep WebKit's nested sandbox enabled. All sockets live in private namespaces.
set -euo pipefail
umask 077
test "$(id -u)" -ne 0
test "$(uname -sm)" = 'Linux x86_64'
case "${1:-}" in x11|xwayland|wayland) ;; *) echo 'Specify x11, xwayland or wayland' >&2; exit 2 ;; esac
test "$#" -eq 1
src=$(cd -- "$(dirname -- "$0")" && pwd -P)
root=$(git rev-parse --show-toplevel)
out="$root/qa-ui-auto-report/_local"
mkdir -p "$out"
run=$(mktemp -d "$out/display-$1-XXXXXXXX")
mkdir "$run/logs"
echo "Display backend $1, results in $run"
exec > >(tee "$run/run.log") 2>&1

# Optional extracted distro libraries for non-root QA images. Compile with the
# corresponding pkg-config sysroot. Neither overlay grants write access.
runtime=(--ro-bind /usr /usr)
fonts=(--ro-bind /etc/fonts /etc/fonts)
if test -n "${BV2_QA_USR:-}"; then
  test -d "$BV2_QA_USR/lib/x86_64-linux-gnu"
  runtime=(--overlay-src /usr --overlay-src "$BV2_QA_USR" --ro-overlay /usr)
fi
if test -n "${BV2_QA_FONT_CONFIG:-}"; then
  test -f "$BV2_QA_FONT_CONFIG"
  mkdir "$run/fonts"
  cp -- "$BV2_QA_FONT_CONFIG" "$run/fonts/taomni-qa-fonts.conf"
  fonts=(--overlay-src /etc/fonts --overlay-src "$run/fonts" --ro-overlay /etc/fonts
         --setenv FONTCONFIG_FILE /etc/fonts/taomni-qa-fonts.conf)
fi
flags=$(pkg-config --cflags --libs webkit2gtk-4.1 gtk+-3.0 wayland-client x11)
read -ra deps <<<"$flags"
gcc -O2 -std=c17 -Wall -Wextra -Werror -Wno-unused-parameter -fPIE -pie -Wl,-z,relro,-z,now \
  -o "$run/observe" "$src/observe.c" "${deps[@]}"
sha256sum "$src/observe.c" "$src/run.sh" "$src/control.sh" "$run/observe"
# WebKit's own bwrap requires the five mount points. Leave them empty.
timeout --kill-after=10s 145s bwrap --clearenv --unshare-all --die-with-parent --new-session --hostname bv2-display --cap-drop ALL \
 "${runtime[@]}" \
 --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 --symlink usr/sbin /sbin \
 --dir /sys/block --dir /sys/bus --dir /sys/class --dir /sys/dev --dir /sys/devices \
 --proc /proc --dev /dev --tmpfs /tmp --tmpfs /run --tmpfs /home --dir /home/qa --perms 0700 --dir /run/qa \
 --ro-bind /etc/ld.so.cache /etc/ld.so.cache --ro-bind /etc/passwd /etc/passwd --ro-bind /etc/group /etc/group \
 --ro-bind /etc/ssl/certs /etc/ssl/certs --ro-bind /etc/xdg /etc/xdg --ro-bind /etc/alternatives /etc/alternatives \
 "${fonts[@]}" \
 --ro-bind "$src/control.sh" /opt/control.sh --ro-bind "$run/observe" /opt/observe --bind "$run/logs" /output \
 --setenv HOME /home/qa --setenv PATH /usr/local/bin:/usr/bin:/bin --setenv LANG C.UTF-8 \
 --setenv XDG_RUNTIME_DIR /run/qa \
 --setenv NO_AT_BRIDGE 1 --chdir /home/qa dbus-run-session -- bash /opt/control.sh "$1"
