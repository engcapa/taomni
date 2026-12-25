//! Isolated Git commit scoping, host-authorized clone sources, and host-resolved proxy helpers
//! for Mobile orchestration workspace routes (R3-04 / CR-01).

use super::server::{ApiError, Service};
use crate::orchestration::worktree_mgr::WorktreeManager;
use std::collections::BTreeSet;
use std::path::{Component, Path as StdPath, PathBuf};
use std::process::{Command, Stdio};

/// Resolve `raw_target` strictly inside one of the host-authorized workspace roots (CR-01).
pub(super) fn resolve_authorized_workspace_target(
    raw_target: &str,
    authorized_roots: &[PathBuf],
) -> Result<PathBuf, ApiError> {
    if authorized_roots.is_empty() {
        return Err("path_denied".into());
    }
    let target = PathBuf::from(raw_target);
    if !target.is_absolute()
        || target
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("path_denied".into());
    }
    let mut existing = target.clone();
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(ToOwned::to_owned) else {
            return Err("path_denied".into());
        };
        tail.push(name);
        let Some(parent) = existing.parent() else {
            return Err("path_denied".into());
        };
        existing = parent.to_path_buf();
    }
    let canon_existing = std::fs::canonicalize(&existing).map_err(|_| "path_denied")?;
    let mut resolved = canon_existing;
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }

    for root in authorized_roots {
        let _ = std::fs::create_dir_all(root);
        let Ok(canon_root) = std::fs::canonicalize(root) else {
            continue;
        };
        if resolved.starts_with(&canon_root) && resolved != canon_root {
            return Ok(resolved);
        }
    }
    Err("path_denied".into())
}

/// Validate clone source strictly against host-configured origin allowlist OR local repo inside
/// host-authorized workspace roots (R3-04: never accept arbitrary unconfigured remote URLs!).
pub(super) fn validate_clone_source(
    url: &str,
    authorized_roots: &[PathBuf],
    allowed_origins: &[String],
) -> Result<String, ApiError> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains('\0')
        || trimmed.contains("..")
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return Err("repo_source_denied".into());
    }

    let is_remote = trimmed.starts_with("https://")
        || trimmed.starts_with("ssh://")
        || (trimmed.starts_with("git@") && trimmed.contains(':'));
    if is_remote {
        // Must match an explicit host-authorized origin prefix (rejecting arbitrary public/LAN URLs).
        let authorized = allowed_origins.iter().any(|origin| {
            let norm = origin.trim().trim_end_matches('/');
            !norm.is_empty()
                && (trimmed == norm
                    || trimmed
                        .strip_prefix(norm)
                        .is_some_and(|rest| rest.starts_with('/') || rest.starts_with(':')))
        });
        if !authorized {
            return Err("repo_source_denied".into());
        }
        // Reject embedded username/password smuggling in HTTPS URLs.
        if let Some(after_scheme) = trimmed.strip_prefix("https://") {
            let authority = after_scheme.split('/').next().unwrap_or("");
            if authority.contains('@') {
                return Err("repo_source_denied".into());
            }
        }
        return Ok(trimmed.to_string());
    }

    // Local repo source: strip optional `file://`, then strictly verify it sits inside an authorized root.
    let local_raw = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let local_path = StdPath::new(local_raw);
    if !local_path.is_absolute() {
        return Err("repo_source_denied".into());
    }
    let canon = std::fs::canonicalize(local_path).map_err(|_| "repo_source_denied")?;
    for root in authorized_roots {
        if let Ok(canon_root) = std::fs::canonicalize(root) {
            if canon.starts_with(&canon_root) {
                return Ok(canon.to_string_lossy().into_owned());
            }
        }
    }
    Err("repo_source_denied".into())
}

/// Resolve proxy strictly from host configuration (`MobileRuntime` override or Settings default proxy).
/// Never honors client-supplied proxy URLs (R3-04)!
pub(super) fn resolve_host_clone_proxy(s: &Service) -> Result<Option<String>, ApiError> {
    if let Ok(guard) = s.runtime.clone_proxy_override.lock() {
        if let Some(ref p) = *guard {
            return Ok(Some(p.clone()));
        }
    }
    match crate::proxy::resolve_default(s.core.state()) {
        Ok(opt) => Ok(opt.map(|p| p.to_url())),
        Err(_) => Err("host_proxy_resolution_failed".into()),
    }
}

/// Validate explicit literal relative file paths (no wildcards, pathspec magic, `..`, `.git`,
/// or escaping symlinks) (R3-04 / CR-01).
pub(super) fn validate_commit_files(
    repo_root: &StdPath,
    files: &[String],
) -> Result<Vec<String>, ApiError> {
    if files.is_empty() {
        return Err("missing_commit_files".into());
    }
    let canon_repo = std::fs::canonicalize(repo_root).map_err(|_| "path_denied")?;
    let mut seen = BTreeSet::new();
    let mut verified = Vec::with_capacity(files.len());
    for raw in files {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.starts_with(":(")
            || trimmed
                .chars()
                .any(|c| matches!(c, '*' | '?' | '[' | ']' | '\0' | '\n' | '\r'))
        {
            return Err("path_denied".into());
        }
        let rel = StdPath::new(trimmed);
        if rel.is_absolute() {
            return Err("path_denied".into());
        }
        for comp in rel.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err("path_denied".into());
                }
                Component::Normal(name) if name == ".git" => return Err("path_denied".into()),
                _ => {}
            }
        }
        let full = canon_repo.join(rel);
        if full.exists() {
            let meta = std::fs::symlink_metadata(&full).map_err(|_| "path_denied")?;
            if meta.file_type().is_symlink() {
                return Err("path_denied".into());
            }
            let canon_file = std::fs::canonicalize(&full).map_err(|_| "path_denied")?;
            if !canon_file.starts_with(&canon_repo) || !canon_file.is_file() {
                return Err("path_denied".into());
            }
        }
        let normalized = trimmed.replace('\\', "/");
        if seen.insert(normalized.clone()) {
            verified.push(normalized);
        }
    }
    Ok(verified)
}

fn run_git_env(cwd: &StdPath, envs: &[(&str, &str)], args: &[&str]) -> Result<String, ApiError> {
    let mut cmd = Command::new("git");
    cmd.env_clear()
        .current_dir(cwd)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "submodule.recurse=false",
        ])
        .args(args)
        .stdin(Stdio::null());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().map_err(|_| "git_commit_failed")?;
    if !out.status.success() {
        return Err("git_commit_failed".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Commit STRICTLY the requested literal files using an isolated temporary `GIT_INDEX_FILE`
/// initialized from `HEAD`, verify the resulting tree diff equals ONLY requested files,
/// advance the branch via compare-and-swap `update-ref`, and preserve all OTHER pre-existing
/// staged entries in the repository's real `.git/index` untouched (R3-04)!
pub(super) fn isolated_literal_commit(
    target: &StdPath,
    expected_head: &str,
    verified_files: &[String],
    msg: &str,
    author_name: &str,
    author_email: &str,
) -> Result<(String, Vec<String>), ApiError> {
    let current_head = WorktreeManager::run_safe_git(target, &["rev-parse", "HEAD"])
        .unwrap_or_else(|_| "UNBORN".into());
    if current_head != expected_head {
        return Err("head_mismatch".into());
    }
    let branch_ref = WorktreeManager::run_safe_git(target, &["symbolic-ref", "HEAD"])
        .map_err(|_| "git_detached_head_denied")?;

    let tmp = tempfile::tempdir().map_err(|_| "git_commit_failed")?;
    let tmp_index = tmp.path().join("isolated.index");
    let tmp_idx_str = tmp_index.to_string_lossy().into_owned();
    let idx_env = [("GIT_INDEX_FILE", tmp_idx_str.as_str())];

    let has_head = current_head != "UNBORN";
    if has_head {
        run_git_env(target, &idx_env, &["read-tree", &current_head])?;
    }

    for f in verified_files {
        let full = target.join(f);
        if full.is_file() {
            run_git_env(target, &idx_env, &["update-index", "--add", "--", f])?;
        } else if has_head {
            let in_head = run_git_env(
                target,
                &idx_env,
                &["ls-tree", "--name-only", &current_head, "--", f],
            )
            .map(|s| !s.is_empty())
            .unwrap_or(false);
            if !in_head {
                return Err("path_denied".into());
            }
            run_git_env(
                target,
                &idx_env,
                &["update-index", "--force-remove", "--", f],
            )?;
        } else {
            return Err("path_denied".into());
        }
    }

    let new_tree = run_git_env(target, &idx_env, &["write-tree"])?;
    let actual_changed: Vec<String> = if has_head {
        let head_tree = WorktreeManager::run_safe_git(
            target,
            &["rev-parse", &format!("{current_head}^{{tree}}")],
        )
        .map_err(|_| "git_commit_failed")?;
        if new_tree == head_tree {
            return Err("nothing_to_commit".into());
        }
        run_git_env(
            target,
            &idx_env,
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-only",
                "-r",
                &head_tree,
                &new_tree,
            ],
        )?
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
    } else {
        run_git_env(
            target,
            &idx_env,
            &["ls-tree", "-r", "--name-only", &new_tree],
        )?
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
    };

    if actual_changed.is_empty() {
        return Err("nothing_to_commit".into());
    }
    let requested_set: BTreeSet<&str> = verified_files.iter().map(String::as_str).collect();
    if actual_changed
        .iter()
        .any(|f| !requested_set.contains(f.as_str()))
    {
        return Err("commit_scope_mismatch".into());
    }

    let author_envs = [
        ("GIT_INDEX_FILE", tmp_idx_str.as_str()),
        ("GIT_AUTHOR_NAME", author_name),
        ("GIT_AUTHOR_EMAIL", author_email),
        ("GIT_COMMITTER_NAME", author_name),
        ("GIT_COMMITTER_EMAIL", author_email),
    ];
    let new_commit = if has_head {
        run_git_env(
            target,
            &author_envs,
            &["commit-tree", &new_tree, "-p", &current_head, "-m", msg],
        )?
    } else {
        run_git_env(target, &author_envs, &["commit-tree", &new_tree, "-m", msg])?
    };

    // Atomic CAS ref update: fails with `head_mismatch` if HEAD drifted concurrently!
    let cas_old = if has_head {
        current_head.as_str()
    } else {
        "0000000000000000000000000000000000000000"
    };
    if WorktreeManager::run_safe_git(target, &["update-ref", &branch_ref, &new_commit, cas_old])
        .is_err()
    {
        return Err("head_mismatch".into());
    }

    // Sync ONLY the committed literal paths in the real `.git/index` so all other pre-existing
    // staged files remain completely untouched!
    for f in &actual_changed {
        let entry = WorktreeManager::run_safe_git(target, &["ls-tree", &new_tree, "--", f]).ok();
        if let Some(line) = entry.filter(|s| !s.is_empty()) {
            // Format: "<mode> <type> <oid>\t<path>"
            let mut parts = line.split_whitespace();
            if let (Some(mode), Some(_ty), Some(oid)) = (parts.next(), parts.next(), parts.next()) {
                let _ = WorktreeManager::run_safe_git(
                    target,
                    &[
                        "update-index",
                        "--add",
                        "--cacheinfo",
                        &format!("{mode},{oid},{f}"),
                    ],
                );
            }
        } else {
            let _ =
                WorktreeManager::run_safe_git(target, &["update-index", "--force-remove", "--", f]);
        }
    }

    Ok((new_commit, actual_changed))
}
