# Trusted isolated loopback runner only. Inject fixture variables after
# building taomni_lib on the same source SHA. Run from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$TAOMNI_QA_CLICKHOUSE_DISPOSABLE" = isolated-https
test -d ../evidence
(
    umask 077
    log=../evidence/clickhouse-metadata.log
    python3 tests/fixtures/clickhouse-session.py | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::clickhouse_cases::orchestration_native_clickhouse_https_authority_and_exact_query_cancel ... ok' "$log")" -eq 16
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 16
    test "$(grep -Fxc 'ClickHouse exact HTTP query cancelled before timeout and fresh pickup revoked on lock' "$log")" -eq 1
    for event in columns wrong_host wrong_leaf wrong_ca wrong_release wrong_profile wrong_server wrong_database wrong_table wrong_revision wrong_type missing_column wide proxy bad_proxy after; do
        test "$(grep -Fxc "Checked ClickHouse column authority $event" "$log")" -eq 1
    done
)
