# Separate invocation in the existing Linux QA storage step. Keep all
# existing storage-session.py counts and scenarios as an independent run.
set -euo pipefail
(
  umask 077
  test "$GITHUB_ACTIONS" = true
  test "$RUNNER_OS" = Linux
  export TAOMNI_QA_OBJECT_PATHS=versioned-loopback
  log=../evidence/storage-paths.log
  python3 tests/fixtures/storage-session.py | tee "$log"
  test "$(grep -Fxc 'test orchestration::worker_sessions::tests::object_flows::paths::hosted::orchestration_native_storage_versioned_public_paths_are_atomic_and_single_use ... ok' "$log")" -eq 9
  test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 9
  for item in historical wrong_tag forbidden_version mismatch duplicates array extra incomplete after; do
    test "$(grep -Fxc "Verified immutable storage $item" "$log")" -eq 1
  done
)
