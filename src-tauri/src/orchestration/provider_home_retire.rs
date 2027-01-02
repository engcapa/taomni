//! Release only the private HOME recorded for the stopped dispatch.
//! The caller still has to prove process exit. Never infer ownership from
//! a path that happens to be below the active profile.
use super::{
    BoundHome, OrchestrationError, Path, PathBuf, credential_target, ensure_private_directory,
    location::exists, unavailable, valid_dispatch_id,
};
use rustix::fs::{AtFlags, unlinkat};
use std::{fs, os::unix::fs::MetadataExt};

type Result<T> = std::result::Result<T, OrchestrationError>;

fn directory(path: &Path) -> Result<fs::Metadata> {
    let m = path.symlink_metadata().map_err(|_| unavailable())?;
    if !m.is_dir()
        || m.uid() != unsafe { libc::geteuid() }
        || path.canonicalize().map_err(|_| unavailable())? != path
    {
        return Err(unavailable());
    }
    Ok(m)
}

// Strip the known login before checking the archive, even on a collision.
// The only mutating syscall here uses the exact checked directory handle.
fn remove_credential(bound: &BoundHome) -> Result<()> {
    remove_credential_at(bound, || {})
}

fn check_credential_parent(bound: &BoundHome, parent: &fs::File) -> Result<()> {
    bound.check()?;
    let held = parent.metadata().map_err(|_| unavailable())?;
    let current = bound.credential_parent()?.ok_or_else(unavailable)?;
    let named = current.metadata().map_err(|_| unavailable())?;
    if !held.is_dir()
        || held.uid() != unsafe { libc::geteuid() }
        || (held.dev(), held.ino()) != (named.dev(), named.ino())
    {
        return Err(unavailable());
    }
    bound.check()
}

fn remove_credential_at(bound: &BoundHome, before_unlink: impl FnOnce()) -> Result<()> {
    let Some((_, name)) = credential_target(&bound.owner.provider) else {
        return Ok(());
    };
    bound.check()?;
    let Some(parent) = bound.credential_parent()? else {
        return bound.check();
    };
    check_credential_parent(bound, &parent)?;
    before_unlink();
    // The directory may have been renamed after the check. Its handle
    // still identifies the original checked object, not its replacement.
    // A leaf symlink, if present, is itself unlinked rather than followed.
    match unlinkat(&parent, name, AtFlags::empty()) {
        Ok(()) | Err(rustix::io::Errno::NOENT) => {}
        Err(_) => return Err(unavailable()),
    }
    // Do not proceed with transcript preservation or recursive cleanup
    // after detecting a changed directory or binding.
    check_credential_parent(bound, &parent)
}

struct Transcript {
    source: PathBuf,
    target: PathBuf,
    id: (u64, u64),
}

impl Transcript {
    fn verify(&self, path: &Path) -> Result<()> {
        let meta = directory(path)?;
        if (meta.dev(), meta.ino()) != self.id {
            return Err(unavailable());
        }
        Ok(())
    }
}

fn preserve(
    profile: &Path,
    dispatch: &str,
    home: &Path,
    bound: &BoundHome,
) -> Result<Vec<PathBuf>> {
    let paths: &[(&str, &str)] = match bound.owner.provider.as_str() {
        "claude-code" => &[(".claude/projects", "projects")],
        "codex" => &[
            (".codex/sessions", "sessions"),
            (".codex/archived_sessions", "archived_sessions"),
        ],
        _ => &[],
    };
    let root = profile.join("provider-history");
    let archive = root.join(dispatch);
    let mut planned = Vec::new();
    // Detect a collision in either Codex transcript directory before
    // moving the first. A retry must not displace another archive.
    for (relative, name) in paths {
        let source = home.join(relative);
        if !exists(&source)? {
            continue;
        }
        bound.check()?;
        let m = directory(&source)?;
        let target = archive.join(name);
        planned.push(Transcript {
            source,
            target,
            id: (m.dev(), m.ino()),
        });
    }
    if planned.is_empty() {
        return Ok(Vec::new());
    }
    bound.check()?;
    ensure_private_directory(&root)?;
    let parent = super::location::Directory::open(root)?;
    ensure_private_directory(&archive)?;
    let destination = super::location::Directory::open(archive)?;
    for item in &planned {
        item.verify(&item.source)?;
        if exists(&item.target)? {
            return Err(unavailable());
        }
    }
    let mut archived = Vec::new();
    for item in planned {
        bound.check()?;
        parent.check()?;
        destination.check()?;
        item.verify(&item.source)?;
        crate::filebrowser::local_ops::rename_no_replace(&item.source, &item.target)
            .map_err(|_| unavailable())?;
        parent.check()?;
        destination.check()?;
        item.verify(&item.target)?;
        archived.push(item.target);
    }
    Ok(archived)
}

pub(in crate::orchestration) fn remove_terminal_home(
    profile: &Path,
    dispatch: &str,
) -> Result<Vec<PathBuf>> {
    if !valid_dispatch_id(dispatch) {
        return Err(unavailable());
    }
    let home = profile.join("provider-homes").join(dispatch);
    let binding = profile
        .join("provider-bindings")
        .join(format!("{dispatch}.json"));
    if !exists(&home)? && !exists(&binding)? {
        return Ok(Vec::new());
    }
    let bound = BoundHome::load(profile, dispatch)?;
    remove_credential(&bound)?;
    let archived = preserve(profile, dispatch, &home, &bound)?;
    bound.check()?;
    fs::remove_dir_all(&home).map_err(|_| unavailable())?;
    bound.check_record()?;
    if exists(&home)? {
        return Err(unavailable());
    }
    fs::remove_file(&binding).map_err(|_| unavailable())?;
    Ok(archived)
}

#[cfg(test)]
#[path = "provider_home_retire_tests.rs"]
mod tests;
