# Hosted Linux only. The existing MySQL fixture remains independently required.
# Run from src-tauri on a non-root GitHub-hosted Ubuntu 24.04 x86_64 QA runner.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test "$(uname -m)" = x86_64
test "$(id -u)" != 0
test -d "$RUNNER_TEMP" && test -d ../evidence
(
    umask 077
    bundle="$(mktemp -d "$RUNNER_TEMP/taomni-maria.XXXXXXXX")"
    trap 'rm -rf -- "$bundle"' EXIT
    (
        cd "$bundle"
        # No daemon or package installation, no changes to system MySQL.
        apt-get download mariadb-server-core mariadb-server mariadb-client-core mariadb-client \
            mariadb-common libmariadb3 liburing2 libaio1t64 libnuma1 libpmem1
        mkdir tool
        for archive in ./*.deb; do
            dpkg-deb -x "$archive" tool
        done
    )
    log=../evidence/mariadb-session.log
    TAOMNI_QA_MARIA_HOME="$bundle/tool/usr" python tests/fixtures/mariadb-session.py 2>&1 | tee "$log"
    test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::maria_cases::orchestration_native_mariadb_separate_column_authority_identity_and_query_id_cancel ... ok' "$log")" -eq 16
    test "$(grep -Fc 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log")" -eq 16
    test "$(grep -Fxc 'MariaDB loopback TLS role denied hidden column and INSERT' "$log")" -eq 1
    test "$(grep -Fxc 'MariaDB original query interrupted by ID, followed by fresh read and denied stale pickup' "$log")" -eq 1
    for event in columns wrong_id wrong_uid wrong_tag wrong_time changed_version column write table role another lost_column invisible replacement new public; do
        test "$(grep -Fxc "Checked MariaDB column authority $event" "$log")" -eq 1
    done
)
