#!/usr/bin/env bash
# Run the existing native transport controls in an empty profile with loopback
# as the only network device. Use the Linux lib test executable built locally.
set -euo pipefail
test "$#" -eq 2
test "$(uname -sm)" = "Linux x86_64"
umask 077
ulimit -c 0
bin=$(realpath -e -- "$1")
digest=$2
test -f "$bin"
test -x "$bin"
[[ "$digest" =~ ^[a-f0-9]{64}$ ]]
test "$(sha256sum "$bin"|cut -d' ' -f1)" = "$digest"
echo "Rust tests $digest"
test "$(id -u)" -ne 0
runtime=(--ro-bind /usr /usr)
if test -n "${BV2_QA_USR:-}"; then
  test -d "$BV2_QA_USR/lib/x86_64-linux-gnu"
  runtime=(--overlay-src /usr --overlay-src "$BV2_QA_USR" --ro-overlay /usr)
fi
exec bwrap --clearenv --unshare-all --die-with-parent --new-session --hostname native-qa --cap-drop ALL \
 "${runtime[@]}" \
 --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 --symlink usr/sbin /sbin \
 --proc /proc --dev /dev --tmpfs /tmp --tmpfs /run --tmpfs /home --dir /home/qa --perms 0700 --dir /run/qa \
 --ro-bind /etc/ld.so.cache /etc/ld.so.cache --ro-bind /etc/passwd /etc/passwd --ro-bind /etc/group /etc/group \
 --ro-bind /etc/ssl/certs /etc/ssl/certs --ro-bind /etc/nsswitch.conf /etc/nsswitch.conf \
 --ro-bind "$bin" /opt/qa-tests --setenv HOME /home/qa --setenv PATH /usr/bin:/bin --setenv LANG C.UTF-8 \
 --setenv XDG_RUNTIME_DIR /run/qa --setenv HTTP_PROXY http://127.0.0.1:1 --setenv HTTPS_PROXY http://127.0.0.1:1 \
 --setenv ALL_PROXY http://127.0.0.1:1 --chdir /home/qa /bin/bash -euc '
  test ! -e /workspace
  test ! -e /root
  grep "lo:" /proc/net/dev
  test "$(tail -n+3 /proc/net/dev | wc -l)" -eq 1
  sha256sum -c <<<"$1  /opt/qa-tests"
  prefix=plugin::network::tests::native
  first="$prefix::persisted_application_proxy_resolves_vault_auth_and_rereads_failures_without_direct_fallback"
  second="$prefix::persisted_custom_proxy_and_no_proxy_bypass_application_config_and_environment"
  names=$(/opt/qa-tests --ignored --list --format=terse --exact "$first" "$second")
  test "$names" = "$(printf "%s: test\\n%s: test" "$first" "$second")"
  exec /opt/qa-tests --ignored --test-threads=1 --exact "$first" "$second"
' _ "$digest"
