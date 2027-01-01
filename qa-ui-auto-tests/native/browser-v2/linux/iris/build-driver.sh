#!/bin/bash
# Local non-root QA only. Supply the upstream archive and an unused directory.
set -euo pipefail
umask 077
test "$(id -u)" -gt 0
here=$(cd "$(dirname "$0")" && pwd)
archive=$(realpath -e "$1")
test "$(sha256sum "$archive" | cut -d' ' -f1)" = 097842f3e49d996868b38688db87b006f7d4541e93ce86d2f341d8b3e7be7c93
mkdir -m700 "$2"
cd "$2"
tar -xJf "$archive" --no-same-owner
patch -d mesa-25.2.8 -p1 --fuzz=0 <"$here/defer-compiler.patch"
meson setup out mesa-25.2.8 --prefix="$PWD/driver" --libdir=lib --buildtype=release \
  -Doptimization=1 -Dgallium-drivers=iris -Dvulkan-drivers= -Dplatforms= -Dglx=disabled \
  -Degl=enabled -Dgbm=enabled -Dllvm=enabled -Dglvnd=enabled -Dbuild-tests=false \
  -Dgallium-va=disabled -Dgallium-vdpau=disabled -Dvideo-codecs= -Dlibunwind=disabled \
  -Dgallium-rusticl=false -Dshared-glapi=enabled
ninja -C out -j6
# Retain the relative RUNPATH from the build tree. No system installation,
# loader injection, or replacement of an installed Mesa image.
mkdir -p iris/egl iris/gallium/targets/dri iris/gbm
install -m500 out/src/egl/libEGL_mesa.so.0.0.0 iris/egl/
install -m500 out/src/gallium/targets/dri/libgallium-25.2.8.so iris/gallium/targets/dri/
install -m500 out/src/gbm/libgbm.so.1.0.0 iris/gbm/libgbm.so.1
echo '{"file_format_version":"1.0.0","ICD":{"library_path":"/opt/iris/egl/libEGL_mesa.so.0.0.0"}}' >iris/mesa.json
