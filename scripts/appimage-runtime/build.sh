#!/usr/bin/env bash
set -euo pipefail

output="$(realpath -m "${1:-linux-appimage-runtime}")"
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
source_sha=fedfad51acc2860b2916a1eef32ba4a500ff31ef
source_digest=a1601c596b81768626afca9abecf0137092d2d7b281bb6c4b9067d2c79e44a21
curl --fail --location --retry 3 --output "$work/source.tar.gz" \
  "https://codeload.github.com/AppImage/type2-runtime/legacy.tar.gz/$source_sha"
printf '%s  %s\n' "$source_digest" "$work/source.tar.gz" | sha256sum --check --strict
mkdir "$work/source"
tar -xzf "$work/source.tar.gz" --strip-components=1 -C "$work/source"
cp scripts/appimage-runtime/build-inner.sh "$work/build-inner.sh"
DOCKER_BUILDKIT=1 docker build --file scripts/appimage-runtime/Dockerfile \
  --output "type=local,dest=$output" "$work"
test -s "$output/runtime-$(uname -m)"
printf '%s\n' "$source_sha" > "$output/source-sha.txt"
printf '%s\n' "$source_digest" > "$output/source-archive-sha256.txt"
