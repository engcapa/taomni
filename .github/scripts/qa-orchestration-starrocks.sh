# Trusted isolated loopback runner only. Inject fixture variables after
# building taomni_lib on the same source SHA. Run from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$TAOMNI_QA_STARROCKS_DISPOSABLE" = isolated-https
test -d ../evidence
(
    umask 077
    log=../evidence/starrocks-metadata.log
    python3 tests/fixtures/starrocks-session.py | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::starrocks_cases::orchestration_native_starrocks_https_authority_and_disconnect ... ok' "$log")" -eq 15
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 15
    test "$(grep -Fxc 'StarRocks connection closed without claiming server cancellation and fresh pickup revoked on lock' "$log")" -eq 1
    for event in columns wrong_host wrong_leaf wrong_ca wrong_release wrong_reader_host wrong_table wrong_type wrong_nullable missing_column wide implicit proxy bad_proxy after; do
        test "$(grep -Fxc "Checked StarRocks column authority $event" "$log")" -eq 1
    done
)
