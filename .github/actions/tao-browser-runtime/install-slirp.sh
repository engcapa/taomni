#!/usr/bin/env bash
set -euo pipefail

# Keep the Jammy ABI and compile natively on both runners. The Jammy dev
# package predates SlirpConfig v4. Do not install a shared runtime on the host.
work="$(mktemp -d "${RUNNER_TEMP:?}/tao-slirp.XXXXXXXX")"
prefix="$work/prefix"
mkdir "$work/source"
archive="$work/libslirp.tar.bz2"
curl --fail --silent --show-error --retry 3 --max-time 120 --proto '=https' \
  --max-filesize 139255 --output "$archive" \
  https://deb.debian.org/debian/pool/main/libs/libslirp/libslirp_4.9.8.orig.tar.bz2
sha256sum --check <<< "f801d68e0d296fea5df3bb450e5462f187d0a0c0ed9de9e49e4293007c012d2d  $archive"
tar -xjf "$archive" -C "$work/source" --strip-components=1
meson setup "$work/build" "$work/source" --buildtype=release \
  --prefix="$prefix" --libdir=lib --default-library=static --wrap-mode=nodownload
meson compile -C "$work/build" -j 4
meson install -C "$work/build" --no-rebuild
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
pkg-config --exact-version=4.9.8 slirp
test "$(pkg-config --variable=libdir slirp)" = "$prefix/lib"
test -s "$prefix/lib/libslirp.a"
echo "PKG_CONFIG_PATH=$PKG_CONFIG_PATH" >> "${GITHUB_ENV:?}"
