#!/usr/bin/env bash
set -euo pipefail
payload="$1"
certificate="$2"
timestamp="$3"
app="$payload/runtime/tao_browser.app"
frameworks="$app/Contents/Frameworks"
framework="$frameworks/Chromium Embedded Framework.framework"
entitlements="$(dirname "$0")/jit.plist"
sign() {
  codesign --force --sign "$certificate" --options runtime "$timestamp" "$@"
}
for library in "$framework"/Libraries/*.dylib; do
  chmod 755 "$library"
  sign "$library"
done
chmod 755 "$framework/Chromium Embedded Framework"
sign "$framework"
for bundle in "$frameworks"/tao_browser*.app "$app"; do
  chmod 755 "$bundle/Contents/MacOS/$(basename "$bundle" .app)"
  sign --entitlements "$entitlements" "$bundle"
  codesign --verify --strict --deep "$bundle"
done
python "$(dirname "$0")/portable.py" index "$MODULE_PLATFORM" "$payload"
