//! Disposable hosted Linux integration only. The scheduler, worktree,
//! unsuccessful Git removal and local profile are real. The exit proof
//! is supplied by this fixture. No worker is run by this test.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof,
    adapters::LivenessState,
    contract::{CreateTaskParams, WorkerDoneParams, WorkerOutcome},
};

#[test]
#[ignore = "Requires a disposable local Git checkout on the hosted Linux runner"]
fn orchestration_native_registration_preserves_only_the_missing_original_checkout_path() {
    interrupted(false);
}

#[test]
#[ignore = "Requires the existing hosted Linux checkout fixture and a disposable private profile"]
fn orchestration_native_unregistered_preserves_only_the_original_reviewed_files() {
    interrupted(true);
}

fn interrupted(move_registration: bool) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("repo");
    let profile = base.join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    fs::create_dir(&root).unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
    git(&["init", "-q", "-b", "main"]);
    fs::write(root.join("guide.txt"), "original").unwrap();
    git(&["add", "guide.txt"]);
    git(&[
        "-c",
        "user.name=QA",
        "-c",
        "user.email=review@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "test",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let svc = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let claim = svc
        .commit(|s| {
            let (run, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: root.to_str().unwrap().into(),
                    base_ref: "main".into(),
                    objective: "Review a registered checkout".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            s.create_task(
                &CreateTaskParams {
                    run_id: run,
                    agent_id: "Codex".into(),
                    title: "Inspect guide".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: Some("inspect".into()),
                },
                now_ms(),
            )?;
            Ok(s.claim_next(now_ms())?.unwrap())
        })
        .unwrap();
    let manager = WorktreeManager::default();
    let wt = manager
        .provision_attempt(
            &svc,
            &base.join("working"),
            &root,
            "main",
            &claim.run_id,
            &claim.task_id,
            &claim.dispatch_id,
            "inspect",
            None,
        )
        .unwrap();
    assert_eq!(wt.worktree_id, format!("wt-{}", claim.dispatch_id));
    assert_eq!(wt.base_commit, head);
    svc.commit(|s| {
        let slot = s
            .conn
            .query_row(
                "SELECT worktree_id FROM dispatches WHERE id=?1",
                [&claim.dispatch_id],
                |r| r.get::<_, String>(0),
            )
            .unwrap();
        assert_ne!(slot, wt.worktree_id);
        s.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
        let revision = s
            .conn
            .query_row(
                "SELECT revision FROM tasks WHERE id=?1",
                [&claim.task_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
            .to_string();
        s.worker_done(
            &WorkerDoneParams {
                task_id: claim.task_id.clone(),
                dispatch_id: claim.dispatch_id.clone(),
                revision,
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec![],
            },
            now_ms(),
        )?;
        s.confirm_stop(&claim.dispatch_id, now_ms())?;
        Ok(())
    })
    .unwrap();
    git(&[
        "worktree",
        "lock",
        "--reason",
        "private reason",
        wt.worktree_path.to_str().unwrap(),
    ]);
    let lock = root
        .join(".git/worktrees")
        .join(&claim.dispatch_id)
        .join("locked");
    let before = fs::read(&lock).unwrap();
    let exited = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        pid: None,
    };
    assert!(
        manager
            .safe_cleanup(&svc, &wt.worktree_id, &exited)
            .is_err()
    );
    svc.commit(|s| s.archive_run(&claim.run_id, now_ms()))
        .unwrap();
    let ledger = |owner: &OrchestrationService| {
        let s = owner.store_guard().unwrap();
        let marker = read(&s, &format!("worktree.cleanup.v1.{}", wt.worktree_id))
            .unwrap()
            .unwrap();
        assert_eq!(marker["state"], "pending");
        let quarantined = s
            .conn
            .query_row(
                "SELECT quarantined FROM worktrees WHERE id=?1",
                [&wt.worktree_id],
                |r| r.get::<_, bool>(0),
            )
            .unwrap();
        assert!(quarantined);
        marker
    };
    let initial = ledger(&svc);
    let call = |owner: &OrchestrationService, op: Value| {
        crate::orchestration::artifact_retirement::execute(
            owner,
            &AuthenticatedPrincipal::desktop_human("main", now_ms()),
            owner.vault_epoch(),
            json!({"generation":"g","runId":claim.run_id,
                "command":{"type":"cleanup","operation":action(op)}}),
        )
    };
    let select = || json!({"type":"inspect","worktreeId":wt.worktree_id});
    let accept = |step: &str, source: &Value| json!({"type":step,"confirmed":true,"review":source["review"],"worktreeId":wt.worktree_id});
    if move_registration {
        // The shared hosted setup has completed. The inspection and both
        // decisions below run solely through production read-only APIs.
        let request = |owner: &OrchestrationService, scope: &str, op: Value| {
            crate::orchestration::artifact_retirement::execute(
                owner,
                &AuthenticatedPrincipal::desktop_human("main", now_ms()),
                owner.vault_epoch(),
                json!({"generation":"g","runId":claim.run_id,
                    "command":{"type":"cleanup","operation":{"type":scope,"action":op}}}),
            )
        };
        let inspect =
            |owner: &OrchestrationService| request(owner, "unregistered", select()).unwrap();
        assert_eq!(inspect(&svc)["reason"], "noBaseline");
        let stage = request(&svc, "retained", select()).unwrap();
        let files = request(&svc, "retained", accept("compare", &stage)).unwrap();
        let kept = request(&svc, "retained", accept("keep", &files)).unwrap();
        assert_eq!(kept["status"], "kept");
        let moved = base.join("retired-metadata");
        let entry = lock.parent().unwrap();
        let pointer = fs::read(wt.worktree_path.join(".git")).unwrap();
        fs::rename(entry, &moved).unwrap();
        let compare = |owner: &OrchestrationService| {
            let view = inspect(owner);
            assert_eq!(view["status"], "unregisteredInspection", "{view}");
            assert_eq!(view["lockedAtBaseline"], true);
            assert_eq!(view["currentLockKnown"], false);
            assert_eq!(view["retainedAtMs"], kept["recordedAtMs"]);
            assert!(view.get("checkout").is_none());
            request(owner, "unregistered", accept("verify", &view)).unwrap()
        };
        let interrupted = compare(&svc);
        assert_eq!(interrupted["status"], "unregisteredReady");
        drop(svc);
        let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
        assert!(request(&owner, "unregistered", accept("record", &interrupted)).is_err());
        let fresh = compare(&owner);
        let done = request(&owner, "unregistered", accept("record", &fresh)).unwrap();
        assert_eq!(done["status"], "unregisteredRecorded");
        assert_eq!(done["cleanupPending"], true);
        assert_eq!(done["quarantined"], true);
        assert_eq!(done["filesChanged"], false);
        assert!(request(&owner, "unregistered", accept("record", &fresh)).is_err());
        drop(owner);
        let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
        let again = compare(&owner);
        assert_eq!(again["status"], "unregisteredSame");
        assert_eq!(again["previousAtMs"], done["recordedAtMs"]);
        assert!(again["review"].is_null());
        assert!(!entry.exists());
        assert_eq!(fs::read(wt.worktree_path.join(".git")).unwrap(), pointer);
        assert_eq!(
            fs::read(wt.worktree_path.join("guide.txt")).unwrap(),
            b"original"
        );
        assert_eq!(fs::read(moved.join("locked")).unwrap(), before);
        assert_eq!(ledger(&owner), initial);
        assert_eq!(call(&owner, select()).unwrap()["reason"], "otherReceipt");
        return;
    }
    assert_eq!(call(&svc, select()).unwrap()["reason"], "partial");
    let offline = base.join("offline");
    fs::rename(&wt.worktree_path, &offline).unwrap();
    let check = |owner: &OrchestrationService| {
        let first = call(owner, select()).unwrap();
        assert_eq!(first["status"], "registrationInspection", "{first}");
        assert_eq!(first["branch"], wt.branch);
        assert_eq!(first["gitLocked"], true);
        assert!(!first.to_string().contains("private reason"));
        call(owner, accept("verify", &first)).unwrap()
    };
    let refused = check(&svc);
    assert_eq!(refused["status"], "registrationReady");
    call(&svc, json!({"type":"dismiss","review":refused["review"]})).unwrap();
    assert!(call(&svc, accept("record", &refused)).is_err());
    let interrupted = check(&svc);
    assert_eq!(interrupted["status"], "registrationReady");
    drop(svc);
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    assert!(call(&owner, accept("record", &interrupted)).is_err());
    let fresh = check(&owner);
    assert_eq!(fresh["status"], "registrationReady");
    let saved = call(&owner, accept("record", &fresh)).unwrap();
    assert_eq!(saved["status"], "registrationRecorded");
    assert_eq!(saved["checkoutMissingHere"], true);
    assert_eq!(saved["adminPresent"], true);
    assert_eq!(saved["filesChanged"], false);
    assert!(call(&owner, accept("record", &fresh)).is_err());
    drop(owner);
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let matched = check(&owner);
    assert_eq!(matched["status"], "registrationSame", "{matched}");
    assert_eq!(matched["previousAtMs"], saved["recordedAtMs"]);
    assert!(matched["review"].is_null());
    assert_eq!(ledger(&owner), initial);
    assert_eq!(fs::read(&lock).unwrap(), before);
    assert_eq!(
        git(&[
            "rev-parse",
            "--verify",
            &format!("refs/heads/{}", wt.branch)
        ]),
        head
    );
    assert_eq!(fs::read(root.join("guide.txt")).unwrap(), b"original");
    assert_eq!(fs::read(offline.join("guide.txt")).unwrap(), b"original");
    assert!(git(&["worktree", "list", "--porcelain"]).contains(wt.worktree_path.to_str().unwrap()));
    fs::rename(&offline, &wt.worktree_path).unwrap();
    let returned = call(&owner, select()).unwrap();
    assert_eq!(returned["reason"], "partial");
    assert_eq!(returned["previousAtMs"], saved["recordedAtMs"]);
    assert_eq!(
        fs::read(wt.worktree_path.join("guide.txt")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(lock).unwrap(), before);
    assert_eq!(ledger(&owner), initial);
}
