#!/usr/bin/env bash
# Stage the Core's companion CLI for the actual bundle target (§11.1).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root/src-tauri"
profile="${TAOMNI_CLI_PROFILE:-release}"
target_triple="${TAOMNI_TARGET_TRIPLE:-${TAURI_ENV_TARGET_TRIPLE:-${CARGO_BUILD_TARGET:-$(rustc -vV | awk '/^host:/ { print $2 }')}}}"
[[ "$target_triple" =~ ^[[:alnum:]_]+(-[[:alnum:]_]+){2,}$ ]] || { echo "Invalid CLI target" >&2; exit 1; }
if [[ -n "${TAURI_ENV_TARGET_TRIPLE:-}" && "$TAURI_ENV_TARGET_TRIPLE" != "$target_triple" ]]; then
  echo "CLI and desktop target triples differ" >&2
  exit 1
fi
cargo_args=(build --locked -p taomni-cli --target "$target_triple")
case "$target_triple" in
  x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu)
    cargo_args+=(--features agent-llm)
    ;;
esac
case "$profile" in
  release) cargo_args+=(--release) ;;
  debug) ;;
  *) echo "Invalid CLI profile" >&2; exit 1 ;;
esac
ext=""
case "$target_triple" in
  *windows*) ext=".exe" ;;
esac

target_dir="${CARGO_TARGET_DIR:-target}"
if command -v cygpath >/dev/null; then
  target_dir="$(cygpath -u "$target_dir")"
fi
cargo "${cargo_args[@]}" --target-dir "$target_dir"
src_bin="$target_dir/$target_triple/$profile/taomni-cli$ext"
out_dir="$repo_root/src-tauri/binaries"
mkdir -p "$out_dir"
dst_bin="$out_dir/taomni-cli-$target_triple$ext"
staged="$(mktemp "$out_dir/.taomni-cli.XXXXXXXX")"
trap 'rm -f "$staged"' EXIT
test -s "$src_bin"
cp "$src_bin" "$staged"
chmod 755 "$staged"
mv -f "$staged" "$dst_bin"
echo "Staged bundled taomni-cli -> $dst_bin"
case "$target_triple" in
  *-apple-darwin)
    bash "$repo_root/scripts/stage-agent-check-macos.sh" "$target_triple" "$profile" "$target_dir"
    ;;
esac
