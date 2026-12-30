use super::*;

#[test]
fn r911_group_refusal_only_points_to_a_fresh_offline_preview_with_all_original_records() {
    let message = check(
        true,
        true,
        || Ok(false),
        || Ok(true),
        || Err("case-secret".into()),
    )
    .unwrap_err();
    for expected in [
        "--staged-group <primary> <id>",
        "--staged-files <original-count>",
        "--cleared 0",
        "--cleared 1",
        "Notes alone was removed first",
        "independent --tail-sha256",
        "both original records",
        "Review every member again",
        "unknown or writable",
    ] {
        assert!(message.contains(expected), "{expected}");
    }
    for hidden in [
        "case-secret",
        "--protect-",
        "--confirm-review",
        "--verified-all-members",
    ] {
        assert!(!message.contains(hidden));
    }
    assert_eq!(
        check(true, true, || Ok(false), || Ok(true), || Ok(())),
        Ok(())
    );
}

#[test]
fn r816_stage_tail_receipts_are_fixed_distinct_and_never_selectable_as_backups() {
    let id = "1aa8a656-42f7-4cd1-bfff-175efe93ad05";
    let value = [19u8; 32];
    let full = receipt(id, value).unwrap();
    for n in [1, 2] {
        let (name, contents) = tail_record(id, n, value).unwrap();
        assert_eq!(name, format!("agent-stage-tail-{id}-{n}.sha256"));
        assert_ne!(name, full.0);
        assert_eq!(contents, full.1);
        assert!(name.ends_with(".sha256"));
    }
    for n in [0, 3, usize::MAX] {
        assert!(tail_record(id, n, value).is_none());
    }
    assert!(tail_record(id, 1, [0; 32]).is_none());
    for other in [id.to_uppercase(), format!("../{id}"), format!("{id}-1")] {
        assert!(tail_record(&other, 1, value).is_none());
    }
    for marker in [
        "--staged-tail",
        "--tail-sha256",
        "--cleared",
        "two independently",
    ] {
        assert!(BLOCKED.contains(marker));
    }
}

#[test]
fn r1051_any_shared_agent_copy_stops_the_restart_before_rewriting_the_source_record() {
    let mut seen = Vec::new();
    check_family(|name| {
        seen.push(name.to_owned());
        Ok(false)
    })
    .unwrap();
    assert_eq!(seen.len(), 4);
    for member in [
        "orchestration.db",
        "orchestration.db-wal",
        "orchestration.db-shm",
        "orchestration.db-journal",
    ] {
        let denied = check(
            true,
            true,
            || Ok(false),
            || Ok(true),
            || {
                check_family(|name| {
                    if name == member {
                        Err("sensitive source".into())
                    } else {
                        Ok(true)
                    }
                })
            },
        )
        .unwrap_err();
        for text in [
            "--staged-copies <id>",
            "--cleared <count>",
            "--staged-files <original-count>",
            "--tail-sha256",
            "--commit-sha256",
            "--stage-sha256",
        ] {
            assert!(denied.contains(text));
        }
        for text in [
            "sensitive source",
            "--protect-staged-copy",
            "--confirm-review",
            "--family ",
            "S-1-",
        ] {
            assert!(!denied.contains(text));
        }
    }
}

#[test]
fn r756_restart_before_generation_only_checks_missing_instruction_committed_agent_residues() {
    for (commit, agent, instruction, pending) in [
        (false, true, false, true),
        (true, false, false, true),
        (true, true, true, true),
        (true, true, false, false),
    ] {
        check(
            commit,
            agent,
            || Ok(instruction),
            || Ok(pending),
            || panic!("unexpected inspection"),
        )
        .unwrap();
    }
    let fail = || Err("private marker".into());
    let denied = check(true, true, || Ok(false), || Ok(true), fail).unwrap_err();
    assert!(denied.contains("--agent-staged-remainder"));
    assert!(!denied.contains("private marker"));
    assert!(check(true, true, || Err("unknown".into()), || Ok(true), || Ok(())).is_err());
    assert!(
        check(
            true,
            true,
            || Ok(false),
            || Err("unknown".into()),
            || Ok(())
        )
        .is_err()
    );
    check(true, true, || Ok(false), || Ok(true), || Ok(())).unwrap();
}

#[test]
fn r786_pending_startup_only_points_to_offline_previews_for_the_two_original_companions() {
    let refused = check(
        true,
        true,
        || Ok(false),
        || Ok(true),
        || Err("private path".into()),
    )
    .unwrap_err();
    for command in [
        "--agent-staged-remainder",
        "--companion-staged-remainder taomni.db",
        "--companion-staged-remainder notes.db",
        "--verified-independent-record",
        "--commit-sha256",
        "--stage-sha256",
        "All other files must be private",
    ] {
        assert!(refused.contains(command), "{command}");
    }
    for blocked in [
        "protect-staged",
        "--confirm-review",
        "--force",
        "private path",
        "vault.db",
        "taomni.db-wal",
    ] {
        assert!(!refused.contains(blocked), "{blocked}");
    }
}

#[test]
fn r786_pending_startup_keeps_the_ordinary_private_restart_and_fails_before_touching_unauthorized_staging()
 {
    use std::cell::Cell;
    let observed = Cell::new(0);
    let inspect = || {
        observed.set(observed.get() + 1);
        Ok(())
    };
    check(true, true, || Ok(false), || Ok(true), inspect).unwrap();
    assert_eq!(observed.get(), 1);
    for (committed, agent, intent, pending) in [
        (true, true, true, true),
        (false, true, false, true),
        (true, false, false, true),
        (true, true, false, false),
    ] {
        check(committed, agent, || Ok(intent), || Ok(pending), inspect).unwrap();
    }
    assert!(check(true, true, || Ok(false), || Err("missing".into()), inspect).is_err());
    assert_eq!(observed.get(), 1);
}

#[test]
fn r756_stage_record_is_opaque_and_distinct_from_the_committed_journal_and_backup_archives() {
    let id = "37c1b8e0-b6b6-4810-8e0a-53cf796dc1ea";
    let (name, text) = receipt(id, [15; 32]).unwrap();
    assert_eq!(name, format!("agent-stage-{id}.sha256"));
    assert_ne!(name, format!("agent-commit-{id}.sha256"));
    assert_eq!(text, "0f".repeat(32) + "\n");
    assert_eq!(text.len(), 65);
    for value in [id, ".db", "pending", "path", "generation", "user"] {
        assert!(!text.contains(value));
    }
    for bad in [
        "",
        "../backup",
        "37c1b8e0-b6b6-1810-8e0a-53cf796dc1ea",
        &id.to_ascii_uppercase(),
    ] {
        assert!(receipt(bad, [1; 32]).is_none());
    }
    assert!(receipt(id, [0; 32]).is_none());
}

#[test]
fn r1141_after_cleanup_checks_both_families_before_the_original_journal_can_change() {
    let failure = || Err("unexpected private path".into());
    let message = check(
        true,
        true,
        || Ok(false),
        || location(Ok(false), failure),
        || panic!(),
    )
    .unwrap_err();
    assert_eq!(message, CLOSED);
    for key in [
        "--closed-copies",
        "--staged-files",
        "--commit-sha256",
        "--stage-sha256",
        "--cleanup-sha256",
        "--verified-independent-record",
    ] {
        assert!(message.contains(key));
    }
    for forbidden in [
        "unexpected private path",
        "--protect-",
        "--confirm",
        "--tail-sha256",
        "--cleared",
    ] {
        assert!(!message.contains(forbidden));
    }
    assert_eq!(location(Ok(false), || Ok(())), Ok(false));
    assert_eq!(location(Ok(true), || panic!()), Ok(true));
    assert!(location(Err("unknown".into()), || panic!()).is_err());
    for (committed, agent, intent) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        check(
            committed,
            agent,
            || Ok(intent),
            || location(Ok(false), || panic!()),
            || panic!(),
        )
        .unwrap();
    }
}

#[test]
fn r1141_final_cleanup_records_use_separate_names_and_never_authorize_a_missing_or_pruned_prefix() {
    let id = "11111111-1111-4111-8111-111111111111";
    let (name, contents) = cleanup_record(id, [9; 32]).unwrap();
    assert_eq!(name, format!("agent-cleanup-{id}.sha256"));
    assert_eq!(contents, format!("{}\n", "09".repeat(32)));
    assert_ne!(name, receipt(id, [9; 32]).unwrap().0);
    for count in 1..=2 {
        assert_ne!(name, tail_record(id, count, [9; 32]).unwrap().0);
    }
    assert!(cleanup_record("../unverified", [9; 32]).is_none());
    assert!(cleanup_record(id, [0; 32]).is_none());
}
