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
case "$3" in AppImage|deb|rpm) ;; *) exit 2 ;; esac
exe=/usr/bin/taomni
xfwm4 --compositor=off >/output/wm.log 2>&1 &
wm=$!
for attempt in {1..120};do
  if wmctrl -m 2>/dev/null | grep -iq xfwm;then break;fi
  sleep .15
done
wmctrl -m
wmctrl -m|grep -iq xfwm
if test "$3" = AppImage; then
  image="/source/$2.AppImage"
  APPIMAGE_EXTRACT_AND_RUN=1 setsid --wait "$image" >/output/application.log 2>&1 &
  launcher=$!
  app=""
  for attempt in {1..300}; do
    kill -0 "$launcher"
    candidates=$(pgrep -g "$launcher" -x taomni || true)
    if test -n "$candidates"; then app="$candidates"; break; fi
    sleep .2
  done
  [[ "$app" =~ ^[1-9][0-9]+$ ]]
  # Verify the exact launcher and the extracted executable, not just a title.
  grep -Fzxq "APPIMAGE=$image" "/proc/$app/environ"
  appdir=$(tr '\0' '\n' < "/proc/$app/environ" | sed -n 's/^APPDIR=//p')
  [[ "$appdir" = /tmp/* && "$appdir" != *..* && "$(realpath -e "$appdir")" = "$appdir" ]]
  exe="$appdir/usr/bin/taomni"
  test "$(readlink "/proc/$app/exe")" = "$exe"
else
  "$exe" >/output/application.log 2>&1 &
  app=$!
  launcher=$app
fi
test "$(sha256sum "$exe" | cut -d' ' -f1)" = "$1"
echo "App PID in namespace $app"
window=""
for attempt in {1..360};do
  if ! kill -0 "$app" 2>/dev/null;then tail -7 /output/application.log;exit 2;fi
  window=$( (wmctrl -lpG 2>/dev/null || true) |awk -v id="$app" '$3==id && $6>=480 && $7>=320 {print $1;exit}')
  if test -n "$window" && pgrep -P "$app" -f '/WebKitWebProcess ' >/dev/null;then break;fi
  sleep .2
done
test -n "$window"
sleep 5
test "$(readlink "/proc/$app/exe")" = "$exe"
wmctrl -lpG
xprop -id "$window" _NET_WM_PID WM_CLASS WM_NAME
xprop -id "$window" _NET_WM_PID|grep -Eq " = $app$"
ps -eo pid,ppid,comm
grep -q 'libwebkit2gtk' "/proc/$app/maps"
if grep -iE 'libcef|tao-browser' "/proc/$app/maps";then exit 3;fi
for role in WebKitWebProcess WebKitNetworkProcess; do
  pids=$(pgrep -P "$app" -f "/$role ")
  test -n "$pids"
  for pid in $pids; do
    binary=$(readlink "/proc/$pid/exe")
    system="/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1/$role"
    if test "$3" = AppImage; then
      [[ "$binary" = "$appdir$system" || "$binary" = "$system" ]]
    else
      test "$binary" = "$system"
    fi
    echo "$pid $binary" >>/output/webkit-pids
  done
done
previous=""
stable=0
for sample in {1..25}; do
  test "$(readlink "/proc/$app/exe")" = "$exe"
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
find "$HOME" -maxdepth 6 -iname '*taomni*' -type d | sort | sed -n '1,10p'
wmctrl -ic "$window"
for attempt in {1..55};do
  if ! kill -0 "$app" 2>/dev/null;then break;fi
  sleep .2
done
if kill -0 "$app" 2>/dev/null;then
 echo "Window did not fully exit" >&2
 exit 16
else
 wait "$launcher"
 echo 'Application exited through WM close'
fi
sha256sum /output/first.png
echo "Unmodified $3 application start and exit passed for $2"
