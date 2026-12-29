#!/bin/bash
set -euo pipefail
umask 077
ulimit -c 0
if test "$2" = 0.6.13; then
 test -z "$(ls -A "$HOME")"
else
 test -d "$HOME/.local/share/com.taomni.app"
 test -f "$HOME/.local/share/com.taomni.app/upgrade-probe.txt"
fi
test ! -e /workspace
test ! -e /root
test "$(id -u)" -ne 0
grep 'lo:' /proc/net/dev
test "$(tail -n+3 /proc/net/dev|wc -l)" -eq 1
test "$(sha256sum /usr/bin/taomni | cut -d' ' -f1)" = "$1"
xfwm4 --compositor=off >/output/wm.log 2>&1 &
wm=$!
for attempt in {1..120};do
  if wmctrl -m 2>/dev/null | grep -iq xfwm;then break;fi
  sleep .15
done
wmctrl -m
wmctrl -m|grep -iq xfwm
/usr/bin/taomni >/output/application.log 2>&1 &
app=$!
echo "App PID in namespace $app"
window=""
for attempt in {1..360};do
  if ! kill -0 "$app" 2>/dev/null;then tail -7 /output/application.log;exit 2;fi
  window=$( (wmctrl -lpG 2>/dev/null || true) |awk -v id="$app" '$3==id && $6>=480 && $7>=320 {print $1;exit}')
  if test -n "$window" && pgrep -f '^/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKitWebProcess ' >/dev/null;then break;fi
  sleep .2
done
test -n "$window"
test -n "$window"
sleep 5
test "$(readlink "/proc/$app/exe")" = '/usr/bin/taomni'
wmctrl -lpG
xprop -id "$window" _NET_WM_PID WM_CLASS WM_NAME
xprop -id "$window" _NET_WM_PID|grep -Eq " = $app$"
ps -eo pid,ppid,comm
grep -q 'libwebkit2gtk' "/proc/$app/maps"
if grep -iE 'libcef|tao-browser' "/proc/$app/maps";then exit 3;fi
pgrep -f '^/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/WebKit(Web|Network)Process ' > /output/webkit-pids
test "$(wc -l < /output/webkit-pids)" -gt 1
for role in WebKitWebProcess WebKitNetworkProcess; do
  pgrep -P "$app" -f "^/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/$role " >/dev/null
done
previous=""
stable=0
for sample in {1..25}; do
  test "$(readlink "/proc/$app/exe")" = '/usr/bin/taomni'
  xprop -id "$window" _NET_WM_PID|grep -Eq " = $app$"
  rect=$(wmctrl -lpG |awk -v id="$app" -v win="$window" '$1==win && $3==id {print $6"x"$7"+"$4"+"$5}')
  test -n "$rect"
  import -silent -window root -crop "$rect" -depth 8 /output/first.png
  colors=$(convert /output/first.png -format '%k' info:)
  echo "Frame $sample $rect $colors"
  pixels=$(convert /output/first.png -depth 8 rgb:- | sha256sum | cut -d' ' -f1)
  if ((colors > 320)) && (( $(stat -c %s /output/first.png) > 12000 )) && [[ "$previous" = "$pixels" ]]; then
    stable=1
    echo "Stable frame $pixels"
    break
  fi
  previous=$pixels
  sleep 2
done
test "$stable" -eq 1
identify /output/first.png
test "$(convert /output/first.png -format '%k' info:)" -gt 320
find "$HOME" -maxdepth 6 -iname '*taomni*' -type d|sort|head -10
wmctrl -ic "$window"
for attempt in {1..55};do
  if ! kill -0 "$app" 2>/dev/null;then break;fi
  sleep .2
done
if kill -0 "$app" 2>/dev/null;then
 echo "Window did not fully exit" >&2
 exit 16
else
 wait "$app"
 echo 'Application exited through WM close'
fi
sha256sum /output/first.png
echo "Unmodified installed Debian application start and exit passed for $2"
