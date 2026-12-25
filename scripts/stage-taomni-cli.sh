#!/usr/bin/env bash
# Stage the bundled `taomni-cli` executable for the current host target triple (§11.1 / TASK-15).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
profile="${TAOMNI_CLI_PROFILE:-release}"
target_triple="${TAOMNI_TARGET_TRIPLE:-$(rustc -vV | awk '/^host:/ { print $2 }')}"
ext=""
case "$target_triple" in
  *windows*) ext=".exe" ;;
esac

cargo_args=(build --locked -p taomni-cli)
if [ "$profile" = "release" ]; then
  cargo_args+=(--release)
fi

(cd "$repo_root/src-tauri" && cargo "${cargo_args[@]}")

target_dir="${CARGO_TARGET_DIR:-$repo_root/src-tauri/target}"
src_bin="$target_dir/$profile/taomni-cli$ext"
out_dir="$repo_root/src-tauri/binaries"
mkdir -p "$out_dir"
dst_bin="$out_dir/taomni-cli-$target_triple$ext"
cp "$src_bin" "$dst_bin"
chmod 755 "$dst_bin"
echo "Staged bundled taomni-cli -> $dst_bin"
