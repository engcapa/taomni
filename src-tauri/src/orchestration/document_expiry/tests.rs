use super::*;
use crate::orchestration::{
    contract::CreateRunParams,
    document_undo::{register, restore},
    provider_private::{ensure_private_directory, write_private_file},
};
use std::{fs, os::unix::fs::symlink, path::PathBuf};

struct Fixture {
    owner: OrchestrationService,
    run: String,
    tree: PathBuf,
    dir: PathBuf,
    id: String,
    _temp: tempfile::TempDir,
}
fn hash(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let tree = root.join("tree");
        let dir = root.join("document-undo");
        ensure_private_directory(&tree).unwrap();
        ensure_private_directory(&dir).unwrap();
        let owner = OrchestrationService::open_persistent(&root, "g").unwrap();
        let run=owner.commit(|s|{
            let (run,_)=s.create_run("desktop-human",&CreateRunParams{
                project_id:"repo".into(),base_ref:"main".into(),objective:"archive".into(),
                lead_agent:"Codex".into(),policy_ref:None},1)?;
            s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
                VALUES('t',?1,'title','Codex','main','{}','[]','completed',1,1)",[&run]).unwrap();
            s.conn.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at,settled_at)
                VALUES('d','t',1,'Codex','env','wt','grants','settled',1,10)",[]).unwrap();
            s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
                VALUES('wt',?1,'t','repo',?2,'taomni/old','base','d',1)",params![run,tree.to_str()]).unwrap();
            s.archive_run(&run,11)?;
            Ok(run)
        }).unwrap();
        let mut f = Self {
            owner,
            run,
            tree,
            dir,
            id: String::new(),
            _temp: temp,
        };
        f.id = f.add_copy(0, 2);
        f
    }

    fn add_copy(&self, n: usize, updated: i64) -> String {
        let name = format!("report-{n}.md");
        let source = self.dir.join(format!(".taomni-undo-{n}"));
        write_private_file(&source, b"original").unwrap();
        fs::write(self.tree.join(&name), "reviewed").unwrap();
        let args = json!({"path":name,"worktreeRoot":self.tree,"expectedSha256":hash("original")});
        let mut receipt = json!({"undoBackupPath":source,"sha256":hash("reviewed")});
        self.owner
            .commit(|s| {
                register(
                    s,
                    self.owner.data_dir().unwrap(),
                    &args,
                    "bound",
                    &mut receipt,
                    Some("d"),
                    updated,
                )
            })
            .unwrap();
        receipt["undoId"].as_str().unwrap().into()
    }
    fn saved(&self) -> PathBuf {
        self.dir.join(".taomni-undo-0")
    }
    fn recovery(&self) -> PathBuf {
        self.dir.join(format!(".taomni-recover-{}", self.id))
    }
    fn stage(&self) -> PathBuf {
        self.dir.join(format!(".taomni-expire-{}", self.id))
    }
    fn live(&self) -> PathBuf {
        self.tree.join("report-0.md")
    }
    fn context(&self) -> Context<'_> {
        Context {
            profile: self.owner.data_dir().unwrap(),
            service: &self.owner,
            run: &self.run,
            epoch: self.owner.vault_epoch(),
        }
    }
    fn request(&self, command: Value) -> Value {
        json!({"runId":self.run,"generation":"g","command":command})
    }
    fn command(&self, command: Value) -> Result<Value> {
        execute(
            &self.owner,
            "main",
            self.owner.vault_epoch(),
            self.request(command),
        )
    }
    fn review(&self) -> Value {
        self.command(json!({"type":"preview"})).unwrap()
    }
    fn apply(&self, page: &Value) -> Value {
        json!({"type":"apply","id":self.id,"previewId":page["previewId"],"confirmed":true})
    }
    fn reserve(&self) -> Intent {
        let page = self.review();
        self.owner
            .commit(|s| {
                self.context()
                    .reserve(s, page["previewId"].as_str().unwrap(), &self.id)
            })
            .unwrap()
    }
}

#[test]
fn r147_expiry_consumes_one_private_copy_and_keeps_the_live_tree_and_backups() {
    let f = Fixture::new();
    let backup = f.dir.parent().unwrap().join("backup-copy");
    fs::write(&backup, "unrelated").unwrap();
    let page = f.review();
    assert_eq!(
        page["items"][0],
        json!({"id":f.id,"taskId":"t","state":"available","copy":"beforeEdit","eligibleAtMs":11+30*DAY,"bytes":8})
    );
    for text in [
        "bound",
        "report-0",
        "document-undo",
        "original",
        "reviewed",
        "taomni-undo",
        &hash("original"),
    ] {
        assert!(!page.to_string().contains(text));
    }
    let mut no = f.apply(&page);
    no["confirmed"] = json!(false);
    assert!(f.command(no).is_err());
    let mut injected = f.apply(&page);
    injected["path"] = json!("other");
    assert!(f.command(injected).is_err());
    assert!(f.command(json!({"type":"apply","id":Uuid::new_v4(),"confirmed":true,"previewId":page["previewId"]})).is_err());
    let dismiss = json!({"type":"dismiss","previewId":page["previewId"]});
    assert_eq!(f.command(dismiss).unwrap()["status"], "dismissed");
    assert!(f.command(f.apply(&page)).is_err());
    assert!(f.saved().exists());
    let decide = f.apply(&f.review());
    let done = f.command(decide.clone()).unwrap();
    assert_eq!(done["status"], "removed");
    assert_eq!(done["id"], f.id);
    assert!(!f.stage().exists() && !f.saved().exists());
    assert_eq!(fs::read_to_string(f.live()).unwrap(), "reviewed");
    assert_eq!(fs::read_to_string(backup).unwrap(), "unrelated");
    assert!(f.command(decide).is_err());
    assert_eq!(f.review()["items"], json!([]));
}

#[test]
fn r147_policy_authority_and_archive_changes_invalidate_the_selection() {
    let f = Fixture::new();
    let view = f.review();
    let request = f.request(f.apply(&view));
    assert!(execute(&f.owner, "other", f.owner.vault_epoch(), request.clone()).is_err());
    assert!(execute(&f.owner, "main", f.owner.vault_epoch() + 1, request).is_err());
    f.owner
        .commit(|s| {
            remember(
                s,
                "retention.policy.v1",
                &json!({"auditDays":365,"usageDays":365,"contentDays":365}),
                12,
            )
        })
        .unwrap();
    assert!(f.command(f.apply(&view)).is_err());
    let page = f.review();
    assert_eq!(page["contentDays"], 365);
    f.owner.commit(|s|{
        s.conn.execute("UPDATE settings SET value_json=json_set(value_json,'$.expires',0) WHERE key=?1",[PENDING]).unwrap();
        Ok(())
    }).unwrap();
    assert!(f.command(f.apply(&page)).is_err());
    let command = f.apply(&f.review());
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(f.command(command.clone()).is_err());
    f.owner.on_vault_unlocked();
    assert!(f.command(command).is_err());
    let command = f.apply(&f.review());
    f.owner
        .commit(|s| {
            s.conn
                .execute("UPDATE worktrees SET quarantined=1", [])
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(f.command(command).is_err());
    assert!(f.saved().exists());
}

#[test]
fn r147_staging_and_lost_receipt_recovery_need_fresh_distinct_decisions() {
    for missing in [false, true] {
        let f = Fixture::new();
        let intent = f.reserve();
        fs::rename(f.saved(), f.stage()).unwrap();
        if missing {
            fs::remove_file(f.stage()).unwrap();
        }
        assert!(f.context().finish(intent).is_err());
        let page = f.review();
        assert_eq!(
            page["items"][0]["state"],
            if missing { "missing" } else { "staged" }
        );
        assert_eq!(f.stage().exists(), !missing);
        let outcome = f.command(f.apply(&page)).unwrap();
        assert_eq!(
            outcome["status"],
            if missing {
                "absenceRecorded"
            } else {
                "removed"
            }
        );
        assert!(!f.stage().exists());
        assert_eq!(fs::read_to_string(f.live()).unwrap(), "reviewed");
    }
}

#[test]
fn r147_changed_source_links_or_interrupted_undo_always_preserve_recovery() {
    for cause in ["same", "link", "hard", "stage", "undo", "live", "foreign"] {
        let f = Fixture::new();
        let intent = f.reserve();
        let other = f.dir.join("other");
        match cause {
            "same" => {
                fs::rename(f.saved(), &other).unwrap();
                write_private_file(&f.saved(), b"original").unwrap();
            }
            "link" => {
                fs::rename(f.saved(), &other).unwrap();
                symlink(&other, f.saved()).unwrap();
            }
            "hard" => fs::hard_link(f.saved(), &other).unwrap(),
            "stage" => fs::write(f.stage(), b"other").unwrap(),
            "undo" => fs::rename(f.live(), f.recovery()).unwrap(),
            "live" => fs::write(f.live(), "later").unwrap(),
            "foreign" => fs::write(f.recovery(), "unknown").unwrap(),
            _ => unreachable!(),
        }
        assert!(f.context().finish(intent).is_err(), "{cause}");
        let blocked = f.review();
        assert_eq!(blocked["items"][0]["state"], "blocked", "{cause}");
        assert!(f.command(f.apply(&blocked)).is_err());
        assert_eq!(fs::read_to_string(f.saved()).unwrap(), "original");
        if cause == "undo" {
            assert_eq!(fs::read_to_string(f.recovery()).unwrap(), "reviewed");
        }
    }
}

#[test]
fn r147_undo_recovery_copy_is_retained_until_the_latest_change_ages_out() {
    let f = Fixture::new();
    f.owner
        .commit(|store| {
            let args = json!({"action":"document.edit","path":"report-0.md","worktreeRoot":f.tree,
            "undoId":f.id,"expectedSha256":hash("reviewed"),"restoreSha256":hash("original")});
            restore(store, f.owner.data_dir().unwrap(), &args, "bound")?;
            Ok(())
        })
        .unwrap();
    let retained = f.review();
    assert_eq!(retained["items"][0]["state"], "retained");
    assert_eq!(retained["items"][0]["copy"], "beforeUndo");
    assert!(f.command(f.apply(&retained)).is_err());
    f.owner
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE settings SET updated_at=12 WHERE key GLOB 'document.undo.v1.*'",
                    [],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    let page = f.review();
    assert_eq!(page["items"][0]["eligibleAtMs"], 12 + DAY * 30);
    assert_eq!(page["items"][0]["state"], "available");
    assert_eq!(fs::read_to_string(f.recovery()).unwrap(), "reviewed");
    assert_eq!(f.command(f.apply(&page)).unwrap()["status"], "removed");
    assert_eq!(fs::read_to_string(f.live()).unwrap(), "original");
    assert!(!f.recovery().exists());
}

#[test]
fn r147_removed_tree_requires_an_exact_matching_cleanup_receipt() {
    let f = Fixture::new();
    fs::rename(&f.tree, f.dir.parent().unwrap().join("elsewhere")).unwrap();
    assert_eq!(f.review()["items"][0]["state"], "blocked");
    let mark =
        |dispatch: &str| {
            f.owner.commit(|s|remember(s,"worktree.cleanup.v1.wt",
        &json!({"state":"removed","dispatch":dispatch,"fingerprint":hash("snapshot"),
            "generation":"g","id":Uuid::new_v4()}),13)).unwrap()
        };
    mark("other");
    assert_eq!(f.review()["items"][0]["state"], "blocked");
    mark("d");
    let page = f.review();
    assert_eq!(page["items"][0]["state"], "available");
    mark("d");
    assert!(f.command(f.apply(&page)).is_err());
    assert_eq!(
        f.command(f.apply(&f.review())).unwrap()["status"],
        "removed"
    );
}

#[test]
fn r147_preview_pages_expire_previous_decisions_and_never_transfer_to_a_backup() {
    let f = Fixture::new();
    let _pending = f.reserve();
    for i in 1..=LIMIT {
        f.add_copy(i, now_ms());
    }
    let page = f.review();
    assert_eq!(page["items"].as_array().unwrap().len(), LIMIT);
    assert_eq!(page["more"], true);
    let turn = json!({"type":"next","previewId":page["previewId"]});
    let tail = f.command(turn.clone()).unwrap();
    assert_eq!(tail["items"].as_array().unwrap().len(), 1);
    assert_eq!(tail["more"], false);
    assert!(f.command(turn).is_err());
    assert!(f.command(f.apply(&page)).is_err());
    let dest = f.dir.parent().unwrap().join("copy.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&dest)
        .unwrap();
    let copy = rusqlite::Connection::open(&dest).unwrap();
    let count:i64=copy.query_row(
        "SELECT COUNT(*) FROM settings WHERE key GLOB 'document.expiry.v1.*' OR key GLOB 'document.undo.v1.*'",
        [],|r|r.get(0)).unwrap();
    assert_eq!(count, 0);
    assert!(f.saved().exists());
}

#[test]
fn r147_sql_failure_after_unlink_keeps_reconciliation_evidence_in_the_writer() {
    let f = Fixture::new();
    let intent = f.reserve();
    f.owner
        .commit(|s| {
            s.conn
                .execute_batch(
                    "CREATE TRIGGER simulate_rollback BEFORE DELETE ON settings
            WHEN old.key GLOB 'document.undo.v1.*' BEGIN SELECT RAISE(ABORT,'unit'); END;",
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(f.context().finish(intent).is_err());
    assert!(!f.saved().exists());
    let missing = f.review();
    assert_eq!(missing["items"][0]["state"], "missing");
    f.owner
        .commit(|s| {
            s.conn
                .execute_batch("DROP TRIGGER simulate_rollback")
                .unwrap();
            Ok(())
        })
        .unwrap();
    let receipt = f.command(f.apply(&missing)).unwrap();
    assert_eq!(receipt["status"], "absenceRecorded");
    assert_eq!(fs::read_to_string(f.live()).unwrap(), "reviewed");
}

#[path = "hosted.rs"]
pub(super) mod hosted;

#[test]
fn r147_restart_and_same_value_policy_replacement_require_new_consent() {
    let mut f = Fixture::new();
    let policy = json!({"auditDays":90,"usageDays":92,"contentDays":30});
    let set = |now| {
        f.owner
            .commit(|s| remember(s, "retention.policy.v1", &policy, now))
            .unwrap()
    };
    set(21);
    let decide = f.apply(&f.review());
    set(22);
    assert!(f.command(decide).is_err());
    let previous = f.apply(&f.review());
    let root = f.owner.data_dir().unwrap().to_path_buf();
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&root, "g").unwrap();
    assert!(
        setting(&f.owner.store_guard().unwrap(), PENDING)
            .unwrap()
            .is_none()
    );
    assert!(f.command(previous).is_err());
    assert_eq!(fs::read_to_string(f.saved()).unwrap(), "original");
    assert_eq!(f.review()["items"][0]["state"], "available");
}
