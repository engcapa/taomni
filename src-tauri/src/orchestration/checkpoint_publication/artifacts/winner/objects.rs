//! Read fixed local objects under a checked publication identity. All command
//! output remains private, capped and subject to the original subscription.
use super::*;
use crate::orchestration::directory_identity::directory_id;
use std::{io::Read, process::Stdio, thread};

pub(super) fn repository(root: &str) -> Result<Repo> {
    let path = Path::new(root);
    if !path.is_absolute()
        || root.chars().any(char::is_control)
        || !path.is_dir()
        || path.canonicalize().map_err(|_| changed())? != path
    {
        return Err(changed());
    }
    let common = path.join(".git");
    if common.canonicalize().map_err(|_| changed())? != common {
        return Err(changed());
    }
    let location = directory_id(path).map_err(|_| changed())?;
    let identity = digest(&(&common, directory_id(&common).map_err(|_| changed())?))?;
    Ok(Repo {
        root: path.to_owned(),
        common,
        location,
        identity,
    })
}

pub(super) fn read_object(
    repo: &Repo,
    args: &[&str],
    cap: usize,
    check: &impl Fn() -> Result<()>,
) -> Result<Vec<u8>> {
    check()?;
    if &repository(checked_path(&repo.root)?)? != repo {
        return Err(changed());
    }
    let mut cmd = WorktreeManager::git_command(&repo.root);
    cmd.env("GIT_DIR", &repo.common)
        .env("GIT_WORK_TREE", &repo.root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(["--no-pager", "--no-replace-objects"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|_| changed())?;
    let result = thread::scope(|scope| {
        let stream = child.stdout.take().ok_or_else(changed)?;
        let reader = thread::Builder::new()
            .spawn_scoped(scope, move || {
                let mut bytes = Vec::new();
                stream
                    .take((cap + 1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|_| changed())?;
                Ok::<_, OrchestrationError>(bytes)
            })
            .map_err(|_| changed())?;
        let status = loop {
            if check().is_err() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(changed());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(changed());
                }
            }
        };
        let bytes = reader.join().map_err(|_| changed())??;
        if !status.success() || bytes.len() > cap {
            return Err(changed());
        }
        Ok(bytes)
    });
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    check()?;
    if &repository(checked_path(&repo.root)?)? != repo {
        return Err(changed());
    }
    result
}

fn verify_ref(repo: &Repo, entry: &Entry, check: &impl Fn() -> Result<()>) -> Result<()> {
    let raw = read_object(
        repo,
        &[
            "for-each-ref",
            "--count=2",
            "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
            &entry.reference,
        ],
        1024,
        check,
    )?;
    validate_ref(&raw, &entry.reference, &entry.tree)
}

fn validate_ref(raw: &[u8], reference: &str, tree: &str) -> Result<()> {
    if raw != format!("{reference}\t{tree}\ttree\t\n").as_bytes() {
        return Err(changed());
    }
    Ok(())
}

fn diff(repo: &Repo, base: &str, tip: &str, check: &impl Fn() -> Result<()>) -> Result<Vec<u8>> {
    read_object(
        repo,
        &[
            "diff-tree",
            "-r",
            "--raw",
            "-z",
            "--no-abbrev",
            "--no-commit-id",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--ignore-submodules=none",
            base,
            tip,
            "--",
        ],
        changes::MAX_BYTES,
        check,
    )
}

fn head(
    repo: &Repo,
    reference: &str,
    width: usize,
    check: &impl Fn() -> Result<()>,
) -> Result<String> {
    let raw = read_object(
        repo,
        &[
            "for-each-ref",
            "--count=2",
            "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
            reference,
        ],
        1024,
        check,
    )?;
    branch::read_head(&raw, reference, width)
}

pub(super) struct Outcome {
    pub counts: changes::Changes,
    pub branch: Option<branch::Review>,
    pub files: Option<Vec<files::FileChange>>,
    pub candidate: Option<candidate::Candidate>,
}

pub(super) fn compare(
    repo: &Repo,
    entry: &Entry,
    reference: Option<&str>,
    view: View,
    epoch: u64,
    check: impl Fn() -> Result<()>,
) -> Result<Outcome> {
    if matches!(view, View::Candidate | View::Files) && reference.is_none()
        || view == View::Receipt && reference.is_some()
    {
        return Err(invalid());
    }
    let mut files = None;
    let mut candidate = None;
    verify_ref(repo, entry, &check)?;
    if read_object(repo, &["cat-file", "-t", &entry.base], 32, &check)? != b"commit\n" {
        return Err(changed());
    }
    let width = entry.tree.len();
    let raw = diff(repo, &entry.base, &entry.tree, &check)?;
    let (counts, winner) = changes::inspect(&raw, width)?;
    let inspect = || {
        files::inspect(&raw, width, epoch, |oid, limit| {
            if read_object(repo, &["cat-file", "-t", oid], 32, &check)? != b"blob\n" {
                return Err(changed());
            }
            read_object(repo, &["cat-file", "blob", oid], limit, &check)
        })
    };
    // A receipt can outlive the original branch tip. Recheck the exact
    // published tree under the same file policy without returning its text.
    if view == View::Receipt {
        drop(inspect()?);
    }
    let review = if let Some(reference) = reference {
        let tip = head(repo, reference, width, &check)?;
        if view != View::Counts {
            if tip != entry.base {
                return Err(changed());
            }
            files = Some(inspect()?);
        }
        if view == View::Candidate {
            candidate = Some(candidate::preview(repo, entry, &check)?);
        }
        let target = if tip == entry.base {
            Vec::new()
        } else {
            diff(repo, &entry.base, &tip, &check)?
        };
        let (_, names) = changes::inspect(&target, width)?;
        let summary = branch::review(tip == entry.base, &winner, &names);
        if head(repo, reference, width, &check)? != tip {
            return Err(changed());
        }
        Some(summary)
    } else {
        None
    };
    verify_ref(repo, entry, &check)?;
    Ok(Outcome {
        counts,
        branch: review,
        files,
        candidate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2784_only_a_single_direct_ref_at_the_registered_tree_is_evidence() {
        let reference = "refs/taomni/artifacts/task-1/dispatch-1";
        let tree = "a".repeat(40);
        let known = format!("{reference}\t{tree}\ttree\t\n");
        assert!(validate_ref(known.as_bytes(), reference, &tree).is_ok());
        for invalid in [
            String::new(),
            known.repeat(2),
            known.replace(&tree, &"f".repeat(40)),
            known.replace("dispatch-1", "dispatch-10"),
            known.replace("tree", "commit"),
            known.replace("tree", "tag"),
            known.replace("tree\t", "tree\trefs/taomni/artifacts/task-2/other"),
            known.trim_end().to_owned(),
        ] {
            assert!(validate_ref(invalid.as_bytes(), reference, &tree).is_err());
        }
    }
}
