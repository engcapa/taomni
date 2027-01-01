#!/usr/bin/env bash
set -euo pipefail

# These upstream downloads verify their SHA-256 before extraction. Having the
# static liblzma development package present enables SquashFUSE's XZ decoder.
bash scripts/common/install-dependencies.sh
grep -q '^LIBS .* = -lsquashfuse -lsquashfuse_ll -lzstd -lz -lfuse3 -lmimalloc$' src/runtime/Makefile
sed -i 's/^LIBS .*$/LIBS = -lsquashfuse -lsquashfuse_ll -llzma -lzstd -lz -lfuse3 -lmimalloc/' src/runtime/Makefile
printf '%s\n' 'https://github.com/AppImage/type2-runtime/commit/fedfad51acc2860b2916a1eef32ba4a500ff31ef#taomni-xz' > src/runtime/version
bash scripts/build-runtime.sh
{
  printf 'upstream=fedfad51acc2860b2916a1eef32ba4a500ff31ef\n'
  printf 'change=enable static liblzma; upstream runtime.c unchanged\n'
  clang --version
  apk info -v | sort
  sha256sum src/runtime/runtime.c out/runtime-$(uname -m)
} > out/build-identity.txt
