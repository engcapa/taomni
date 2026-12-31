#!/usr/bin/env bash
# Run from src-tauri in the isolated Linux and macOS Core jobs.
set -euo pipefail

run_library_test() {
  case "$RUNNER_OS" in
    Linux) timeout 5m "$@" ;;
    macOS) "$@" ;;
    *) echo "Unexpected platform for the library copy test" >&2; return 1 ;;
  esac
}

name=orchestration::worker_sessions::dev_profiles::tests::copy_tests::hosted::orchestration_native_explicit_library_copy_uses_original_wal_and_cannot_recover_old_authority
evidence="../evidence/$RUNNER_OS-browser-library-copy.log"
run_library_test cargo test --locked --lib "$name" -- --exact --ignored --show-output --test-threads=1 2>&1 | tee "$evidence"
grep -Fqx "test $name ... ok" "$evidence"
grep -Fqx 'library-copy wal=checked source=unchanged duplicate=denied restart=revoked grants=0' "$evidence"
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$evidence"
