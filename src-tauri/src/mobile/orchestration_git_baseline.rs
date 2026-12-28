//! Bind the mobile inspection to a particular checkout, including unborn HEAD.
use super::*;
use sha2::{Digest, Sha256};

pub(in crate::mobile) struct Baseline {
    pub branch_ref: String,
    pub worktree_id: String,
    pub head_oid: String,
}

fn identity(gate: &WorkspaceMutation, target: &StdPath) -> Result<String, ApiError> {
    let mut digest = Sha256::new();
    let git = |arg: &str| {
        run_git_env(
            gate,
            target,
            &[],
            &["rev-parse", "--path-format=absolute", arg],
        )
    };
    let dir = gate.git_directory(&git("--absolute-git-dir")?)?;
    let common = gate.git_directory(&git("--git-common-dir")?)?;
    for path in [target, dir.as_path(), common.as_path()] {
        let meta = std::fs::metadata(path).map_err(|_| "workspace_not_repository")?;
        digest.update(path.as_os_str().as_encoded_bytes());
        digest.update([0]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            digest.update(meta.dev().to_le_bytes());
            digest.update(meta.ino().to_le_bytes());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            digest.update(meta.creation_time().to_le_bytes());
        }
    }
    Ok(hex::encode(digest.finalize()))
}

fn branch(gate: &WorkspaceMutation, target: &StdPath) -> Result<String, ApiError> {
    let name = run_git_env(gate, target, &[], &["symbolic-ref", "HEAD"]).map_err(|e| {
        if e.0 == "git_commit_failed" {
            "git_detached_head_denied".into()
        } else {
            e
        }
    })?;
    if !name.starts_with("refs/heads/") {
        return Err("git_detached_head_denied".into());
    }
    Ok(name)
}

fn head(gate: &WorkspaceMutation, target: &StdPath, branch: &str) -> Result<String, ApiError> {
    match run_git_env(gate, target, &[], &["rev-parse", "--verify", "HEAD"]) {
        Ok(oid) => Ok(oid),
        Err(e) if e.0 == "git_commit_failed" => {
            let refs = run_git_env(
                gate,
                target,
                &[],
                &["for-each-ref", "--format=%(refname)", branch],
            )?;
            if refs.lines().any(|r| r == branch) {
                return Err("git_head_unavailable".into());
            }
            Ok("UNBORN".into())
        }
        Err(e) => Err(e),
    }
}

impl Baseline {
    pub(super) fn verify(
        &self,
        gate: &WorkspaceMutation,
        target: &StdPath,
        oid: &str,
    ) -> Result<(), ApiError> {
        if identity(gate, target)? != self.worktree_id
            || branch(gate, target)? != self.branch_ref
            || head(gate, target, &self.branch_ref)? != oid
        {
            return Err("head_mismatch".into());
        }
        gate.check()
    }
}

pub(in crate::mobile) fn inspect_baseline(
    gate: &WorkspaceMutation,
    target: &StdPath,
) -> Result<Baseline, ApiError> {
    let top = run_git_env(gate, target, &[], &["rev-parse", "--show-toplevel"]).map_err(|e| {
        if e.0 == "git_commit_failed" {
            "workspace_not_repository".into()
        } else {
            e
        }
    })?;
    if std::fs::canonicalize(top).map_err(|_| "path_denied")? != target {
        return Err("workspace_not_repository".into());
    }
    let worktree_id = identity(gate, target)?;
    let branch_ref = branch(gate, target)?;
    let head_oid = head(gate, target, &branch_ref)?;
    let baseline = Baseline {
        branch_ref,
        head_oid,
        worktree_id,
    };
    baseline.verify(gate, target, &baseline.head_oid)?;
    Ok(baseline)
}

fn outcome(b: &Baseline, p: &CommitPublication, index: Option<&str>) -> Result<bool, ApiError> {
    if !p.worktree_id.is_empty() && b.worktree_id == p.worktree_id && b.branch_ref == p.branch_ref {
        if b.head_oid == p.candidate_head_oid && index == Some(p.index_after_sha256.as_str()) {
            return Ok(true);
        }
        if b.head_oid == p.expected_head_oid && index == p.index_before_sha256.as_deref() {
            return Ok(false);
        }
    }
    Err("commit_outcome_unresolved".into())
}

/// Observe only. Git's index lock excludes concurrent normal index writers.
/// Never repair, reset or replay a partial publication.
pub(in crate::mobile) fn verify_publication<T>(
    gate: &WorkspaceMutation,
    target: &StdPath,
    p: &CommitPublication,
    finish: impl FnOnce(bool) -> Result<T, ApiError>,
) -> Result<T, ApiError> {
    let lock = IndexPublication::acquire(gate, target)?;
    let b = inspect_baseline(gate, target)?;
    let hash = lock
        .original
        .as_ref()
        .map(|v| hex::encode(Sha256::digest(v)));
    let published = outcome(&b, p, hash.as_deref())?;
    lock.verify()?;
    b.verify(gate, target, &b.head_oid)?;
    finish(published)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r48_only_two_complete_publication_pairs_allow_resolution() {
        let mut b = Baseline {
            branch_ref: "refs/heads/main".into(),
            worktree_id: "checkout".into(),
            head_oid: "UNBORN".into(),
        };
        let p = CommitPublication {
            branch_ref: b.branch_ref.clone(),
            worktree_id: b.worktree_id.clone(),
            expected_head_oid: b.head_oid.clone(),
            candidate_head_oid: "new".into(),
            index_before_sha256: None,
            index_after_sha256: "after".into(),
        };
        assert!(matches!(outcome(&b, &p, None), Ok(false)));
        assert!(outcome(&b, &p, Some("after")).is_err());
        b.head_oid = "new".into();
        assert!(outcome(&b, &p, None).is_err());
        assert!(matches!(outcome(&b, &p, Some("after")), Ok(true)));
        b.branch_ref = "refs/heads/other".into();
        assert!(outcome(&b, &p, Some("after")).is_err());
        b.branch_ref = p.branch_ref.clone();
        b.worktree_id = "replacement".into();
        assert!(outcome(&b, &p, Some("after")).is_err());
    }
}
