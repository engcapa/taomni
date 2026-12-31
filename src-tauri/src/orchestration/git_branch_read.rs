//! Read one Core-owned linked worktree's current branch reference. No Git
//! executable, repository config, object history, sibling ref exposure, or
//! network operation is needed. Unsupported repository layouts fail closed.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::domain_auth::{authorize_domain_action, is_desktop_human, recheck_before_effect};
use super::policy::{GrantScope, SensitivityLabel};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::params;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[cfg(unix)]
#[path = "git_branch_list/mod.rs"]
pub(super) mod listing;
#[cfg(unix)]
#[path = "git_retained.rs"]
pub(super) mod retained;

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.worktreeNotBound")
}
fn inconsistent() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        true,
        "orch.error.branchIdentityChanged",
    )
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) struct Target {
    run: String,
    task: String,
    dispatch: String,
    epoch: i64,
    repo: PathBuf,
    pub worktree: PathBuf,
    pub branch: String,
    pub base: String,
}

pub(super) fn target(
    store: &OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    now: i64,
) -> Result<Target, OrchestrationError> {
    // No caller-provided paths, branch names, ref names, or revision selectors.
    if args.as_object().is_none_or(|object| {
        object
            .keys()
            .any(|key| !matches!(key.as_str(), "action" | "runId" | "taskId" | "dispatchId"))
    }) {
        return Err(denied());
    }
    let value = |key: &str| args.get(key).and_then(Value::as_str);
    let (run, task, dispatch) = if is_desktop_human(caller) {
        if caller.channel != "desktop:main" {
            return Err(denied());
        }
        (
            value("runId").ok_or_else(denied)?.to_owned(),
            value("taskId").ok_or_else(denied)?.to_owned(),
            value("dispatchId").ok_or_else(denied)?.to_owned(),
        )
    } else {
        let bound = super::authority::resolve_bound_caller(store, caller)?;
        for (key, actual) in [
            ("runId", &bound.run_id),
            ("taskId", &bound.task_id),
            ("dispatchId", &bound.dispatch_id),
        ] {
            if args.get(key).is_some() && value(key) != Some(actual.as_str()) {
                return Err(denied());
            }
        }
        (bound.run_id, bound.task_id, bound.dispatch_id)
    };
    let rows = store
        .conn
        .prepare(
            "SELECT d.epoch,w.repo_root,w.worktree_path,w.branch,w.base_commit
         FROM dispatches d JOIN tasks t ON t.id=d.task_id AND t.active_dispatch_id=d.id
         JOIN runs r ON r.id=t.run_id JOIN worktrees w ON w.owner_dispatch_id=d.id
              AND w.task_id=t.id AND w.run_id=r.id
         WHERE r.id=?1 AND t.id=?2 AND d.id=?3 AND r.state='active'
           AND d.state='active' AND d.fenced_at IS NULL AND w.quarantined=0",
        )
        .and_then(|mut stmt| {
            stmt.query_map(params![run, task, dispatch], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|e| store_err("lookup owned worktree branch", e))?;
    let [(epoch, repo, worktree, branch, base)] = rows.as_slice() else {
        return Err(denied());
    };
    super::grant_lineage::dispatch_binding(store, &run, &dispatch, now)?;
    if !branch.starts_with("taomni/") || !valid_branch(branch) || !oid(base) {
        return Err(denied());
    }
    Ok(Target {
        run,
        task,
        dispatch,
        epoch: *epoch,
        repo: PathBuf::from(repo),
        worktree: PathBuf::from(worktree),
        branch: branch.clone(),
        base: base.clone(),
    })
}

fn valid_branch(branch: &str) -> bool {
    branch.len() <= 256
        && branch.split('/').all(|part| {
            !part.is_empty()
                && part.len() <= 128
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
}
fn oid(raw: &str) -> bool {
    // Core's provisioned worktree contract pins SHA-1 OIDs. Do not claim
    // support for a different object format without updating that contract.
    raw.len() == 40
        && raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && raw.bytes().any(|b| b != b'0')
}

pub(super) fn read_branch(
    store: &mut OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    grant: &GrantScope,
    vault_epoch: u64,
    now: i64,
) -> Result<Value, OrchestrationError> {
    let selected = target(store, caller, args, now)?;
    authorize_domain_action(
        store,
        grant,
        "git.branch",
        &[SensitivityLabel::Internal],
        "local:workspace",
        Some(&selected.worktree),
        vault_epoch,
        now,
    )?;
    let head = read_head(&selected)?;
    let fresh = recheck_before_effect(store, caller, grant, None, now)?;
    if target(store, caller, args, fresh)? != selected {
        return Err(inconsistent());
    }
    // Store only the scope and outcome of this read, never the actual ref
    // body. Normal domain receipt replay also excludes data-bearing results.
    store
        .append_event(
            Some(&selected.run),
            &selected.dispatch,
            selected.epoch,
            "git.branch_read",
            &json!({"taskId":selected.task,"dispatchId":selected.dispatch,
            "headMatchesBase":head==selected.base}),
            fresh,
        )
        .map_err(|e| store_msg_err(&e))?;
    Ok(json!({
        "runId":selected.run,"taskId":selected.task,"dispatchId":selected.dispatch,
        "branch":selected.branch,"headOid":head,"baseCommit":selected.base,
        "headMatchesBase":head==selected.base,"verifiedAtMs":fresh
    }))
}

#[cfg(not(unix))]
pub(super) fn read_head(_: &Target) -> Result<String, OrchestrationError> {
    Err(OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.branchReadUnsupported",
    ))
}

#[cfg(unix)]
use std::{
    ffi::CString,
    fs::{File, OpenOptions},
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::Component,
};

#[cfg(unix)]
const SMALL: usize = 4096;
#[cfg(unix)]
const PACKED_LIMIT: usize = 2 * 1024 * 1024;

#[cfg(unix)]
fn child(parent: &File, name: &std::ffi::OsStr, directory: bool) -> io::Result<File> {
    let name = CString::new(name.as_bytes())?;
    let flags = libc::O_RDONLY
        | libc::O_NOFOLLOW
        | libc::O_CLOEXEC
        | libc::O_NONBLOCK
        | if directory { libc::O_DIRECTORY } else { 0 };
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a fresh descriptor whose ownership is unique.
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(unix)]
fn open_path(parent: &File, path: &Path, directory: bool) -> io::Result<File> {
    let mut current = parent.try_clone()?;
    let mut components = path.components().peekable();
    if components.peek().is_none() {
        return Err(io::Error::other("empty metadata path"));
    }
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return Err(io::Error::other("unbound metadata path"));
        };
        current = child(&current, name, directory || components.peek().is_some())?;
    }
    Ok(current)
}

#[cfg(unix)]
fn root(path: &Path) -> io::Result<File> {
    let relative = path.strip_prefix("/").map_err(io::Error::other)?;
    let fsroot = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open("/")?;
    open_path(&fsroot, relative, true)
}

#[cfg(unix)]
fn identity(file: &File) -> io::Result<(u64, u64)> {
    let meta = file.metadata()?;
    Ok((meta.dev(), meta.ino()))
}

#[cfg(unix)]
fn read(parent: &File, path: &Path, cap: usize) -> io::Result<String> {
    let mut file = open_path(parent, path, false)?;
    let before = file.metadata()?;
    if !before.is_file() || before.nlink() != 1 || before.len() > cap as u64 {
        return Err(io::Error::other("unsafe metadata file"));
    }
    let mut bytes = Vec::new();
    (&mut file).take(cap as u64 + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    if bytes.len() > cap
        || before.len() != bytes.len() as u64
        || (
            before.len(),
            before.mtime(),
            before.mtime_nsec(),
            before.ctime(),
            before.ctime_nsec(),
        ) != (
            after.len(),
            after.mtime(),
            after.mtime_nsec(),
            after.ctime(),
            after.ctime_nsec(),
        )
        || after.nlink() != 1
        || identity(&file)? != identity(&open_path(parent, path, false)?)?
    {
        return Err(io::Error::other("metadata changed during read"));
    }
    String::from_utf8(bytes).map_err(io::Error::other)
}

#[cfg(unix)]
fn one_line(value: &str) -> Option<&str> {
    let value = value.strip_suffix('\n')?;
    if value.is_empty() || value.contains(['\n', '\r', '\0']) {
        None
    } else {
        Some(value)
    }
}

#[cfg(unix)]
fn exact_ref(repo: &File, name: &str) -> io::Result<String> {
    match read(repo, Path::new(name), SMALL) {
        Ok(raw) => one_line(&raw)
            .filter(|v| oid(v))
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other("invalid loose ref")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let packed = read(repo, Path::new("packed-refs"), PACKED_LIMIT)?;
            let mut found = None;
            for line in packed.lines() {
                if let Some((hash, reference)) = line.split_once(' ')
                    && reference == name
                {
                    if !oid(hash) || found.replace(hash.to_owned()).is_some() {
                        return Err(io::Error::other("ambiguous packed ref"));
                    }
                }
            }
            let head = found.ok_or_else(|| io::Error::other("missing ref"))?;
            // A loose ref could appear after the packed snapshot.
            match open_path(repo, Path::new(name), false) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(head),
                _ => Err(io::Error::other("ref changed")),
            }
        }
        Err(err) => Err(err),
    }
}

#[cfg(unix)]
#[derive(PartialEq, Eq, serde::Serialize)]
struct HeadSnapshot {
    head: String,
    worktree: (u64, u64),
    common: (u64, u64),
    local: (u64, u64),
    links: [(u64, u64, i64, i64); 4],
}

#[cfg(unix)]
fn link_identity(parent: &File, name: &str) -> io::Result<(u64, u64, i64, i64)> {
    let meta = open_path(parent, Path::new(name), false)?.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::Error::other("invalid Git link"));
    }
    Ok((meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
}

#[cfg(unix)]
fn snapshot(target: &Target) -> io::Result<HeadSnapshot> {
    let worktree = root(&target.worktree)?;
    let repo = root(&target.repo)?;
    let common = open_path(&repo, Path::new(".git"), true)?;
    // Reftable repositories may leave stale loose/packed references. Do
    // not mistake those old files for the active backend's HEAD.
    match open_path(&common, Path::new("reftable"), false) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        _ => return Err(io::Error::other("unsupported ref storage")),
    }
    let raw = read(&worktree, Path::new(".git"), SMALL)?;
    let pointer = one_line(&raw)
        .and_then(|s| s.strip_prefix("gitdir: "))
        .ok_or_else(|| io::Error::other("missing linked worktree entry"))?;
    let registered = target.repo.join(".git/worktrees");
    let relative = Path::new(pointer)
        .strip_prefix(&registered)
        .map_err(io::Error::other)?;
    if !matches!(
        (relative.components().next(), relative.components().count()),
        (Some(Component::Normal(_)), 1)
    ) {
        return Err(io::Error::other("foreign worktree pointer"));
    }
    let local = open_path(&common, &Path::new("worktrees").join(relative), true)?;
    let reverse = read(&local, Path::new("gitdir"), SMALL)?;
    let common_link = read(&local, Path::new("commondir"), SMALL)?;
    if one_line(&reverse).map(Path::new) != Some(target.worktree.join(".git").as_path())
        || one_line(&common_link) != Some("../..")
    {
        return Err(io::Error::other("worktree linkage changed"));
    }
    let expected = format!("refs/heads/{}", target.branch);
    if one_line(&read(&local, Path::new("HEAD"), SMALL)?)
        != Some(format!("ref: {expected}").as_str())
    {
        return Err(io::Error::other("HEAD is not the owned branch"));
    }
    let head = exact_ref(&common, &expected)?;
    Ok(HeadSnapshot {
        head,
        worktree: identity(&worktree)?,
        common: identity(&common)?,
        local: identity(&local)?,
        links: [
            link_identity(&worktree, ".git")?,
            link_identity(&local, "gitdir")?,
            link_identity(&local, "commondir")?,
            link_identity(&local, "HEAD")?,
        ],
    })
}

#[cfg(unix)]
pub(super) fn read_head(target: &Target) -> Result<String, OrchestrationError> {
    let first = snapshot(target).map_err(|_| inconsistent())?;
    if snapshot(target).map_err(|_| inconsistent())? != first {
        return Err(inconsistent());
    }
    Ok(first.head)
}

/// The selected-directory reader requires the live owned branch to be
/// at its original base. It compares snapshots bracketing every enumeration
/// and again before delivery, without disclosing the linked checkout.
#[cfg(target_os = "linux")]
pub(super) fn selected_directory_head(target: &Target) -> Result<[u8; 32], OrchestrationError> {
    use sha2::{Digest, Sha256};
    let head = snapshot(target).map_err(|_| inconsistent())?;
    if head.head != target.base {
        return Err(inconsistent());
    }
    let bytes = serde_json::to_vec(&head).map_err(|_| inconsistent())?;
    Ok(Sha256::digest(bytes).into())
}

#[cfg(all(test, unix))]
#[path = "git_branch_read_tests.rs"]
mod tests;
