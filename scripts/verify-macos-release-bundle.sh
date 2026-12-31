#!/usr/bin/env bash
# Post-bundle release gate for the Taomni macOS app. This validates Taomni's
# fixed signing certificate separately from Apple notarization and mitmproxy.
set -Eeuo pipefail
trap 'status=$?; echo "macOS bundle verification failed at line $LINENO (exit $status)." >&2' ERR
export LC_ALL=C
export LANG=C

if [ "$#" -ne 2 ]; then
  echo "Usage: $0 <rust-target-triple> <expected-arch>" >&2
  exit 2
fi

target_triple="$1"
expected_arch="$2"
expected_team_id="${APPLE_TEAM_ID:-}"
signing_mode="${MACOS_SIGNING_MODE:?MACOS_SIGNING_MODE is required}"
expected_certificate="${MACOS_SIGNING_CERT_SHA1:-}"
notarize="${MACOS_NOTARIZE:-false}"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bundle_root="$repo_root/src-tauri/target/$target_triple/release/bundle"
app="$bundle_root/macos/Taomni.app"
main_executable="$app/Contents/MacOS/taomni"
cli_executable="$app/Contents/MacOS/taomni-cli"
helper_executable="$app/Contents/Helpers/taomni-agent-check"
test -x "$cli_executable" || { echo "Missing executable taomni-cli" >&2; exit 1; }

test -d "$app" || {
  echo "Taomni app bundle is missing: $app" >&2
  exit 1
}
test -x "$main_executable" || {
  echo "Taomni executable is missing: $main_executable" >&2
  exit 1
}
bash "$repo_root/scripts/verify-macos-runtime-paths.sh" "$app"

case "$signing_mode" in
  developer-id|self-signed)
    [[ "$expected_certificate" =~ ^[A-F0-9]{40}$ ]] || {
      echo "A pinned MACOS_SIGNING_CERT_SHA1 is required for certificate-signed builds." >&2
      exit 1
    }
    ;;
  adhoc)
    test -z "${RELEASE_TAG:-}" || {
      echo "A release must use a fixed certificate; ad-hoc signing is only allowed for workflow artifacts." >&2
      exit 1
    }
    test "$notarize" = false
    ;;
  *) echo "Unknown macOS signing mode: $signing_mode" >&2; exit 1 ;;
esac

verification_dir="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/taomni-bundle-verify.XXXXXX")"
trap 'rm -rf "$verification_dir"' EXIT

verify_leaf_certificate() {
  local signed_app="$1" certificate_prefix="$2" actual_certificate
  codesign -d --extract-certificates="$certificate_prefix" "$signed_app"
  actual_certificate="$(shasum -a 1 "${certificate_prefix}0" | awk '{print toupper($1)}')"
  printf 'Signing certificate SHA-1: %s\n' "$actual_certificate"
  test "$actual_certificate" = "$expected_certificate" || {
    echo "Signing certificate does not match MACOS_SIGNING_CERT_SHA1: $signed_app" >&2
    return 1
  }
}

verify_companion() {
  local binary="$1" prefix="$2"
  if [ ! -f "$binary" ] || [ -L "$binary" ] || [ ! -x "$binary" ]; then
    echo "Expected a regular executable taomni-cli" >&2
    return 1
  fi
  test "$(lipo -archs "$binary")" = "$expected_arch" || { echo "Unexpected taomni-cli architecture" >&2; return 1; }
  codesign --verify --strict "$binary"
  if [ "$signing_mode" != adhoc ]; then
    verify_leaf_certificate "$binary" "$prefix"
  fi
  shasum -a 256 "$binary"
}

verify_agent_helper() {
  local binary="$1" prefix="$2" description
  if [[ ! -f "$binary" || -L "$binary" || ! -x "$binary" ]]; then
    echo "Missing regular executable taomni-agent-check" >&2
    return 1
  fi
  test "$(lipo -archs "$binary")" = "$expected_arch" || {
    echo "Unexpected taomni-agent-check architecture" >&2
    return 1
  }
  codesign --verify --strict "$binary"
  description="$(codesign -d --verbose=4 "$binary" 2>&1)"
  grep -Fxq 'Identifier=com.taomni.app.agent-check' <<<"$description"
  grep -Eq 'flags=.*\(runtime\)' <<<"$description"
  if [[ "$signing_mode" != adhoc ]]; then
    verify_leaf_certificate "$binary" "$prefix"
  fi
  codesign --display --entitlements - "$binary" 2>/dev/null |
    plutil -convert json -o - - |
    node -e '
      const entitlement = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
      if (Object.keys(entitlement).length !== 1 || entitlement["com.apple.security.app-sandbox"] !== true) {
        throw new Error("Unexpected Agent helper entitlements");
      }'
  shasum -a 256 "$binary"
}

verify_agent_helper "$helper_executable" "$verification_dir/agent-cert-"
verify_companion "$cli_executable" "$verification_dir/cli-cert-"

verify_certificate_signature() {
  local signed_app="$1"
  local certificate_prefix="$2"
  local signature requirement
  codesign --verify --deep --strict --verbose=2 "$signed_app"
  signature="$(codesign -d --verbose=4 "$signed_app" 2>&1)"
  printf '%s\n' "$signature"
  grep -Fxq 'Identifier=com.taomni.app' <<<"$signature"
  if grep -Fq 'Signature=adhoc' <<<"$signature"; then
    echo "Expected a certificate signature, found ad-hoc: $signed_app" >&2
    return 1
  fi
  if [ "$signing_mode" = developer-id ] || [ "${MACOS_STATIC_KRB5:-false}" = true ]; then
    grep -Eq 'flags=.*\(runtime\)' <<<"$signature"
  elif grep -Eq 'flags=.*\(runtime\)' <<<"$signature"; then
    echo "Self-signed bundles must disable hardened runtime to load krb5 libraries without an Apple Team ID." >&2
    return 1
  fi
  verify_leaf_certificate "$signed_app" "$certificate_prefix"
  requirement="$(codesign -d -r- "$signed_app" 2>&1 | sed -n 's/^designated => //p')"
  printf 'Designated requirement: %s\n' "$requirement"
  grep -Fq 'identifier "com.taomni.app"' <<<"$requirement"
  grep -Eq 'certificate |anchor( =)? H"' <<<"$requirement"
  if grep -Fq 'cdhash' <<<"$requirement"; then
    echo "The designated requirement depends on a changing binary hash: $signed_app" >&2
    return 1
  fi
  if [ "$signing_mode" = developer-id ] && [ -n "$expected_team_id" ]; then
    grep -Fxq "TeamIdentifier=$expected_team_id" <<<"$signature"
  fi
  printf '%s\n' "$requirement" > "${certificate_prefix}requirement"
}

if [ "$signing_mode" != adhoc ]; then
  verify_certificate_signature "$app" "$verification_dir/app-cert-"
  archive="$app.tar.gz"
  test -s "$archive" || {
    echo "The macOS app archive is missing." >&2
    exit 1
  }
  if [ -n "${RELEASE_TAG:-}${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
    test -s "$archive.sig" || {
      echo "The macOS updater signature is missing." >&2
      exit 1
    }
  fi
  if [[ "${TAOMNI_AGENT_SIGNED_CHECK:-}" == 1 ]]; then
    test -f "$archive" && test ! -L "$archive" || exit 1
    updater_digest="$(shasum -a 256 "$archive" | awk '{print $1}')"
  fi
  mkdir "$verification_dir/updater"
  tar -xzf "$archive" -C "$verification_dir/updater"
  updater_app="$verification_dir/updater/Taomni.app"
  bash "$repo_root/scripts/verify-macos-runtime-paths.sh" "$updater_app"
  verify_certificate_signature "$updater_app" "$verification_dir/updater-cert-"
  cmp "$main_executable" "$updater_app/Contents/MacOS/taomni"
  verify_companion "$updater_app/Contents/MacOS/taomni-cli" "$verification_dir/updater-cli-cert-"
  cmp "$cli_executable" "$updater_app/Contents/MacOS/taomni-cli"
  verify_agent_helper "$updater_app/Contents/Helpers/taomni-agent-check" "$verification_dir/updater-agent-cert-"
  cmp "$helper_executable" "$updater_app/Contents/Helpers/taomni-agent-check"
  cmp "$verification_dir/app-cert-requirement" "$verification_dir/updater-cert-requirement"
  if [[ "${TAOMNI_AGENT_SIGNED_CHECK:-}" == 1 ]]; then
    node "$repo_root/scripts/verify-macos-agent-check.mjs" "$app" "$expected_arch" \
      | tee "$verification_dir/agent-check.json"
  fi
else
  echo "Workflow-only build without a certificate; fixed signing and updater signature checks are skipped."
fi

main_architectures="$(lipo -archs "$main_executable")"
test "$main_architectures" = "$expected_arch" || {
  echo "Expected Taomni architecture $expected_arch, found: $main_architectures" >&2
  exit 1
}
verify_separate_installer() {
  local misplaced
  misplaced="$(find "$1" \( -path '*/sockscap/*' -o -name 'sockscap-redirector-bridge' -o -name 'Mitmproxy Redirector.app.tar' -o -path '*/macos/redirector' -o -iname xray \) -print -quit)"
  if [ -n "$misplaced" ]; then
    echo "The SocksCap module installer or runtime was included in the core bundle: $misplaced" >&2
    return 1
  fi
}
verify_test_fixture_absent() {
  local fixture
  fixture="$(find "$1" -iname 'acp-fake-agent' -print -quit)"
  if [ -n "$fixture" ]; then
    echo "The macOS app contains the ACP integration test fixture: $fixture" >&2
    return 1
  fi
}
verify_test_fixture_absent "$app"
verify_separate_installer "$app"
if [ -n "${updater_app:-}" ]; then
  verify_test_fixture_absent "$updater_app"
  verify_separate_installer "$updater_app"
fi

if [ "$notarize" = true ]; then
  test "$signing_mode" = developer-id && test -n "$expected_team_id"
  gatekeeper="$(spctl --assess --type execute --verbose=4 "$app" 2>&1)"
  grep -Fq 'source=Notarized Developer ID' <<<"$gatekeeper"
  xcrun stapler validate "$app"
  echo "Taomni macOS $expected_arch verified with fixed Developer ID, updater identity, notarization and separate SocksCap installer."
else
  echo "Taomni macOS $expected_arch verified with $signing_mode signing and separate SocksCap installer (unnotarized build)."
fi

# A signed app on the build host alone is insufficient. Inspect the actual
# disk image without invoking Finder or writing to the mounted file system.
verify_image() (
  local image="$1" mount attached=false installed image_digest assessment=0 attributes quarantine=unknown
  image_digest="$(shasum -a 256 "$image" | awk '{print $1}')"
  # Keep this directory separate from verification_dir. A failed detach
  # must never lead to recursive deletion through a live mount.
  mount="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/taomni-readonly.XXXXXX")"
  cleanup_image() {
    local result=$?
    trap - EXIT
    if [[ "$attached" == true ]]; then
      hdiutil detach "$mount" || exit 1
    fi
    if [[ -d "$mount" ]]; then rmdir "$mount" || exit 1; fi
    exit "$result"
  }
  trap cleanup_image EXIT
  hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$image"
  attached=true
  installed="$mount/Taomni.app"
  test -d "$installed" && test ! -L "$installed" || exit 1
  bash "$repo_root/scripts/verify-macos-runtime-paths.sh" "$installed"
  verify_test_fixture_absent "$installed"
  verify_separate_installer "$installed"
  verify_certificate_signature "$installed" "$verification_dir/dmg-cert-"
  verify_companion "$installed/Contents/MacOS/taomni-cli" "$verification_dir/dmg-cli-cert-"
  verify_agent_helper "$installed/Contents/Helpers/taomni-agent-check" "$verification_dir/dmg-agent-cert-"
  cmp "$verification_dir/app-cert-requirement" "$verification_dir/dmg-cert-requirement"
  cmp "$main_executable" "$installed/Contents/MacOS/taomni"
  cmp "$cli_executable" "$installed/Contents/MacOS/taomni-cli"
  cmp "$helper_executable" "$installed/Contents/Helpers/taomni-agent-check"

  if attributes="$(xattr "$installed")"; then
    if grep -Fxq 'com.apple.quarantine' <<<"$attributes"; then quarantine=present; else quarantine=absent; fi
  fi
  spctl --assess --type execute --verbose=4 "$installed" >"$verification_dir/assessment.txt" 2>&1 || assessment=$?
  cat "$verification_dir/assessment.txt"
  if [[ "$notarize" == true ]]; then
    test "$assessment" -eq 0
    grep -Fxq 'source=Notarized Developer ID' "$verification_dir/assessment.txt"
    xcrun stapler validate "$installed"
  fi
  node "$repo_root/scripts/verify-macos-companions.mjs" "$app" "$updater_app" "$installed" \
    "$image" "$image_digest" "$updater_digest" "$expected_arch" "$target_triple" "$verification_dir" \
    "$assessment" "$quarantine" > "$verification_dir/macos-agent-companion.json"
)

if [[ "${TAOMNI_AGENT_SIGNED_CHECK:-}" == 1 && "$signing_mode" != adhoc ]]; then
  images=("$bundle_root"/dmg/*.dmg)
  if [[ "${#images[@]}" != 1 || ! -s "${images[0]}" || ! -f "${images[0]}" || -L "${images[0]}" ]]; then
    echo "Expected exactly one regular macOS disk image." >&2
    exit 1
  fi
  verify_image "${images[0]}"
  output="$repo_root/tauri-artifacts/macos-${target_triple%%-*}"
  mkdir -p "$output"
  cp "$verification_dir/macos-agent-companion.json" "$output/"
fi
