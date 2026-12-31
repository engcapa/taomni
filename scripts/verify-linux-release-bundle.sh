#!/usr/bin/env bash
set -euo pipefail
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
verifier="$repo/scripts/verify_linux_companions.py"
export LC_ALL=C
python3 -B -m unittest discover -s "$repo/scripts" -p test_verify_linux_companions.py
bundle="${1:-src-tauri/target/release/bundle}"
shopt -s nullglob
deb=("$bundle"/deb/*.deb)
rpm=("$bundle"/rpm/*.rpm)
image=("$bundle"/appimage/*.AppImage)
if (( ${#deb[@]} != 1 || ${#rpm[@]} != 1 || ${#image[@]} != 1 )); then
  echo "Expected one Debian, RPM and AppImage package in $bundle" >&2
  exit 1
fi
for package in "${deb[0]}" "${rpm[0]}" "${image[0]}"; do
  bytes="$(stat -c %s "$package")"
  if (( bytes > 100000000 )); then
    echo "Core package $package is $bytes bytes; limit is 100000000" >&2
    exit 1
  fi
done

work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
# Inspect original file types and modes. Never unpack an archive path directly.
dpkg-deb --fsys-tarfile "${deb[0]}" |
  python3 -B "$verifier" extract "$work/deb" > "$work/deb.files"
rpm -qpl "${rpm[0]}" > "$work/rpm.files"
rpm2cpio "${rpm[0]}" | bsdtar -cf - --format pax @- |
  python3 -B "$verifier" extract "$work/rpm" >> "$work/rpm.files"
image_path="$(realpath "${image[0]}")"
(cd "$work" && "$image_path" --appimage-extract > /dev/null)
find "$work/squashfs-root" -printf '%P\n' > "$work/appimage.files"

for format in deb rpm appimage; do
  files="$work/$format.files"
  if ! grep -Eq '(^|/)usr/bin/taomni$' "$files"; then
    echo "The $format package is missing usr/bin/taomni" >&2
    exit 1
  fi
  if ! grep -Eq '(^|/)usr/bin/taomni-cli$' "$files"; then
    echo "The $format package is missing usr/bin/taomni-cli" >&2
    exit 1
  fi
  if grep -E '(^|/)acp-fake-agent$' "$files"; then
    echo "The $format package contains the ACP integration test fixture" >&2
    exit 1
  fi
  if grep -E '(^|/)xray$' "$files"; then
    echo "The $format core package contains SocksCap's Xray executable" >&2
    exit 1
  fi
  if grep -E '(^|/)taomni-sockscap-trace-launcher$' "$files"; then
    echo "The $format core package contains the SocksCap module trace launcher" >&2
    exit 1
  fi
  if grep -Ei '(^|/)(plugins|taoffice-(pdf|excel|word|project|video|ppt|visio|image))(/|$)' "$files"; then
    echo "The $format core package contains independently delivered module files" >&2
    exit 1
  fi
  echo "Verified $format core installer contents"
done

# glibc baseline: the core is built on Ubuntu 22.04 (glibc 2.35) and must not
# require a newer glibc than the oldest supported distribution provides.
glibc_baseline="${TAOMNI_GLIBC_BASELINE:-2.35}"
for name in taomni taomni-cli; do
  binary="$work/squashfs-root/usr/bin/$name"
  if [[ ! -f "$binary" || -L "$binary" || ! -x "$binary" ]]; then
    echo "Expected a regular executable $name" >&2
    exit 1
  fi
  sha256sum "$binary"
  objdump -T "$binary" > "$work/$name.symbols"
  max_glibc="$(grep -oE 'GLIBC_[0-9]+\.[0-9]+(\.[0-9]+)?' "$work/$name.symbols" | sed 's/^GLIBC_//' | sort -Vu | tail -1)"
  if [ "$(printf '%s\n%s\n' "$glibc_baseline" "$max_glibc" | sort -V | tail -1)" != "$glibc_baseline" ]; then
    echo "$name requires GLIBC_$max_glibc, above the $glibc_baseline baseline" >&2
    exit 1
  fi
  echo "$name max GLIBC symbol version is $max_glibc (baseline $glibc_baseline)"
done

# Keep the source-bound inventory with the existing Linux evidence artifact.
# Installer and updater checks continue to operate on the original packages.
evidence=()
if [[ "${GITHUB_ACTIONS:-}" == true ]]; then
  evidence=(--receipt "$repo/linux-appimage-runtime/agent-companion.json")
fi
python3 -B "$verifier" verify "$work" --repo "$repo" \
  --deb "${deb[0]}" --rpm "${rpm[0]}" --appimage "$image_path" "${evidence[@]}"
