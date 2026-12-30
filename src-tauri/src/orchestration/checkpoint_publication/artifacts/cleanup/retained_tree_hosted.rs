//! Hosted release process for the real Git interaction only. The exited
//! worker is a supplied fixture, never evidence of actual process cleanup.
use super::*;
use crate::orchestration::{actor_io::ProcessExitProof, adapters::LivenessState};

#[test]
#[ignore = "Requires a disposable local Git checkout on the hosted Linux runner"]
fn orchestration_native_retained_tree_keeps_one_original_dirty_publication() {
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

    fs::write(path.join("guide.txt"), b"changed").unwrap();
    fs::create_dir(path.join("a")).unwrap();
    fs::write(path.join("a").join("说明"), b"binary\x00data").unwrap();
    fs::write(path.join("a.c"), b"").unwrap();
    fs::write(path.join("a0"), b"run").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path.join("a0"), fs::Permissions::from_mode(0o700)).unwrap();
    let wt = crate::orchestration::worktree_mgr::ProvisionedWorktree {
        worktree_id: ID.into(),
        repo_root: root.clone(),
        worktree_path: path.clone(),
        base_commit: head.clone(),
        branch: BRANCH.into(),
        setup_config: None,
        copied_ignored: vec![],
    };
    let preserved = WorktreeManager::default()
        .preserve_attempt_artifacts(&svc, &wt, "T-1", "d-1", now_ms())
        .unwrap();
    assert!(preserved.dirty_preserved && preserved.fully_preserved);
    assert_eq!(preserved.artifact_ref, REFERENCE);
    let index = root.join(".git/worktrees/d-1/index");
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

    let prior_index = fs::read(&index).unwrap();
    assert_eq!(compare(&f)["status"], "different");
    let measured = check(&f);
    assert_eq!(measured["status"], "matched", "{measured}");
    assert_eq!(measured["files"], 4);
    assert_eq!(measured["gitStatusChecked"], false);
    let decision = request(&f, confirm("keep", &measured)).unwrap();
    assert_eq!(decision["status"], "kept");
    assert_eq!(decision["gitStatusChecked"], false);
    assert_eq!(decision["filesChanged"], false);
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    assert_eq!(check(&f)["status"], "same");
    fs::set_permissions(path.join("a0"), fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(check(&f)["status"], "different");
    assert_eq!(fs::read(path.join("guide.txt")).unwrap(), b"changed");
    assert_eq!(fs::read(index).unwrap(), prior_index);
    assert_eq!(fs::read(lock).unwrap(), before);
    assert_eq!(
        git(&["rev-parse", "--verify", REFERENCE]),
        preserved.tree_oid
    );
    assert_eq!(
        git(&["rev-parse", "--verify", &format!("refs/heads/{BRANCH}")]),
        head
    );
    assert_eq!(fs::read(root.join("guide.txt")).unwrap(), b"original");
    assert_eq!(f.state(), serde_json::from_str::<Value>(&f.raw).unwrap());
    active(&f);
}
