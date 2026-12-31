#!/usr/bin/env bash
# Run from src-tauri on the isolated Windows worker, after building its matching CLI.
set -eo pipefail

timeout 5m cargo test --locked -p taomni-cli --test windows_safety_copy -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-safety-copy.log
grep -F 'windows_cli_applies_only_the_fresh_agent_safety_review ... ok' ../evidence/windows-cli-safety-copy.log
grep -F 'windows_cli_ordinary_review_rejects_scope_switch_and_new_private_companions ... ok' ../evidence/windows-cli-safety-copy.log
grep -E 'test result: ok\. 2 passed; 0 failed; 0 ignored' ../evidence/windows-cli-safety-copy.log
cargo test --locked --lib native_agent_restore_rechecks_a_reviewed_safety_copy_before_staging -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-restore-safety-review.log
grep -F 'native_agent_restore_rechecks_a_reviewed_safety_copy_before_staging ... ok' ../evidence/windows-restore-safety-review.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-restore-safety-review.log
timeout 5m cargo test --locked -p taomni-cli --test windows_agent_staging -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-staging.log
grep -F 'windows_cli_protects_only_the_reviewed_agent_staging_branch ... ok' ../evidence/windows-cli-staging.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-staging.log
timeout 5m cargo test --locked --lib native_agent_staging_requires_private_reapproval_before_resuming_an_archive -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-agent-staging.log
grep -F 'native_agent_staging_requires_private_reapproval_before_resuming_an_archive ... ok' ../evidence/windows-agent-staging.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-agent-staging.log
timeout 5m cargo test --locked -p taomni-cli --test windows_previous_agent -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-previous.log
grep -F 'windows_cli_protects_one_canonical_previous_agent_generation ... ok' ../evidence/windows-cli-previous.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-previous.log
timeout 5m cargo test --locked -p taomni-cli --test windows_restore_parent -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-parent.log
grep -F 'windows_cli_checks_the_selected_restore_parent_after_interruption ... ok' ../evidence/windows-cli-parent.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-parent.log
timeout 5m cargo test --locked -p taomni-cli --test windows_journal_member -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-journal.log
grep -F 'windows_cli_changes_only_one_reviewed_journal_member_and_requires_fresh_sibling_consent ... ok' ../evidence/windows-cli-journal.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-journal.log
timeout 5m cargo test --locked --lib native_agent_committed_ordinal_permissions_unblock_only_the_original_restart -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-committed-journal.log
grep -F 'native_agent_committed_ordinal_permissions_unblock_only_the_original_restart ... ok' ../evidence/windows-committed-journal.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-committed-journal.log
timeout 5m cargo test --locked -p taomni-cli --test windows_original_copies -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-original-copies.log
grep -F 'windows_cli_original_backup_protection_requires_the_declared_phase_and_current_rolling_file ... ok' ../evidence/windows-cli-original-copies.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-original-copies.log
timeout 5m cargo test --locked -p taomni-cli --test windows_rotating_member -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-partial-rotation.log
grep -F 'windows_cli_requires_the_original_journal_and_same_rotation_step_for_each_private_ordinal ... ok' ../evidence/windows-cli-partial-rotation.log
grep -F 'windows_cli_rotating_copy_pins_the_only_sidecar_without_authorizing_primary_or_numbered_files ... ok' ../evidence/windows-cli-partial-rotation.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/windows-cli-partial-rotation.log
timeout 5m cargo test --locked --lib native_agent_partial_rotation_preserves_the_original_generation_and_resumes_once_after_review -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-partial-rotation.log
grep -F 'native_agent_partial_rotation_preserves_the_original_generation_and_resumes_once_after_review ... ok' ../evidence/windows-partial-rotation.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-partial-rotation.log
timeout 5m cargo test --locked -p taomni-cli --test windows_published_member -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-complete-publication.log
grep -F 'windows_cli_complete_publication_needs_both_counts_and_one_fresh_ordinal_approval ... ok' ../evidence/windows-cli-complete-publication.log
grep -F 'windows_cli_published_copy_keeps_original_intent_and_does_not_authorize_numbered_cleanup ... ok' ../evidence/windows-cli-complete-publication.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/windows-cli-complete-publication.log
timeout 5m cargo test --locked --lib native_agent_finished_publication_rechecks_all_original_evidence_across_both_restart_boundaries -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-complete-publication.log
grep -F 'native_agent_finished_publication_rechecks_all_original_evidence_across_both_restart_boundaries ... ok' ../evidence/windows-complete-publication.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-complete-publication.log
timeout 5m cargo test --locked -p taomni-cli --test windows_uncommitted_member -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-uncommitted.log
grep -F 'windows_cli_uncommitted_member_rechecks_current_contents_before_each_independent_decision ... ok' ../evidence/windows-cli-uncommitted.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-uncommitted.log
timeout 5m cargo test --locked --lib native_agent_uncommitted_rollback_only_accepts_unchanged_active_files_before_a_normal_restart -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-uncommitted-rollback.log
grep -F 'native_agent_uncommitted_rollback_only_accepts_unchanged_active_files_before_a_normal_restart ... ok' ../evidence/windows-uncommitted-rollback.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-uncommitted-rollback.log
timeout 5m cargo test --locked -p taomni-cli --test windows_replaced_member -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-replaced.log
grep -F 'windows_cli_replaced_member_requires_unique_forward_evidence_and_does_not_resume_the_restore ... ok' ../evidence/windows-cli-replaced.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-replaced.log
timeout 5m cargo test --locked --lib native_agent_replaced_ordinal_keeps_each_original_manifest_order_until_a_normal_rollback -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-replaced-rollback.log
grep -F 'native_agent_replaced_ordinal_keeps_each_original_manifest_order_until_a_normal_rollback ... ok' ../evidence/windows-replaced-rollback.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-replaced-rollback.log
timeout 5m cargo test --locked -p taomni-cli --test windows_closed_member -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-closed.log
grep -F 'windows_cli_closed_members_require_the_independent_hash_and_never_authorize_restart ... ok' ../evidence/windows-cli-closed.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-closed.log
timeout 5m cargo test --locked -p taomni-cli --test windows_staged_remainder -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-remainder.log
grep -F 'windows_cli_staged_remainder_requires_original_pair_and_only_changes_the_staged_agent_acl ... ok' ../evidence/windows-cli-remainder.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-remainder.log
timeout 5m cargo test --locked -p taomni-cli --test windows_staged_companion -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-companion.log
grep -F 'windows_cli_pending_companions_never_accept_the_other_database_or_an_agent_decision ... ok' ../evidence/windows-cli-companion.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-companion.log
timeout 5m cargo test --locked -p taomni-cli --test windows_staged_tail -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-tail.log
grep -F 'windows_cli_pending_tail_binds_the_selected_file_and_completed_prefix_without_moving_other_objects ... ok' ../evidence/windows-cli-tail.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-cli-tail.log
timeout 5m cargo test --locked -p taomni-cli --test windows_staged_group -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-group.log
grep -F 'windows_cli_pending_group_binds_all_three_primaries_then_protects_one_at_a_time ... ok' ../evidence/windows-cli-group.log
grep -F 'windows_cli_pending_group_needs_a_distinct_independent_proof_for_the_two_remaining_primaries ... ok' ../evidence/windows-cli-group.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/windows-cli-group.log
timeout 5m cargo test --locked -p taomni-cli --test windows_staged_ordinal -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-cli-ordinal.log
grep -F 'windows_cli_pending_ordinal_requires_a_fresh_independent_review_without_changing_staging ... ok' ../evidence/windows-cli-ordinal.log
grep -F 'windows_cli_pending_ordinal_rechecks_the_exact_receipt_after_each_authorized_prefix ... ok' ../evidence/windows-cli-ordinal.log
grep -F 'windows_cli_pending_copies_protect_only_one_exact_published_agent_role ... ok' ../evidence/windows-cli-ordinal.log
grep -F 'windows_cli_pending_copies_require_the_original_prefix_proof_and_current_snapshot ... ok' ../evidence/windows-cli-ordinal.log
grep -F 'windows_cli_cleaned_copies_accept_one_complete_receipt_and_refuse_its_replay ... ok' ../evidence/windows-cli-ordinal.log
grep -F 'windows_cli_cleaned_copies_reject_identical_replacements_across_processes ... ok' ../evidence/windows-cli-ordinal.log
grep -F 'test result: ok. 6 passed; 0 failed; 0 ignored' ../evidence/windows-cli-ordinal.log
for scenario in native_cleaned_copies_stop_before_generation_then_require_a_fresh_review_for_each_family native_pending_copies_require_both_generations_before_an_ordinal_and_staged_approval native_pending_ordinal_restart_waits_for_the_original_member_and_each_staged_approval native_agent_after_cleanup_uses_the_original_commit_record_without_reissuing_it native_agent_commit_record_never_overwrites_an_existing_receipt_or_creates_a_backup_root native_agent_staged_remainder_preserves_both_records_and_protects_only_after_owner_review native_agent_private_pending_restart_does_not_require_digests_or_all_original_staging_files native_agent_unknown_stage_history_never_causes_a_new_witness_or_cleanup_on_restart native_pending_other_databases_require_the_original_pair_and_only_the_selected_primary_changes native_pending_companion_does_not_repair_a_partial_package_or_two_shared_roles native_pending_tail_requires_the_actual_order_and_three_records_before_a_single_owner_change native_pending_tail_normal_cleanup_never_keeps_a_private_package_or_uses_a_record_on_restart native_pending_tail_collisions_leave_preexisting_records_and_the_committed_data_untouched native_pending_group_requires_each_staged_primary_to_be_private_before_a_normal_restart; do
  logfile="../evidence/windows-$scenario.log"
  timeout 5m cargo test --locked --lib "$scenario" -- --ignored --test-threads=1 2>&1 | tee "$logfile"
  grep -F "$scenario ... ok" "$logfile"
  grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' "$logfile"
done
timeout 5m cargo test --locked --lib native_previous_agent_lists_only_retired_generations_after_restart_rotation -- --ignored --test-threads=1 2>&1 | tee ../evidence/windows-previous-rotation.log
grep -F 'native_previous_agent_lists_only_retired_generations_after_restart_rotation ... ok' ../evidence/windows-previous-rotation.log
grep -E 'test result: ok\. 1 passed; 0 failed; 0 ignored' ../evidence/windows-previous-rotation.log

timeout 5m cargo test --locked -p taomni-profile-locks --lib windows_private_files::tests::journal_member_tests::input_tests::native_uncommitted_inputs_bind_removed_slots_without_accepting_commit_or_a_later_family_first -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-uncommitted-input-1.log
grep -Fx 'test windows_private_files::tests::journal_member_tests::input_tests::native_uncommitted_inputs_bind_removed_slots_without_accepting_commit_or_a_later_family_first ... ok' ../evidence/windows-uncommitted-input-1.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-uncommitted-input-1.log
timeout 5m cargo test --locked -p taomni-profile-locks --lib windows_private_files::tests::journal_member_tests::input_tests::native_uncommitted_inputs_deny_missing_records_changed_generation_and_writable_or_replaced_peers -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-uncommitted-input-2.log
grep -Fx 'test windows_private_files::tests::journal_member_tests::input_tests::native_uncommitted_inputs_deny_missing_records_changed_generation_and_writable_or_replaced_peers ... ok' ../evidence/windows-uncommitted-input-2.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-uncommitted-input-2.log
timeout 5m cargo test --locked -p taomni-profile-locks --lib windows_private_files::tests::journal_member_tests::input_tests::native_uncommitted_inputs_narrow_one_verified_location_then_require_fresh_rolling_consent -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-uncommitted-input-3.log
grep -Fx 'test windows_private_files::tests::journal_member_tests::input_tests::native_uncommitted_inputs_narrow_one_verified_location_then_require_fresh_rolling_consent ... ok' ../evidence/windows-uncommitted-input-3.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-uncommitted-input-3.log
timeout 5m cargo test --locked -p taomni-cli --test windows_uncommitted_inputs windows_cli_uncommitted_input_requires_the_matching_role_and_never_reuses_a_stale_snapshot -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-uncommitted-input-4.log
grep -Fx 'test windows_cli_uncommitted_input_requires_the_matching_role_and_never_reuses_a_stale_snapshot ... ok' ../evidence/windows-uncommitted-input-4.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-uncommitted-input-4.log

timeout 5m cargo test --locked --lib backup::restore::journal::agent_tests::journal_member::first_input::native_agent_first_input_never_rebinds_unverified_originals_or_cleans_a_shared_stage -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-first-input-1.log
grep -Fx 'test backup::restore::journal::agent_tests::journal_member::first_input::native_agent_first_input_never_rebinds_unverified_originals_or_cleans_a_shared_stage ... ok' ../evidence/windows-first-input-1.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-first-input-1.log
timeout 5m cargo test --locked --lib backup::restore::journal::agent_tests::journal_member::first_input::native_agent_first_input_only_the_verified_staged_role_unblocks_a_normal_rollback -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-first-input-2.log
grep -Fx 'test backup::restore::journal::agent_tests::journal_member::first_input::native_agent_first_input_only_the_verified_staged_role_unblocks_a_normal_rollback ... ok' ../evidence/windows-first-input-2.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-first-input-2.log
timeout 5m cargo test --locked -p taomni-profile-locks --lib windows_private_files::tests::journal_member_tests::input_tests::first::native_first_inputs_bind_each_active_or_staged_file_without_creating_a_rolling_member -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-first-input-3.log
grep -Fx 'test windows_private_files::tests::journal_member_tests::input_tests::first::native_first_inputs_bind_each_active_or_staged_file_without_creating_a_rolling_member ... ok' ../evidence/windows-first-input-3.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-first-input-3.log
timeout 5m cargo test --locked -p taomni-profile-locks --lib windows_private_files::tests::journal_member_tests::input_tests::first::native_first_inputs_never_reconstruct_original_absence_from_a_modified_live_directory -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-first-input-4.log
grep -Fx 'test windows_private_files::tests::journal_member_tests::input_tests::first::native_first_inputs_never_reconstruct_original_absence_from_a_modified_live_directory ... ok' ../evidence/windows-first-input-4.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-first-input-4.log
timeout 5m cargo test --locked -p taomni-cli --test windows_uncommitted_inputs first::windows_cli_first_input_needs_explicit_original_absence_and_a_fresh_per_role_consent -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-first-input-5.log
grep -Fx 'test first::windows_cli_first_input_needs_explicit_original_absence_and_a_fresh_per_role_consent ... ok' ../evidence/windows-first-input-5.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-first-input-5.log

timeout 5m cargo test --locked --lib backup::restore::journal::agent_tests::journal_member::restart::native_agent_before_rebinding_every_numbered_copy_needs_its_original_bytes -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-restart-evidence-1.log
grep -Fx 'test backup::restore::journal::agent_tests::journal_member::restart::native_agent_before_rebinding_every_numbered_copy_needs_its_original_bytes ... ok' ../evidence/windows-restart-evidence-1.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-restart-evidence-1.log
timeout 5m cargo test --locked --lib backup::restore::journal::agent_tests::journal_member::restart::native_agent_rollback_inventory_and_private_controls_block_restart_without_cleanup -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-restart-evidence-2.log
grep -Fx 'test backup::restore::journal::agent_tests::journal_member::restart::native_agent_rollback_inventory_and_private_controls_block_restart_without_cleanup ... ok' ../evidence/windows-restart-evidence-2.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-restart-evidence-2.log
timeout 5m cargo test --locked -p taomni-profile-locks --lib windows_private_files::tests::journal_member_tests::restart::native_restart_identity_requires_the_same_exact_private_name_object_and_parent -- --exact --ignored --test-threads=1 2>&1 | tee ../evidence/windows-restart-evidence-3.log
grep -Fx 'test windows_private_files::tests::journal_member_tests::restart::native_restart_identity_requires_the_same_exact_private_name_object_and_parent ... ok' ../evidence/windows-restart-evidence-3.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/windows-restart-evidence-3.log
