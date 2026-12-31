#!/usr/bin/env bash
set -euo pipefail

tooling="$PWD"
if [[ $# == 1 ]]; then cd "$1"; fi

if [[ "$MODULE_LIFECYCLE" == 'true' ]]; then
  "$tooling/scripts/plugin-package/target/release/taomni-plugin-package" \
    --payload candidate/unsigned-module --platform "$MODULE_PLATFORM" \
    --output signed-module --source-sha "$MODULE_SOURCE_SHA" \
    --qa-catalog true
  for pair in 'unsigned-previous previous' 'handshake-failure handshake-failure'; do
    read -r payload destination <<< "$pair"
    "$tooling/scripts/plugin-package/target/release/taomni-plugin-package" \
      --payload "candidate/$payload" --platform "$MODULE_PLATFORM" \
      --output "signed-module/$destination" --source-sha "$MODULE_SOURCE_SHA"
  done
else
  "$tooling/scripts/plugin-package/target/release/taomni-plugin-package" \
    --payload candidate/unsigned-module --platform "$MODULE_PLATFORM" \
    --output signed-module --source-sha "$MODULE_SOURCE_SHA"
fi
