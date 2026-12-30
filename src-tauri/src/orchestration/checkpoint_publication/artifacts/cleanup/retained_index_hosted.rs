//! Hosted Linux only. Exercise real isolated Git state, a complete
//! publication and the production cleanup attempt without a checkout lock.
//! The supplied exit proof does not attest to a real worker exit.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof, adapters::LivenessState, worktree_mgr::ProvisionedWorktree,
};

fn run(mode: &str) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("repo");
    let profile = base.join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    fs::create_dir(&root).unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "index.version", "2"]);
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
        "baseline",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let svc = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let (run, folder, _) = seed(&svc, &root, &base.join("working"), &head);
    git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        BRANCH,
        folder.to_str().unwrap(),
        "HEAD",
    ]);
    let linked = |args: &[&str]| WorktreeManager::run_safe_git(&folder, args).unwrap();
    svc.store_guard()
        .unwrap()
        .conn
        .execute("DELETE FROM settings WHERE key=?1", [MARKER])
        .unwrap();
    let name = if mode == "AM" {
        "second.txt"
    } else {
        "guide.txt"
    };
    let item = folder.join(name);
    if mode != "working" {
        fs::write(&item, "stage content").unwrap();
        linked(&["add", "--", name]);
    }
    if mode == "MD" {
        fs::remove_file(&item).unwrap();
    } else if mode != "index" {
        fs::write(&item, "published local contents").unwrap();
    }
    if mode == "ignored" {
        fs::write(root.join(".git/info/exclude"), "local.cache\n").unwrap();
        fs::write(folder.join("local.cache"), "ignored test detail").unwrap();
    }
    let local = root.join(".git/worktrees/d-1");
    private_root(&base, &root.join(".git"));
    let index = local.join("index");
    fs::set_permissions(&index, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!local.join("locked").exists());
    let status = WorktreeManager::run_safe_git_bytes(
        &folder,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .unwrap();
    let tag = match mode {
        "working" => " M",
        "index" => "M ",
        "ignored" => "MM",
        other => other,
    };
    assert_eq!(&status[..2], tag.as_bytes());
    let before = fs::read(&index).unwrap();
    let remote = fs::read(root.join(".git/index")).unwrap();
    let admin = fs::read(local.join("gitdir")).unwrap();
    let staged = linked(&["rev-parse", &format!(":{name}")]);
    let wt = ProvisionedWorktree {
        worktree_id: ID.into(),
        repo_root: root.clone(),
        worktree_path: folder.clone(),
        base_commit: head.clone(),
        branch: BRANCH.into(),
        setup_config: None,
        copied_ignored: vec![],
    };
    let mgr = WorktreeManager::default();
    let preserved = mgr
        .preserve_attempt_artifacts(&svc, &wt, "T-1", "d-1", now_ms())
        .unwrap();
    assert_eq!(fs::read(&index).unwrap(), before);
    assert!(preserved.dirty_preserved);
    assert_eq!(preserved.artifact_ref, REFERENCE);
    if mode != "ignored" {
        assert!(preserved.fully_preserved);
    }
    let proof = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        pid: None,
    };
    let outcome = mgr.safe_cleanup(&svc, ID, &proof);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), remote);
    assert_eq!(
        git(&["rev-parse", "--verify", REFERENCE]),
        preserved.tree_oid
    );
    assert_eq!(
        git(&["rev-parse", "--verify", &format!("refs/heads/{BRANCH}")]),
        head
    );
    assert_eq!(fs::read(root.join("guide.txt")).unwrap(), b"original");
    if matches!(mode, "working" | "index") {
        outcome.unwrap();
        assert!(!folder.exists() && !local.exists());
        let state = read(&svc.store_guard().unwrap(), MARKER).unwrap().unwrap();
        assert_eq!(state["state"], "removed");
        assert!(state.get("stageHold").is_none());
        return;
    }
    assert!(outcome.is_err());
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(local.join("gitdir")).unwrap(), admin);
    assert_eq!(linked(&["rev-parse", &format!(":{name}")]), staged);
    assert_eq!(git(&["cat-file", "blob", &staged]), "stage content");
    if mode == "MD" {
        assert!(!item.exists());
    } else {
        assert_eq!(fs::read(item).unwrap(), b"published local contents");
    }
    if mode == "ignored" {
        assert_eq!(
            fs::read(folder.join("local.cache")).unwrap(),
            b"ignored test detail"
        );
        return;
    }
    let (raw, origin) = {
        let store = svc.store_guard().unwrap();
        let raw = read(&store, MARKER).unwrap().unwrap();
        assert_eq!(raw["stageHold"], "overlap");
        let raw = raw.to_string();
        let receipt = origin::load(&store, ID, &raw).unwrap();
        assert!(receipt.verified_at_ms.is_none());
        (raw, receipt.origin)
    };
    drop(svc);
    let f = Fixture {
        _temp: tmp,
        owner: OrchestrationService::open_persistent(&profile, "g").unwrap(),
        run,
        origin,
        raw,
    };
    let result = evaluate(&f);
    assert_eq!(result["indexScope"]["hold"], "overlap");
    assert_eq!(result["staging"]["original"], "exact");
    assert_eq!(result["staging"]["diskMatchesPublished"], true);
    assert_eq!(result["staging"]["stagingMatchesPublished"], false);
    let counter = if mode == "MD" {
        "indexOnly"
    } else {
        "contentOnly"
    };
    assert_eq!(result["staging"]["counts"][counter], 1);
    assert!(mgr.safe_cleanup(&f.owner, ID, &proof).is_err());
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(local.join("gitdir")).unwrap(), admin);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), remote);
    assert_eq!(git(&["cat-file", "blob", &staged]), "stage content");
    assert_eq!(linked(&["rev-parse", &format!(":{name}")]), staged);
    active(&f);
}

#[test]
#[ignore = "Hosted Linux only. A fixture exit proof and an unlocked disposable Git worktree are required"]
fn orchestration_native_staging_protects_unpublished_versions_before_removal_and_after_restart() {
    for scenario in ["MM", "AM", "MD", "ignored"] {
        run(scenario);
        println!("Verified isolated staging hold {scenario}");
    }
}

#[test]
#[ignore = "Hosted Linux only. Original eligibility for ordinary changes must remain intact"]
fn orchestration_native_staging_preserves_existing_eligible_single_version_cleanup() {
    for scenario in ["working", "index"] {
        run(scenario);
        println!("Verified isolated ordinary cleanup {scenario}");
    }
}
