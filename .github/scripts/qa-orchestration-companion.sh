#!/usr/bin/env bash
# Hosted runners only. Run in src-tauri after building TAOMNI_QA_CLI.
set -euo pipefail
platform="$1"
case "$platform" in
  linux)
    name=orchestration::cli_install::linux::tests::hosted_linux_companion_permissions_mount_replacement_and_shortcut_removal
    log=../evidence/linux-cli-readiness.log
    ;;
  windows)
    name=orchestration::cli_install::desktop::tests::hosted_windows_sibling_digest_matches_the_pinned_file_and_rejects_replacements
    log=../evidence/windows-cli-file.log
    ;;
  macos)
    name=orchestration::cli_install::desktop::mac::tests::hosted_macos_moved_cli_requires_new_consent_and_rejects_a_substituted_member
    log=../evidence/macos-cli-file.log
    ;;
  *)
    echo 'Expected a supported runner platform' >&2
    exit 2
    ;;
esac

companion_digest() {
  python - <<'PY'
import hashlib
import os

with open(os.environ["TAOMNI_QA_CLI"], "rb") as stream:
    digest = hashlib.sha256()
    for block in iter(lambda: stream.read(1024 * 1024), b""):
        digest.update(block)
    print(digest.hexdigest())
PY
}

receipt="../evidence/$platform-delivery-cli.sha256"
companion_digest > "$receipt"
bash tests/fixtures/orchestration-cli-build.sh "$platform"

run_file_check() {
  if [[ "$platform" == macos ]]; then
    cargo test --locked --lib "$@"
  else
    timeout 5m cargo test --locked --lib "$@"
  fi
}

run_file_check "$name" -- --ignored --exact --test-threads=1 2>&1 | tee "$log"
grep -Fx "test $name ... ok" "$log"
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log"
companion_digest | cmp - "$receipt"
