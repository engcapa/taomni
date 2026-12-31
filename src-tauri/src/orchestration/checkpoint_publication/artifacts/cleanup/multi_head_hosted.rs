//! Hosted with disposable per-worktree metadata and actual Git only.
use super::*;
use std::path::Path;

pub(super) fn start(checkout: &Path, admin: &Path, first: &str, other: &str, head: &str) {
    assert!(
        WorktreeManager::run_safe_git(
            checkout,
            &[
                "merge",
                "--no-commit",
                "--no-ff",
                "-s",
                "octopus",
                "independent",
                "other"
            ]
        )
        .is_err()
    );
    assert_eq!(
        fs::read_to_string(admin.join("MERGE_HEAD")).unwrap(),
        format!("{first}\n{other}\n")
    );
    assert_eq!(
        fs::read_to_string(admin.join("ORIG_HEAD")).unwrap(),
        format!("{head}\n")
    );
    assert_eq!(
        WorktreeManager::run_safe_git(checkout, &["rev-parse", "HEAD"]).unwrap(),
        head
    );
    assert_eq!(
        fs::read_to_string(checkout.join("ordinary.txt")).unwrap(),
        "independent change\n"
    );
}

#[test]
#[ignore = "Hosted Linux only with two real incoming commits and a final octopus conflict"]
fn orchestration_native_git_multi_head_review_retains_the_ordered_heads_and_every_index_side() {
    exercise_merge(4, true, true, false, None, true);
}
