//! Actual original staging Capture over a disposable Core SQLite profile
//! and the fixture's real Git-generated REF pair. No new owner route.
use super::*;
use crate::orchestration::worktree_mgr::ProvisionedWorktree;

fn no_prior_route(f: &Fixture) {
    let owner = subscriber(f);
    for route in [
        "retained",
        "retainedTree",
        "retainedIndex",
        "retainedIndexV3",
        "retainedIndexV4",
        "retainedConflicts",
        "retainedPackedConflicts",
        "retainedPackedOfsConflicts",
    ] {
        let mut op = json!({"type":route,"action":{"type":"inspect","worktreeId":ID}});
        if matches!(
            route,
            "retainedIndexV3"
                | "retainedIndexV4"
                | "retainedConflicts"
                | "retainedPackedConflicts"
                | "retainedPackedOfsConflicts"
        ) {
            op["subscriptionId"] = json!(owner);
        }
        let view = f.call("main", op).unwrap();
        assert_eq!(view["status"], "protected", "{route}: {view}");
        assert!(view.get("indexScope").is_none());
        assert!(view.get("review").is_none());
    }
    // Public-side/ordinary staged private-copy inspection has no REF
    // slot and offers no scope or Save decision. Never invoke a write.
    for side in [None, Some("ours"), Some("theirs"), Some("base")] {
        let mut op = json!({"type":if side.is_some(){"conflictRecovery"}else{"stageRecovery"},
            "subscriptionId":owner,"action":{"type":"inspect","worktreeId":ID}});
        if let Some(part) = side {
            op["side"] = json!(part);
        }
        let view = f.call("main", op).unwrap();
        assert_eq!(view["status"], "unavailable");
        assert!(view.get("review").is_none());
    }
    assert!(saved(f).is_none());
}

#[test]
fn r3060_ref_actual_original_staging_ledger_preserves_hold_and_blocks_every_older_route() {
    let PackedFixture { f, pack, index, .. } = PackedFixture::encoding(true, true);
    let row = f.owner.commit(|s| Entry::retained(s, ID)).unwrap();
    let wt = ProvisionedWorktree {
        worktree_id: ID.into(),
        repo_root: f.origin.repo.root.clone(),
        worktree_path: f.origin.checkout.clone(),
        base_commit: row.base.clone(),
        branch: row.branch.clone(),
        setup_config: None,
        copied_ignored: Vec::new(),
    };
    let ref_path = f.origin.repo.common.join(REFERENCE);
    let ref_bytes = fs::read(&ref_path).unwrap();
    let old_state = f.state();
    let old_raw = old_state.to_string();
    let updated: i64 = f
        .owner
        .commit(|s| {
            Ok(s.conn
                .query_row(
                    "SELECT updated_at FROM settings WHERE key=?1",
                    [MARKER],
                    |r| r.get(0),
                )
                .unwrap())
        })
        .unwrap();
    let original_files = [path(&f), pack, index];
    let bytes = original_files.each_ref().map(|p| fs::read(p).unwrap());
    // This disposable fixture models the original pre-cleanup boundary:
    // same registered owner, no retained cleanup decision, no published ref.
    f.set("UPDATE worktrees SET quarantined=0; DELETE FROM settings WHERE key='worktree.cleanup.v1.wt-d-1'");
    fs::remove_file(&ref_path).unwrap();
    let first = ledger::Capture::start(&f.owner, &wt, &row.task, &row.dispatch)
        .expect("actual original REF start");
    // Actual owner/record exists, but first location alone cannot write.
    assert!(
        f.owner
            .commit(|s| first.record(&f.owner, s, ID, row.preserved))
            .is_err()
    );
    let (unpaired, _) = IndexWitness::capture_for(
        &wt.repo_root,
        &wt.worktree_path,
        &wt.branch,
        &mut || true,
        None,
    )
    .unwrap();
    assert!(unpaired.ref_conflicts() && !unpaired.ref_receipt_ready());
    assert!(
        f.owner
            .commit(|s| ledger::publish(s, &Entry::read(s, ID)?, &unpaired))
            .is_err()
    );
    assert_eq!(f.owner.commit(|s|Ok(s.conn.query_row(
        "SELECT (SELECT COUNT(*) FROM settings WHERE key=?1)+(SELECT COUNT(*) FROM audit_log WHERE policy='worktree.preserved.index.v1')",
        [STAGE_KEY],|r|r.get::<_,i64>(0)).unwrap())).unwrap(),0);
    fs::write(&ref_path, &ref_bytes).unwrap();
    let paired = first
        .matched(
            &f.owner,
            &wt,
            &row.task,
            &row.dispatch,
            &row.reference,
            &row.tree,
        )
        .expect("same original REF publication");
    f.owner
        .commit(|s| paired.record(&f.owner, s, ID, row.preserved))
        .unwrap();
    assert!(f.owner.commit(|s| ledger::requires_hold(s, ID)).unwrap());
    // Duplicate publication cannot create a second receipt or audit.
    assert!(
        f.owner
            .commit(|s| paired.record(&f.owner, s, ID, row.preserved))
            .is_err()
    );
    // Restore the exact disposable retained cleanup state without adding
    // a stageHold flag. The independent canonical REF receipt must still
    // deny every generic or older staging owner observation/Keep route.
    f.owner
        .commit(|s| {
            s.conn
                .execute("UPDATE worktrees SET quarantined=1", [])
                .unwrap();
            s.conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                    params![MARKER, old_raw, updated],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(f.state().get("stageHold").is_none());
    assert!(
        f.owner
            .commit(|s| ledger::blocks_unadvertised_ref(s, ID))
            .unwrap()
    );
    let proof = f
        .owner
        .commit(|s| ledger::load(s, &Entry::retained(s, ID)?))
        .unwrap()
        .unwrap();
    assert!(proof.ref_conflicts() && proof.packed_conflicts() && !proof.ofs_conflicts());
    let saved_raw: String = f
        .owner
        .commit(|s| {
            Ok(s.conn
                .query_row(
                    "SELECT value_json FROM settings WHERE key=?1",
                    [STAGE_KEY],
                    |r| r.get(0),
                )
                .unwrap())
        })
        .unwrap();
    assert!(saved_raw.len() <= 512);
    let receipt: Value = serde_json::from_str(&saved_raw).unwrap();
    assert_eq!(receipt["proof"]["conflicts"]["ref"], true);
    assert!(receipt["proof"]["conflicts"].get("packed").is_none());
    no_prior_route(&f);
    // One-sided deletion or a canonical-marker substitution must be
    // damaged, not legacy. Never clear or rewrite the original receipt.
    f.set("DELETE FROM settings WHERE key='artifact.retire.v1.index.wt-d-1'");
    assert!(
        f.owner
            .commit(|s| ledger::blocks_unadvertised_ref(s, ID))
            .is_err()
    );
    no_prior_route(&f);
    f.owner
        .commit(|s| {
            s.conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                    params![STAGE_KEY, saved_raw, row.preserved],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    f.set("UPDATE settings SET value_json=json_remove(value_json,'$.proof.conflicts.ref') WHERE key='artifact.retire.v1.index.wt-d-1'");
    assert!(
        f.owner
            .commit(|s| ledger::blocks_unadvertised_ref(s, ID))
            .is_err()
    );
    no_prior_route(&f);
    f.owner
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE settings SET value_json=?1 WHERE key=?2",
                    params![saved_raw, STAGE_KEY],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    f.set("DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'");
    assert!(
        f.owner
            .commit(|s| ledger::blocks_unadvertised_ref(s, ID))
            .is_err()
    );
    no_prior_route(&f);
    for (p, raw) in original_files.iter().zip(bytes) {
        assert_eq!(fs::read(p).unwrap(), raw);
    }
    assert_eq!(f.state(), old_state);
    assert!(saved(&f).is_none());
    // Valid historical origins and genuine absence retain their old API.
    for old in [
        ready(2),
        PackedFixture::mode(false).f,
        PackedFixture::new().f,
        unsealed(2, false),
    ] {
        assert!(
            !old.owner
                .commit(|s| ledger::blocks_unadvertised_ref(s, ID))
                .unwrap()
        );
    }
}
