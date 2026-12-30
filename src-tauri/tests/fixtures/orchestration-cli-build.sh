#!/usr/bin/env bash
# Hosted only. Call from src-tauri after recording the native companion hash.
set -euo pipefail
case "$1" in
  windows|macos|linux) platform="$1" ;;
  *) echo "Expected a supported runner platform" >&2; exit 2 ;;
esac
: "${TAOMNI_QA_CLI:?Missing native CLI}"
name="orchestration::cli_install::tests::hosted_cli_release_line_matches_core_without_a_profile_or_stdin"
receipt="../evidence/$platform-delivery-cli.sha256"
log="../evidence/$platform-cli-build.log"

verify_cli() {
  python - "$receipt" <<'PY'
import hashlib, os, sys
from pathlib import Path

path = Path(os.environ["TAOMNI_QA_CLI"])
expected = Path(sys.argv[1]).read_text(encoding="ascii").strip()
if not path.is_absolute() or path.is_symlink() or not path.is_file():
    raise SystemExit("Expected a regular companion at an absolute path")
with path.open("rb") as stream:
    digest = hashlib.sha256()
    for block in iter(lambda: stream.read(1024 * 1024), b""):
        digest.update(block)
if digest.hexdigest() != expected:
    raise SystemExit("CLI changed after its digest was recorded")
PY
}

verify_cli
cargo test --locked --lib "$name" -- --ignored --exact --test-threads=1 2>&1 | tee "$log"
grep -F "test $name ... ok" "$log"
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log"
verify_cli
