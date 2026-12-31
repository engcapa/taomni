//! Release only the private HOME recorded for the stopped dispatch.
//! The caller still has to prove process exit. Never infer ownership from
//! a path that happens to be below the active profile.
use super::{
    BoundHome, OrchestrationError, Path, PathBuf, credential_target, ensure_private_directory,
    location::exists, unavailable, valid_dispatch_id,
};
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
// Do not follow a link from the credential parent.
fn remove_credential(bound: &BoundHome, home: &Path) -> Result<()> {
    let Some((dir, name)) = credential_target(&bound.owner.provider) else {
        return Ok(());
    };
    let parent = home.join(dir);
    if exists(&parent)? {
        bound.check()?;
        directory(&parent)?;
        match fs::remove_file(parent.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(unavailable()),
        }
    }
    Ok(())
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
    remove_credential(&bound, &home)?;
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
