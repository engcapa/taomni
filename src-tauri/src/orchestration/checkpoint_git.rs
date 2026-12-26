//! Low-level Git temporary-index checkpoint capture, worktree inspection, and sync helpers (R3-02/R3-03).

use super::checkpoints::{CapturedCheckpoint, MAX_CHECKPOINT_FILE_BYTES};
use super::contract::{ErrorCode, OrchestrationError};
use super::worktree_mgr::WorktreeManager;
use super::worktrees::CheckpointCompleteness;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// Bind in-place restore preview hash strictly to repo, checkpoint tree, target path,
/// target current HEAD OID, AND target current file-version digest (R3-03).
pub fn compute_in_place_restore_preview_hash(
    repo_root: &Path,
    tree_oid: &str,
    target_dir: &Path,
    target_head_oid: &str,
    target_version_digest: &str,
) -> String {
    let mut h = Sha256::new();
    h.update(repo_root.as_os_str().as_encoded_bytes());
    h.update(b"|");
    h.update(tree_oid.as_bytes());
    h.update(b"|");
    h.update(target_dir.as_os_str().as_encoded_bytes());
    h.update(b"|");
    h.update(target_head_oid.as_bytes());
    h.update(b"|");
    h.update(target_version_digest.as_bytes());
    hex::encode(h.finalize())
}

/// Inspect a target Git worktree authoritatively: verify it is a genuine Git worktree whose toplevel
/// equals `target_dir`, read HEAD, read `git status --porcelain` (never ignoring errors!), and compute
/// a version digest over HEAD + tree + status (R3-03).
pub fn inspect_git_worktree_state(
    target_dir: &Path,
) -> Result<(String, String, bool), OrchestrationError> {
    let canon = std::fs::canonicalize(target_dir).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidRestoreTarget",
        )
    })?;
    let inside = WorktreeManager::run_safe_git(&canon, &["rev-parse", "--is-inside-work-tree"])
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.restoreTargetNotGitWorktree",
            )
        })?;
    if inside.trim() != "true" {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.restoreTargetNotGitWorktree",
        ));
    }
    let toplevel = WorktreeManager::run_safe_git(&canon, &["rev-parse", "--show-toplevel"])
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.restoreTargetNotGitWorktree",
            )
        })?;
    let canon_top = std::fs::canonicalize(toplevel).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.restoreTargetNotGitWorktree",
        )
    })?;
    if canon_top != canon {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.restoreTargetNotWorktreeRoot",
        ));
    }
    let head_oid = WorktreeManager::run_safe_git(&canon, &["rev-parse", "--verify", "HEAD"])
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.restoreTargetHeadFailed",
            )
        })?;
    let status = WorktreeManager::run_safe_git_bytes(
        &canon,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .map_err(|_| {
        OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.restoreTargetStatusFailed",
        )
    })?;
    let tree_oid = WorktreeManager::run_safe_git(&canon, &["rev-parse", "--verify", "HEAD^{tree}"])
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.restoreTargetHeadFailed",
            )
        })?;
    let dirty = !status.is_empty();
    let mut h = Sha256::new();
    h.update(head_oid.as_bytes());
    h.update(b"|");
    h.update(tree_oid.as_bytes());
    h.update(b"|");
    h.update(&status);
    Ok((head_oid, hex::encode(h.finalize()), dirty))
}

/// Lossless parser for NUL-delimited Git path lists (`-z` with `core.quotePath=false`),
/// preserving leading/trailing whitespace and non-ASCII/CJK filenames verbatim (R4-05).
pub(crate) fn parse_nul_paths(bytes: &[u8]) -> Result<Vec<String>, OrchestrationError> {
    bytes
        .split(|&b| b == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf8(slice.to_vec()).map_err(|_| path_error()))
        .collect()
}

/// Lossless parser for `git status --porcelain=v1 -z --untracked-files=all` returning live paths (R4-05).
pub(crate) fn parse_porcelain_z_paths(bytes: &[u8]) -> Result<Vec<String>, OrchestrationError> {
    std::str::from_utf8(bytes).map_err(|_| path_error())?;
    let mut out = Vec::new();
    let mut iter = bytes.split(|&b| b == 0).filter(|s| !s.is_empty());
    while let Some(entry) = iter.next() {
        if entry.len() < 4 || entry[2] != b' ' {
            return Err(path_error());
        }
        let x = entry[0] as char;
        let y = entry[1] as char;
        let path = std::str::from_utf8(&entry[3..])
            .map_err(|_| path_error())?
            .to_owned();
        if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            // In `-z` porcelain format, rename/copy entries are followed by a second NUL record for orig path.
            iter.next().ok_or_else(path_error)?;
        }
        if !path.is_empty() {
            out.push(path);
        }
    }
    Ok(out)
}

fn path_error() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.worktreeUnreadableFile",
    )
}

pub(super) fn checked_path(path: &Path) -> Result<&str, OrchestrationError> {
    path.to_str().ok_or_else(path_error)
}

fn relative_git_path(path: &Path) -> Result<String, OrchestrationError> {
    let name = checked_path(path)?;
    #[cfg(windows)]
    return Ok(name.replace('\\', "/"));
    #[cfg(not(windows))]
    Ok(name.to_owned())
}

fn git_with_index(
    repo_root: &Path,
    index_file: &Path,
    args: &[&str],
) -> Result<String, OrchestrationError> {
    let out = Command::new("git")
        .env_clear()
        .current_dir(repo_root)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("GIT_INDEX_FILE", index_file)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "core.quotePath=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "submodule.recurse=false",
        ])
        .args(args)
        .output()
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.gitSpawnFailed",
            )
        })?;
    if !out.status.success() {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.checkpointGitFailed",
        )
        .with_details(json!({ "stderr": String::from_utf8_lossy(&out.stderr).trim() })));
    }
    Ok(String::from_utf8(out.stdout)
        .map_err(|_| path_error())?
        .trim()
        .to_owned())
}

fn collect_worktree_files(
    root: &Path,
    cur: &Path,
    included: &mut Vec<String>,
    skipped: &mut Vec<String>,
) {
    let entries = match std::fs::read_dir(cur) {
        Ok(it) => it,
        Err(_) => {
            let rel = cur
                .strip_prefix(root)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| ".".into());
            skipped.push(format!("unreadable:{rel}"));
            return;
        }
    };
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            skipped.push("unreadable:<entry>".into());
            continue;
        };
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let Ok(rel_path) = path.strip_prefix(root) else {
            continue;
        };
        let Ok(rel_s) = relative_git_path(rel_path) else {
            skipped.push(format!(
                "unrepresentable:{}",
                hex::encode(rel_path.as_os_str().as_encoded_bytes())
            ));
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            skipped.push(format!("unreadable:{rel_s}"));
            continue;
        };
        if meta.file_type().is_symlink() {
            skipped.push(format!("symlink:{rel_s}"));
            continue;
        }
        if meta.is_dir() {
            if path.join(".git").exists() {
                skipped.push(format!("submodule:{rel_s}"));
                continue;
            }
            collect_worktree_files(root, &path, included, skipped);
        } else if meta.is_file() {
            if meta.len() > MAX_CHECKPOINT_FILE_BYTES {
                skipped.push(format!("oversized:{rel_s}"));
                continue;
            }
            match std::fs::File::open(&path) {
                Ok(mut f) => {
                    use std::io::Read;
                    let mut prefix = [0u8; 64];
                    match f.read(&mut prefix) {
                        Ok(n) => {
                            if prefix[..n]
                                .starts_with(b"version https://git-lfs.github.com/spec/v1")
                            {
                                skipped.push(format!("lfs:{rel_s}"));
                                continue;
                            }
                            included.push(rel_s);
                        }
                        Err(_) => {
                            skipped.push(format!("unreadable:{rel_s}"));
                        }
                    }
                }
                Err(_) => {
                    skipped.push(format!("unreadable:{rel_s}"));
                }
            }
        }
    }
}

/// Build a Git tree OID for `repo_root` inside a throwaway `GIT_INDEX_FILE` initialized from `HEAD`
/// using lossless NUL-delimited paths (`-z` + `core.quotePath=false`) and surfacing EVERY index error (R4-05).
pub(crate) fn compute_live_worktree_tree_oid(
    repo_root: &Path,
) -> Result<(String, usize, Vec<String>), OrchestrationError> {
    let tmp_dir = tempfile::tempdir().map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.checkpointTmpFailed",
        )
    })?;
    let tmp_index = tmp_dir.path().join("temp.index");

    let mut included = Vec::new();
    let mut skipped = Vec::new();
    collect_worktree_files(repo_root, repo_root, &mut included, &mut skipped);
    included.sort();
    let skipped_paths: BTreeSet<String> = skipped
        .iter()
        .filter_map(|s| s.split_once(':').map(|(_, p)| p.to_string()))
        .collect();

    let has_head =
        WorktreeManager::run_safe_git(repo_root, &["rev-parse", "--verify", "HEAD^{tree}"]).is_ok();
    if has_head {
        git_with_index(repo_root, &tmp_index, &["read-tree", "HEAD"])?;
        let head_bytes = WorktreeManager::run_safe_git_bytes(
            repo_root,
            &["ls-tree", "-r", "-z", "--name-only", "HEAD"],
        )?;
        for rel in parse_nul_paths(&head_bytes)? {
            if !repo_root.join(&rel).exists() && !skipped_paths.contains(&rel) {
                if git_with_index(
                    repo_root,
                    &tmp_index,
                    &["update-index", "--force-remove", "--", &rel],
                )
                .is_err()
                {
                    skipped.push(format!("index_remove_error:{rel}"));
                }
            }
        }
    }

    for rel in &included {
        let is_ignored =
            WorktreeManager::run_safe_git(repo_root, &["check-ignore", "-q", "--", rel]).is_ok();
        let is_tracked = has_head
            && WorktreeManager::run_safe_git_bytes(
                repo_root,
                &["ls-tree", "-z", "--name-only", "HEAD", "--", rel],
            )
            .map(|out| !out.is_empty())
            .unwrap_or(false);
        if is_ignored && !is_tracked {
            continue;
        }
        if git_with_index(repo_root, &tmp_index, &["update-index", "--add", "--", rel]).is_err() {
            skipped.push(format!("index_error:{rel}"));
        }
    }
    let tree_oid = git_with_index(repo_root, &tmp_index, &["write-tree"])?;
    Ok((tree_oid, included.len(), skipped))
}

/// Capture an isolated Git checkpoint tree using a temporary `GIT_INDEX_FILE` initialized from
/// `HEAD` tree (when present) so skipped tracked files retain their baseline tree object while
/// genuinely deleted files (including CJK & whitespace paths) are removed losslessly (R4-05 / R3-02).
pub fn capture_git_checkpoint(
    repo_root: &Path,
    thread_id: &str,
    turn_id: &str,
    max_quota: usize,
) -> Result<CapturedCheckpoint, OrchestrationError> {
    let (tree_oid, included_files, skipped) = compute_live_worktree_tree_oid(repo_root)?;
    let ref_name = format!("refs/taomni/checkpoints/{thread_id}/{turn_id}");
    WorktreeManager::run_safe_git(repo_root, &["update-ref", &ref_name, &tree_oid])?;
    let verified = WorktreeManager::run_safe_git(
        repo_root,
        &["rev-parse", "--verify", &format!("{ref_name}^{{tree}}")],
    )?;
    if verified != tree_oid {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.checkpointRefVerifyFailed",
        ));
    }

    let prefix = format!("refs/taomni/checkpoints/{thread_id}/");
    let listed = WorktreeManager::run_safe_git(
        repo_root,
        &[
            "for-each-ref",
            "--sort=refname",
            "--format=%(refname)",
            &prefix,
        ],
    )
    .unwrap_or_default();
    let mut refs: Vec<String> = listed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    let mut pruned_refs = Vec::new();
    let quota = max_quota.max(1);
    while refs.len() > quota {
        let old = refs.remove(0);
        if WorktreeManager::run_safe_git(repo_root, &["update-ref", "-d", &old]).is_ok() {
            pruned_refs.push(old);
        }
    }

    let completeness = if skipped.is_empty() {
        CheckpointCompleteness::Complete
    } else {
        CheckpointCompleteness::Partial
    };

    Ok(CapturedCheckpoint {
        ref_name,
        tree_oid,
        thread_id: thread_id.to_string(),
        turn_id: turn_id.to_string(),
        completeness,
        included_files,
        skipped_files: skipped,
        pruned_refs,
    })
}

pub(super) fn tree_diff_summary(
    repo_root: &Path,
    from_tree: &str,
    to_tree: &str,
) -> Result<(Vec<String>, Vec<String>, Vec<String>), OrchestrationError> {
    let raw = WorktreeManager::run_safe_git_bytes(
        repo_root,
        &[
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-status",
            from_tree,
            to_tree,
        ],
    )?;
    let mut added = Vec::new();
    let mut modified = Vec::new();
    let mut deleted = Vec::new();
    let tokens = parse_nul_paths(&raw)?;
    let mut idx = 0;
    while idx + 1 < tokens.len() {
        let status = &tokens[idx];
        let path = &tokens[idx + 1];
        idx += 2;
        match status.chars().next().unwrap_or(' ') {
            'A' => added.push(path.clone()),
            'D' => deleted.push(path.clone()),
            _ => modified.push(path.clone()),
        }
    }
    Ok((added, modified, deleted))
}

/// Synchronize a dedicated Git worktree's index & working tree strictly to `tree_oid`,
/// accurately applying added, modified, AND deleted files (R3-03).
pub(super) fn sync_worktree_to_tree(
    worktree_dir: &Path,
    tree_oid: &str,
) -> Result<(), OrchestrationError> {
    WorktreeManager::run_safe_git(worktree_dir, &["read-tree", "--reset", "-u", tree_oid])?;
    WorktreeManager::run_safe_git(worktree_dir, &["clean", "-fdq"])?;
    Ok(())
}

/// Compute a deterministic content fingerprint of a Git worktree covering HEAD, lossless NUL-delimited
/// porcelain status, and every non-ignored regular file's relative path, length, and SHA-256 bytes (R4-05).
pub fn compute_worktree_content_fingerprint(wt: &Path) -> Result<String, OrchestrationError> {
    let head = WorktreeManager::run_safe_git(wt, &["rev-parse", "--verify", "HEAD"])?;
    let status = WorktreeManager::run_safe_git_bytes(
        wt,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let mut entries = Vec::<(String, u64, String)>::new();
    collect_fingerprint_entries(wt, wt, &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    hasher.update(head.as_bytes());
    hasher.update(b"\0");
    hasher.update(&status);
    hasher.update(b"\0");
    for (rel, len, digest) in entries {
        hasher.update(rel.as_bytes());
        hasher.update(b":");
        hasher.update(len.to_le_bytes());
        hasher.update(b":");
        hasher.update(digest.as_bytes());
        hasher.update(b"\n");
    }
    Ok(hex::encode(hasher.finalize()))
}

fn collect_fingerprint_entries(
    root: &Path,
    cur: &Path,
    out: &mut Vec<(String, u64, String)>,
) -> Result<(), OrchestrationError> {
    let read_dir = std::fs::read_dir(cur).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.worktreeUnreadableFile",
        )
    })?;
    for entry_res in read_dir {
        let entry = entry_res.map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeUnreadableFile",
            )
        })?;
        let path = entry.path();
        if entry.file_name() == ".git" {
            continue;
        }
        let rel = relative_git_path(path.strip_prefix(root).map_err(|_| path_error())?)?;
        let meta = std::fs::symlink_metadata(&path).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.worktreeUnreadableFile",
            )
        })?;
        if meta.file_type().is_symlink() {
            let link_target = std::fs::read_link(&path).map_err(|_| path_error())?;
            out.push((
                rel,
                0,
                format!(
                    "symlink:{}",
                    hex::encode(Sha256::digest(link_target.as_os_str().as_encoded_bytes()))
                ),
            ));
            continue;
        }
        if meta.is_dir() {
            if path.join(".git").exists() {
                out.push((rel, 0, "submodule".into()));
                continue;
            }
            collect_fingerprint_entries(root, &path, out)?;
        } else if meta.is_file() {
            let ignored =
                WorktreeManager::run_safe_git(root, &["check-ignore", "-q", "--", &rel]).is_ok();
            if ignored {
                let tracked = WorktreeManager::run_safe_git_bytes(
                    root,
                    &["ls-tree", "-z", "--name-only", "HEAD", "--", &rel],
                )
                .map(|s| !s.is_empty())
                .unwrap_or(false);
                if !tracked {
                    continue;
                }
            }
            let bytes = std::fs::read(&path).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.worktreeUnreadableFile",
                )
            })?;
            out.push((rel, meta.len(), hex::encode(Sha256::digest(&bytes))));
        }
    }
    Ok(())
}
