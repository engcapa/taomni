#!/bin/bash
# Run only in a fresh compositor namespace. No candidate files are mounted here.
set -euo pipefail
umask 077
ulimit -c 0
test "$(id -u)" -gt 0
test "$HOME" = /home/qa
test "$XDG_RUNTIME_DIR" = /run/qa
test ! -e /workspace
test ! -e /opt/taomni-cef-qa
test -z "$(ls -A /run/qa)"
test -z "$(ls -A /tmp/.X11-unix)"
test "$(tail -n+3 /proc/net/dev | wc -l)" -eq 1
grep -q 'lo:' /proc/net/dev
case "$1" in x11|xwayland|wayland) ;; *) exit 3;; esac
if test -d /usr/share/icons/breeze_cursors/cursors; then export XCURSOR_THEME=breeze_cursors; fi
peers=()
function close_display() {
  local i pid
  for ((i=${#peers[@]}-1; i>=0; i--)); do
    pid=${peers[i]}
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
}
trap close_display EXIT
function prepare_x() {
  export DISPLAY="$1" XAUTHORITY="/run/qa/$2"
  touch "$XAUTHORITY"
  chmod 600 "$XAUTHORITY"
  xauth -f "$XAUTHORITY" add "$DISPLAY" MIT-MAGIC-COOKIE-1 "$(mcookie)"
}
function wait_x() {
  for attempt in {1..240}; do
    kill -0 "$1"
    if xdpyinfo >/dev/null 2>&1; then return; fi
    sleep .1
  done
  return 1
}
function bind_peer() {
  local expected="/usr/bin/$1"
  if test "$1" = weston && test -x /opt/west/bin/weston; then expected=/opt/west/bin/weston; fi
  test "$(readlink "/proc/$2/exe")" = "$expected"
  test "/proc/$2/exe" -ef "$expected"
  sha256sum "/proc/$2/exe" | cut -d' ' -f1 > "/run/qa/$1.hash"
  printf '%s\n' "$2" > "/run/qa/$1.pid"
}
prepare_x :94 outer
outer_flags=()
if test "$1" = x11; then outer_flags=(-extension MIT-SHM); fi
Xvfb "$DISPLAY" -screen 0 1600x1000x24 "${outer_flags[@]}" -noreset -nolisten tcp -auth "$XAUTHORITY" &
parent=$!
peers+=("$parent")
wait_x "$parent"
bind_peer Xvfb "$parent"
if test "$1" = x11; then
  echo x11 >/run/qa/ready
  read -r -t 150 stop
  test "$stop" = stop
  kill -0 "$parent"
  exit
fi
export WAYLAND_DISPLAY=wayland-qa XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland
modules=()
# Optional extracted Weston packages on hosts without bwrap overlay support.
# These libraries exist only in the separate display server namespace.
if test -x /opt/west/bin/weston; then
  lib=/opt/west/lib/x86_64-linux-gnu
  export PATH=/opt/west/bin:/usr/bin:/bin
  export LD_LIBRARY_PATH="$lib:$lib/weston"
  export WESTON_MODULE_MAP="x11-backend.so=$lib/libweston-13/x11-backend.so;kiosk-shell.so=$lib/weston/kiosk-shell.so"
  modules+=(--shell=kiosk-shell.so)
fi
if test -e /opt/watch.so || test -e /run/observer; then
  test "$1" = wayland && test -f /opt/watch.so && test -S /run/observer || exit 4
  modules+=(--modules=/opt/watch.so)
fi
weston "${modules[@]}" --backend=x11 --renderer=pixman --width=1440 --height=900 --no-config \
  --socket="$WAYLAND_DISPLAY" --idle-time=0 --log=/run/qa/weston.log &
compositor=$!
peers+=("$compositor")
unset DISPLAY XAUTHORITY
for attempt in {1..240}; do
  kill -0 "$compositor"
  if test -S "/run/qa/$WAYLAND_DISPLAY"; then break; fi
  sleep .1
done
bind_peer weston "$compositor"
wayland-info > /run/qa/interfaces
for interface in wl_seat wl_compositor xdg_wm_base; do grep -q "$interface" /run/qa/interfaces; done
if test "$1" = xwayland; then
  prepare_x :95 client
  # GTK and the private X server deliberately have different IPC namespaces.
  # Advertising MIT-SHM makes GDK try an inaccessible SysV segment on first paint.
  Xwayland "$DISPLAY" -geometry 1440x900 -noreset -nolisten tcp -auth "$XAUTHORITY" \
    -extension MIT-SHM &
  bridge=$!
  peers+=("$bridge")
  wait_x "$bridge"
  extensions=$(LC_ALL=C xdpyinfo -queryExtensions)
  grep -Eq '^[[:space:]]+RENDER[[:space:]]' <<<"$extensions"
  if grep -Eq '^[[:space:]]+MIT-SHM[[:space:]]' <<<"$extensions"; then exit 5; fi
  bind_peer Xwayland "$bridge"
else
  test ! -e /tmp/.X11-unix/X95
  test ! -e /run/qa/client
fi
printf '%s\n' "$1" >/run/qa/ready
read -r -t 190 stop
test "$stop" = stop
for pid in "${peers[@]}"; do kill -0 "$pid"; done
