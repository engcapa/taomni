//! In-memory ledger only. Neither selection nor Git is executed.
use super::*;
use crate::orchestration::races::tests::fixture;

fn winner(independent: bool) -> OrchestrationStore {
    let (store, _) = fixture();
    store.conn.execute_batch(
        "UPDATE races SET winner_task_id='winner', settled_at=10;
         INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
          VALUES ('g','r','race-123456abcdef',2,'race.winner_selected',
                  '{\"raceId\":\"race-123456abcdef\",\"winnerTaskId\":\"winner\",\"winnerDispatchId\":\"d\",\"preservedLosingWorktreeCount\":1}',10);
         UPDATE worktrees SET base_commit='aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';"
    ).unwrap();
    if independent {
        store.conn.execute_batch(
            "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
            VALUES('wt-d','r','winner','repo','unmaterialized/private','taomni/race/123456/1-model/d','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','d',4)"
        ).unwrap();
    } else {
        store
            .conn
            .execute_batch("UPDATE worktrees SET owner_dispatch_id='d' WHERE task_id='winner'")
            .unwrap();
    }
    store.conn.execute_batch(
        "INSERT INTO worktree_artifacts(worktree_id,task_id,dispatch_id,artifact_ref,tree_oid,dirty_preserved,preserved_at_ms,completeness,status_fingerprint)
          SELECT id,'winner','d','refs/taomni/artifacts/winner/d','bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',1,8,'complete',
            'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc' FROM worktrees WHERE owner_dispatch_id='d';
         INSERT INTO settings(key,value_json,updated_at)
          SELECT 'artifact.retire.v1.owned.'||worktree_id,
           '{\"scope\":\"dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd\"}',8
          FROM worktree_artifacts;"
    ).unwrap();
    store
}

fn row(store: &OrchestrationStore) -> Value {
    let mut rows = json!([
        {"runId":"r","id":"other-task","state":"ready","raceArtifact":{"status":"complete"}},
        {"runId":"r","id":"winner","state":"completed","raceArtifact":{"status":"stale"}}
    ]);
    super::super::project(store, &mut rows);
    assert!(rows[0].get("raceArtifact").is_none());
    rows[1].take()
}

#[test]
fn matches_owned_and_separate_checkouts_without_projecting_local_details() {
    for independent in [false, true] {
        let store = winner(independent);
        let original = row(&store);
        assert_eq!(original["raceSelection"].as_object().unwrap().len(), 6);
        assert_eq!(
            original["raceArtifact"],
            json!({
                "generation":"g","runId":"r","taskId":"winner","dispatchId":"d",
                "raceId":"race-123456abcdef","eventSeq":"1","status":"complete"
            })
        );
        store
            .conn
            .execute_batch("DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.owned.%'")
            .unwrap();
        assert_eq!(row(&store)["raceArtifact"]["status"], "partial");
        store.conn.execute_batch("UPDATE worktree_artifacts SET status_fingerprint='',completeness='partial',skipped_json='[\"private\"]'").unwrap();
        let partial = row(&store);
        assert_eq!(partial["raceArtifact"]["status"], "partial");
        assert!(!partial.to_string().contains("private"));
        store
            .conn
            .execute_batch("DELETE FROM worktree_artifacts")
            .unwrap();
        assert_eq!(row(&store)["raceArtifact"]["status"], "missing");
        store
            .conn
            .execute_batch("UPDATE worktrees SET owner_dispatch_id=NULL")
            .unwrap();
        let missing = row(&store);
        assert_eq!(missing["raceArtifact"]["status"], "missing");
        assert_eq!(missing["raceSelection"], original["raceSelection"]);
    }
}

#[test]
fn treats_inconsistent_ownership_evidence_and_timing_as_conflicts() {
    let store = winner(true);
    for sql in [
        "UPDATE worktree_artifacts SET task_id='other-task'",
        "UPDATE worktree_artifacts SET dispatch_id='old'",
        "UPDATE worktree_artifacts SET artifact_ref='refs/taomni/artifacts/other-task/d'",
        "UPDATE worktree_artifacts SET preserved_at_ms=10",
        "UPDATE worktree_artifacts SET tree_oid='invalid'",
        "UPDATE worktree_artifacts SET status_fingerprint='invalid'",
        "UPDATE worktree_artifacts SET dirty_preserved=-1",
        "UPDATE worktree_artifacts SET skipped_json='[\"private\"]'",
        "UPDATE worktree_artifacts SET skipped_json='broken'",
        "UPDATE worktree_artifacts SET completeness='unknown'",
        "UPDATE worktrees SET created_at=2 WHERE id='wt-d'",
        "UPDATE worktrees SET branch='taomni/other/d' WHERE id='wt-d'",
        "UPDATE worktrees SET base_commit='invalid' WHERE id='wt-d'",
        "UPDATE worktrees SET owner_dispatch_id=NULL WHERE id='wt-d'",
        "UPDATE worktrees SET owner_dispatch_id='d' WHERE id='wt-race-123456-1'",
        "UPDATE worktrees SET repo_root='another' WHERE id='wt-d'",
        "UPDATE settings SET updated_at=10 WHERE key LIKE 'artifact.retire.v1.owned.%'",
        "UPDATE settings SET value_json='{\"scope\":\"bad\"}' WHERE key LIKE 'artifact.retire.v1.owned.%'",
        "DELETE FROM worktree_artifacts",
        "INSERT INTO worktree_artifacts(worktree_id,task_id,dispatch_id,artifact_ref,tree_oid,preserved_at_ms) VALUES('additional','winner','d','other','bogus',7)",
    ] {
        store.conn.execute_batch("SAVEPOINT mutation").unwrap();
        store.conn.execute_batch(sql).unwrap();
        assert_eq!(row(&store)["raceArtifact"]["status"], "conflict", "{sql}");
        store
            .conn
            .execute_batch("ROLLBACK TO mutation; RELEASE mutation")
            .unwrap();
    }
}

#[test]
fn quarantine_still_withholds_the_registration_after_an_owner_is_detached() {
    let store = winner(true);
    store
        .conn
        .execute_batch("UPDATE worktrees SET owner_dispatch_id=NULL,quarantined=1 WHERE id='wt-d';")
        .unwrap();
    assert!(row(&store).get("raceArtifact").is_none());
    // Even a conflicting legacy ID is evidence of the quarantine when
    // the receipt remains attached to the winning dispatch.
    store
        .conn
        .execute_batch(
            "UPDATE worktrees SET id='detached' WHERE id='wt-d';
         UPDATE worktree_artifacts SET worktree_id='detached';",
        )
        .unwrap();
    assert!(row(&store).get("raceArtifact").is_none());
    store
        .conn
        .execute_batch(
            "UPDATE worktrees SET id='wt-d' WHERE id='detached';
         DELETE FROM worktree_artifacts;",
        )
        .unwrap();
    assert!(row(&store).get("raceArtifact").is_none());
}

#[test]
fn withholds_quarantined_and_unverifiable_winner_records() {
    let store = winner(true);
    store
        .conn
        .execute_batch("UPDATE worktrees SET quarantined=1 WHERE id='wt-d'")
        .unwrap();
    let withheld = row(&store);
    assert!(withheld.get("raceSelection").is_some());
    assert!(withheld.get("raceArtifact").is_none());
    store
        .conn
        .execute_batch("UPDATE worktrees SET quarantined=0")
        .unwrap();
    for sql in [
        "UPDATE worktrees SET quarantined=1 WHERE id='wt-race-123456-1'",
        "UPDATE events SET generation='revoked'",
        "UPDATE events SET projection_json=replace(projection_json,'\"d\"','\"other\"')",
        "UPDATE events SET run_id='other'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
         SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events",
    ] {
        store.conn.execute_batch("SAVEPOINT mutation").unwrap();
        store.conn.execute_batch(sql).unwrap();
        let hidden=row(&store);
        assert!(hidden.get("raceSelection").is_none(),"{sql}");
        assert!(hidden.get("raceArtifact").is_none(),"{sql}");
        store.conn.execute_batch("ROLLBACK TO mutation; RELEASE mutation").unwrap();
    }
}

#[test]
fn r2781_only_complete_original_winner_registration_resolves_for_comparison() {
    for independent in [false, true] {
        let store = winner(independent);
        let expected: String = store
            .conn
            .query_row(
                "SELECT id FROM worktrees WHERE owner_dispatch_id='d'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let lookup = |run, task, dispatch, event| {
            winner_tree(&store, run, "race-123456abcdef", task, dispatch, event)
        };
        assert_eq!(lookup("r", "winner", "d", "1").unwrap(), expected);
        for (run, task, dispatch, event) in [
            ("other", "winner", "d", "1"),
            ("r", "other-task", "d", "1"),
            ("r", "winner", "other", "1"),
            ("r", "winner", "d", "01"),
        ] {
            assert!(lookup(run, task, dispatch, event).is_err());
        }
        store
            .conn
            .execute(
                "DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.owned.%'",
                [],
            )
            .unwrap();
        assert!(lookup("r", "winner", "d", "1").is_err());
    }
}
