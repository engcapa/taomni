//! Real Git is reserved for the isolated runner. Exercise the actual
//! removal command, fail only the last receipt and reopen the same profile.
use super::*;
use crate::orchestration::{actor_io::ProcessExitProof, adapters::LivenessState};

#[test]
#[ignore = "Requires a disposable local Git checkout on the hosted Linux runner"]
fn orchestration_native_checkout_reconciliation_preserves_replacements_and_closes_the_original_receipt()
 {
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
    let (run, path, _) = seed(&svc, &root, &base.join("working"), &head);
    git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        BRANCH,
        path.to_str().unwrap(),
        "HEAD",
    ]);
    let keep = base.join("other");
    git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        keep.to_str().unwrap(),
        "HEAD",
    ]);
    let offline = base.join("stored-elsewhere");
    fs::rename(&keep, &offline).unwrap();
    svc.store_guard().unwrap().conn.execute_batch(
        "DELETE FROM settings WHERE key LIKE 'worktree.cleanup.%';
         CREATE TEMP TRIGGER stop_update BEFORE UPDATE OF value_json ON settings
         WHEN NEW.key='worktree.cleanup.v1.wt-d-1' AND json_extract(NEW.value_json,'$.state')='removed'
         BEGIN SELECT RAISE(ABORT,'stop'); END;"
    ).unwrap();
    // As in the worktree manager tests, process exit is a supplied fixture.
    // This test asserts only real Git and store behavior.
    let exited = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        pid: None,
    };
    assert!(
        WorktreeManager::default()
            .safe_cleanup(&svc, ID, &exited)
            .is_err()
    );
    assert!(matches!(path.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound));
    drop(svc);
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let call = |operation: Value| {
        crate::orchestration::artifact_retirement::execute(
            &owner,
            &actor,
            owner.vault_epoch(),
            json!({"generation":"g","runId":run,
            "command":{"type":"cleanup","operation":operation}}),
        )
    };
    let inspect = || call(json!({"type":"inspect","worktreeId":ID})).unwrap();
    let apply = |ticket: &Value| {
        call(
            json!({"type":"apply","worktreeId":ID,"decision":ticket["decision"],
        "review":ticket["review"],"confirmed":true}),
        )
    };
    let prior = inspect();
    assert_eq!(prior["decision"], "closeReceipt");
    assert_eq!(prior["quarantined"], true);
    call(json!({"type":"dismiss","review":prior["review"]})).unwrap();
    assert!(apply(&prior).is_err());
    let second = inspect();
    fs::create_dir(&path).unwrap();
    fs::write(path.join("keep"), "leave here").unwrap();
    assert!(apply(&second).is_err());
    assert_eq!(fs::read_to_string(path.join("keep")).unwrap(), "leave here");
    assert_eq!(inspect()["status"], "protected");
    fs::rename(&path, base.join("retained")).unwrap();
    assert!(apply(&second).is_err());
    let last = inspect();
    let receipt = apply(&last).unwrap();
    assert_eq!(receipt["status"], "receiptClosed");
    assert_eq!(receipt["filesChanged"], false);
    assert_eq!(receipt["quarantined"], true);
    assert!(apply(&last).is_err());
    assert_eq!(
        git(&["rev-parse", "--verify", &format!("refs/heads/{BRANCH}")]),
        head
    );
    assert!(git(&["worktree", "list", "--porcelain"]).contains(keep.to_str().unwrap()));
    assert_eq!(
        fs::read_to_string(offline.join("guide.txt")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(root.join("guide.txt")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(base.join("retained/keep")).unwrap(),
        "leave here"
    );
}
