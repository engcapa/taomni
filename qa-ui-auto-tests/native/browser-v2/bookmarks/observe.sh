#!/bin/bash
set -euo pipefail
umask 077
ulimit -c 0
test -z "$(ls -A "$HOME")"
test ! -e /workspace
test ! -e /root
test "$(id -u)" -gt 0
test "$(awk -F: 'NR>2 {print $1}' /proc/net/dev |xargs)" = lo
test "$(sha256sum /opt/qa/taomni|cut -d' ' -f1)" = "$1"
export NEWMOB_DATA_DIR="$HOME/data" NEWMOB_CONFIG_DIR="$HOME/config" NEWMOB_CACHE_DIR="$HOME/cache"
export TAOMNI_QA_SYSTEM_URL_LOG=/output/system-urls.log
mkdir -m 700 "$NEWMOB_DATA_DIR" "$NEWMOB_CONFIG_DIR" "$NEWMOB_CACHE_DIR"
touch "$TAOMNI_QA_SYSTEM_URL_LOG"
xfwm4 --compositor=off >/output/wm.log 2>&1 &
wm=$!
app=''
function reap_session() {
 if [[ -n "$app" ]];then
  kill "$app" 2>/dev/null || true
  wait "$app" 2>/dev/null || true
 fi
 kill "$wm" 2>/dev/null || true
 wait "$wm" 2>/dev/null || true
}
trap reap_session EXIT
for attempt in {1..120};do
 if wmctrl -m 2>/dev/null | grep -iq xfwm;then break;fi
 sleep .15
done
wmctrl -m|grep -iq xfwm
gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled "<true>"
/opt/qa/taomni > /output/desktop.log 2>&1 &
app=$!
python3 -B -u /opt/case/import_bookmarks.py "$app"
wait "$app"
app=''
test -s /output/checkpoints.json
test "$(wc -l </output/system-urls.log)" = 2
