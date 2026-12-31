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
case "$1" in xwayland|wayland) ;; *) exit 3;; esac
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
  test "$(readlink "/proc/$2/exe")" = "/usr/bin/$1"
  test "/proc/$2/exe" -ef "/usr/bin/$1"
  sha256sum "/proc/$2/exe" | cut -d' ' -f1 > "/run/qa/$1.hash"
  printf '%s\n' "$2" > "/run/qa/$1.pid"
}
prepare_x :94 outer
Xvfb "$DISPLAY" -screen 0 1600x1000x24 -noreset -nolisten tcp -auth "$XAUTHORITY" &
parent=$!
peers+=("$parent")
wait_x "$parent"
bind_peer Xvfb "$parent"
export WAYLAND_DISPLAY=wayland-qa XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland
modules=()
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
