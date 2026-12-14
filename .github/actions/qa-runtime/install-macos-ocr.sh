#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -m)" != x86_64 ]]; then
  brew install krb5 tesseract
  exit 0
fi

# Homebrew no longer publishes Intel bottles. Building Tesseract's dependency
# tree from source tries to relink Python over the hosted runner's tools.
bash scripts/install-krb5-macos-x86_64.sh
root="$(mktemp -d "$RUNNER_TEMP/qa-ocr.XXXXXXXX")"
export MAMBA_ROOT_PREFIX="$root/mamba"
url="https://github.com/mamba-org/micromamba-releases/releases/download/2.10.0-0/micromamba-osx-64"
digest="8421462a1ef1df9f7acd114f9e2a24c1332ce4f4e29f44465b4acb44e2755172"
curl --fail --location --retry 3 --max-time 120 "$url" -o "$root/micromamba"
printf '%s  %s\n' "$digest" "$root/micromamba" | shasum -a 256 --check
chmod +x "$root/micromamba"
"$root/micromamba" create --yes --no-rc --prefix "$root/ocr" \
  --override-channels --channel conda-forge "tesseract=5.5.5=h4f4a88a_0"

# Only expose Tesseract. The existing setup step verifies both pinned
# languages using the same executable that the native cases will use.
mkdir "$root/bin"
ln -s "$root/ocr/bin/tesseract" "$root/bin/tesseract"
"$root/bin/tesseract" --version
echo "$root/bin" >> "$GITHUB_PATH"
