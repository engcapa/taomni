//! Full Core disposable original mixed publication fixture. Actual Git
//! pair, actual source Capture/SQLite owner receipt and old IPC denial.
//! No owner mixed reader, product capability, restore or real user data.
use super::*;
use crate::orchestration::{
    git_branch_read::retained::mixed_test_pair, worktree_mgr::ProvisionedWorktree,
};

fn fixture_mixed() -> (Fixture, [PathBuf; 2]) {
    let f = unsealed(2, false);
    let (pack, index, id, bodies) = mixed_test_pair();
    fs::write(
        path(&f),
        stages_with(
            2,
            [
                bodies[0].as_bytes(),
                bodies[2].as_bytes(),
                bodies[4].as_bytes(),
            ],
        ),
    )
    .unwrap();
    let target = f.origin.repo.common.join("objects/pack");
    fs::create_dir_all(&target).unwrap();
    private(&target, 0o700);
    let stem = format!("pack-{}", hex::encode(id));
    let paths = ["pack", "idx"].map(|suffix| target.join(format!("{stem}.{suffix}")));
    create(&paths[0], &pack, 0o400);
    create(&paths[1], &index, 0o400);
    // Only old synthetic loose fixture contents. No selected mixed root,
    // delta stage or ancestor has a loose representation in this source.
    for body in [BASE, OURS, THEIRS] {
        fs::remove_file(object_path(&f, body)).unwrap();
    }
    (f, paths)
}

fn no_mixed_owner(f: &Fixture) {
    no_prior_route(f);
    let sub = subscriber(f);
    let view = ref_call(f, &sub, json!({"type":"inspect","worktreeId":ID})).unwrap();
    assert_eq!(view["status"], "protected");
    assert!(view.get("review").is_none() && view.get("indexScope").is_none());
    assert!(
        f.call(
            "main",
            json!({"type":"retainedPackedMixedConflicts","subscriptionId":sub,
        "action":{"type":"inspect","worktreeId":ID}})
        )
        .is_err()
    );
    assert!(saved(f).is_none());
}

#[test]
fn r3095_mixed_actual_original_capture_record_ledger_and_every_existing_owner_route_fail_closed() {
    let (f, [pack, index]) = fixture_mixed();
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
    f.set("UPDATE worktrees SET quarantined=0; DELETE FROM settings WHERE key='worktree.cleanup.v1.wt-d-1'");
    fs::remove_file(&ref_path).unwrap();
    // Another actual direct reference can be observed as a valid Git
    // target, but cannot match this registered owner's publication.
    let wrong_first = ledger::Capture::start(&f.owner, &wt, &row.task, &row.dispatch).unwrap();
    let wrong_reference = format!("{}{}/other-dispatch", refs::ARTIFACTS, row.task);
    let wrong_path = f.origin.repo.common.join(&wrong_reference);
    fs::write(&wrong_path, &ref_bytes).unwrap();
    assert!(
        IndexWitness::capture_for(
            &wt.repo_root,
            &wt.worktree_path,
            &wt.branch,
            &mut || true,
            Some((&wrong_reference, &row.tree)),
        )
        .unwrap()
        .1
        .is_some()
    );
    assert!(
        wrong_first
            .matched(
                &f.owner,
                &wt,
                &row.task,
                &row.dispatch,
                &wrong_reference,
                &row.tree,
            )
            .is_none()
    );
    fs::remove_file(&wrong_path).unwrap();
    // Re-snapshot the real start after the independent ref fixture.
    let first = ledger::Capture::start(&f.owner, &wt, &row.task, &row.dispatch)
        .expect("actual fresh mixed original start");
    assert!(
        f.owner
            .commit(|s| first.record(&f.owner, s, ID, row.preserved))
            .is_err()
    );
    let (mut unpaired, _) = IndexWitness::capture_for(
        &wt.repo_root,
        &wt.worktree_path,
        &wt.branch,
        &mut || true,
        None,
    )
    .unwrap();
    assert!(unpaired.mixed_conflicts() && !unpaired.mixed_receipt_ready());
    assert!(
        f.owner
            .commit(|s| ledger::publish(s, &Entry::read(s, ID)?, &unpaired))
            .is_err()
    );
    assert_eq!(f.owner.commit(|s|Ok(s.conn.query_row(
        "SELECT (SELECT COUNT(*) FROM settings WHERE key=?1)+(SELECT COUNT(*) FROM audit_log WHERE policy='worktree.preserved.index.v1')",
        [STAGE_KEY],|r|r.get::<_,i64>(0)).unwrap())).unwrap(),0);
    fs::write(&ref_path, &ref_bytes).unwrap();
    let (second, seal) = IndexWitness::capture_for(
        &wt.repo_root,
        &wt.worktree_path,
        &wt.branch,
        &mut || true,
        Some((&row.reference, &row.tree)),
    )
    .unwrap();
    assert!(unpaired.pair(&second, seal) && unpaired.mixed_receipt_ready());
    // Even an individually paired witness cannot bypass the actual
    // original in-memory Capture lifecycle through the older helper.
    assert!(
        f.owner
            .commit(|s| ledger::publish(s, &Entry::read(s, ID)?, &unpaired))
            .is_err()
    );
    let paired = first
        .matched(
            &f.owner,
            &wt,
            &row.task,
            &row.dispatch,
            &row.reference,
            &row.tree,
        )
        .expect("same actual mixed publication");
    // Change only the persisted row after exact matching, preserving all
    // owner/time/source data. Both target substitutions must fail before
    // writing settings/audit; a valid restored row still succeeds.
    for (reference, tree) in [
        (wrong_reference.as_str(), row.tree.as_str()),
        (
            row.reference.as_str(),
            "cccccccccccccccccccccccccccccccccccccccc",
        ),
    ] {
        f.owner.commit(|s| {
            s.conn.execute("UPDATE worktree_artifacts SET artifact_ref=?1,tree_oid=?2 WHERE worktree_id=?3",
                params![reference,tree,ID]).unwrap();
            Ok(())
        }).unwrap();
        assert!(
            f.owner
                .commit(|s| paired.record(&f.owner, s, ID, row.preserved))
                .is_err()
        );
        assert_eq!(f.owner.commit(|s|Ok(s.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM settings WHERE key=?1)+(SELECT COUNT(*) FROM audit_log WHERE policy='worktree.preserved.index.v1')",
            [STAGE_KEY],|r|r.get::<_,i64>(0)).unwrap())).unwrap(),0);
    }
    f.owner.commit(|s|{
        s.conn.execute("UPDATE worktree_artifacts SET artifact_ref=?1,tree_oid=?2 WHERE worktree_id=?3",
            params![row.reference,row.tree,ID]).unwrap();
        Ok(())
    }).unwrap();
    f.owner
        .commit(|s| paired.record(&f.owner, s, ID, row.preserved))
        .unwrap();
    assert!(f.owner.commit(|s| ledger::requires_hold(s, ID)).unwrap());
    assert!(
        f.owner
            .commit(|s| paired.record(&f.owner, s, ID, row.preserved))
            .is_err()
    );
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
    assert!(
        proof.mixed_receipt_ready()
            && proof.packed_conflicts()
            && !proof.ref_conflicts()
            && !proof.ofs_conflicts()
    );
    let raw: String = f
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
    assert!(raw.len() <= 512);
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["proof"]["conflicts"]["mixed"], true);
    for old in ["packed", "ofs", "ref", "sides"] {
        assert!(value["proof"]["conflicts"].get(old).is_none());
    }
    no_mixed_owner(&f);
    f.set("DELETE FROM settings WHERE key='artifact.retire.v1.index.wt-d-1'");
    assert!(
        f.owner
            .commit(|s| ledger::blocks_unadvertised_ref(s, ID))
            .is_err()
    );
    no_mixed_owner(&f);
    f.owner
        .commit(|s| {
            s.conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                    params![STAGE_KEY, raw, row.preserved],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    f.set("UPDATE settings SET value_json=json_remove(value_json,'$.proof.conflicts.mixed') WHERE key='artifact.retire.v1.index.wt-d-1'");
    assert!(
        f.owner
            .commit(|s| ledger::blocks_unadvertised_ref(s, ID))
            .is_err()
    );
    no_mixed_owner(&f);
    f.owner
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE settings SET value_json=?1 WHERE key=?2",
                    params![raw, STAGE_KEY],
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
    no_mixed_owner(&f);
    for (p, raw) in original_files.iter().zip(bytes) {
        assert_eq!(fs::read(p).unwrap(), raw);
    }
    assert_eq!(f.state(), old_state);
    assert!(saved(&f).is_none());
}
