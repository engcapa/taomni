#!/usr/bin/env bash
# Called serially from the isolated Linux Core job in src-tauri.
set -euo pipefail

verify_history() {
  local name="$1" log="../evidence/$2.log"
  timeout 5m cargo test --locked --lib "$name" -- --exact --ignored --show-output --test-threads=1 2>&1 | tee "$log"
  grep -Fqx "test $name ... ok" "$log"
  grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$log"
}

verify_history orchestration::history_index::tests::groups::hosted::orchestration_native_history_compare_restart_refuses_pending_and_visible_tickets history-comparison
verify_history orchestration::history_index::tests::groups::sources::hosted::orchestration_native_history_sources_restart_rejects_partial_approvals_and_untrusted_backups history-sources
grep -Fqx 'source-group-restart partial=denied visible=denied grants=ephemeral archived-fts=0' ../evidence/history-sources.log
