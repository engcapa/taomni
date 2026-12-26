#!/usr/bin/env bash
# Operator-only Linux login for Fleet. No personal HOME, worktree, runtime
# socket, Vault or agent lease is mounted. Never run this from a worker.
set -euo pipefail
umask 077

if [[ $# != 3 || ! -t 0 || ! -t 1 ]]; then
  echo "Usage (trusted local terminal): bash $0 PROFILE_DIR claude-code|codex PROVIDER_BINARY" >&2
  exit 2
fi
profile=$(realpath -e -- "$1")
provider=$2
program=$(realpath -e -- "$3")
[[ -d "$profile" && "$profile" != / && -f "$program" && -x "$program" && "$program" != "$profile/"* ]] || exit 2
case "$provider" in
  claude-code)
    login_args=(auth login)
    credential=.claude/.credentials.json
    ;;
  codex)
    login_args=(-c 'cli_auth_credentials_store="file"' login --device-auth)
    credential=.codex/auth.json
    ;;
  *) echo "No verified file-credential login contract for this provider." >&2; exit 2 ;;
esac
printf 'Prepare a separate %s login with network access. No ordinary HOME is inherited. Continue? [yes/no] ' "$provider"
read -r confirmation
[[ "$confirmation" == yes ]] || exit 1

private_dir() {
  if [[ ! -e "$1" ]]; then mkdir -m 700 -- "$1"; fi
  [[ -d "$1" && ! -L "$1" && -O "$1" && $(stat -c %a -- "$1") == 700 ]] || {
    echo "Unsafe Fleet login directory; refusing." >&2; exit 1;
  }
}
private_dir "$profile/provider-login"
seed_dir="$profile/provider-login/$provider"
private_dir "$seed_dir"
scratch=$(mktemp -d -- "$seed_dir/.login.XXXXXXXX")
pending=
cleanup() {
  [[ -z "$pending" ]] || rm -f -- "$pending"
  rm -rf -- "$scratch"
}
trap cleanup EXIT

args=(--unshare-all --unshare-user --unshare-pid --disable-userns --share-net
  --die-with-parent --cap-drop ALL --proc /proc --dev /dev --tmpfs /tmp)
for path in /usr /lib /lib64 /bin /etc/ssl /etc/resolv.conf /etc/hosts /etc/ld.so.cache; do
  if [[ -e "$path" ]]; then args+=(--ro-bind "$path" "$path"); fi
done
if [[ "$program" != /usr/* ]]; then args+=(--ro-bind "$program" "$program"); fi
args+=(--bind "$scratch" /home/worker --setenv HOME /home/worker
  --setenv XDG_CONFIG_HOME /home/worker/.config --setenv XDG_CACHE_HOME /home/worker/.cache
  --chdir /home/worker -- "$program")
env -i PATH=/usr/bin:/bin LANG=C.UTF-8 /usr/bin/bwrap "${args[@]}" "${login_args[@]}"

source_file="$scratch/$credential"
[[ -f "$source_file" && ! -L "$source_file" && -O "$source_file" && $(realpath -e -- "$source_file") == "$source_file" \
  && $(stat -c %h -- "$source_file") == 1 && $(stat -c %s -- "$source_file") -gt 0 \
  && $(stat -c %s -- "$source_file") -le 1048576 ]] || {
  echo "Provider did not produce an isolated file credential; no login was imported." >&2; exit 1;
}
# No auth bytes on argv/stdout. Publish only the known credential file, not
# settings, shell history, extensions, session history or refresh artifacts.
pending=$(mktemp -- "$seed_dir/.credential.XXXXXXXX")
install -m 600 -- "$source_file" "$pending"
mv -T -- "$pending" "$seed_dir/credential.json"
pending=
echo "Fleet login seed published. Start a new dispatch to use this identity."
