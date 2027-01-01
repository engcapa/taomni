#!/usr/bin/env bash
# One file-only run and four separate workspace runs (text, CSV, JSON, TSV).
set -euo pipefail
log=${1:?expected an offline ACP test log}
test -s "$log"

test "$(grep -Fc 'Offline ACP reviewed two independent file grants and reused both without resending.' "$log")" = 5
test "$(grep -Fc 'Offline ACP received one separately approved workspace group and reused it without retransmission.' "$log")" = 4
test "$(grep -Fc 'Offline ACP received a reviewed source group once and stopped at eight turns.' "$log")" = 4
test "$(grep -Fc 'The original workspace actor received both tables once and required independent table and source consent.' "$log")" = 1
test "$(grep -Fc 'The original workspace actor received both JSON records once and required independent record and source consent.' "$log")" = 1
test "$(grep -Fc 'The original workspace actor received both TSV files once and required independent TSV and source consent.' "$log")" = 1
