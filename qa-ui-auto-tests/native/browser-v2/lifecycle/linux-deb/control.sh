#!/usr/bin/env bash
# Private entry used only by linux_deb.py. Never run dpkg in the host namespace.
set -euo pipefail
ulimit -c 0
test "$#" -eq 3
kind=$3
case "$kind" in deb|rpm|AppImage) ;; *) exit 2 ;; esac
[[ "$1" =~ ^[a-f0-9]{64}$ && "$2" =~ ^[a-f0-9]{64}$ ]]
test "$HOME" = /home/qa
test "$(hostname)" = bv2-deb
test "$(stat -f -c %T /var)" = tmpfs
test "$(stat -f -c %T /home)" = tmpfs
test ! -e /var/lib/dpkg
test -f /db/status
trap 'echo "Failure at $LINENO" >&2' ERR
test "$(id -u)" -ne 0
test -z "$(ls -A "$HOME")"
test ! -e /usr/bin/taomni
test ! -e /workspace
test ! -e /root
test ! -e /run/systemd/system
test "$(tail -n+3 /proc/net/dev|wc -l)" -eq 1
grep 'lo:' /proc/net/dev
cat /proc/self/uid_map
grep -E '^CapEff|^NoNew' /proc/self/status
mkdir -p /var/{lib,log,cache,backups} /etc/systemd/system
mkdir /var/lib/dpkg
tar -C /db --exclude=./lock --exclude=./lock-frontend --exclude=./triggers/Lock -cf - . |tar -C /var/lib/dpkg --no-same-owner -xf -
function manage_packages() {
  test "$(stat -f -c %T /var/lib/dpkg)" = tmpfs
  bwrap --unshare-all --new-session --die-with-parent --uid 0 --gid 0 --cap-drop ALL \
    --bind / / --proc /proc --dev /dev --ro-bind /source /source --ro-bind /deps /deps \
    --chdir /tmp bash -euc 'test "$(id -u)" = 0; cat /proc/self/uid_map; exec dpkg "$@"' _ "$@"
}
dpkg --version | sed -n '1p'
dpkg --assert-multi-arch
if compgen -G "/deps/*.deb" >/dev/null; then manage_packages -i /deps/*.deb; fi
audit=$(dpkg --audit)
test -z "$audit"
fonts=()
if test -r /etc/fonts/taomni-qa-fonts.conf; then
  fonts=(--setenv FONTCONFIG_FILE /etc/fonts/taomni-qa-fonts.conf)
fi
function check_marker() {
  test "$(sha256sum "$HOME/.local/share/com.taomni.app/upgrade-probe.txt"|cut -d' ' -f1)" = "$marker"
}
function install_deb() {
  local version=$1 exe=$2
  manage_packages -i "/source/$version.deb"
  test "$(dpkg-query -W -f='${Status} ${Version}' taomni)" = "install ok installed $version"
  dpkg -s taomni |grep -E '^(Package|Version|Depends|Status):'
  local result
  result=$(dpkg --verify taomni)
  test -z "$result"
  test "$(sha256sum /usr/bin/taomni|cut -d' ' -f1)" = "$exe"
  dpkg -L taomni | sort >"/output/list-$version"
}

function select_version() {
  case "$kind" in
    deb) install_deb "$@";;
    rpm) install_rpm "$@";;
    AppImage) test -x "/source/$1.AppImage" && test ! -e /usr/bin/taomni; return;;
  esac
  local version="$1"
  if grep -Ei 'libcef|tao-browser|chrome-sandbox|\.taomni-plugin' "/output/list-$version"; then exit 1; fi
}
function observe_version() {
  local version=$1 exe=$2
  local source=()
  if test "$kind" = AppImage; then
    source=(--ro-bind "/source/$version.AppImage" "/source/$version.AppImage")
  fi
  mkdir "/output/$version"
  timeout --kill-after=8s 230s bwrap --clearenv --unshare-all --die-with-parent --new-session --hostname bv2-upgrade --cap-drop ALL \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 --symlink usr/sbin /sbin \
    --dir /sys/block --dir /sys/bus --dir /sys/class --dir /sys/dev --dir /sys/devices \
    --proc /proc --dev /dev --tmpfs /tmp --tmpfs /run --perms 0700 --dir /run/qa \
    "${source[@]}" --ro-bind /etc /etc --bind /home/qa /home/qa --bind "/output/$version" /output --ro-bind /opt/observe.sh /opt/observe.sh \
    --setenv HOME /home/qa --setenv PATH /usr/local/bin:/usr/bin:/bin --setenv LANG C.UTF-8 \
    "${fonts[@]}" --setenv XDG_RUNTIME_DIR /run/qa \
    --setenv XDG_DESKTOP_DIR /home/qa/Desktop --setenv XDG_CURRENT_DESKTOP XFCE --setenv XDG_SESSION_TYPE x11 \
    --setenv GDK_BACKEND x11 --setenv NO_AT_BRIDGE 1 --chdir /home/qa \
    dbus-run-session -- xvfb-run -a -s '-screen 0 1440x900x24 -nolisten tcp' bash /opt/observe.sh "$exe" "$version" "$kind"
}
if test "$kind" = rpm; then source /opt/rpm.sh; fi
select_version 0.6.13 "$1"
observe_version 0.6.13 "$1"
test -d "$HOME/.local/share/com.taomni.app"
test ! -e "$HOME/.local/share/com.taomni.app/upgrade-probe.txt"
printf '%s\n' 'QA 0.6.13 upgrade retention marker' > "$HOME/.local/share/com.taomni.app/upgrade-probe.txt"
marker=$(sha256sum "$HOME/.local/share/com.taomni.app/upgrade-probe.txt"|cut -d' ' -f1)
echo "Local retention marker $marker"
select_version 0.6.14 "$2"
check_marker
observe_version 0.6.14 "$2"
check_marker
case "$kind" in
  deb) manage_packages --remove taomni;;
  rpm) remove_rpm;;
  AppImage) test ! -e /usr/bin/taomni;;
esac
test ! -e /usr/bin/taomni
test ! -e /usr/share/applications/Taomni.desktop
if dpkg-query -W -f='${db:Status-Abbrev}' taomni 2>/dev/null|grep -Eq '^ii';then exit 1;fi
check_marker
echo "Two $kind versions and normal window closes preserved the profile marker"
