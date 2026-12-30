//! Hosted-only Git integration. Generate actual v3 extended entries,
//! preserve bytes under the original dispatch, run the production
//! cleanup path, then inspect the quarantined attempt after restart.
//! This fixture supplies the exit proof and cannot attest a Worker exit.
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
    let skip = matches!(mode, "hidden" | "missing" | "mixed");
    let intent = matches!(mode, "intent" | "mixed" | "withdrawn");
    assert!(skip || intent);
    let guide = folder.join("guide.txt");
    let draft = folder.join("draft.txt");
    if mode == "mixed" {
        fs::write(&guide, b"separate staged contents").unwrap();
        linked(&["add", "--", "guide.txt"]);
    }
    if intent {
        fs::write(&draft, b"local future file").unwrap();
        linked(&["add", "-N", "--", "draft.txt"]);
        if mode == "withdrawn" {
            fs::remove_file(&draft).unwrap();
        }
    }
    if skip {
        linked(&["update-index", "--skip-worktree", "--", "guide.txt"]);
        if mode == "missing" {
            fs::remove_file(&guide).unwrap();
        } else {
            fs::write(&guide, b"changed behind skip-worktree").unwrap();
        }
        assert_eq!(
            linked(&["ls-files", "-v", "--", "guide.txt"]),
            "S guide.txt"
        );
    }
    let local = root.join(".git/worktrees/d-1");
    let index = local.join("index");
    private_root(&base, &root.join(".git"));
    fs::set_permissions(&index, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!local.join("locked").exists());
    let before = fs::read(&index).unwrap();
    // No fabricated version header. Git selected v3 for technical flags.
    assert_eq!(&before[..8], b"DIRC\0\0\0\x03");
    let status = WorktreeManager::run_safe_git_bytes(
        &folder,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .unwrap();
    if matches!(mode, "hidden" | "missing") {
        assert!(status.is_empty());
    }
    if mode == "mixed" {
        assert!(status.windows(12).any(|s| s == b"M  guide.txt"));
    }
    let staged = linked(&["rev-parse", ":guide.txt"]);
    let original = if mode == "mixed" {
        "separate staged contents"
    } else {
        "original"
    };
    assert_eq!(git(&["cat-file", "blob", &staged]), original);
    let primary = fs::read(root.join(".git/index")).unwrap();
    let reverse = fs::read(local.join("gitdir")).unwrap();
    let forward = fs::read(folder.join(".git")).unwrap();
    let raw_guide = fs::read(&guide).ok();
    let raw_draft = fs::read(&draft).ok();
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
    let published = mgr
        .preserve_attempt_artifacts(&svc, &wt, "T-1", "d-1", now_ms())
        .unwrap();
    assert!(published.dirty_preserved && published.fully_preserved);
    assert_eq!(published.artifact_ref, REFERENCE);
    assert_eq!(fs::read(&index).unwrap(), before);
    let objects = git(&["count-objects", "-v"]);
    let proof = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        pid: None,
    };
    assert!(mgr.safe_cleanup(&svc, ID, &proof).is_err());
    let (raw, origin) = {
        let s = svc.store_guard().unwrap();
        let state = read(&s, MARKER).unwrap().unwrap();
        assert_eq!(state["state"], "pending");
        assert_eq!(state["stageHold"], "unresolved");
        let raw = state.to_string();
        let receipt = origin::load(&s, ID, &raw).unwrap();
        assert!(receipt.verified_at_ms.is_none());
        (raw, receipt.origin)
    };
    drop(svc);
    let mut f = Fixture {
        _temp: tmp,
        owner: OrchestrationService::open_persistent(&profile, "g").unwrap(),
        run,
        origin,
        raw,
    };
    let owner = subscriber(&f);
    let observation = compare3(&f, &owner);
    assert_eq!(observation["indexScope"]["hold"], "unresolved");
    assert_eq!(observation["staging"]["original"], "exact");
    assert_eq!(observation["staging"]["diskMatchesPublished"], true);
    let checked = &observation["staging"]["coverage"];
    assert_eq!(observation["staging"]["staged"], 1);
    assert_eq!(
        checked["skipped"]["contentOnly"],
        u8::from(skip && mode != "missing")
    );
    assert_eq!(checked["skipped"]["indexOnly"], u8::from(mode == "missing"));
    assert_eq!(
        checked["intentPresent"],
        u8::from(intent && mode != "withdrawn")
    );
    assert_eq!(checked["intentMissing"], u8::from(mode == "withdrawn"));
    assert_eq!(checked["diskOnly"], 0);
    let receipt = keep(&f, &owner, &observation);
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let verified = compare3(&f, &subscriber(&f));
    assert_eq!(verified["observation"], "same");
    assert_eq!(
        verified["indexScope"]["observedAtMs"],
        receipt["recordedAtMs"]
    );
    assert!(verified["review"].is_null());
    assert!(mgr.safe_cleanup(&f.owner, ID, &proof).is_err());
    active(&f);
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), primary);
    assert_eq!(fs::read(local.join("gitdir")).unwrap(), reverse);
    assert_eq!(fs::read(folder.join(".git")).unwrap(), forward);
    assert_eq!(fs::read(&guide).ok(), raw_guide);
    assert_eq!(fs::read(&draft).ok(), raw_draft);
    assert_eq!(git(&["count-objects", "-v"]), objects);
    assert_eq!(
        git(&["rev-parse", "--verify", REFERENCE]),
        published.tree_oid
    );
    assert_eq!(
        git(&["rev-parse", "--verify", &format!("refs/heads/{BRANCH}")]),
        head
    );
    assert_eq!(git(&["cat-file", "blob", &staged]), original);
    assert_eq!(linked(&["rev-parse", ":guide.txt"]), staged);
}

#[test]
#[ignore = "Hosted Linux only. Git-generated skip-worktree, hidden changes and separate disk versions"]
fn orchestration_native_git_v3_hidden_copies_stay_quarantined_and_verifiable() {
    for scenario in ["hidden", "missing", "mixed"] {
        run(scenario);
        println!("Verified Git v3 staging {scenario}");
    }
}

#[test]
#[ignore = "Hosted Linux only. Exercise real Git intent-to-add, including a removed candidate"]
fn orchestration_native_git_v3_intent_placeholders_do_not_become_staged_blobs() {
    for scenario in ["intent", "withdrawn"] {
        run(scenario);
        println!("Verified Git v3 staging {scenario}");
    }
}
