# Trusted isolated loopback runner only. Inject fixture variables after
# building taomni_lib on the same source SHA. Run from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$TAOMNI_QA_HBASE_FLAGS_DISPOSABLE" = isolated-kerberos
test -d ../evidence
(
    umask 077
    log=../evidence/hbase-public-flags.log
    python3 tests/fixtures/hbase-flags-session.py | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::hbase_flags_cases::orchestration_native_hbase_public_flags_https_kerberos_cancel_and_lock ... ok' "$log")" -eq 16
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 16
    test "$(grep -Fxc 'HBase desktop requested cancellation and did not claim remote termination' "$log")" -eq 1
    test "$(grep -Fxc 'HBase fresh pickup revoked on lock' "$log")" -eq 1
    for event in flags wrong_host wrong_ca wrong_leaf wrong_service wrong_role wrong_cluster changed_table changed_key changed_name changed_order changed_principal proxy bad_proxy after interrupt; do
        test "$(grep -Fxc "Checked HBase public flag authority $event" "$log")" -eq 1
    done
)
