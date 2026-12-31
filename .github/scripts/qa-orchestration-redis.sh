#!/usr/bin/env bash
# Verify the isolated TLS fixture and each original CLI claim from src-tauri.
set -euo pipefail

python tests/fixtures/redis-session.py 2>&1 | tee ../evidence/redis-session.log
grep -F 'orchestration_native_redis_acl_exact_keys_and_typed_flag ... ok' ../evidence/redis-session.log
test "$(grep -Fc 'orchestration_native_redis_counter_group_requires_all_exact_values_and_exclusive_authority ... ok' ../evidence/redis-session.log)" -eq 7
for scenario in valid denied missing prefix negative_zero overflow empty; do
  grep -Fx "Redis counter case $scenario" ../evidence/redis-session.log
done
test "$(grep -Fc 'orchestration_native_redis_hash_flags_bound_fields_and_watch_are_required_for_one_claim ... ok' ../evidence/redis-session.log)" -eq 10
for scenario in valid denied broader_acl missing empty oversized trailing untyped wrong_type changed; do
  reads=0
  case "$scenario" in valid) reads=4 ;; untyped) reads=2 ;; esac
  grep -Fx "Verified public hash case $scenario executed $reads HGET" ../evidence/redis-session.log
done
test "$(grep -Fc 'orchestration_native_redis_set_members_requires_a_live_set_unchanged_watch_and_one_bound_cli_claim ... ok' ../evidence/redis-session.log)" -eq 10
for scenario in valid no_match denied broader_acl sibling_acl missing wrong_type changed aba removed; do
  reads=0
  case "$scenario" in valid|no_match) reads=2 ;; esac
  grep -Fx "Verified public set case $scenario executed $reads SMISMEMBER" ../evidence/redis-session.log
done
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/redis-session.log

test "$(grep -Fxc 'test orchestration::worker_sessions::tests::hosted::redis_score_hosted::orchestration_native_redis_scores_one_exact_read_and_one_original_alias_claim ... ok' ../evidence/redis-session.log)" -eq 12
for scenario in one valid eight denied broader_acl sibling_acl missing partial wrong_type fractional overflow underflow; do
  reads=1
  case "$scenario" in one|valid|eight) reads=2 ;; denied|broader_acl|sibling_acl) reads=0 ;; esac
  test "$(grep -Fxc "Verified public scores case $scenario executed $reads ZMSCORE" ../evidence/redis-session.log)" -eq 1
done
