//! Hosted Linux only. The Git repository, checkout, loose blob, full
//! publication, quarantine and private output use the real production
//! chain. The fixture supplies the dispatch and exit proof, so this does
//! not attest a Worker lifecycle, desktop approval or OS input.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof, adapters::LivenessState, worktree_mgr::ProvisionedWorktree,
};

fn run(version: u8, only: bool) {
    exercise(version, only, false);
}

fn exercise(version: u8, only: bool, reconcile: bool) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("repo");
    let home = base.join("profile");
    crate::orchestration::store::snapshot::Directory::create(&home).unwrap();
    fs::create_dir(&root).unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "config",
        "index.version",
        if version == 4 { "4" } else { "2" },
    ]);
    fs::write(root.join("guide.txt"), "original").unwrap();
    fs::write(root.join(NOTE), "earlier draft").unwrap();
    git(&["add", "--", "guide.txt", NOTE]);
    git(&[
        "-c",
        "user.name=QA",
        "-c",
        "user.email=review@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "public stage baseline",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let service = OrchestrationService::open_persistent(&home, "g").unwrap();
    let (run, checkout, _) = seed(&service, &root, &base.join("working"), &head);
    git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        BRANCH,
        checkout.to_str().unwrap(),
        "HEAD",
    ]);
    service
        .store_guard()
        .unwrap()
        .conn
        .execute("DELETE FROM settings WHERE key=?1", [MARKER])
        .unwrap();
    let linked = |args: &[&str]| WorktreeManager::run_safe_git(&checkout, args).unwrap();
    let file = checkout.join(NOTE);
    fs::write(&file, TEXT).unwrap();
    linked(&["add", "--", NOTE]);
    if only {
        fs::remove_file(&file).unwrap();
    } else {
        fs::write(&file, "separate working file").unwrap();
    }
    if version == 3 {
        linked(&["update-index", "--skip-worktree", "--", "guide.txt"]);
    }
    if version == 4 {
        linked(&["update-index", "--index-version", "4"]);
    }
    let hash = linked(&["rev-parse", &format!(":{NOTE}")]);
    assert_eq!(hash, hex::encode(oid(TEXT.as_bytes())));
    assert_eq!(git(&["cat-file", "blob", &hash]), TEXT);
    let common = root.join(".git");
    let admin = common.join("worktrees/d-1");
    let index = admin.join("index");
    let objects = common.join("objects");
    let fanout = objects.join(&hash[..2]);
    let loose = fanout.join(&hash[2..]);
    let raw = fs::read(&loose).unwrap();
    private_root(&base, &common);
    for dir in [&objects, &objects.join("info"), &fanout, &checkout] {
        assert!(dir.starts_with(&base) && dir.symlink_metadata().unwrap().is_dir());
        private(dir, 0o700);
    }
    private(&index, 0o600);
    private(&checkout.join("guide.txt"), 0o600);
    if !only {
        private(&file, 0o600);
    }
    private(&loose, 0o400);
    let before = fs::read(&index).unwrap();
    assert_eq!(&before[..8], &[b'D', b'I', b'R', b'C', 0, 0, 0, version]);
    let status = WorktreeManager::run_safe_git_bytes(
        &checkout,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .unwrap();
    let expected = if only { "MD" } else { "MM" };
    assert_eq!(status, format!("{expected} {NOTE}\0").as_bytes());
    let prior = fs::read(&file).ok();
    let original_index = fs::read(common.join("index")).unwrap();
    let wt = ProvisionedWorktree {
        worktree_id: ID.into(),
        repo_root: root.clone(),
        worktree_path: checkout.clone(),
        base_commit: head,
        branch: BRANCH.into(),
        setup_config: None,
        copied_ignored: vec![],
    };
    let mgr = WorktreeManager::default();
    // seed() records dispatch settlement at 4 and run archival at 7.
    let publication = mgr
        .preserve_attempt_artifacts(&service, &wt, "T-1", "d-1", 4)
        .unwrap();
    assert!(publication.fully_preserved && publication.dirty_preserved);
    assert_eq!(publication.artifact_ref, REFERENCE);
    let object_inventory = git(&["count-objects", "-v"]);
    let exit = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        pid: None,
    };
    assert!(mgr.safe_cleanup(&service, ID, &exit).is_err());
    let (raw_intent, origin) = {
        let s = service.store_guard().unwrap();
        let state = read(&s, MARKER).unwrap().unwrap();
        assert_eq!(state["stageHold"], "overlap");
        assert_eq!(state["state"], "pending");
        let key = state.to_string();
        let receipt = origin::load(&s, ID, &key).unwrap();
        assert!(receipt.verified_at_ms.is_none());
        (key, receipt.origin)
    };
    let f = reopen(Fixture {
        _temp: tmp,
        owner: service,
        run,
        raw: raw_intent,
        origin,
    });
    let sub = account(&f);
    let first = preview(&f, &sub);
    let cancel = json!({"type":"dismiss","review":first["review"]});
    send(&f, &sub, cancel).unwrap();
    assert!(send(&f, &sub, save_copy(&first)).is_err());
    assert!(!destination(&f, &first).exists());
    let view = preview(&f, &sub);
    assert_eq!(view["format"], version);
    assert_eq!(view["text"], TEXT);
    assert_eq!(view["onlyStaged"], only);
    let request = save_copy(&view);
    let path = destination(&f, &view);
    let f = if reconcile {
        interrupted::block(&f, POLICY, "stored");
        assert!(send(&f, &sub, request.clone()).is_err());
        interrupted::resume(&f);
        let before = interrupted::identity(&path);
        let f = reopen(f);
        let owner = account(&f);
        let uncertain = inspect_copy(&f, &owner);
        assert_eq!(uncertain["status"], "uncertain");
        let scope = send(&f, &owner, interrupted::probe(&uncertain)).unwrap();
        assert_eq!(scope["status"], "receiptScope");
        let check = send(&f, &owner, interrupted::examine(&scope)).unwrap();
        assert_eq!(check["text"], TEXT);
        let confirm = interrupted::confirm(&scope, &check);
        let receipt = send(&f, &owner, confirm.clone()).unwrap();
        assert_eq!(receipt["status"], "registered");
        assert_eq!(receipt["filesChanged"], false);
        assert!(send(&f, &owner, confirm).is_err());
        assert_eq!(before, interrupted::identity(&path));
        f
    } else {
        drop(send(&f, &sub, request.clone()).unwrap());
        f
    };
    let f = reopen(f);
    let latest = account(&f);
    let offer = inspect_copy(&f, &latest);
    assert_eq!(offer["stored"], view["operationId"]);
    let stored = send(&f, &latest, read_copy(&offer)).unwrap();
    assert_eq!(stored["status"], "opened");
    assert_eq!(stored["text"], TEXT);
    assert_eq!(fs::read_to_string(&path).unwrap(), TEXT);
    assert_eq!(path.metadata().unwrap().mode() & 0o7777, 0o600);
    assert_eq!(
        path.parent().unwrap().metadata().unwrap().mode() & 0o7777,
        0o700
    );
    assert!(send(&f, &latest, request).is_err());
    assert_eq!(fs::read(&loose).unwrap(), raw);
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(common.join("index")).unwrap(), original_index);
    assert_eq!(fs::read(&file).ok(), prior);
    assert_eq!(git(&["count-objects", "-v"]), object_inventory);
    assert_eq!(git(&["cat-file", "blob", &hash]), TEXT);
    assert_eq!(git(&["rev-parse", REFERENCE]), publication.tree_oid);
    assert!(!admin.join("index.lock").exists());
    assert!(mgr.safe_cleanup(&f.owner, ID, &exit).is_err());
    active(&f);
    println!("Verified independent Git v{version} public staged copy and restart");
}

#[test]
#[ignore = "Hosted Linux Git index v2 required"]
fn orchestration_native_stage_copy_v2_preserves_the_independent_working_file() {
    run(2, false);
}
#[test]
#[ignore = "Hosted Linux Git index v3 required"]
fn orchestration_native_stage_copy_v3_recovers_the_single_staged_version_without_the_disk_file() {
    run(3, true);
}
#[test]
#[ignore = "Hosted Linux Git index v4 required"]
fn orchestration_native_stage_copy_v4_preserves_the_exact_compressed_index_and_publication() {
    run(4, false);
}

#[test]
#[ignore = "Hosted Linux only with a real isolated publication and interrupted receipt"]
fn orchestration_native_private_receipt_reopens_v2_v3_and_v4_without_rewriting_the_copy() {
    for (version, only) in [(2, false), (3, true), (4, false)] {
        exercise(version, only, true);
        println!("Reconciled original Git v{version} staged receipt without rewriting the file");
    }
}
