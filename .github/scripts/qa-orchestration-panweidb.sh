# Trusted licensed loopback runner only. Inject fixture variables after
# building taomni_lib on the same source SHA. Run from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$TAOMNI_QA_PANWEI_DISPOSABLE" = licensed-loopback
test -d ../evidence
(
    umask 077
    log=../evidence/panwei-metadata.log
    python3 tests/fixtures/panweidb-session.py | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::panwei_cases::orchestration_native_panwei_strict_tls_release_authority_and_exact_backend_cancel ... ok' "$log")" -eq 14
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 14
    test "$(grep -Fxc 'PanWeiDB original backend cancelled before timeout and fresh pickup revoked on lock' "$log")" -eq 1
    for event in columns wrong_host wrong_leaf wrong_ca wrong_release wrong_role wrong_database wrong_schema wrong_table wrong_node wrong_number missing_column wide after; do
        test "$(grep -Fxc "Checked PanWeiDB column authority $event" "$log")" -eq 1
    done
)
