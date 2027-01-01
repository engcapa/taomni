#!/usr/bin/env bash
set -euo pipefail

bundle="${1:-src-tauri/target/release/bundle}"
receipt="${2:-linux-appimage-repack.json}"
shopt -s nullglob
images=("$bundle"/appimage/*.AppImage)
if (( ${#images[@]} != 1 )); then
  echo "Expected one core AppImage in $bundle" >&2
  exit 1
fi
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
  echo 'An updater signing key is required before compacting the AppImage.' >&2
  exit 1
fi

python3 scripts/linux_appimage.py "${images[0]}" --runtime linux-appimage-runtime/runtime-$(uname -m) \
  --receipt "$receipt" --source-sha "$GITHUB_SHA"
# Repacking changes the signed bytes. Replace the updater signature only after
# content equivalence and the 100 MB limit pass; never publish the old signature.
version="$(node -e 'const fs=require("node:fs"); const c=JSON.parse(process.env.TAURI_RELEASE_CONFIG || "{}"); console.log(c.version || JSON.parse(fs.readFileSync("package.json")).version)')"
pnpm exec tauri signer sign --app-version "$version" "${images[0]}"
node scripts/verify-updater-signatures.mjs "$(dirname "${images[0]}")"
