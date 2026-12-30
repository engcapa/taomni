#!/bin/bash
set -euo pipefail
umask 077
ulimit -c 0

test -z "$(ls -A "$HOME")"
test ! -e /workspace
test ! -e /root
test "$(id -u)" -gt 0
test "$(awk -F: 'NR>2 {print $1}' /proc/net/dev | xargs)" = lo
test "$(sha256sum /opt/qa/taomni | cut -d' ' -f1)" = "$1"
case "$2" in
  com.taomni.app.qa)
    export NEWMOB_DATA_DIR="$HOME/data" NEWMOB_CONFIG_DIR="$HOME/config" NEWMOB_CACHE_DIR="$HOME/cache"
    mkdir -m 700 "$NEWMOB_DATA_DIR" "$NEWMOB_CONFIG_DIR" "$NEWMOB_CACHE_DIR"
    ;;
  com.taomni.app) ;;
  *) exit 2 ;;
esac

xfwm4 --compositor=off >/output/wm.log 2>&1 &
wm=$!
function stop_private_session() {
  kill "$wm" 2>/dev/null || true
  wait "$wm" 2>/dev/null || true
}
trap stop_private_session EXIT
for attempt in {1..120}; do
  if wmctrl -m 2>/dev/null | grep -iq xfwm; then break; fi
  sleep .15
done
wmctrl -m | grep -iq xfwm
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
  --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled "<true>"
python3 -B -u /opt/case/open_files.py "$1" "$2"
