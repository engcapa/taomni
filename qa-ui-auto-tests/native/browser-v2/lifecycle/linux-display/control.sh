#!/usr/bin/env bash
# Run only inside a dedicated, temporary Linux display namespace.
set -euo pipefail
umask 077
ulimit -c 0
test "$(id -u)" -ne 0
test "$HOME" = /home/qa
test "$XDG_RUNTIME_DIR" = /run/qa
test ! -e /workspace
test ! -e /root
test -z "$(ls -A "$HOME")"
grep 'lo:' /proc/net/dev
test "$(tail -n+3 /proc/net/dev | wc -l)" -eq 1
mode="$1"
case "$mode" in x11|xwayland|wayland) ;; *) exit 3;; esac
if test -d /usr/share/icons/breeze_cursors/cursors; then export XCURSOR_THEME=breeze_cursors; fi
weston_pid=
x11_pid=
seat_pid=
function stop_owned_servers() {
  if test -n "$x11_pid"; then
    kill "$x11_pid" 2>/dev/null || true
    wait "$x11_pid" 2>/dev/null || true
  fi
  if test -n "$weston_pid"; then
    kill "$weston_pid" 2>/dev/null || true
    wait "$weston_pid" 2>/dev/null || true
  fi
  if test -n "$seat_pid"; then
    kill "$seat_pid" 2>/dev/null || true
    wait "$seat_pid" 2>/dev/null || true
  fi
}
function authorize_display() {
  export DISPLAY="$1" XAUTHORITY="/run/qa/$2"
  touch "$XAUTHORITY"
  chmod 600 "$XAUTHORITY"
  xauth -f "$XAUTHORITY" add "$DISPLAY" MIT-MAGIC-COOKIE-1 "$(mcookie)"
}
function wait_for_server() {
  for attempt in {1..170}; do
    kill -0 "$1"
    if xdpyinfo > "/output/$2" 2>/dev/null; then return; fi
    sleep .1
  done
  return 1
}
trap stop_owned_servers EXIT
if test "$mode" != x11; then
  # The private Xvfb parent gives Weston a real input seat. Only Weston
  # connects to it. The Wayland client gets no X11 address or cookie.
  authorize_display :94 outer
  Xvfb "$DISPLAY" -screen 0 1600x1000x24 -noreset -nolisten tcp -auth "$XAUTHORITY" >/output/outer.log 2>&1 &
  seat_pid=$!
  wait_for_server "$seat_pid" parent-info
  export WAYLAND_DISPLAY=wayland-bv2 XDG_SESSION_TYPE=wayland GDK_BACKEND=wayland
  weston --version
  weston --backend=x11 --renderer=pixman --width=1440 --height=900 --no-config \
    --socket="$WAYLAND_DISPLAY" --idle-time=0 --log=/output/weston.log &
  weston_pid=$!
  unset DISPLAY XAUTHORITY
  for attempt in {1..180}; do
    kill -0 "$weston_pid"
    if test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"; then break; fi
    sleep .1
  done
  test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
  test "$(readlink "/proc/$weston_pid/exe")" = /usr/bin/weston
  wayland-info > /output/wayland-interfaces
  grep -m1 wl_seat /output/wayland-interfaces
  grep -m1 wl_compositor /output/wayland-interfaces
  grep -m1 xdg_wm_base /output/wayland-interfaces
  expected=$weston_pid
  negative=4
fi
if test "$mode" != wayland; then
  authorize_display :95 client
  if test "$mode" = xwayland; then
    Xwayland -version
    Xwayland "$DISPLAY" -geometry 1440x900 -noreset -nolisten tcp -auth "$XAUTHORITY" >/output/xwayland.log 2>&1 &
    server=Xwayland
  else
    Xvfb "$DISPLAY" -screen 0 1440x900x24 -noreset -nolisten tcp -auth "$XAUTHORITY" >/output/xvfb.log 2>&1 &
    server=Xvfb
  fi
  x11_pid=$!
  unset WAYLAND_DISPLAY
  export GDK_BACKEND=x11 XDG_SESSION_TYPE=x11
  wait_for_server "$x11_pid" xdpyinfo
  test "$(readlink "/proc/$x11_pid/exe")" = "/usr/bin/$server"
  grep 'dimensions:' /output/xdpyinfo
  grep -q '1440x900' /output/xdpyinfo
  expected=$x11_pid
  negative=5
fi
echo "Expected $mode peer $expected"
rejected=0
/opt/observe "$mode" "$$" || rejected=$?
test "$rejected" -eq "$negative"
echo 'Wrong display peer rejected'
/opt/observe "$mode" "$expected"
kill -0 "$expected"
if test -n "$weston_pid"; then kill -0 "$weston_pid";fi
echo "Independent $mode display control complete"
