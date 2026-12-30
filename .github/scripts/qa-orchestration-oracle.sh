# Trusted isolated loopback runner only. Inject fixture variables after
# building taomni_lib on the same source SHA. Run from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$TAOMNI_QA_ORACLE_DISPOSABLE" = isolated-tcps
test -d ../evidence
(
    umask 077
    log=../evidence/oracle-metadata.log
    python3 tests/fixtures/oracle-session.py | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::oracle_cases::orchestration_native_oracle_bound_metadata_https_tcps_cancel_and_lock ... ok' "$log")" -eq 18
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 18
    test "$(grep -Fxc 'Oracle desktop cancelled without claiming remote termination and fresh pickup revoked on lock' "$log")" -eq 1
    for event in columns wrong_host wrong_ca wrong_leaf wrong_service wrong_role wrong_pdb wrong_release changed_table changed_type changed_nullable changed_order changed_user changed_object changed_stamp proxy bad_proxy after; do
        test "$(grep -Fxc "Checked Oracle column authority $event" "$log")" -eq 1
    done
)
