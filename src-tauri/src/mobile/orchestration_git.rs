//! Isolated Git commit scoping, host-authorized clone sources, and host-resolved proxy helpers
//! for Mobile orchestration workspace routes (R3-04 / CR-01).

use super::{
    orchestration_workspace::WorkspaceMutation,
    server::{ApiError, Service},
};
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
    let resolved = resolve_existing_ancestor(&target)?;
    for root in authorized_roots {
        let Ok(canon_root) = resolve_existing_ancestor(root) else {
            continue;
        };
        if resolved.starts_with(&canon_root) && resolved != canon_root {
            return Ok(resolved);
        }
    }
    Err("path_denied".into())
}

/// Pure resolution: even an inspect/denied request must not create roots.
fn resolve_existing_ancestor(path: &StdPath) -> Result<PathBuf, ApiError> {
    let mut existing = path.to_path_buf();
    let mut tail = Vec::new();
    loop {
        match std::fs::symlink_metadata(&existing) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                return Err("path_denied".into());
            }
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tail.push(existing.file_name().ok_or("path_denied")?.to_os_string());
                existing = existing.parent().ok_or("path_denied")?.to_path_buf();
            }
            Err(_) => return Err("path_denied".into()),
        }
    }
    let mut resolved = std::fs::canonicalize(&existing).map_err(|_| "path_denied")?;
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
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

    // SSH requires a separately authorized identity. Never implicitly use
    // the desktop account's SSH agent/config/known_hosts during phone clone.
    if trimmed.starts_with("ssh://") || trimmed.starts_with("git@") {
        return Err("repo_source_denied".into());
    }
    if trimmed.starts_with("https://") {
        let requested = parse_clone_https(trimmed)?;
        let authorized = allowed_origins
            .iter()
            .filter_map(|origin| parse_clone_https(origin).ok())
            .any(|origin| {
                let prefix = origin.path().trim_end_matches('/');
                requested.host_str() == origin.host_str()
                    && requested.port_or_known_default() == origin.port_or_known_default()
                    && (requested.path() == prefix
                        || requested
                            .path()
                            .strip_prefix(prefix)
                            .is_some_and(|rest| rest.starts_with('/')))
            });
        if !authorized {
            return Err("repo_source_denied".into());
        }
        return Ok(requested.to_string());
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

fn parse_clone_https(raw: &str) -> Result<url::Url, ApiError> {
    // Reject ambiguous encodings and Git/URL normalization surprises.
    if raw.contains(['%', '\\']) || raw.contains(char::is_whitespace) {
        return Err("repo_source_denied".into());
    }
    let url = url::Url::parse(raw).map_err(|_| "repo_source_denied")?;
    if url.scheme() != "https"
        || url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || raw.split('/').any(|p| matches!(p, "." | ".."))
    {
        return Err("repo_source_denied".into());
    }
    Ok(url)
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

pub(super) fn run_git_env(
    gate: &WorkspaceMutation,
    cwd: &StdPath,
    envs: &[(&str, &str)],
    args: &[&str],
) -> Result<String, ApiError> {
    let mut cmd = Command::new("git");
    cmd.env_clear()
        .current_dir(cwd)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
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
            "core.quotePath=false",
            "-c",
            "submodule.recurse=false",
        ])
        .args(args)
        .stdin(Stdio::null());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    gate.run_git(cmd, args.first() == Some(&"update-ref"))
}

/// Git's own worktree index lock serializes this publication with other
/// mobile requests and normal desktop Git operations, including linked worktrees.
struct IndexPublication {
    index: PathBuf,
    lock: PathBuf,
    file: Option<std::fs::File>,
    original: Option<Vec<u8>>,
    published: bool,
}
impl IndexPublication {
    fn acquire(gate: &WorkspaceMutation, target: &StdPath) -> Result<Self, ApiError> {
        let index = PathBuf::from(run_git_env(
            gate,
            target,
            &[],
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        )?);
        let parent = std::fs::canonicalize(index.parent().ok_or("path_denied")?)
            .map_err(|_| "path_denied")?;
        let index = parent.join(index.file_name().ok_or("path_denied")?);
        let lock = index.with_file_name(format!(
            "{}.lock",
            index.file_name().ok_or("path_denied")?.to_string_lossy()
        ));
        let file = gate.with_live(|| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock)
                .map_err(|_| "index_conflict".into())
        })?;
        let mut publication = Self {
            index,
            lock,
            file: Some(file),
            original: None,
            published: false,
        };
        publication.original = publication.read_index()?;
        Ok(publication)
    }
    fn read_index(&self) -> Result<Option<Vec<u8>>, ApiError> {
        match std::fs::symlink_metadata(&self.index) {
            Ok(m) if m.is_file() && !m.file_type().is_symlink() && m.len() <= 128 * 1024 * 1024 => {
                std::fs::read(&self.index)
                    .map(Some)
                    .map_err(|_| "index_conflict".into())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            _ => Err("index_conflict".into()),
        }
    }
    fn verify(&self) -> Result<(), ApiError> {
        if self.read_index()? != self.original {
            return Err("index_conflict".into());
        }
        Ok(())
    }
    fn prepare(&mut self, shadow: &StdPath) -> Result<(), ApiError> {
        use std::io::Write;
        let data = std::fs::read(shadow).map_err(|_| "git_commit_failed")?;
        let file = self.file.as_mut().ok_or("index_conflict")?;
        file.write_all(&data)
            .and_then(|_| file.sync_all())
            .map_err(|_| "git_commit_failed".into())
    }
    fn publish(mut self) -> Result<(), ApiError> {
        self.verify()?;
        drop(self.file.take());
        std::fs::rename(&self.lock, &self.index).map_err(|_| "workspace_outcome_unresolved")?;
        self.published = true;
        Ok(())
    }
}
impl Drop for IndexPublication {
    fn drop(&mut self) {
        drop(self.file.take());
        if !self.published {
            let _ = std::fs::remove_file(&self.lock);
        }
    }
}

fn check_head_and_branch(
    gate: &WorkspaceMutation,
    target: &StdPath,
    head: &str,
    branch: &str,
) -> Result<(), ApiError> {
    let current_branch = run_git_env(gate, target, &[], &["symbolic-ref", "HEAD"])?;
    let current_head = match run_git_env(gate, target, &[], &["rev-parse", "--verify", "HEAD"]) {
        Ok(v) => v,
        Err(e) if e.0 == "git_commit_failed" => "UNBORN".into(),
        Err(e) => return Err(e),
    };
    if current_branch != branch || current_head != head {
        return Err("head_mismatch".into());
    }
    Ok(())
}

/// Compare the exact selected index entry with the old/new tree. A staged
/// version distinct from both is another user's content, never overwrite it.
fn tree_entry(
    gate: &WorkspaceMutation,
    target: &StdPath,
    tree: &str,
    path: &str,
) -> Result<Option<(String, String)>, ApiError> {
    let line = run_git_env(gate, target, &[], &["ls-tree", tree, "--", path])?;
    if line.is_empty() {
        return Ok(None);
    }
    let mut fields = line.split_whitespace();
    let mode = fields.next().ok_or("index_conflict")?;
    let kind = fields.next().ok_or("index_conflict")?;
    let oid = fields.next().ok_or("index_conflict")?;
    if kind != "blob" {
        return Err("index_conflict".into());
    }
    Ok(Some((mode.into(), oid.into())))
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommitPublication {
    pub branch_ref: String,
    pub expected_head_oid: String,
    pub candidate_head_oid: String,
    pub index_before_sha256: Option<String>,
    pub index_after_sha256: String,
}

/// Commit STRICTLY the requested literal files using an isolated temporary `GIT_INDEX_FILE`
/// initialized from `HEAD`, verify the resulting tree diff equals ONLY requested files,
/// advance the branch via compare-and-swap `update-ref`, and preserve all OTHER pre-existing
/// staged entries in the repository's real `.git/index` untouched (R3-04)!
pub(super) fn isolated_literal_commit(
    gate: &WorkspaceMutation,
    target: &StdPath,
    expected_head: &str,
    verified_files: &[String],
    msg: &str,
    author_name: &str,
    author_email: &str,
    before_publish: impl FnOnce(CommitPublication) -> Result<(), ApiError>,
) -> Result<(String, Vec<String>), ApiError> {
    let mut publication = IndexPublication::acquire(gate, target)?;
    let current_head = match run_git_env(gate, target, &[], &["rev-parse", "--verify", "HEAD"]) {
        Ok(head) => head,
        Err(error) if error.0 == "git_commit_failed" => "UNBORN".into(),
        Err(error) => return Err(error),
    };
    if current_head != expected_head {
        return Err("head_mismatch".into());
    }
    let branch_ref = run_git_env(gate, target, &[], &["symbolic-ref", "HEAD"])
        .map_err(|_| "git_detached_head_denied")?;

    let tmp = tempfile::tempdir().map_err(|_| "git_commit_failed")?;
    let tmp_index = tmp.path().join("isolated.index");
    let tmp_idx_str = tmp_index.to_string_lossy().into_owned();
    let idx_env = [("GIT_INDEX_FILE", tmp_idx_str.as_str())];

    let has_head = current_head != "UNBORN";
    if has_head {
        run_git_env(gate, target, &idx_env, &["read-tree", &current_head])?;
    }

    for f in verified_files {
        let full = target.join(f);
        if full.is_file() {
            run_git_env(gate, target, &idx_env, &["update-index", "--add", "--", f])?;
        } else if has_head {
            let in_head = run_git_env(
                gate,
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
                gate,
                target,
                &idx_env,
                &["update-index", "--force-remove", "--", f],
            )?;
        } else {
            return Err("path_denied".into());
        }
    }

    let new_tree = run_git_env(gate, target, &idx_env, &["write-tree"])?;
    let actual_changed: Vec<String> = if has_head {
        let head_tree = run_git_env(
            gate,
            target,
            &[],
            &["rev-parse", &format!("{current_head}^{{tree}}")],
        )
        .map_err(|_| "git_commit_failed")?;
        if new_tree == head_tree {
            return Err("nothing_to_commit".into());
        }
        run_git_env(
            gate,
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
            gate,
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
            gate,
            target,
            &author_envs,
            &["commit-tree", &new_tree, "-p", &current_head, "-m", msg],
        )?
    } else {
        run_git_env(
            gate,
            target,
            &author_envs,
            &["commit-tree", &new_tree, "-m", msg],
        )?
    };

    // Prepare an entire new real index from the stable original. Only clean
    // or already-matching selected entries may change. Other entries (and
    // their flags) remain in the shadow index, which is published once.
    let shadow = tmp.path().join("real-shadow.index");
    let shadow_raw = shadow.to_str().ok_or("path_denied")?;
    let shadow_env = [("GIT_INDEX_FILE", shadow_raw)];
    if let Some(original) = &publication.original {
        std::fs::write(&shadow, original).map_err(|_| "git_commit_failed")?;
    } else {
        run_git_env(gate, target, &shadow_env, &["read-tree", "--empty"])?;
    }
    for f in &actual_changed {
        let staged = run_git_env(gate, target, &shadow_env, &["ls-files", "--stage", "--", f])?;
        let index_entry = if staged.is_empty() {
            None
        } else {
            let mut parts = staged.split_whitespace();
            let mode = parts.next().ok_or("index_conflict")?;
            let oid = parts.next().ok_or("index_conflict")?;
            if parts.next() != Some("0") || staged.lines().count() != 1 {
                return Err("index_conflict".into());
            }
            Some((mode.to_owned(), oid.to_owned()))
        };
        let old = if has_head {
            tree_entry(gate, target, &current_head, f)?
        } else {
            None
        };
        let new = tree_entry(gate, target, &new_tree, f)?;
        if index_entry != old && index_entry != new {
            return Err("index_conflict".into());
        }
        if index_entry == new {
            continue;
        }
        if let Some((mode, oid)) = new {
            run_git_env(
                gate,
                target,
                &shadow_env,
                &[
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("{mode},{oid},{f}"),
                ],
            )?;
        } else {
            run_git_env(
                gate,
                target,
                &shadow_env,
                &["update-index", "--force-remove", "--", f],
            )?;
        }
    }
    publication.prepare(&shadow)?;
    publication.verify()?;
    check_head_and_branch(gate, target, &current_head, &branch_ref)?;
    // Keep evidence of the exact proposed ref and index before the first
    // irreversible operation. A crash or revoked result is manually
    // inspectable, not an instruction to replay or reset the real worktree.
    use sha2::{Digest, Sha256};
    let shadow_bytes = std::fs::read(&shadow).map_err(|_| "git_commit_failed")?;
    before_publish(CommitPublication {
        branch_ref: branch_ref.clone(),
        expected_head_oid: current_head.clone(),
        candidate_head_oid: new_commit.clone(),
        index_before_sha256: publication
            .original
            .as_ref()
            .map(|data| hex::encode(Sha256::digest(data))),
        index_after_sha256: hex::encode(Sha256::digest(&shadow_bytes)),
    })?;
    publication.verify()?;
    check_head_and_branch(gate, target, &current_head, &branch_ref)?;
    // Branch CAS and index publication are two distinct effects; an unknown
    // result between them MUST keep the durable operation fence.
    let cas_old = if has_head {
        current_head.as_str()
    } else {
        "0000000000000000000000000000000000000000"
    };
    gate.check()?;
    run_git_env(
        gate,
        target,
        &[],
        &["update-ref", &branch_ref, &new_commit, cas_old],
    )
    .map_err(|_| "workspace_outcome_unresolved")?;
    check_head_and_branch(gate, target, &new_commit, &branch_ref)
        .map_err(|_| "workspace_outcome_unresolved")?;
    gate.with_live(|| publication.publish())
        .map_err(|_| "workspace_outcome_unresolved")?;
    // update-ref from another process does not obey index.lock. Confirm the
    // publication still belongs to the exact checked HEAD after the rename.
    check_head_and_branch(gate, target, &new_commit, &branch_ref)
        .map_err(|_| "workspace_outcome_unresolved")?;
    gate.check().map_err(|_| "workspace_outcome_unresolved")?;
    Ok((new_commit, actual_changed))
}

#[cfg(test)]
mod scope_tests {
    use super::*;

    #[test]
    fn lookup_does_not_create_workspace_roots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("not-created");
        let target = root.join("project");
        assert!(
            resolve_authorized_workspace_target(
                target.to_str().unwrap(),
                std::slice::from_ref(&root)
            )
            .is_ok()
        );
        assert!(!root.exists());
        let other = dir.path().join("unrelated").join("project");
        assert!(
            resolve_authorized_workspace_target(
                other.to_str().unwrap(),
                std::slice::from_ref(&root)
            )
            .is_err()
        );
        assert!(!other.exists());
    }

    #[test]
    fn clone_origin_matches_exact_https_authority_and_path_boundary() {
        let origins = vec!["https://example.invalid:8443/team".to_string()];
        assert!(
            validate_clone_source(
                "https://example.invalid:8443/team/project.git",
                &[],
                &origins
            )
            .is_ok()
        );
        for source in [
            "https://example.invalid/team/project.git",
            "https://example.invalid:8443/team-other/project.git",
            "https://username@example.invalid:8443/team/project.git",
            "https://example.invalid:8443/team%2fproject.git",
            "ssh://example.invalid/team/project.git",
        ] {
            assert!(validate_clone_source(source, &[], &origins).is_err());
        }
    }
}
