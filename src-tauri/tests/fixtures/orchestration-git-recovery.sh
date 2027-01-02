#!/usr/bin/env bash
# Hosted Linux only, from src-tauri with an isolated profile and matching CLI.
set -eo pipefail

timeout 5m cargo test --locked --lib orchestration_native_checkout_reconciliation_preserves_replacements_and_closes_the_original_receipt -- --ignored --test-threads=1 2>&1 | tee ../evidence/checkout-recovery.log
grep -F 'orchestration_native_checkout_reconciliation_preserves_replacements_and_closes_the_original_receipt ... ok' ../evidence/checkout-recovery.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-recovery.log
timeout 5m cargo test --locked --lib orchestration_native_retained_checkout_preserves_a_failed_locked_removal -- --ignored --test-threads=1 2>&1 | tee ../evidence/checkout-retained.log
grep -F 'orchestration_native_retained_checkout_preserves_a_failed_locked_removal ... ok' ../evidence/checkout-retained.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-retained.log
timeout 5m cargo test --locked --lib orchestration_native_retained_tree_keeps_one_original_dirty_publication -- --ignored --test-threads=1 2>&1 | tee ../evidence/checkout-tree.log
grep -F 'orchestration_native_retained_tree_keeps_one_original_dirty_publication ... ok' ../evidence/checkout-tree.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-tree.log
timeout 5m cargo test --locked --lib orchestration_native_staging_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/checkout-staging.log
grep -F 'orchestration_native_staging_protects_unpublished_versions_before_removal_and_after_restart' ../evidence/checkout-staging.log
grep -F 'orchestration_native_staging_preserves_existing_eligible_single_version_cleanup' ../evidence/checkout-staging.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/checkout-staging.log
for outcome in MM AM MD ignored; do
  test "$(grep -Fc "Verified isolated staging hold $outcome" ../evidence/checkout-staging.log)" -eq 1
done
for outcome in working index; do
  test "$(grep -Fc "Verified isolated ordinary cleanup $outcome" ../evidence/checkout-staging.log)" -eq 1
done
timeout 5m cargo test --locked --lib orchestration_native_git_v3_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/checkout-staging-v3.log
grep -F 'orchestration_native_git_v3_hidden_copies_stay_quarantined_and_verifiable' ../evidence/checkout-staging-v3.log
grep -F 'orchestration_native_git_v3_intent_placeholders_do_not_become_staged_blobs' ../evidence/checkout-staging-v3.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/checkout-staging-v3.log
for outcome in hidden missing mixed intent withdrawn; do
  test "$(grep -Fc "Verified Git v3 staging $outcome" ../evidence/checkout-staging-v3.log)" -eq 1
done
timeout 5m cargo test --locked --lib orchestration_native_git_v4_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/checkout-staging-v4.log
grep -F 'orchestration_native_git_v4_prefixes_stay_bound_to_the_original_quarantined_attempt' ../evidence/checkout-staging-v4.log
grep -F 'orchestration_native_git_v4_mixed_entries_preserve_staged_disk_and_placeholder_distinctions' ../evidence/checkout-staging-v4.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/checkout-staging-v4.log
for outcome in ordinary hidden missing mixed intent withdrawn; do
  test "$(grep -Fc "Verified Git v4 staging $outcome" ../evidence/checkout-staging-v4.log)" -eq 1
done
timeout 5m cargo test --locked --lib orchestration_native_git_parallel_conflicts_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/checkout-conflict-parallel.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-conflict-parallel.log
for version in 2 3 4; do
  test "$(grep -Fc "Verified parallel conflict v$version with all 49 stage records and original bytes" ../evidence/checkout-conflict-parallel.log)" -eq 1
done
timeout 5m cargo test --locked --lib orchestration_native_git_parallel_index_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/checkout-staging-parallel.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-staging-parallel.log
for version in 2 3 4; do
  test "$(grep -Fc "Verified original parallel Git v$version offsets and tree" ../evidence/checkout-staging-parallel.log)" -eq 1
done
timeout 8m cargo test --locked --lib orchestration_native_stage_copy_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/stage-copy.log
grep -F 'test result: ok. 3 passed; 0 failed; 0 ignored' ../evidence/stage-copy.log
for version in 2 3 4; do
  grep -F "Verified independent Git v$version public staged copy and restart" ../evidence/stage-copy.log
done
timeout 8m cargo test --locked --lib orchestration_native_conflict_index_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/checkout-conflicts.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/checkout-conflicts.log
for result in 'v2 unmerged stages merge=false' 'v3 unmerged stages merge=false' 'v4 unmerged stages merge=true'; do
  test "$(grep -Fc "Verified Git $result without mutation" ../evidence/checkout-conflicts.log)" -eq 1
done
timeout 8m cargo test --locked --lib orchestration_native_git_replay_ -- --ignored --show-output --test-threads=1 2>&1 | tee ../evidence/checkout-replay.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/checkout-replay.log
for op in 'v2 CHERRY_PICK_HEAD' 'v4 REVERT_HEAD'; do
  test "$(grep -Fc "Verified Git $op conflict comparison, three private sides and replacement refusal" ../evidence/checkout-replay.log)" -eq 1
done
timeout 8m cargo test --locked --lib orchestration_native_conflict_copy_ -- --ignored --show-output --test-threads=1 2>&1 | tee ../evidence/checkout-conflict-copies.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/checkout-conflict-copies.log
for result in 'v2 conflict copies merge=false' 'v3 conflict copies merge=false' 'v4 conflict copies merge=true'; do
  test "$(grep -Fc "Verified Git $result without mutation" ../evidence/checkout-conflict-copies.log)" -eq 1
done
grep -F 'orchestration_native_conflict_copy_preserves_the_three_original_sides_in_git_v2_and_v3 ... ok' ../evidence/checkout-conflict-copies.log
grep -F 'orchestration_native_conflict_copy_rechecks_the_exact_v4_merge_and_refuses_replaced_markers ... ok' ../evidence/checkout-conflict-copies.log
timeout 8m cargo test --locked --lib orchestration_native_private_receipt_ -- --ignored --show-output --test-threads=1 2>&1 | tee ../evidence/checkout-private-receipts.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/checkout-private-receipts.log
grep -F 'orchestration_native_private_receipt_reopens_v2_v3_and_v4_without_rewriting_the_copy ... ok' ../evidence/checkout-private-receipts.log
grep -F 'orchestration_native_private_receipt_registers_each_v4_conflict_side_of_the_original_publication ... ok' ../evidence/checkout-private-receipts.log
for version in 2 3 4; do
  test "$(grep -Fc "Reconciled original Git v$version staged receipt without rewriting the file" ../evidence/checkout-private-receipts.log)" -eq 1
done
test "$(grep -Fc 'Reconciled all three Git v4 conflict receipts without rewriting any file' ../evidence/checkout-private-receipts.log)" -eq 1

timeout 8m cargo test --locked --lib orchestration_native_git_multi_head_review_ -- --ignored --nocapture --test-threads=1 2>&1 | tee ../evidence/checkout-multi-head.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-multi-head.log
test "$(grep -Fc 'Verified Git v4 two incoming heads, three private sides and replacement refusal' ../evidence/checkout-multi-head.log)" -eq 1

timeout 5m cargo test --locked --lib orchestration_native_private_winner_candidate_publication -- --ignored --test-threads=1 2>&1 | tee ../evidence/checkout-winner-candidate.log
grep -F 'orchestration_native_private_winner_candidate_publication ... ok' ../evidence/checkout-winner-candidate.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-winner-candidate.log

timeout 5m cargo test --locked --lib orchestration_native_private_winner_recovery_after_restart -- --ignored --test-threads=1 2>&1 | tee ../evidence/checkout-winner-recovery-restart.log
grep -E '^test ([[:alnum:]_]+::)*orchestration_native_private_winner_recovery_after_restart \.\.\. ok$' ../evidence/checkout-winner-recovery-restart.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/checkout-winner-recovery-restart.log
