#!/usr/bin/env bash
# Linux portable restore rules. Run in src-tauri with the source-matched
# toolchain. Native ACL and process tests run separately on Windows.
set -euo pipefail

cargo test --locked -p taomni-profile-locks --lib r1231_ -- --test-threads=1 2>&1 | tee ../evidence/ordinary-profile-rules.log
grep -Fx 'test profile_inventory::tests::r1231_only_confirmed_shared_read_objects_can_receive_acl_handles ... ok' ../evidence/ordinary-profile-rules.log
grep -Fx 'test profile_inventory::tests::r1231_unchanged_guard_appearance_and_directory_scope_change_the_proof ... ok' ../evidence/ordinary-profile-rules.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/ordinary-profile-rules.log

cargo test --locked -p taomni-profile-locks --lib r566_ -- --test-threads=1 2>&1 | tee ../evidence/agent-committed-journal-rules.log
grep -F 'test result: ok. 6 passed; 0 failed; 0 ignored' ../evidence/agent-committed-journal-rules.log
cargo test --locked -p taomni-profile-locks --lib r596_ -- --test-threads=1 2>&1 | tee ../evidence/agent-partial-rotation-rules.log
grep -F 'test result: ok. 4 passed; 0 failed; 0 ignored' ../evidence/agent-partial-rotation-rules.log
cargo test --locked -p taomni-profile-locks --lib r626_ -- --test-threads=1 2>&1 | tee ../evidence/agent-complete-publication-rules.log
grep -F 'test result: ok. 5 passed; 0 failed; 0 ignored' ../evidence/agent-complete-publication-rules.log
cargo test --locked -p taomni-profile-locks --lib r651_ -- --test-threads=1 2>&1 | tee ../evidence/agent-uncommitted-rules.log
grep -F 'test result: ok. 5 passed; 0 failed; 0 ignored' ../evidence/agent-uncommitted-rules.log
cargo test --locked -p taomni-profile-locks --lib r681_ -- --test-threads=1 2>&1 | tee ../evidence/agent-replaced-rules.log
grep -F 'test result: ok. 6 passed; 0 failed; 0 ignored' ../evidence/agent-replaced-rules.log
cargo test --locked -p taomni-profile-locks --lib r711_ -- --test-threads=1 2>&1 | tee ../evidence/agent-closed-rules.log
grep -F 'test result: ok. 4 passed; 0 failed; 0 ignored' ../evidence/agent-closed-rules.log
grep -Fx 'test committed_journal::tests::closed::r711_closed_parser_requires_the_original_sorted_agent_and_compatibility_roles ... ok' ../evidence/agent-closed-rules.log
grep -Fx 'test committed_journal::tests::closed::r711_closed_parser_rejects_a_guess_based_only_on_count_names_or_the_commit_bit ... ok' ../evidence/agent-closed-rules.log
grep -Fx 'test committed_journal::tests::closed::r711_closed_compatibility_requires_every_numbered_guard_and_no_extra_file ... ok' ../evidence/agent-closed-rules.log
grep -Fx 'test committed_journal::tests::closed::r711_closed_requires_both_full_rotation_sets_including_an_empty_previous_family ... ok' ../evidence/agent-closed-rules.log
cargo test --locked -p taomni-profile-locks --lib r756_ -- --test-threads=1 2>&1 | tee ../evidence/agent-remainder-rules.log
grep -F 'test result: ok. 3 passed; 0 failed; 0 ignored' ../evidence/agent-remainder-rules.log
grep -Fx 'test committed_journal::tests::pending::r756_pending_roles_must_match_the_whole_journal_and_never_a_live_intent ... ok' ../evidence/agent-remainder-rules.log
grep -Fx 'test committed_journal::tests::pending::r756_pending_gate_requires_direct_bounded_unambiguous_primary_evidence ... ok' ../evidence/agent-remainder-rules.log
grep -Fx 'test committed_journal::tests::pending::r756_pending_retains_old_ordinal_and_closed_parser_boundaries ... ok' ../evidence/agent-remainder-rules.log
cargo test --locked -p taomni-profile-locks --lib r786_ -- --test-threads=1 2>&1 | tee ../evidence/companion-remainder-rules.log
grep -F 'test result: ok. 3 passed; 0 failed; 0 ignored' ../evidence/companion-remainder-rules.log
grep -Fx 'test committed_journal::tests::pending::r786_companion_database_is_an_exact_primary_in_the_sorted_closed_original_list ... ok' ../evidence/companion-remainder-rules.log
grep -Fx 'test committed_journal::tests::pending::r786_companion_never_admits_names_outside_the_original_role_set_or_unsorted_primaries ... ok' ../evidence/companion-remainder-rules.log
grep -Fx 'test committed_journal::tests::pending::r786_companion_keeps_the_original_ordinal_generation_and_commit_requirements ... ok' ../evidence/companion-remainder-rules.log
cargo test --locked -p taomni-profile-locks --lib r816_ -- --test-threads=1 2>&1 | tee ../evidence/staged-tail-rules.log
grep -F 'test result: ok. 3 passed; 0 failed; 0 ignored' ../evidence/staged-tail-rules.log
grep -Fx 'test committed_journal::tests::pending::r816_only_multi_primary_direct_commits_have_provable_partial_cleanup_steps ... ok' ../evidence/staged-tail-rules.log
grep -Fx 'test committed_journal::tests::pending::r816_no_whole_cleaned_unknown_or_ambiguous_selection_can_become_a_partial_snapshot ... ok' ../evidence/staged-tail-rules.log
grep -Fx 'test committed_journal::tests::pending::r816_only_the_original_closed_order_can_define_one_remaining_member ... ok' ../evidence/staged-tail-rules.log
cargo test --locked -p taomni-profile-locks --lib r911_ -- --test-threads=1 2>&1 | tee ../evidence/staged-group-rules.log
grep -F 'test result: ok. 3 passed; 0 failed; 0 ignored' ../evidence/staged-group-rules.log
grep -Fx 'test committed_journal::staged_group::tests::r911_an_incomplete_reordered_or_oversized_group_cannot_authorize_a_member ... ok' ../evidence/staged-group-rules.log
grep -Fx 'test committed_journal::staged_group::tests::r911_every_read_sharing_combination_only_permits_one_explicit_change ... ok' ../evidence/staged-group-rules.log
grep -Fx 'test committed_journal::staged_group::tests::r911_only_the_full_two_or_three_primary_package_and_one_original_prefix_can_be_reviewed ... ok' ../evidence/staged-group-rules.log
cargo test --locked -p taomni-profile-locks --lib r961_ -- --test-threads=1 2>&1 | tee ../evidence/staged-ordinal-rules.log
grep -Fx 'test committed_journal::staged_group::tests::r961_pending_ordinal_supports_only_the_real_complete_sets_and_cleanup_prefixes ... ok' ../evidence/staged-ordinal-rules.log
grep -Fx 'test committed_journal::staged_group::tests::r961_ordinal_staging_observation_cannot_implicitly_expand_the_group_write_route ... ok' ../evidence/staged-ordinal-rules.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/staged-ordinal-rules.log
cargo test --locked -p taomni-profile-locks --lib r1051_ -- --test-threads=1 2>&1 | tee ../evidence/staged-copy-rules.log
grep -Fx 'test committed_journal::staged_copies::tests::r1051_published_and_previous_files_keep_the_original_rotation_order_and_exact_budget ... ok' ../evidence/staged-copy-rules.log
grep -Fx 'test committed_journal::staged_copies::tests::r1051_equal_file_names_and_bytes_still_require_one_exact_read_shared_role ... ok' ../evidence/staged-copy-rules.log
grep -F 'test result: ok. 2 passed; 0 failed; 0 ignored' ../evidence/staged-copy-rules.log
cargo test --locked -p taomni-profile-locks --lib r1141_ -- --test-threads=1 2>&1 | tee ../evidence/after-cleanup-copy-rules.log
grep -Fx 'test committed_journal::staged_copies::tests::r1141_after_cleanup_requires_the_exact_original_inventory_and_three_distinct_records ... ok' ../evidence/after-cleanup-copy-rules.log
grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' ../evidence/after-cleanup-copy-rules.log

cargo test --locked -p taomni-profile-locks --lib r1511_ -- --test-threads=1 2>&1 | tee ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_every_active_and_staged_slot_has_one_fixed_position_and_size ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_new_stage_cannot_carry_the_original_phase_or_its_evidence ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_only_the_declared_forward_prefix_can_lose_an_active_sidecar ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_original_inputs_are_independent_of_both_read_shared_witness_groups ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_owner_generation_pins_and_original_counts_bind_a_single_step ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_prefix_rejects_holes_wrong_family_order_and_retained_wal_before_later_replacement ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_refuse_ambiguous_primaries_and_count_only_plans ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_reject_staged_sidecar_foreign_database_or_ordinal_substitution ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_same_bytes_and_name_do_not_authorize_both_input_locations ... ok' ../evidence/uncommitted-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::r1511_saved_numbers_guards_and_old_copy_holes_must_all_match ... ok' ../evidence/uncommitted-input-rules.log
grep -F 'test result: ok. 10 passed; 0 failed; 0 ignored' ../evidence/uncommitted-input-rules.log

cargo test --locked -p taomni-profile-locks --lib r1521_ -- --test-threads=1 2>&1 | tee ../evidence/first-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::first::r1521_distinct_approval_evidence_covers_each_empty_role_and_pinned_sibling ... ok' ../evidence/first-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::first::r1521_empty_first_review_changes_only_one_exact_shared_input_per_new_inventory ... ok' ../evidence/first-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::first::r1521_first_inputs_keep_staged_primary_and_every_saved_guard_bounded ... ok' ../evidence/first-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::first::r1521_first_inputs_preserve_independent_replacement_order_and_original_hash_rules ... ok' ../evidence/first-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::first::r1521_four_recorded_roles_match_only_the_exact_observed_sparse_vector ... ok' ../evidence/first-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::first::r1521_lost_primary_or_lost_entire_prior_family_cannot_switch_to_empty_review ... ok' ../evidence/first-input-rules.log
grep -Fx 'test committed_journal::inputs::tests::first::r1521_occupied_originally_empty_role_is_rejected_for_every_precommit_phase ... ok' ../evidence/first-input-rules.log
grep -F 'test result: ok. 7 passed; 0 failed; 0 ignored' ../evidence/first-input-rules.log

cargo test --locked --lib -- --exact backup::coordination::tests::restart_waits_for_the_existing_reader_before_applying_a_pending_restore backup::generation_tests::legacy_journal_rollback_never_restores_the_previous_profile_generation backup::plugins::restore_tests::missing_or_damaged_safety_copy_never_deletes_readable_uncommitted_data backup::plugins::restore_tests::uncommitted_modular_journal_recovers_old_data_and_keeps_new_generation --test-threads=1 2>&1 | tee ../evidence/restart-evidence-compatibility.log
grep -Fx 'test backup::coordination::tests::restart_waits_for_the_existing_reader_before_applying_a_pending_restore ... ok' ../evidence/restart-evidence-compatibility.log
grep -Fx 'test backup::generation_tests::legacy_journal_rollback_never_restores_the_previous_profile_generation ... ok' ../evidence/restart-evidence-compatibility.log
grep -Fx 'test backup::plugins::restore_tests::missing_or_damaged_safety_copy_never_deletes_readable_uncommitted_data ... ok' ../evidence/restart-evidence-compatibility.log
grep -Fx 'test backup::plugins::restore_tests::uncommitted_modular_journal_recovers_old_data_and_keeps_new_generation ... ok' ../evidence/restart-evidence-compatibility.log
grep -F 'test result: ok. 4 passed; 0 failed; 0 ignored' ../evidence/restart-evidence-compatibility.log
