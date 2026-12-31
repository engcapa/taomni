#!/usr/bin/env bash
set -euo pipefail

tooling="$PWD"
if [[ $# == 1 ]]; then cd "$1"; fi

export MODULE_SLUG="$QA_MODULE"
bash "$tooling/scripts/sign-macos-module-host.sh" "candidate/unsigned-module/taomni-plugin-$MODULE_SLUG" macos-signing
if [[ "$MODULE_LIFECYCLE" == 'true' ]]; then
  host="taomni-plugin-$MODULE_SLUG"
  bash "$tooling/scripts/sign-macos-module-host.sh" "candidate/unsigned-previous/$host" macos-signing/previous
  cp "candidate/unsigned-module/$host" "candidate/handshake-failure/$host"
fi
