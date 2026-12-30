//! Worktree provisioning, artifact integrity preservation, and safe cleanup regressions (R3-02 / CR-06).

use super::*;
use crate::orchestration::adapters::LivenessState;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
use std::os::unix::fs::PermissionsExt;

pub(super) fn init_git_repo(dir: &Path) {
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "QA"],
        vec!["config", "user.email", "qa@example.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(dir.join("app.txt"), "v1\n").unwrap();
    std::fs::write(dir.join("obsolete.txt"), "to-be-deleted\n").unwrap();
    std::fs::create_dir_all(dir.join(".taomni")).unwrap();
    std::fs::write(
        dir.join(".taomni/worktree.json"),
        r#"{"setup":[{"program":"echo","args":["hi"],"relativeCwd":"."}],"copyIgnored":["local.sample"]}"#,
    )
    .unwrap();
    std::fs::write(dir.join(".gitignore"), "local.sample\n").unwrap();
    std::fs::write(dir.join("local.sample"), "safe-config").unwrap();
    assert!(
        Command::new("git")
            .current_dir(dir)
            .args([
                "add",
                "app.txt",
                "obsolete.txt",
                ".gitignore",
                ".taomni/worktree.json"
            ])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(dir)
            .args(["commit", "-qm", "init"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(dir.join("app.txt"), "user-uncommitted-draft\n").unwrap();
}

pub(super) fn setup_settled_dispatch(
    svc: &OrchestrationService,
    repo: &Path,
) -> (String, String, String) {
    svc.commit(|s| {
        let (r, _) = s.create_run(
            "human",
            &CreateRunParams {
                project_id: repo.to_string_lossy().into_owned(),
                base_ref: "main".into(),
                objective: "Worktree test".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            now_ms(),
        )?;
        let (t, _, _) = s.create_task(
            &CreateTaskParams {
                run_id: r.clone(),
                title: "T1".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: Some("task/t1".into()),
            },
            now_ms(),
        )?;
        let c = s.claim_next(now_ms())?.unwrap();
        Ok((r, t, c.dispatch_id))
    })
    .unwrap()
}

pub(super) fn mark_dispatch_settled(svc: &OrchestrationService, disp_id: &str) {
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE dispatches SET state = 'settled', slot_held = 0, settled_at = 1 WHERE id = ?1",
                [disp_id],
            )
            .map_err(|e| store_err("settle test disp", e))?;
        Ok(())
    })
    .unwrap();
}

fn confirmed_exit() -> ProcessExitProof {
    ProcessExitProof {
        pid: Some(1),
        exit_code: Some(0),
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
    }
}

#[test]
fn provision_isolated_worktree_enforces_setup_digest_and_safe_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    let wt_root = tmp.path().join("worktrees");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo);

    let svc = OrchestrationService::open_in_memory("gen-wt").unwrap();
    let (run_id, task_id, disp_id) = setup_settled_dispatch(&svc, &repo);
    let mgr = WorktreeManager::default();

    let bad_binding = SetupApprovalBinding {
        repo_root: std::fs::canonicalize(&repo)
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        base_commit: "0000000000000000000000000000000000000000".into(),
        config_digest: "deadbeef".into(),
        environment_id: "local".into(),
    };
    assert_eq!(
        mgr.provision_attempt(
            &svc,
            &wt_root,
            &repo,
            "main",
            &run_id,
            &task_id,
            "d-bad",
            "b",
            Some(&bad_binding)
        )
        .unwrap_err()
        .code,
        ErrorCode::PreviewStale
    );

    let protected: bool = svc
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT quarantined=1 AND setup_digest IS NULL AND owner_dispatch_id='d-bad'
         FROM worktrees WHERE id='wt-d-bad'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(protected);
    assert!(
        !wt_root
            .join(&run_id)
            .join("d-bad")
            .join("local.sample")
            .exists()
    );

    let prov = mgr
        .provision_attempt(
            &svc, &wt_root, &repo, "main", &run_id, &task_id, &disp_id, "task/t1", None,
        )
        .unwrap();
    assert!(prov.branch.starts_with("taomni/"));
    let sym =
        WorktreeManager::run_safe_git(&prov.worktree_path, &["symbolic-ref", "--short", "HEAD"])
            .unwrap();
    assert_eq!(sym, prov.branch);
    assert_eq!(
        std::fs::read_to_string(prov.worktree_path.join("app.txt")).unwrap(),
        "v1\n"
    );
    // A repository declaration alone can never release this file.
    assert!(!prov.worktree_path.join("local.sample").exists());
    assert!(prov.copied_ignored.is_empty());
    assert_eq!(
        std::fs::read_to_string(repo.join("local.sample")).unwrap(),
        "safe-config"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("app.txt")).unwrap(),
        "user-uncommitted-draft\n"
    );

    // Modify text, add binary file, and perform a STAGED deletion (`git rm obsolete.txt`) (R3-02).
    std::fs::write(prov.worktree_path.join("app.txt"), "v1\nworker-change\n").unwrap();
    let binary_bytes: Vec<u8> = vec![0x00, 0xFF, 0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    std::fs::write(prov.worktree_path.join("img.bin"), &binary_bytes).unwrap();
    WorktreeManager::run_safe_git(&prov.worktree_path, &["rm", "-q", "obsolete.txt"]).unwrap();

    // Unconfirmed exit blocked.
    let unconfirmed = ProcessExitProof {
        pid: Some(1),
        exit_code: None,
        confirmed_exited: false,
        liveness: LivenessState::Unverifiable,
    };
    assert_eq!(
        mgr.safe_cleanup(&svc, &prov.worktree_id, &unconfirmed)
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );

    // Still owned by live dispatch blocked.
    assert_eq!(
        mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
            .unwrap_err()
            .message_key,
        "orch.error.worktreeStillOwned"
    );

    mark_dispatch_settled(&svc, &disp_id);
    // Unpreserved dirty tree blocked AND quarantined.
    assert_eq!(
        mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
            .unwrap_err()
            .message_key,
        "orch.error.worktreeArtifactsNotPreserved"
    );
    assert!(prov.worktree_path.exists());
    // Clear test quarantine before running preservation.
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE worktrees SET quarantined = 0 WHERE id = ?1",
                [&prov.worktree_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();

    // Preserve artifacts and verify binary, modified file, AND staged deletion in the saved Git tree!
    let preserved = mgr
        .preserve_attempt_artifacts(&svc, &prov, &task_id, &disp_id, now_ms())
        .unwrap();
    assert!(preserved.dirty_preserved);
    assert!(preserved.fully_preserved);
    assert_eq!(preserved.completeness, CheckpointCompleteness::Complete);
    let ls_tree = WorktreeManager::run_safe_git(
        &repo,
        &["ls-tree", "-r", "--name-only", &preserved.tree_oid],
    )
    .unwrap();
    assert!(ls_tree.lines().any(|l| l == "img.bin"));
    assert!(
        !ls_tree.lines().any(|l| l == "obsolete.txt"),
        "staged git rm deletion must be reflected in preserved tree!"
    );
    let saved_bin = Command::new("git")
        .current_dir(&repo)
        .args([
            "cat-file",
            "blob",
            &format!("{}:img.bin", preserved.tree_oid),
        ])
        .output()
        .unwrap();
    assert_eq!(saved_bin.stdout, binary_bytes);

    // An unrelated offline checkout would be lost to a repository-wide prune.
    let other = tmp.path().join("offline");
    let git = WorktreeManager::run_safe_git;
    git(
        &repo,
        &[
            "worktree",
            "add",
            "--detach",
            "--",
            other.to_str().unwrap(),
            "HEAD",
        ],
    )
    .unwrap();
    std::fs::rename(&other, tmp.path().join("mounted-elsewhere")).unwrap();
    git(&repo, &["config", "gc.worktreePruneExpire", "now"]).unwrap();
    // Cleanup succeeds cleanly now and leaves source repo untouched.
    mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
        .unwrap();
    assert!(!prov.worktree_path.exists());
    assert!(
        git(&repo, &["worktree", "list", "--porcelain"])
            .unwrap()
            .contains(other.to_str().unwrap())
    );
    assert_eq!(
        git(&repo, &["rev-parse", &preserved.artifact_ref]).unwrap(),
        preserved.tree_oid
    );
    assert!(
        mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
            .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("app.txt")).unwrap(),
        "user-uncommitted-draft\n"
    );
}

#[test]
fn r3_02_partial_oversized_post_capture_edit_unreadable_and_git_failure_block_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    let wt_root = tmp.path().join("worktrees");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo);
    let mgr = WorktreeManager::default();

    // Case 1: Oversized (>10MB) file produces Partial artifact -> MUST block auto-cleanup and keep recoverable dir!
    {
        let svc = OrchestrationService::open_in_memory("gen-r302-big").unwrap();
        let (run_id, task_id, disp_id) = setup_settled_dispatch(&svc, &repo);
        let prov = mgr
            .provision_attempt(
                &svc, &wt_root, &repo, "main", &run_id, &task_id, &disp_id, "task/big", None,
            )
            .unwrap();
        mark_dispatch_settled(&svc, &disp_id);
        let big_path = prov.worktree_path.join("huge.dat");
        std::fs::write(&big_path, vec![0x42u8; (10 * 1024 * 1024) + 128]).unwrap();
        let art = mgr
            .preserve_attempt_artifacts(&svc, &prov, &task_id, &disp_id, now_ms())
            .unwrap();
        assert_eq!(art.completeness, CheckpointCompleteness::Partial);
        assert!(!art.fully_preserved);
        assert!(
            art.skipped_files
                .iter()
                .any(|s| s.starts_with("oversized:"))
        );
        // Cleanup MUST be refused and the huge file stays recoverable on disk!
        let err = mgr
            .safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);
        assert!(big_path.is_file());
        assert_eq!(
            std::fs::metadata(&big_path).unwrap().len(),
            (10 * 1024 * 1024) + 128
        );
    }

    // Case 2: Post-capture modification MUST block cleanup and keep the newly modified bytes!
    {
        let svc = OrchestrationService::open_in_memory("gen-r302-drift").unwrap();
        let (run_id, task_id, disp_id) = setup_settled_dispatch(&svc, &repo);
        let prov = mgr
            .provision_attempt(
                &svc,
                &wt_root,
                &repo,
                "main",
                &run_id,
                &task_id,
                &disp_id,
                "task/drift",
                None,
            )
            .unwrap();
        mark_dispatch_settled(&svc, &disp_id);
        std::fs::write(prov.worktree_path.join("app.txt"), "captured-v1\n").unwrap();
        let art = mgr
            .preserve_attempt_artifacts(&svc, &prov, &task_id, &disp_id, now_ms())
            .unwrap();
        assert!(art.fully_preserved);
        // Write AFTER capture!
        std::fs::write(prov.worktree_path.join("app.txt"), "post-capture-edit-v2\n").unwrap();
        let err = mgr
            .safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
            .unwrap_err();
        assert_eq!(err.message_key, "orch.error.worktreeModifiedAfterCapture");
        assert_eq!(
            std::fs::read_to_string(prov.worktree_path.join("app.txt")).unwrap(),
            "post-capture-edit-v2\n"
        );
    }

    // Case 3: Unreadable file blocks cleanup and keeps directory intact (unless running as root).
    {
        let svc = OrchestrationService::open_in_memory("gen-r302-unreadable").unwrap();
        let (run_id, task_id, disp_id) = setup_settled_dispatch(&svc, &repo);
        let prov = mgr
            .provision_attempt(
                &svc,
                &wt_root,
                &repo,
                "main",
                &run_id,
                &task_id,
                &disp_id,
                "task/unreadable",
                None,
            )
            .unwrap();
        mark_dispatch_settled(&svc, &disp_id);
        let secret_file = prov.worktree_path.join("locked.txt");
        std::fs::write(&secret_file, "keep-locked").unwrap();
        let _ = std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o000));
        if std::fs::read(&secret_file).is_err() {
            let art = mgr
                .preserve_attempt_artifacts(&svc, &prov, &task_id, &disp_id, now_ms())
                .unwrap();
            assert!(!art.fully_preserved);
            assert!(
                mgr.safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
                    .is_err()
            );
            assert!(secret_file.exists());
        }
        let _ = std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o644));
    }

    // Case 4: Broken git status (corrupted .git file) blocks cleanup — never blindly deletes!
    {
        let svc = OrchestrationService::open_in_memory("gen-r302-badgit").unwrap();
        let (run_id, task_id, disp_id) = setup_settled_dispatch(&svc, &repo);
        let prov = mgr
            .provision_attempt(
                &svc,
                &wt_root,
                &repo,
                "main",
                &run_id,
                &task_id,
                &disp_id,
                "task/badgit",
                None,
            )
            .unwrap();
        mark_dispatch_settled(&svc, &disp_id);
        std::fs::write(prov.worktree_path.join("precious.txt"), "do-not-delete").unwrap();
        std::fs::write(
            prov.worktree_path.join(".git"),
            "gitdir: /nonexistent/broken\n",
        )
        .unwrap();
        let err = mgr
            .safe_cleanup(&svc, &prov.worktree_id, &confirmed_exit())
            .unwrap_err();
        assert_eq!(err.message_key, "orch.error.worktreeStatusCheckFailed");
        assert_eq!(
            std::fs::read_to_string(prov.worktree_path.join("precious.txt")).unwrap(),
            "do-not-delete"
        );
    }
}
