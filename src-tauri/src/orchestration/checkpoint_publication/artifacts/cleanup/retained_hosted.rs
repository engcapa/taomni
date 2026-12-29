//! Hosted release process for the real Git interaction only. The exited
//! worker is a supplied fixture, never evidence of actual process cleanup.
use super::*;
use crate::orchestration::{actor_io::ProcessExitProof, adapters::LivenessState};

#[test]
#[ignore = "Requires a disposable local Git checkout on the hosted Linux runner"]
fn orchestration_native_retained_checkout_preserves_a_failed_locked_removal() {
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
    git(&[
        "worktree",
        "lock",
        "--reason",
        "private reason",
        path.to_str().unwrap(),
    ]);
    svc.store_guard()
        .unwrap()
        .conn
        .execute("DELETE FROM settings WHERE key=?1", [MARKER])
        .unwrap();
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
    let lock = root.join(".git/worktrees/d-1/locked");
    let before = fs::read(&lock).unwrap();
    let item = {
        let s = svc.store_guard().unwrap();
        Item::load(&s, &run, ID, now_ms()).unwrap()
    };
    assert!(item.quarantine);
    assert!(item.receipt.verified_at_ms.is_none());
    drop(svc);
    let mut f = Fixture {
        _temp: tmp,
        owner: OrchestrationService::open_persistent(&profile, "g").unwrap(),
        run,
        origin: item.receipt.origin,
        raw: item.raw,
    };
    assert_eq!(
        f.call("main", json!({"type":"inspect","worktreeId":ID}))
            .unwrap()["status"],
        "protected"
    );
    let check = inspect(&f);
    assert_eq!(check["gitLocked"], true);
    assert!(!check.to_string().contains("private reason"));
    let first = call(&f, confirm("compare", &check)).unwrap();
    assert_eq!(first["status"], "matched");
    call(&f, json!({"type":"dismiss","review":first["review"]})).unwrap();
    assert!(call(&f, confirm("keep", &first)).is_err());
    assert!(saved(&f).is_none());
    let confirm_new = compare(&f);
    let kept = call(&f, confirm("keep", &confirm_new)).unwrap();
    assert_eq!(kept["status"], "kept");
    assert_eq!(kept["bytes"], 8);
    assert_eq!(kept["filesChanged"], false);
    assert_eq!(kept["cleanupPending"], true);
    assert_eq!(fs::read(path.join("guide.txt")).unwrap(), b"original");
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    assert_eq!(compare(&f)["status"], "same");
    fs::write(path.join("guide.txt"), b"modified").unwrap();
    assert_eq!(compare(&f)["status"], "different");
    assert_eq!(fs::read(path.join("guide.txt")).unwrap(), b"modified");
    assert_eq!(fs::read(lock).unwrap(), before);
    assert_eq!(
        git(&["rev-parse", "--verify", &format!("refs/heads/{BRANCH}")]),
        head
    );
    assert_eq!(fs::read(root.join("guide.txt")).unwrap(), b"original");
    assert!(git(&["worktree", "list", "--porcelain"]).contains(path.to_str().unwrap()));
    assert_eq!(f.state(), serde_json::from_str::<Value>(&f.raw).unwrap());
    active(&f);
}
