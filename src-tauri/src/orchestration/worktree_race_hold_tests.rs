//! Reservation tests use only ledger rows. No Git checkout or actor is opened.
use super::*;

const ORIGINAL: &str = "wt-race-12abcd-1";
const RETRY: &str = "wt-disp-later";
const OTHER: &str = "wt-disp-other";

fn fixture() -> OrchestrationStore {
    let store = OrchestrationStore::open_in_memory("generation").unwrap();
    store.conn.execute_batch(
        r#"INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
           VALUES ('run','project','main','goal','human','Codex','v1','active',1),
                  ('other','project','main','goal','human','Codex','v1','active',1);
           INSERT INTO tasks (id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
           VALUES ('first','run','first','Codex','race/12abcd/1-model','{"raceId":"race-12abcdef"}','[]','completed',2,2),
                  ('second','run','second','Claude Code','race/12abcd/2-model','{"raceId":"race-12abcdef"}','[]','completed',2,2),
                  ('ordinary','run','ordinary','Codex','race/12abcd/1-model','{"raceId":"race-12abcdef"}','[]','completed',2,2);
           INSERT INTO races(race_id,run_id,objective,contestants_json,created_at)
           VALUES ('race-12abcdef','run','goal',
             '[{"taskId":"first","branch":"race/12abcd/1-model","worktreePath":"root/wt-race-12abcd-1"},
               {"taskId":"second","branch":"race/12abcd/2-model","worktreePath":"root/wt-race-12abcd-2"}]',2);
           INSERT INTO dispatches (id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,outcome,settled_at,created_at)
           VALUES ('disp-first','first',1,'Codex','local','placeholder1','g1','settled','succeeded',5,3),
                  ('disp-later','first',2,'Codex','local','placeholder2','g2','settled','failed',9,6),
                  ('disp-other','ordinary',1,'Codex','local','placeholder3','g3','settled','succeeded',5,3);
           INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
           VALUES ('wt-race-12abcd-1','run','first','repo','root/wt-race-12abcd-1','race/12abcd/1-model','base','disp-first',2),
                  ('wt-race-12abcd-2','run','second','repo','root/wt-race-12abcd-2','race/12abcd/2-model','base',NULL,2),
                  ('wt-disp-later','run','first','repo','retry','taomni/race/12abcd/1-model/disp-later','base','disp-later',6),
                  ('wt-disp-other','run','ordinary','repo','ordinary','taomni/race/12abcd/1-model/disp-other','base','disp-other',3);"#
    ).unwrap();
    store
}

fn attempt(
    store: &OrchestrationStore,
    id: &str,
    status: &[u8],
    head: &str,
) -> Result<String, OrchestrationError> {
    let row = checkout(store, id)?;
    reserve_checked(
        store,
        id,
        &row,
        "fp",
        !status.is_empty(),
        head != row.base,
        staging::reason(status),
    )
}

fn retained(store: &OrchestrationStore, id: &str, status: &[u8], head: &str) {
    let error = attempt(store, id, status, head).unwrap_err();
    assert_eq!(error.message_key, "orch.error.raceWorktreePreserved");
    let missing: bool = store
        .conn
        .query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM settings WHERE key='worktree.cleanup.v1.'||?1)",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(missing);
    assert!(
        checkout(store, id).is_ok(),
        "retention must not quarantine a valid entrant"
    );
}

#[test]
fn r2721_open_losing_and_winning_registrations_never_authorize_removing_changed_work() {
    let s = fixture();
    for winner in [None, Some("second"), Some("first")] {
        s.conn.execute("UPDATE races SET winner_task_id=?1,settled_at=CASE WHEN ?1 IS NULL THEN NULL ELSE 11 END", [winner]).unwrap();
        for status in [
            &b" M a\0"[..],
            b"M  b\0",
            b"?? draft\0",
            b" D file\0",
            b"R  after\0before\0",
        ] {
            retained(&s, ORIGINAL, status, "base");
        }
        retained(&s, ORIGINAL, b"", "ahead");
    }
}

#[test]
fn r2722_retry_checkout_is_protected_without_adopting_the_provisioned_directory() {
    let s = fixture();
    retained(&s, RETRY, b"?? draft\0", "base");
    s.conn
        .execute(
            "UPDATE worktrees SET owner_dispatch_id=NULL WHERE id=?1",
            [ORIGINAL],
        )
        .unwrap();
    retained(&s, RETRY, b"", "other-head");
    assert!(checkout(&s, ORIGINAL).is_err());
    s.conn
        .execute("DELETE FROM worktrees WHERE id=?1", [ORIGINAL])
        .unwrap();
    retained(&s, RETRY, b" M a\0", "base");
}

#[test]
fn r2722_corrupt_roster_or_missing_spec_cannot_erase_the_original_registration() {
    let s = fixture();
    s.conn.execute_batch("UPDATE races SET contestants_json='broken'; UPDATE tasks SET spec_json='{}',branch='replaced'").unwrap();
    for id in [ORIGINAL, RETRY] {
        retained(&s, id, b"?? draft\0", "base");
    }
}

#[test]
fn r2723_unrelated_rosters_specs_and_branch_names_do_not_claim_ordinary_tasks() {
    let s = fixture();
    s.conn.execute_batch(
        r#"INSERT INTO races(race_id,run_id,objective,contestants_json,created_at) VALUES
        ('race-bad','run','bad','broken',2),
        ('race-******','run','invalid prefix','[{"taskId":"ordinary","branch":"race/12abcd/1-model"}]',2),
        ('race-empty','run','empty','["ordinary",null,42]',2),
        ('race-other','run','unrelated','[{"taskId":"ordinary","branch":"unrelated"}]',2),
        ('race-12abcd99','other','foreign','[{"taskId":"ordinary","branch":"race/12abcd/1-model"}]',2);"#
    ).unwrap();
    let intent = attempt(&s, OTHER, b" M ordinary\0", "ahead").unwrap();
    finish(&s, OTHER, &intent).unwrap();
}

#[test]
fn r2723_clean_unchanged_checkouts_keep_the_original_retirement_checks() {
    for id in [ORIGINAL, RETRY, OTHER] {
        let s = fixture();
        let intent = attempt(&s, id, b"", "base").unwrap();
        assert!(attempt(&s, id, b"", "base").is_err());
        finish(&s, id, &intent).unwrap();
        assert!(checkout(&s, id).is_err());
    }
}

#[test]
fn r2724_conflicting_index_copies_still_get_an_independent_hold() {
    for (status, reason) in [(&b"MM a\0"[..], "overlap"), (b"UU b\0", "unresolved")] {
        let s = fixture();
        let intent = attempt(&s, ORIGINAL, status, "base").unwrap();
        let data: serde_json::Value = serde_json::from_str(&intent).unwrap();
        assert_eq!(data["stageHold"], reason);
        assert!(finish(&s, ORIGINAL, &intent).is_err());
        assert!(checkout(&s, ORIGINAL).is_err());
        let audit: i64 = s.conn.query_row(
            "SELECT count(*) FROM audit_log WHERE policy='worktree.staging.hold.v1' AND result=?1", [reason], |r|r.get(0)
        ).unwrap();
        assert_eq!(audit, 1);
    }
}

#[test]
fn r2724_registration_change_after_preflight_invalidates_the_cleanup_reservation() {
    let s = fixture();
    s.conn
        .execute("DELETE FROM worktrees WHERE id=?1", [ORIGINAL])
        .unwrap();
    s.conn
        .execute("UPDATE races SET run_id='other'", [])
        .unwrap();
    let before = checkout(&s, RETRY).unwrap();
    s.conn.execute("UPDATE races SET run_id='run'", []).unwrap();
    assert!(reserve_checked(&s, RETRY, &before, "fp", true, false, None).is_err());
    retained(&s, RETRY, b" M a\0", "base");
}
