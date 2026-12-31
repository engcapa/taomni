#!/usr/bin/env bash
# Run serially from src-tauri with the original pinned reconnect fixture.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
test -n "$TAOMNI_ORCH_ACP_V2_PIN"
test -d ../evidence

check_tree_recovery() {
    local scenario="$1" log="../evidence/$2.log"
    timeout 5m cargo test --locked --lib "$scenario" -- --ignored --test-threads=1 2>&1 | tee "$log"
    grep -F "$scenario ... ok" "$log"
    grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log"
}

check_tree_recovery orchestration_native_acp_replays_closed_descendants_before_resuming_live_controls acp-reconnect-tree-history
check_tree_recovery orchestration_native_acp_verifies_all_retired_children_before_direct_controls acp-reconnect-tree-root
