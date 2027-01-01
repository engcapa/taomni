#!/usr/bin/env bash
# One file-only run and six separate workspace runs (text, CSV, JSON, TSV, JSON Lines, NDJSON).
set -euo pipefail
log=${1:?expected an offline ACP test log}
test -s "$log"

test "$(grep -Fc 'Offline ACP reviewed two independent file grants and reused both without resending.' "$log")" = 7
test "$(grep -Fc 'Offline ACP received one separately approved workspace group and reused it without retransmission.' "$log")" = 6
test "$(grep -Fc 'Offline ACP received a reviewed source group once and stopped at eight turns.' "$log")" = 6
test "$(grep -Fc 'The original workspace actor received both tables once and required independent table and source consent.' "$log")" = 1
test "$(grep -Fc 'The original workspace actor received both JSON records once and required independent record and source consent.' "$log")" = 1
test "$(grep -Fc 'The original workspace actor received both TSV files once and required independent TSV and source consent.' "$log")" = 1
test "$(grep -Fc 'The original workspace actor received both JSON Lines files once and required independent JSON Lines and source consent.' "$log")" = 1
test "$(grep -Fc 'The original workspace actor received both NDJSON files once and required independent NDJSON and source consent.' "$log")" = 1

# The mixed CSV history is a separate ignored test with two complete
# trials. Count whole lines so a substring or a duplicate cannot pass.
require_once() {
    test "$(awk -v expected="$1" '{sub(/\r$/, ""); if ($0 == expected) n++} END {print n + 0}' "$log")" = 1
}
require_once 'test orchestration::acp_actor::text_hosted::turn_file::orchestration_native_offline_csv_dialects_keep_independent_history ... ok'
require_once 'Offline ACP confirmed quoted CSV before plain CSV with fresh approvals and exact bytes for both groups.'
require_once 'Offline ACP confirmed plain CSV before quoted CSV with fresh approvals and exact bytes for both groups.'
