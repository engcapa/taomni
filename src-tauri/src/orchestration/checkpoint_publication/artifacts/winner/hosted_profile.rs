//! Full Core service and local Git protocol against a throwaway profile.
//! The fixture seeds a completed worker attempt; it does not run a model,
//! launch a WebView, simulate physical Vault authentication or contact a host.
use super::super::{
    AuthenticatedPrincipal, Entry, OrchestrationService, Path, Repo, Result, WorktreeManager,
    candidate::Candidate, checked_path, json, now_ms, objects, params, refs, write,
};
use super::{FILE, seed};
use crate::orchestration::{artifact_retirement, races, store::snapshot::Directory};
use serde_json::Value;
use std::{cell::Cell, fs, time::Duration};

const TARGET: &str = "run-original";
const ARTIFACT: &str = "refs/taomni/artifacts/winner/d";
const PRIVATE: &str = "refs/taomni/candidates/winner/d";
const RACE: &str = "race-123456abcdef";

struct Owner<'a> {
    service: &'a OrchestrationService,
    id: String,
    revision: String,
    seq: String,
}
impl<'a> Owner<'a> {
    fn new(service: &'a OrchestrationService) -> Self {
        let id = service.subscribe("main").unwrap().subscription_id;
        let s = service.store_guard().unwrap();
        let revision = s
            .conn
            .query_row(
                "SELECT CAST(revision AS TEXT) FROM tasks WHERE id='winner'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let seq=s.conn.query_row("SELECT CAST(seq AS TEXT) FROM events WHERE entity_id=?1 AND event_type='race.winner_selected'",[RACE],|r|r.get(0)).unwrap();
        Self {
            service,
            id,
            revision,
            seq,
        }
    }
    fn call(&self, operation: &str, mut command: Value) -> Result<Value> {
        command["type"] = json!(operation);
        command["againstRunBase"] = json!(TARGET);
        command["target"] = json!({"subscriptionId":self.id,"raceId":RACE,"taskId":"winner",
            "dispatchId":"d","revision":self.revision,"eventSeq":self.seq});
        artifact_retirement::execute(
            self.service,
            &AuthenticatedPrincipal::desktop_human("main", now_ms()),
            self.service.vault_epoch(),
            json!({"generation":"g","runId":"r","command":command}),
        )
    }
    fn check(&self) -> Value {
        self.call("checkWinnerCommit", json!({})).unwrap()["status"].clone()
    }
    fn review(&self, op: &str, object: &str, status: &str) -> String {
        let view = self.call(op, json!({"object":object})).unwrap();
        assert_eq!(view["status"], status);
        view["review"].as_str().unwrap().to_owned()
    }
    fn confirm(&self, op: &str, object: &str, ticket: &str) -> Result<Value> {
        self.call(
            op,
            json!({"object":object,"review":ticket,"confirmed":true}),
        )
    }
}

fn seed_profile(
    service: &OrchestrationService,
    repo: &Repo,
    sample: &Entry,
    worktrees: &Path,
) -> Entry {
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&repo.root, args).unwrap();
    git(&[
        "update-ref",
        &format!("refs/heads/{TARGET}"),
        &sample.base,
        "",
    ]);
    git(&["update-ref", ARTIFACT, &sample.tree, ""]);
    // Provision real linked checkouts before the writer transaction. The
    // winner's registration and selected attempt must agree on these paths.
    let branches = ["race/123456/1-model", "race/123456/2-model"];
    let paths = ["first", "second"].map(|name| worktrees.join(name));
    for (branch, path) in branches.iter().zip(&paths) {
        git(&[
            "worktree",
            "add",
            "--no-checkout",
            "-b",
            branch,
            checked_path(path).unwrap(),
            &sample.base,
        ]);
    }
    service.commit(|s|{
        let mut members=races::seed_selection_fixture(s);
        s.conn.execute("UPDATE runs SET project_id=?1,base_ref=?2,coordinator_principal='desktop-human' WHERE id='r'",
            params![sample.root,TARGET]).unwrap();
        for (member,path) in members.iter_mut().zip(&paths) {
            member.worktree_path=path.to_owned();
            s.conn.execute("UPDATE worktrees SET repo_root=?1,worktree_path=?2,base_commit=?3 WHERE task_id=?4",
                params![sample.root,checked_path(path)?,sample.base,member.task_id]).unwrap();
        }
        s.conn.execute("UPDATE races SET contestants_json=?1 WHERE race_id=?2",
            params![serde_json::to_string(&members).unwrap(),RACE]).unwrap();
        s.conn.execute("UPDATE worktrees SET owner_dispatch_id='d' WHERE id='wt-race-123456-1'",[]).unwrap();
        s.conn.execute("UPDATE dispatches SET settled_at=?1,worktree_id='wt-race-123456-1' WHERE id='d'",
            [sample.preserved+1]).unwrap();
        s.conn.execute("UPDATE grants SET expires_at=?1 WHERE id='grant'",[sample.preserved+60_000]).unwrap();
        s.conn.execute("INSERT INTO worktree_artifacts(worktree_id,task_id,dispatch_id,artifact_ref,tree_oid,
            dirty_preserved,preserved_at_ms,completeness,skipped_json,status_fingerprint)
            VALUES ('wt-race-123456-1','winner','d',?1,?2,1,?3,'complete','[]',?4)",
            params![ARTIFACT,sample.tree,sample.preserved,sample.fingerprint]).unwrap();
        let entry=Entry::read(s,"wt-race-123456-1")?;
        write(s,&entry.owned_key(),&entry.seal(s,repo)?,entry.preserved)?;
        races::select_race_winner(s,RACE,"winner",&members,sample.preserved+2)?;
        Ok(entry)
    }).unwrap()
}

#[test]
#[ignore = "Hosted only: two durable Core writers, real Git contention and the full review TTL"]
fn orchestration_native_private_winner_recovery_after_restart() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let profile = base.join("profile");
    Directory::create(&profile).unwrap();
    let repo_root = base.join("repo");
    fs::create_dir(&repo_root).unwrap();
    let sample = seed(&repo_root, "sha1");
    let repo = objects::repository(&sample.root).unwrap();
    let open = || OrchestrationService::open_persistent(&profile, "g").unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&repo.root, args).unwrap();
    let first = open();
    let entry = seed_profile(&first, &repo, &sample, &base);
    let candidate = Candidate::for_entry(&entry).unwrap();
    let reference = format!("refs/heads/{TARGET}");
    let listing = || {
        git(&[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname):%(objectname)",
        ])
    };
    let original = listing();
    let index = fs::read(repo.common.join("index")).unwrap();
    let host = Owner::new(&first);
    let preview = host
        .call("inspectWinnerFiles", json!({"previewCommit":true}))
        .unwrap();
    assert_eq!(preview["status"], "planned");
    assert_eq!(preview["candidate"]["object"], candidate.object);
    let old = host.review("reviewWinnerCommit", &candidate.object, "ready");
    let blocked = Cell::new(false);
    refs::CandidateUpdate::new(
        PRIVATE,
        &candidate.object,
        ARTIFACT,
        &entry.tree,
        &reference,
        &entry.base,
    )
    .unwrap()
    .verify_absence(&repo, || Ok(()), &|finish| {
        // A separate real git update-ref process owns all three locks.
        // The real save still persists its intent before failing to publish.
        let reply = host.confirm("saveWinnerCommit", &candidate.object, &old)?;
        assert_eq!(reply["status"], "uncertain");
        blocked.set(true);
        finish()
    })
    .unwrap();
    assert!(blocked.get());
    assert_eq!(listing(), original);
    assert_eq!(host.check(), "uncertain");
    let started: i64 = first
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT created_at FROM audit_log WHERE policy='race.commit.v1' AND result='pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let previous_subscription = host.id.clone();
    drop(host);
    drop(first);
    let second = open();
    assert!(!second.has_subscription(&previous_subscription));
    let host = Owner::new(&second);
    assert_ne!(host.id, previous_subscription);
    assert!(
        host.confirm("saveWinnerCommit", &candidate.object, &old)
            .is_err()
    );
    let deadline = started + super::super::TTL;
    if now_ms() < deadline {
        std::thread::sleep(Duration::from_millis(
            (deadline - now_ms()).max(0) as u64 + 50,
        ));
    }
    assert_eq!(host.check(), "recoveryAvailable");
    assert_eq!(listing(), original);
    let recovery = host.review("reviewWinnerRecovery", &candidate.object, "recoveryReady");
    // Even a valid fresh recovery ticket is not a save grant. Attempting
    // to use it as one consumes that offer without writing a Git ref.
    assert!(
        host.confirm("saveWinnerCommit", &candidate.object, &recovery)
            .is_err()
    );
    let recovery = host.review("reviewWinnerRecovery", &candidate.object, "recoveryReady");
    let closed = host
        .confirm("confirmWinnerRecovery", &candidate.object, &recovery)
        .unwrap();
    assert_eq!(closed["status"], "recoveryClosed");
    assert_eq!(listing(), original);
    assert_eq!(host.check(), "absent");
    assert!(
        host.confirm("confirmWinnerRecovery", &candidate.object, &recovery)
            .is_err()
    );
    let fresh = host.review("reviewWinnerCommit", &candidate.object, "ready");
    let saved = host
        .confirm("saveWinnerCommit", &candidate.object, &fresh)
        .unwrap();
    assert_eq!(saved["status"], "saved");
    assert_eq!(host.check(), "saved");
    assert_eq!(
        host.call("checkWinnerBranchResult", json!({})).unwrap()["status"],
        "branchAtOriginalBase"
    );
    assert_eq!(git(&["rev-parse", PRIVATE]), candidate.object);
    assert_eq!(git(&["rev-parse", &reference]), entry.base);
    assert_eq!(git(&["rev-parse", "HEAD"]), entry.base);
    assert_eq!(fs::read(repo.common.join("index")).unwrap(), index);
    assert_eq!(fs::read(repo_root.join(FILE)).unwrap(), b"unstaged\n");
    assert_eq!(
        fs::read(repo_root.join("untracked.txt")).unwrap(),
        b"local\n"
    );
    let records = second
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT group_concat(result,',') FROM (SELECT result FROM audit_log
         WHERE policy='race.commit.v1' ORDER BY id)",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap();
    assert_eq!(records, "pending,absenceConfirmed,pending,saved");
}
