//! Pinned filesystem authority of a Core preview resource session.
//! The caller supplies its own reviewed-project metadata, if any. No Browser
//! runtime, tab owner, transport, or online route policy is needed here.
use super::pending::GrantRecord;
use super::{
    FileIdentity, GrantRoot, LOCAL_HTML_LIMIT, PreviewAccessError, is_link_like, map_access_error,
    map_io_error, open_entry, policy, source_changed, too_large,
};
use crate::viewer::ScopedRoot;
use std::{fs, path::PathBuf};

/// Filesystem root of one live resource session.
#[derive(Debug)]
pub(crate) enum PreviewResourceRoot<P> {
    /// Regular local/workspace document: pinned parent directory. Siblings
    /// and subdirectories are readable through `ScopedRoot`, nothing else.
    Directory(ScopedRoot),
    Project {
        scope: P,
        dir: ScopedRoot,
        entry: String,
    },
    /// Temporary copy (`remote-temp` / `mail-attachment`): only this exact
    /// owned file may be requested, never its shared temp parent.
    SingleFile { path: PathBuf, name: String },
}

pub(crate) fn build_root<P>(
    record: &GrantRecord,
) -> Result<PreviewResourceRoot<P>, PreviewAccessError> {
    match &record.root {
        GrantRoot::Directory { parent } => {
            let scoped = ScopedRoot::new(parent).map_err(|error| map_access_error(&error))?;
            Ok(PreviewResourceRoot::Directory(scoped))
        }
        GrantRoot::SingleFile => Ok(PreviewResourceRoot::SingleFile {
            path: record.canonical_path.clone(),
            name: record.name.clone(),
        }),
    }
}

/// Re-validate that the entry file is still a readable regular HTML file at
/// the pinned location, owned as a temp copy when applicable. When `expected`
/// is supplied the metadata identity must still match; `reload` passes `None`
/// and adopts the newly saved version.
pub(crate) fn verify_entry<P>(
    root: &PreviewResourceRoot<P>,
    name: &str,
    expected: Option<&FileIdentity>,
) -> Result<FileIdentity, PreviewAccessError> {
    let file = match root {
        PreviewResourceRoot::Project { dir, entry, .. } => {
            dir.open(entry).map_err(|e| map_access_error(&e))?
        }
        PreviewResourceRoot::Directory(scoped) => {
            scoped.open(name).map_err(|e| map_access_error(&e))?
        }
        PreviewResourceRoot::SingleFile { path, name: stored } => {
            if stored.as_str() != name {
                return Err(policy("invalid-name"));
            }
            let leaf = fs::symlink_metadata(path).map_err(|error| map_io_error(&error))?;
            if is_link_like(&leaf) {
                return Err(policy("symlink"));
            }
            if !leaf.is_file() {
                return Err(policy("not-regular"));
            }
            let canonical = path.canonicalize().map_err(|error| map_io_error(&error))?;
            if &canonical != path {
                return Err(policy("symlink"));
            }
            if !crate::viewer::is_owned_temp(path) {
                return Err(policy("temp-not-owned"));
            }
            open_entry(path)?
        }
    };
    let identity = FileIdentity::from_open(&file)?;
    if identity.len > LOCAL_HTML_LIMIT {
        return Err(too_large("html-too-large"));
    }
    if let Some(expected) = expected
        && &identity != expected
    {
        return Err(source_changed());
    }
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::local_html::{LocalSource, validate_entry};
    use std::time::{Duration, Instant};

    fn record(path: &std::path::Path, source: LocalSource) -> GrantRecord {
        let entry = validate_entry(&path.to_string_lossy(), source).unwrap();
        GrantRecord {
            grant_id: "fixture".into(),
            display_path: entry.display_path,
            canonical_path: entry.canonical_path,
            name: entry.name,
            source,
            read_only_reason: None,
            owner_window: "main".into(),
            request_id: None,
            profile_generation: "generation".into(),
            identity: entry.identity,
            root: entry.root,
            expires_at: 0,
            expires_at_instant: Instant::now() + Duration::from_secs(60),
        }
    }

    #[test]
    fn pinned_entry_distinguishes_saved_version_and_explicit_reload() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.html");
        fs::write(&path, b"<p>before</p>").unwrap();
        let grant = record(&path, LocalSource::Workspace);
        let root = build_root::<()>(&grant).unwrap();
        assert_eq!(
            verify_entry(&root, &grant.name, Some(&grant.identity)).unwrap(),
            grant.identity
        );
        fs::write(&path, b"<p>different saved version</p>").unwrap();
        assert_eq!(
            verify_entry(&root, &grant.name, Some(&grant.identity))
                .unwrap_err()
                .detail,
            "source-changed"
        );
        assert_ne!(
            verify_entry(&root, &grant.name, None).unwrap(),
            grant.identity
        );
    }

    #[test]
    fn owned_temporary_entry_revalidates_name_and_registry() {
        let temp = crate::viewer::create_temp("fixture.htm", b"<p>fixture</p>").unwrap();
        let grant = record(std::path::Path::new(&temp.path), LocalSource::RemoteTemp);
        let root = build_root::<()>(&grant).unwrap();
        assert!(matches!(&root, PreviewResourceRoot::SingleFile { .. }));
        assert_eq!(
            verify_entry(&root, "other.htm", None).unwrap_err().detail,
            "invalid-name"
        );
        assert_eq!(
            verify_entry(&root, &grant.name, Some(&grant.identity)).unwrap(),
            grant.identity
        );
        crate::viewer::release_temp(&temp.path).unwrap();
        assert!(verify_entry(&root, &grant.name, None).is_err());
    }
}
