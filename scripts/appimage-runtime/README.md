# XZ-capable AppImage runtime

The Linux core has a 100,000,000-byte installer limit. On the 7319666e5
candidate, XZ/1 MiB compressed the unchanged payload to 94,861,816 bytes;
Zstd level 22 produced 104,684,024 bytes. The distributed type2 runtime
supports zlib/Zstd only, so the original XZ candidate failed its own extraction.

This build uses the exact upstream AppImage/type2-runtime commit
`fedfad51acc2860b2916a1eef32ba4a500ff31ef`, a verified source archive, and a
pinned Alpine 3.21.6 AMD64 base. The xz packages follow that base's
package repository rather than an exact patch pin, which Alpine rotates;
the actual liblzma version is recorded in the build identity. Upstream runtime.c and its Fuse patch remain
unchanged. Adding static liblzma headers/libraries enables SquashFUSE's XZ
decoder; the Makefile links that decoder. Upstream dependency archives retain
their SHA-256 checks. The build runs without signing credentials in its container.

The output retains the upstream license, source reference, archive digest,
compiler/package versions, source hash and runtime hash. The AppImage receipt
binds this runtime to the payload. Before atomic replacement or updater signing,
the gate compares the complete extracted payload, modes and symlinks, then
executes the runtime's own `--appimage-extract` path and verifies file bytes,
file modes, symlink targets and the complete entry set. Upstream runtime
extraction creates directories with its own permissions; SquashFS extraction
checks the preserved directory modes separately.

Actual installed application launch, upgrade and cleanup remain separate hosted
acceptance gates. Unit checks and a successful extraction do not close them.
