#!/usr/bin/env bash
# Sign this fixed helper separately. The desktop and ordinary CLI must not
# inherit its sandbox, and Tauri must preserve the helper's entitlement.
set -euo pipefail
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root/src-tauri"
target="${1:?missing target}"
profile="${2:?missing profile}"
output="${3:?missing Cargo target directory}"
case "$target" in
  aarch64-apple-darwin|x86_64-apple-darwin) ;;
  *) echo "Expected a supported macOS target" >&2; exit 1 ;;
esac
args=(build --locked -p taomni-agent-isolation --features mac-helper --bin taomni-agent-check
  --target "$target" --target-dir "$output")
case "$profile" in
  release) args+=(--release) ;;
  debug) ;;
  *) echo "Expected debug or release profile" >&2; exit 1 ;;
esac
identity="-"
timestamp=(--timestamp=none)
case "${MACOS_SIGNING_MODE:-adhoc}" in
  self-signed|developer-id)
    identity="${MACOS_SIGNING_CERT_SHA1:?missing pinned macOS certificate}"
    [[ "$identity" =~ ^[a-fA-F0-9]{40}$ ]] || exit 1
    if [[ "$MACOS_SIGNING_MODE" == developer-id ]]; then timestamp=(--timestamp); fi
    ;;
  adhoc)
    [[ -z "${RELEASE_TAG:-}" && -z "${APPLE_SIGNING_IDENTITY:-}" && -z "${MACOS_SIGNING_CERT_SHA1:-}" ]] || exit 1
    ;;
  *) exit 1 ;;
esac
cargo "${args[@]}"
mkdir -p binaries
staged="$(mktemp binaries/.taomni-agent-check.XXXXXXXX)"
trap 'if [[ -f "$staged" ]]; then unlink "$staged"; fi' EXIT
cp "$output/$target/$profile/taomni-agent-check" "$staged"
chmod 755 "$staged"
codesign --force --sign "$identity" --options runtime "${timestamp[@]}" \
  --identifier com.taomni.app.agent-check \
  --entitlements crates/taomni-agent-isolation/Entitlements.plist "$staged"
codesign --verify --strict "$staged"
mv "$staged" binaries/taomni-agent-check
