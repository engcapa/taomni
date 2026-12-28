//! Checkpoint capture/restore safety (R3-03 / CR-04) and multi-model race completion (R3-01) tests.

use super::*;
use crate::orchestration::contract::{CreateRunParams, WorkerDoneParams, WorkerOutcome};
use crate::orchestration::service::OrchestrationService;
use std::process::Command;

fn init_test_repo(repo: &Path) {
    std::fs::create_dir_all(repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "QA"],
        vec!["config", "user.email", "qa@example.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn temp_index_checkpoint_restores_managed_worktree_and_enforces_r3_03_in_place_guards() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_test_repo(&repo);
    std::fs::write(repo.join("app.rs"), "fn main() { /* v1 */ }\n").unwrap();
    std::fs::write(repo.join("removed_later.txt"), "bye\n").unwrap();
    std::fs::write(
        repo.join("tracked_lfs.bin"),
        "version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 12\n",
    )
    .unwrap();
    for args in [
        vec!["add", "app.rs", "removed_later.txt", "tracked_lfs.bin"],
        vec!["commit", "-qm", "init"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }

    // Stage something in user's real index AND modify/add/delete working files.
    std::fs::write(repo.join("staged.txt"), "user-staged\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "staged.txt"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(repo.join("app.rs"), "fn main() { /* v2 */ }\n").unwrap();
    std::fs::write(repo.join("added.txt"), "agent-added-v1\n").unwrap();
    std::fs::remove_file(repo.join("removed_later.txt")).unwrap();

    let mut store = OrchestrationStore::open_in_memory("gen-cp").unwrap();
    let real_index_before =
        WorktreeManager::run_safe_git(&repo, &["diff", "--cached", "--name-only"]).unwrap();
    // Quota eviction needs the durable owner records and a separate
    // decision. Exercise the same wire path used by Run Tools.
    let service = OrchestrationService::open_in_memory("gen-cp").unwrap();
    let capture = |turn| {
        crate::orchestration::checkpoint_publication::hosted::capture(
            &service, &repo, "th-1", turn, 2,
        )
    };
    let cp1 = capture("turn-1");
    let cp2 = capture("turn-2");
    let cp3 = capture("turn-3");
    assert!(cp2.pruned_refs.is_empty());
    store.record_checkpoint(&repo, &cp3, 1_000).unwrap();
    let real_index_after =
        WorktreeManager::run_safe_git(&repo, &["diff", "--cached", "--name-only"]).unwrap();

    assert_eq!(real_index_before, "staged.txt");
    assert_eq!(real_index_after, "staged.txt");
    assert_eq!(cp1.completeness, CheckpointCompleteness::Partial);
    assert!(cp1.skipped_files.iter().any(|s| s.starts_with("lfs:")));
    assert_eq!(cp3.pruned_refs, vec!["refs/taomni/checkpoints/th-1/turn-1"]);
    // Tracked LFS file kept its baseline tree object from HEAD.
    let ls_tree =
        WorktreeManager::run_safe_git(&repo, &["ls-tree", "--name-only", &cp3.tree_oid]).unwrap();
    assert!(ls_tree.lines().any(|l| l == "tracked_lfs.bin"));
    assert!(!ls_tree.lines().any(|l| l == "removed_later.txt"));

    // Default restore refuses non-empty target.
    let existing = dir.path().join("already-has-files");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("keep.txt"), "do-not-clobber").unwrap();
    assert_eq!(
        store
            .restore_git_checkpoint_verified(
                &repo,
                &cp3.tree_oid,
                RestoreMode::NewWorktree,
                Some(&existing),
                None,
                &dir.path().join("managed"),
            )
            .unwrap_err()
            .message_key,
        "orch.error.restoreTargetNotEmpty"
    );

    // R3-03: Default restore creates a REAL managed Git worktree verifying added, modified, AND deleted files!
    let restored = store
        .restore_git_checkpoint_verified(
            &repo,
            &cp3.tree_oid,
            RestoreMode::NewWorktree,
            None,
            None,
            &dir.path().join("managed"),
        )
        .unwrap();
    assert_eq!(
        WorktreeManager::run_safe_git(&restored, &["rev-parse", "--is-inside-work-tree"]).unwrap(),
        "true"
    );
    assert_eq!(
        std::fs::read_to_string(restored.join("app.rs")).unwrap(),
        "fn main() { /* v2 */ }\n"
    );
    assert_eq!(
        std::fs::read_to_string(restored.join("added.txt")).unwrap(),
        "agent-added-v1\n"
    );
    assert!(!restored.join("removed_later.txt").exists());

    // R3-03: Unmanaged non-Git directory MUST be rejected for InPlace restore!
    let non_git = dir.path().join("plain-dir");
    std::fs::create_dir_all(&non_git).unwrap();
    assert_eq!(
        store
            .restore_git_checkpoint_verified(
                &repo,
                &cp3.tree_oid,
                RestoreMode::InPlace,
                Some(&non_git),
                None,
                &dir.path().join("managed"),
            )
            .unwrap_err()
            .message_key,
        "orch.error.restoreTargetUnmanaged"
    );

    // R3-03: Complete checkpoint in a clean managed worktree -> preview hash binds HEAD & file version!
    let clean_repo = dir.path().join("clean-repo");
    init_test_repo(&clean_repo);
    std::fs::write(clean_repo.join("f.txt"), "v1\n").unwrap();
    for args in [vec!["add", "f.txt"], vec!["commit", "-qm", "v1"]] {
        assert!(
            Command::new("git")
                .current_dir(&clean_repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let cp_v1 = capture_git_checkpoint(&clean_repo, "th-clean", "t1", 10).unwrap();
    assert_eq!(cp_v1.completeness, CheckpointCompleteness::Complete);
    store.record_checkpoint(&clean_repo, &cp_v1, 2_000).unwrap();

    // Advance HEAD to v2 and add extra file.
    std::fs::write(clean_repo.join("f.txt"), "v2\n").unwrap();
    std::fs::write(clean_repo.join("extra.txt"), "v2-only\n").unwrap();
    for args in [
        vec!["add", "f.txt", "extra.txt"],
        vec!["commit", "-qm", "v2"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&clean_repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let preview = store
        .preview_git_checkpoint_restore(&clean_repo, &cp_v1.tree_oid, &clean_repo)
        .unwrap();
    assert!(preview.allow_in_place);
    assert!(preview.deleted_files.contains(&"extra.txt".to_string()));

    // Drift HEAD to v3 AFTER preview -> stale preview hash MUST fail with PreviewStale!
    std::fs::write(clean_repo.join("f.txt"), "v3\n").unwrap();
    for args in [vec!["add", "f.txt"], vec!["commit", "-qm", "v3"]] {
        assert!(
            Command::new("git")
                .current_dir(&clean_repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    assert_eq!(
        store
            .restore_git_checkpoint_verified(
                &clean_repo,
                &cp_v1.tree_oid,
                RestoreMode::InPlace,
                Some(&clean_repo),
                Some(&preview.preview_hash),
                &dir.path().join("managed"),
            )
            .unwrap_err()
            .code,
        ErrorCode::PreviewStale
    );

    // Fresh preview against v3 succeeds and removes extra.txt while restoring f.txt to v1!
    let fresh_preview = store
        .preview_git_checkpoint_restore(&clean_repo, &cp_v1.tree_oid, &clean_repo)
        .unwrap();
    let in_place = store
        .restore_git_checkpoint_verified(
            &clean_repo,
            &cp_v1.tree_oid,
            RestoreMode::InPlace,
            Some(&clean_repo),
            Some(&fresh_preview.preview_hash),
            &dir.path().join("managed"),
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(in_place.join("f.txt")).unwrap(),
        "v1\n"
    );
    assert!(!in_place.join("extra.txt").exists());
}

#[test]
fn r3_01_race_contestants_are_claimable_and_winner_selection_requires_verified_completion() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let wt_base = dir.path().join("wts");
    init_test_repo(&repo);
    std::fs::write(repo.join("lib.rs"), "pub fn v() -> i32 { 1 }\n").unwrap();
    for args in [vec!["add", "lib.rs"], vec!["commit", "-qm", "init"]] {
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }

    let svc = OrchestrationService::open_in_memory("gen-race").unwrap();
    let (run_id, _) = svc
        .commit(|s| {
            s.create_run(
                "human",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "main".into(),
                    objective: "Race fix".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
        })
        .unwrap();

    let mgr = WorktreeManager::default();
    let race = create_multi_model_race(
        &svc,
        &mgr,
        &wt_base,
        &repo,
        &run_id,
        "main",
        "Optimize cache",
        &["Claude Code", "Codex", "ACP · Gemini"],
        500_000_000,
        1_100,
    )
    .unwrap();
    assert_eq!(race.contestants.len(), 3);
    std::fs::write(
        race.contestants[1].worktree_path.join("draft.txt"),
        "keep-me",
    )
    .unwrap();

    // R3-01: Selecting an UNRUN contestant MUST be rejected!
    let unrun_err = svc
        .commit(|s| {
            select_race_winner(
                s,
                &race.race_id,
                &race.contestants[0].task_id,
                &race.contestants,
                1_150,
            )
        })
        .unwrap_err();
    assert_eq!(unrun_err.message_key, "orch.error.raceWinnerNotCompleted");

    // Claim and complete contestant 0 cleanly!
    let winner_tid = race.contestants[0].task_id.clone();
    svc.commit(|s| {
        let claim = s
            .claim_next(1_160)?
            .expect("race contestant must be claimable");
        assert_eq!(claim.task_id, winner_tid);
        s.mark_dispatch_active(&claim.dispatch_id, 1_165)?;
        s.worker_done(
            &WorkerDoneParams {
                task_id: claim.task_id.clone(),
                dispatch_id: claim.dispatch_id.clone(),
                revision: "2".into(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec!["artifact:race-0".into()],
            },
            1_170,
        )?;
        s.confirm_stop(&claim.dispatch_id, 1_180)?;
        Ok(())
    })
    .unwrap();

    // Now winner selection succeeds and preserves losing dirty worktrees!
    let receipt = svc
        .commit(|s| select_race_winner(s, &race.race_id, &winner_tid, &race.contestants, 1_200))
        .unwrap();
    assert_eq!(receipt.winner_task_id, winner_tid);
    assert_eq!(receipt.preserved_losing_worktrees.len(), 2);
    assert!(
        race.contestants[1]
            .worktree_path
            .join("draft.txt")
            .is_file()
    );

    // Double selection rejected!
    assert_eq!(
        svc.commit(|s| select_race_winner(s, &race.race_id, &winner_tid, &race.contestants, 1_250))
            .unwrap_err()
            .message_key,
        "orch.error.raceAlreadySettled"
    );
}
