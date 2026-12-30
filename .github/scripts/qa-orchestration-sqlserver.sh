# Trusted isolated loopback runner only. Inject fixture variables after
# building taomni_lib on the same source SHA. Run from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$TAOMNI_QA_SQLSERVER_DISPOSABLE" = isolated-tds
test -d ../evidence
(
    umask 077
    log=../evidence/sqlserver-metadata.log
    python3 tests/fixtures/sqlserver-session.py | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::sqlserver_cases::orchestration_native_sqlserver_bound_columns_tds_socket_cancel_and_lock ... ok' "$log")" -eq 20
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 20
    test "$(grep -Fxc 'SQL Server socket closed without claiming remote termination and fresh pickup revoked on lock' "$log")" -eq 1
    for event in columns wrong_host wrong_ca wrong_sid wrong_server wrong_broker wrong_database_id wrong_release wrong_table wrong_object_id wrong_modified wrong_type wrong_nullable missing_column wide inherited invalid_password proxy bad_proxy after; do
        test "$(grep -Fxc "Checked SQL Server column authority $event" "$log")" -eq 1
    done
)
