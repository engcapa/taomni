use super::*;
use crate::orchestration::{contract::CreateRunParams, directory_identity::directory_id};
use std::fs;

const ID: &str = "wt-d-1";
const MARKER: &str = "worktree.cleanup.v1.wt-d-1";
const BRANCH: &str = "taomni/attempt/d-1";

struct Fixture {
    _temp: tempfile::TempDir,
    owner: OrchestrationService,
    run: String,
    origin: Origin,
    raw: String,
}

fn seed(
    owner: &OrchestrationService,
    root: &Path,
    working: &Path,
    base: &str,
) -> (String, PathBuf, String) {
    owner.commit(|s|{
        let (run,_)=s.create_run("desktop-human",&CreateRunParams{
            project_id:"example".into(),base_ref:"main".into(),objective:"test".into(),lead_agent:"Codex".into(),policy_ref:None
        },1)?;
        let path=working.join(&run).join("d-1");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('T-1',?1,'title','Codex','main','{}','[]','completed',1,3)",[&run]).unwrap();
        s.conn.execute_batch("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at,settled_at)
        VALUES('d-1','T-1',1,'Codex','local','wt-d-1','grants','settled',2,4)").unwrap();
        s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
         VALUES(?1,?2,'T-1',?3,?4,?5,?6,'d-1',3)",
            params![ID,run,root.to_str().unwrap(),path.to_str().unwrap(),BRANCH,base]).unwrap();
        let raw=json!({"id":Uuid::new_v4().to_string(),"state":"pending","generation":s.generation(),
            "dispatch":"d-1","fingerprint":"b".repeat(64)}).to_string();
        s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,5)",params![MARKER,raw]).unwrap();
        s.archive_run(&run,7)?;
        Ok((run,path,raw))
    }).unwrap()
}

fn fixture(complete: bool) -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    let repo = root.join("repo");
    let common = repo.join(".git");
    let head = "a".repeat(40);
    fs::create_dir_all(&common).unwrap();
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let (run, checkout, raw) = seed(&owner, &repo, &root.join("working"), &head);
    let origin = Origin {
        repo: Repo {
            root: repo.clone(),
            common: common.clone(),
            location: directory_id(&repo).unwrap(),
            identity: digest(&(&common, directory_id(&common).unwrap())).unwrap(),
        },
        parent: directory_id(checkout.parent().unwrap()).unwrap(),
        checkout,
        branch: BRANCH.into(),
        head,
        object: "checkout".into(),
        admin_id: "admin".into(),
        admin: "d-1".into(),
    };
    owner.commit(|s| origin.record(s, ID, &raw, false)).unwrap();
    if complete {
        owner.commit(|s| origin.record(s, ID, &raw, true)).unwrap();
    }
    Fixture {
        _temp: temp,
        owner,
        run,
        origin,
        raw,
    }
}

impl Fixture {
    fn call(&self, window: &str, operation: Value) -> Result<Value> {
        super::super::execute(
            &self.owner,
            &AuthenticatedPrincipal::desktop_human(window, now_ms()),
            self.owner.vault_epoch(),
            json!({"generation":"g","runId":self.run,
                "command":{"type":"cleanup","operation":operation}}),
        )
    }
    fn item(&self) -> Result<Item> {
        let s = self.owner.store_guard()?;
        Item::load(&s, &self.run, ID, now_ms())
    }
    fn state(&self) -> Value {
        let s = self.owner.store_guard().unwrap();
        read(&s, MARKER).unwrap().unwrap()
    }
    fn set(&self, sql: &str) {
        self.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(sql)
            .unwrap();
    }
}

#[test]
fn r346_closing_a_local_success_keeps_quarantine_and_records_no_external_deletion() {
    let f = fixture(true);
    f.set("UPDATE worktrees SET quarantined=1");
    let item = f.item().unwrap();
    assert!(item.decision() == Choice::CloseReceipt);
    assert!(item.quarantine);
    item.receipt.origin.missing().unwrap();
    let before = f.state();
    let id = Uuid::new_v4().to_string();
    let view = f.owner.commit(|s| item.commit(s, &id, now_ms())).unwrap();
    assert_eq!(view["status"], "receiptClosed");
    assert_eq!(view["filesChanged"], false);
    assert_eq!(view["quarantined"], true);
    assert!(view.get("checkout").is_none());
    assert_eq!(f.state()["id"], before["id"]);
    assert_eq!(f.state()["state"], "removed");
    assert!(f.item().is_err());
    assert!(f.owner.commit(|s| item.commit(s, &id, now_ms())).is_err());
    let s = f.owner.store_guard().unwrap();
    assert!(
        s.conn
            .query_row("SELECT quarantined FROM worktrees WHERE id=?1", [ID], |r| r
                .get::<_, bool>(0))
            .unwrap()
    );
    let audit: String = s
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE operation_id=?1",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&audit).unwrap(), view);
}

#[test]
fn r346_absence_without_a_success_receipt_does_not_promote_cleanup_or_grant_new_ownership() {
    let f = fixture(false);
    let item = f.item().unwrap();
    assert!(item.decision() == Choice::RecordAbsence);
    let id = Uuid::new_v4().to_string();
    let view = f.owner.commit(|s| item.commit(s, &id, now_ms())).unwrap();
    assert_eq!(view["status"], "absenceRecorded");
    assert_eq!(f.state()["state"], "pending");
    assert_eq!(f.state(), serde_json::from_str::<Value>(&f.raw).unwrap());
    assert!(f.item().is_err());
    let page = f.call("main", json!({"type":"list"})).unwrap();
    assert_eq!(page["items"][0]["state"], "observed");
    assert!(page["items"][0].get("branch").is_none());
    assert!(page["items"][0].get("repoRoot").is_none());
}

#[test]
fn r346_detached_legacy_or_changed_records_cannot_adopt_a_checkout_or_supply_a_path() {
    let f = fixture(true);
    let list = json!({"type":"list"});
    assert_eq!(
        f.call("main", list.clone()).unwrap()["items"][0]["state"],
        "check"
    );
    assert!(f.call("detached", list.clone()).is_err());
    assert!(
        f.call("main", json!({"type":"list","after":"wt-other"}))
            .is_err()
    );
    assert!(
        f.call(
            "main",
            json!({"type":"inspect","worktreeId":ID,"repoRoot":"/tmp"})
        )
        .is_err()
    );
    f.set("UPDATE worktrees SET branch='taomni/other'");
    assert!(f.item().is_err());
    f.set("UPDATE worktrees SET branch='taomni/attempt/d-1';
           UPDATE settings SET value_json=json_set(value_json,'$.detached',1) WHERE key LIKE 'worktree.cleanup.%';");
    assert_eq!(
        f.call("main", list.clone()).unwrap()["items"][0]["state"],
        "protected"
    );
    assert!(f.item().is_err());
    f.set("DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.checkout.%';
           UPDATE settings SET value_json=json_remove(value_json,'$.detached') WHERE key LIKE 'worktree.cleanup.%';");
    assert!(f.item().is_err());
    assert_eq!(
        f.call("main", list.clone()).unwrap()["items"][0]["state"],
        "protected"
    );
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(f.call("main", list).is_err());
}

#[test]
fn r346_admin_reappearance_offline_parent_and_equivalent_registrations_prevent_closure() {
    let f = fixture(true);
    let origin = &f.origin;
    origin.missing().unwrap();
    fs::create_dir(&origin.checkout).unwrap();
    assert!(origin.missing().is_err());
    fs::remove_dir(&origin.checkout).unwrap();
    let admin = origin.repo.common.join("worktrees").join("d-1");
    fs::create_dir_all(&admin).unwrap();
    assert!(origin.missing().is_err());
    let other = admin.with_file_name("other");
    fs::rename(&admin, &other).unwrap();
    fs::write(
        other.join("gitdir"),
        origin.checkout.join(".git").to_str().unwrap(),
    )
    .unwrap();
    assert!(origin.registrations().is_err());
    fs::write(other.join("gitdir"), "../unrelated/.git").unwrap();
    assert!(origin.registrations().is_err());
    let parent = origin.checkout.parent().unwrap();
    fs::rename(parent, parent.with_file_name("previous")).unwrap();
    assert!(origin.missing().is_err());
    fs::create_dir(parent).unwrap();
    assert!(origin.missing().is_err());
}

#[test]
fn r346_invalid_decisions_are_consumed_and_audit_failures_leave_the_original_pending() {
    let f = fixture(true);
    let item = f.item().unwrap();
    let id = Uuid::new_v4().to_string();
    let ctx = Context {
        #[cfg(unix)]
        index_owner: None,
        service: &f.owner,
        epoch: f.owner.vault_epoch(),
        run: &f.run,
    };
    f.owner
        .commit(|s| {
            write(
                s,
                TICKET,
                &json!(Approval {
                    id: id.clone(),
                    target: ctx.target()?,
                    stamp: item.stamp.clone(),
                    created: now_ms(),
                    worktree: ID.into(),
                    decision: item.decision()
                }),
                now_ms(),
            )
        })
        .unwrap();
    assert!(apply(&ctx, &id, ID, Choice::RecordAbsence, true).is_err());
    assert!(take(&ctx, &id, false).is_err());
    f.set("CREATE TRIGGER block_recovery BEFORE INSERT ON audit_log BEGIN SELECT RAISE(ABORT,'stop'); END");
    assert!(f.owner.commit(|s| item.commit(s, &id, now_ms())).is_err());
    assert_eq!(f.state()["state"], "pending");
    assert!(f.item().is_ok());
}

#[test]
fn r346_funding_dispatch_and_archive_changes_block_a_previously_settled_candidate() {
    let f = fixture(true);
    assert!(f.item().is_ok());
    f.set("UPDATE dispatches SET slot_held=1");
    assert!(f.item().is_err());
    f.set("UPDATE dispatches SET slot_held=0;
           INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,state,reset_at_ms,updated_at_ms)
           VALUES('run:x','d-1','turn-1','100','10','unknown',100,5)");
    assert!(f.item().is_err());
    f.set("DELETE FROM budget_reservations; UPDATE runs SET coordinator_principal='second'");
    assert!(f.item().is_err());
    assert!(f.call("main", json!({"type":"list"})).is_err());
}

#[cfg(target_os = "linux")]
#[path = "hosted.rs"]
mod hosted;

#[cfg(unix)]
#[path = "retained_tests.rs"]
mod retained_tests;
