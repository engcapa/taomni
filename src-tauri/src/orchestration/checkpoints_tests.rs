use super::*;
use crate::orchestration::contract::CreateRunParams;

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
fn temp_index_checkpoint_inits_from_head_verifies_core_safety_and_blocks_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_test_repo(&repo);
    std::fs::write(repo.join("app.rs"), "fn main() {}\n").unwrap();
    std::fs::write(
        repo.join("tracked_lfs.bin"),
        "version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 12\n",
    )
    .unwrap();
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "app.rs", "tracked_lfs.bin"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["commit", "-qm", "init"])
            .status()
            .unwrap()
            .success()
    );

    // Stage something in user's real index AND add an untracked edit.
    std::fs::write(repo.join("staged.txt"), "user-staged\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "staged.txt"])
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(repo.join("unstaged.txt"), "agent-edit-v1\n").unwrap();

    let mut store = OrchestrationStore::open_in_memory("gen-cp").unwrap();
    let real_index_before =
        WorktreeManager::run_safe_git(&repo, &["diff", "--cached", "--name-only"]).unwrap();
    let cp1 = capture_git_checkpoint(&repo, "th-1", "turn-1", 2).unwrap();
    let cp2 = capture_git_checkpoint(&repo, "th-1", "turn-2", 2).unwrap();
    let cp3 = capture_git_checkpoint(&repo, "th-1", "turn-3", 2).unwrap();
    store.record_checkpoint(&repo, &cp3, 1_000).unwrap();
    let real_index_after =
        WorktreeManager::run_safe_git(&repo, &["diff", "--cached", "--name-only"]).unwrap();

    // User's real Git index is untouched!
    assert_eq!(real_index_before, "staged.txt");
    assert_eq!(real_index_after, "staged.txt");
    assert_eq!(cp1.completeness, CheckpointCompleteness::Partial);
    assert!(cp1.skipped_files.iter().any(|s| s.starts_with("lfs:")));
    assert_eq!(cp3.pruned_refs, vec!["refs/taomni/checkpoints/th-1/turn-1"]);
    // CR-04: Tracked LFS file kept its baseline tree object from HEAD (not treated as deleted!).
    let ls_tree =
        WorktreeManager::run_safe_git(&repo, &["ls-tree", "--name-only", &cp3.tree_oid]).unwrap();
    assert!(ls_tree.lines().any(|l| l == "tracked_lfs.bin"));

    // CR-04: Default restore refuses to overwrite an existing non-empty directory!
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
    assert_eq!(
        std::fs::read_to_string(existing.join("keep.txt")).unwrap(),
        "do-not-clobber"
    );

    // Default restore with None allocates a brand-new managed directory!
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
        std::fs::read_to_string(restored.join("unstaged.txt")).unwrap(),
        "agent-edit-v1\n"
    );

    // CR-04: In-place restore without preview hash rejected with PreviewStale.
    assert_eq!(
        store
            .restore_git_checkpoint_verified(
                &repo,
                &cp3.tree_oid,
                RestoreMode::InPlace,
                Some(&repo),
                None,
                &dir.path().join("managed"),
            )
            .unwrap_err()
            .code,
        ErrorCode::PreviewStale
    );

    // Even WITH exact preview hash, Core-verified Partial completeness + dirty edits block in-place restore!
    let canon_repo = std::fs::canonicalize(&repo).unwrap();
    let preview_hash =
        compute_in_place_restore_preview_hash(&canon_repo, &cp3.tree_oid, &canon_repo);
    assert_eq!(
        store
            .restore_git_checkpoint_verified(
                &repo,
                &cp3.tree_oid,
                RestoreMode::InPlace,
                Some(&repo),
                Some(&preview_hash),
                &dir.path().join("managed"),
            )
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
}

#[test]
fn three_model_race_uses_distinct_worktrees_budgets_and_preserves_losing_dirty_trees() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let wt_base = dir.path().join("wts");
    init_test_repo(&repo);
    std::fs::write(repo.join("lib.rs"), "pub fn v() -> i32 { 1 }\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "lib.rs"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["commit", "-qm", "init"])
            .status()
            .unwrap()
            .success()
    );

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
    let receipt = svc
        .commit(|s| {
            select_race_winner(
                s,
                &race.race_id,
                &race.contestants[0].task_id,
                &race.contestants,
                1_200,
            )
        })
        .unwrap();
    assert_eq!(receipt.preserved_losing_worktrees.len(), 2);
    assert!(
        race.contestants[1]
            .worktree_path
            .join("draft.txt")
            .is_file()
    );
}
