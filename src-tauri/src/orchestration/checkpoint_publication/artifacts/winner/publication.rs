//! Publish one reviewed commit under its private name. The caller retains
//! the original intent across errors and reconciles it separately. A loose
//! object without this exact direct reference is not a publication.
use super::*;
use candidate::Candidate;
use std::io::{ErrorKind, Read, Write};
use std::process::Stdio;

#[cfg(test)]
#[path = "publication_tests.rs"]
mod tests;

fn plan(entry: &Entry, branch: &str, candidate: &Candidate) -> Result<refs::CandidateUpdate> {
    if branch::local_ref(branch)? != branch || *candidate != Candidate::for_entry(entry)? {
        return Err(changed());
    }
    refs::CandidateUpdate::new(
        &candidate.reference,
        &candidate.object,
        &entry.reference,
        &entry.tree,
        branch,
        &entry.base,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Node {
    File,
    Directory,
    Absent,
}

fn direct(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.is_symlink()
}

// A direct name may be packed, so a missing loose file is not proof of
// absence. Check each existing component even when Git reports no result.
fn path_state(common: &Path, relative: &str) -> Result<Node> {
    let mut path = common.to_owned();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        if !refs::segment(part) {
            return Err(changed());
        }
        path.push(part);
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Node::Absent),
            Ok(meta) if direct(&meta) && meta.is_dir() => {}
            Ok(meta) if direct(&meta) && meta.is_file() && parts.peek().is_none() => {
                return Ok(Node::File);
            }
            _ => return Err(changed()),
        }
    }
    Ok(Node::Directory)
}

fn storage(repo: &Repo, candidate: &Candidate) -> Result<()> {
    if objects::repository(checked_path(&repo.root)?)? != *repo
        || path_state(&repo.common, "objects")? != Node::Directory
        || path_state(&repo.common, "objects/pack")? == Node::File
    {
        return Err(changed());
    }
    // Limit publication to the checked local object store. Do not follow
    // a linked worktree, borrowed object database or redirected loose ref.
    for file in [
        "commondir",
        "reftable",
        "objects/info/alternates",
        "objects/info/http-alternates",
    ] {
        if path_state(&repo.common, file)? != Node::Absent {
            return Err(changed());
        }
    }
    let (dir, file) = candidate.object.split_at(2);
    for file in [
        "config",
        "config.worktree",
        "packed-refs",
        &candidate.reference,
        &format!("logs/{}", candidate.reference),
        &format!("objects/{dir}/{file}"),
    ] {
        if path_state(&repo.common, file)? == Node::Directory {
            return Err(changed());
        }
    }
    Ok(())
}

// Git ignores dangling loose symbolic refs in some listings. Inspect
// each on-disk spelling too, including a case-only alias of a directory.
// A sibling named <name>.lock belongs to prepare and is not the ref.
fn alias(name: &std::ffi::OsStr, expected: &str) -> bool {
    let expected = std::ffi::OsStr::new(expected);
    name != expected && name.eq_ignore_ascii_case(expected)
}

fn spelling(common: &Path, reference: &str, check: &impl Fn() -> Result<()>) -> Result<()> {
    let mut at = common.to_owned();
    for part in reference.split('/') {
        let entries = std::fs::read_dir(&at).map_err(|_| changed())?;
        for (index, entry) in entries.enumerate() {
            if index % 1024 == 1023 {
                check()?;
            }
            if alias(&entry.map_err(|_| changed())?.file_name(), part) {
                return Err(changed());
            }
        }
        at.push(part);
        match at.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Ok(meta) if direct(&meta) => {}
            _ => return Err(changed()),
        }
    }
    Ok(())
}

fn listing(repo: &Repo, reference: &str, check: &impl Fn() -> Result<()>) -> Result<Vec<u8>> {
    if path_state(&repo.common, reference)? == Node::Directory {
        return Err(changed());
    }
    spelling(&repo.common, reference, check)?;
    objects::read_object(
        repo,
        &[
            "for-each-ref",
            "--ignore-case",
            "--count=2",
            "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
            reference,
        ],
        1024,
        check,
    )
}

fn direct_target(raw: &[u8], reference: &str, oid: &str, kind: &str) -> Result<()> {
    if raw != format!("{reference}\t{oid}\t{kind}\t\n").as_bytes() {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn sources(
    repo: &Repo,
    entry: &Entry,
    branch: &str,
    candidate: &Candidate,
    check: &impl Fn() -> Result<()>,
) -> Result<()> {
    check()?;
    storage(repo, candidate)?;
    direct_target(
        &listing(repo, &entry.reference, check)?,
        &entry.reference,
        &entry.tree,
        "tree",
    )?;
    direct_target(
        &listing(repo, branch, check)?,
        branch,
        &entry.base,
        "commit",
    )?;
    candidate.vacant(&repo.common, &listing(repo, &candidate.reference, check)?)?;
    // Do not append to an old or unrelated log even when its ref is gone.
    if path_state(&repo.common, &format!("logs/{}", candidate.reference))? != Node::Absent {
        return Err(changed());
    }
    Ok(())
}

/// Serialize the owner’s reconciliation with creation of the private name.
/// An empty listing alone is insufficient: an earlier writer may already have
/// sent its commit line. A prepared verify-only transaction excludes it.
pub(super) fn settle_absence(
    repo: &Repo,
    entry: &Entry,
    branch: &str,
    candidate: &Candidate,
    check: &impl Fn() -> Result<()>,
    settle: &refs::Authorizer<'_>,
) -> Result<()> {
    sources(repo, entry, branch, candidate, check)?;
    plan(entry, branch, candidate)?.verify_absence(
        repo,
        || sources(repo, entry, branch, candidate, check),
        settle,
    )
}

/// The caller is asking where the original branch is *now*, not who moved
/// it. A prepared verify-only transaction gives the direct branch, private
/// ref and artifact a common observation point without assuming branch
/// checkout exclusivity. No new public or private reference is ever written.
pub(super) fn observe_branch(
    repo: &Repo,
    entry: &Entry,
    branch: &str,
    candidate: &Candidate,
    check: &impl Fn() -> Result<()>,
    policy: &impl Fn() -> Result<()>,
    finish: &refs::Authorizer<'_>,
) -> Result<&'static str> {
    let update = plan(entry, branch, candidate)?;
    let check = timed(check);
    let tip = branch::read_head(&listing(repo, branch, &check)?, branch, entry.base.len())?;
    let observed = || {
        if !present(repo, candidate, &check)? {
            return Err(changed());
        }
        direct_target(
            &listing(repo, &entry.reference, &check)?,
            &entry.reference,
            &entry.tree,
            "tree",
        )?;
        direct_target(&listing(repo, branch, &check)?, branch, &tip, "commit")?;
        policy()?;
        check()
    };
    observed()?;
    update.verify_observation(repo, &tip, observed, finish)?;
    check()?;
    Ok(if tip == candidate.object {
        "branchMatchesSaved"
    } else if tip == entry.base {
        "branchAtOriginalBase"
    } else {
        "branchElsewhere"
    })
}

fn written(raw: &[u8], expected: &str) -> Result<()> {
    if raw != format!("{expected}\n").as_bytes() {
        return Err(changed());
    }
    Ok(())
}

fn write_object(
    repo: &Repo,
    expected: &str,
    body: &[u8],
    authorize: &refs::Authorizer<'_>,
) -> Result<()> {
    // The body is generated locally and fits in a single small pipe write.
    // Spawn with an open pipe, and on rejection kill before sending EOF.
    if body.is_empty() || body.len() > 512 {
        return Err(changed());
    }
    let mut child = refs::candidate_command(repo)
        .args(["hash-object", "-t", "commit", "-w", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| changed())?;
    if let Err(error) = refs::guarded_write(authorize, || {
        let input = child.stdin.as_mut().ok_or_else(changed)?;
        input.write_all(body).map_err(|_| changed())?;
        drop(child.stdin.take());
        Ok(())
    }) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    refs::wait_git(&mut child)?;
    let mut answer = Vec::new();
    child
        .stdout
        .take()
        .ok_or_else(changed)?
        .take(66)
        .read_to_end(&mut answer)
        .map_err(|_| changed())?;
    written(&answer, expected)
}

fn verify_object(
    repo: &Repo,
    candidate: &Candidate,
    body: &[u8],
    check: &impl Fn() -> Result<()>,
) -> Result<()> {
    exact_commit(body, |kind, cap| {
        objects::read_object(repo, &["cat-file", kind, &candidate.object], cap, check)
    })
}

fn exact_commit(body: &[u8], read: impl Fn(&str, usize) -> Result<Vec<u8>>) -> Result<()> {
    // Never accept an annotated tag that cat-file could dereference.
    if read("-t", 32)? != b"commit\n" || read("commit", body.len())? != body {
        return Err(changed());
    }
    Ok(())
}

fn timed(check: &impl Fn() -> Result<()>) -> impl Fn() -> Result<()> {
    let start = Instant::now();
    move || {
        if start.elapsed() >= Duration::from_secs(12) {
            return Err(changed());
        }
        check()
    }
}

pub(super) fn publish(
    repo: &Repo,
    entry: &Entry,
    branch: &str,
    candidate: &Candidate,
    check: &impl Fn() -> Result<()>,
    authorize: &impl Fn(&mut dyn FnMut() -> Result<()>) -> Result<()>,
) -> Result<()> {
    let check = timed(check);
    let update = plan(entry, branch, candidate)?;
    let body = candidate.checked_body()?;
    if checked_path(&repo.root)? != entry.root {
        return Err(changed());
    }
    sources(repo, entry, branch, candidate, &check)?;
    repo.check()?;
    check()?;
    write_object(repo, &candidate.object, body.as_bytes(), authorize)?;
    verify_object(repo, candidate, body.as_bytes(), &check)?;
    check()?;
    update.publish(
        repo,
        || {
            // Git holds locks on all three names. Check their visible direct
            // values before the final, separately authorized commit command.
            sources(repo, entry, branch, candidate, &check)?;
            verify_object(repo, candidate, body.as_bytes(), &check)?;
            check()
        },
        authorize,
    )?;
    if !present(repo, candidate, &check).map_err(|_| unknown())? {
        return Err(unknown());
    }
    Ok(())
}

pub(super) fn present(
    repo: &Repo,
    candidate: &Candidate,
    check: &impl Fn() -> Result<()>,
) -> Result<bool> {
    let check = timed(check);
    let body = candidate.checked_body()?;
    check()?;
    storage(repo, candidate)?;
    repo.check()?;
    let reference = &candidate.reference;
    let raw = listing(repo, reference, &check)?;
    if raw.is_empty() {
        candidate.vacant(&repo.common, &raw)?;
        check()?;
        return Ok(false);
    }
    direct_target(&raw, reference, &candidate.object, "commit")?;
    // Subsequent branch movement is legitimate. Check the immutable
    // predecessor and tree themselves, without requiring their old names.
    let (parent, tree) = candidate.predecessors();
    for (id, kind) in [(parent, "commit\n"), (tree, "tree\n")] {
        if objects::read_object(repo, &["cat-file", "-t", id], 32, &check)? != kind.as_bytes() {
            return Err(changed());
        }
    }
    verify_object(repo, candidate, body.as_bytes(), &check)?;
    direct_target(
        &listing(repo, reference, &check)?,
        reference,
        &candidate.object,
        "commit",
    )?;
    storage(repo, candidate)?;
    check()?;
    Ok(true)
}
