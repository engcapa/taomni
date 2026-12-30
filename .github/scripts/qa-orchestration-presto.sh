# Trusted isolated loopback runner only. Inject fixture variables after
# building taomni_lib on the same source SHA. Run from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$TAOMNI_QA_PRESTO_DISPOSABLE" = isolated-https
test -d ../evidence
(
    umask 077
    log=../evidence/presto-metadata.log
    python3 tests/fixtures/presto-session.py | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::presto_cases::orchestration_native_presto_transaction_cancel_rollback_and_hive_metadata ... ok' "$log")" -eq 15
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 15
    test "$(grep -Fxc 'PrestoDB DELETE acknowledged without claiming server termination and fresh pickup revoked on lock' "$log")" -eq 1
    for event in columns wrong_host wrong_leaf wrong_ca wrong_table wrong_node wrong_type wrong_nullable missing_column wide inherited invalid_password proxy bad_proxy after; do
        test "$(grep -Fxc "Checked PrestoDB column authority $event" "$log")" -eq 1
    done
)
