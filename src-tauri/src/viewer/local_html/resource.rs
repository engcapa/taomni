//! Pinned filesystem authority of a Core preview resource session.
//! The caller supplies its own reviewed-project metadata, if any. No Browser
//! runtime, tab owner, transport, or online route policy is needed here.
use super::pending::GrantRecord;
use super::{
    FileIdentity, GrantRoot, LOCAL_HTML_LIMIT, PreviewAccessError, is_link_like, map_access_error,
    map_io_error, open_entry, policy, source_changed, too_large,
};
use super::{associated::Associated, context::PreviewContext};
use crate::viewer::{HARD_BYTES, HARD_TEXT_BYTES, ScopedRoot, paths::io_error};
use std::{fs, path::PathBuf, sync::Arc};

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
    if let PreviewResourceRoot::SingleFile { path, .. } = root
        && !crate::viewer::temporary::mail::permits_preview(path, &identity, None)
    {
        return Err(source_changed());
    }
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

/// A file read through the already-approved, live preview root. The caller
/// still owns session liveness, transformation, and response dispatch.
pub(crate) struct PreparedResource {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub context: PreviewContext,
}

/// Read only from the caller's pinned root and exact declared association set.
/// Do not interpret a request path as new filesystem authority.
pub(crate) fn read_resource<P>(
    root: &PreviewResourceRoot<P>,
    relative_entry: &str,
    entry_identity: &FileIdentity,
    associated: &Arc<Associated>,
    mut ctx: PreviewContext,
    relative: &str,
) -> Result<PreparedResource, String> {
    if relative.starts_with("_net/") {
        return Err("permission: Network resources require asynchronous transport".into());
    }
    let entry = relative == relative_entry;
    let mut file = match root {
        PreviewResourceRoot::Project { dir, .. } => dir.open(relative)?,
        PreviewResourceRoot::Directory(root) => {
            // The pinned root directory is traversed segment-by-segment with
            // no-follow opens, so a renamed root or swapped leaf symlink is
            // still resolved against the pinned inode, never a new path.
            if !entry && !associated.allows(relative) {
                return Err("permission: This file is not a declared preview asset".into());
            }
            ctx.associated = Some((associated.clone(), relative.to_owned()));
            root.open(relative)?
        }
        PreviewResourceRoot::SingleFile { path, name } => {
            if relative != name {
                return Err("permission: Only the previewed file itself is available".into());
            }
            let leaf = fs::symlink_metadata(path)
                .map_err(|error| io_error("stat preview entry", error))?;
            if is_link_like(&leaf) {
                return Err("permission: Symlinked preview entry is not allowed".into());
            }
            if !leaf.is_file() {
                return Err("permission: Preview resource is not a regular file".into());
            }
            let canonical = path
                .canonicalize()
                .map_err(|error| io_error("resolve entry", error))?;
            if &canonical != path {
                return Err("permission: Temporary preview copy changed".into());
            }
            if !crate::viewer::is_owned_temp(path) {
                return Err("permission: Temporary preview copy is no longer owned".into());
            }
            open_entry(path).map_err(|_| "permission: Cannot open registered file".to_string())?
        }
    };
    let metadata = file
        .metadata()
        .map_err(|error| io_error("stat resource", error))?;
    if entry {
        let identity = FileIdentity::from_open(&file)
            .map_err(|_| "permission: Cannot verify document identity".to_string())?;
        if &identity != entry_identity {
            return Err("permission: HTML source changed; reload the preview".into());
        }
    }
    let path = match root {
        PreviewResourceRoot::Directory(root) | PreviewResourceRoot::Project { dir: root, .. } => {
            root.path.join(relative)
        }
        PreviewResourceRoot::SingleFile { path, .. } => path.clone(),
    };
    let mime = crate::viewer::mime(&path, &[]);
    let html = mime == "text/html";
    let limit = if html { HARD_TEXT_BYTES } else { HARD_BYTES };
    if metadata.len() > limit {
        return Err("too_large: Preview resource exceeds size limit".into());
    }
    let bytes = crate::viewer::bounded_read(&mut file, limit)?;
    if bytes.len() as u64 > limit {
        return Err("too_large: Preview resource grew beyond size limit".into());
    }
    Ok(PreparedResource {
        bytes,
        mime,
        context: ctx,
    })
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
            issued_generation: 0,
            identity: entry.identity,
            root: entry.root,
            expires_at: 0,
            expires_at_instant: Instant::now() + Duration::from_secs(60),
        }
    }

    fn context() -> PreviewContext {
        PreviewContext::for_origin(
            "http://taomni-preview.localhost",
            "test",
            "nonce",
            false,
            true,
        )
    }

    #[test]
    fn pinned_resource_reader_admits_only_declared_assets_and_checks_entry_identity() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.html");
        let html = b"<link rel='stylesheet' href='style.css'>";
        fs::write(&path, html).unwrap();
        let css = b"body {color: rgb(12,34,56)}";
        fs::write(temp.path().join("style.css"), css).unwrap();
        fs::write(temp.path().join("unrelated.css"), b"other").unwrap();
        let grant = record(&path, LocalSource::Workspace);
        let root = build_root::<()>(&grant).unwrap();
        let associated = Arc::new(Associated::default());
        let read = |relative| {
            read_resource(
                &root,
                &grant.name,
                &grant.identity,
                &associated,
                context(),
                relative,
            )
        };
        let entry = read(&grant.name).unwrap();
        assert_eq!(entry.bytes, html);
        assert_eq!(entry.mime, "text/html");
        assert_eq!(entry.context.associated.as_ref().unwrap().1, grant.name);
        assert!(Arc::ptr_eq(
            &entry.context.associated.as_ref().unwrap().0,
            &associated
        ));
        assert_eq!(
            read("style.css").err().as_deref(),
            Some("permission: This file is not a declared preview asset")
        );
        associated.observe(&grant.name, "style.css");
        let declared = read("style.css").unwrap();
        assert_eq!(declared.bytes, css);
        assert_eq!(declared.mime, "text/css");
        assert_eq!(declared.context.associated.as_ref().unwrap().1, "style.css");
        assert_eq!(
            read("unrelated.css").err().as_deref(),
            Some("permission: This file is not a declared preview asset")
        );
        assert_eq!(
            read("_net/test").err().as_deref(),
            Some("permission: Network resources require asynchronous transport")
        );
        fs::write(&path, b"<p>new identity: explicit reload required</p>").unwrap();
        assert_eq!(
            read(&grant.name).err().as_deref(),
            Some("permission: HTML source changed; reload the preview")
        );
    }

    #[test]
    fn temporary_resource_reader_never_grants_shared_parent_and_rechecks_ownership() {
        let temp = crate::viewer::create_temp("fixture.htm", b"<p>fixture</p>").unwrap();
        let grant = record(std::path::Path::new(&temp.path), LocalSource::RemoteTemp);
        let root = build_root::<()>(&grant).unwrap();
        let associated = Arc::new(Associated::default());
        associated.observe(&grant.name, "other.css");
        let read = |relative| {
            read_resource(
                &root,
                &grant.name,
                &grant.identity,
                &associated,
                context(),
                relative,
            )
        };
        let entry = read(&grant.name).unwrap();
        assert_eq!(entry.bytes, b"<p>fixture</p>");
        assert!(entry.context.associated.is_none());
        assert_eq!(
            read("other.css").err().as_deref(),
            Some("permission: Only the previewed file itself is available")
        );
        crate::viewer::release_temp(&temp.path).unwrap();
        assert!(read(&grant.name).is_err());
    }

    #[test]
    fn approved_project_root_is_pinned_without_expanding_to_its_parent() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        fs::create_dir_all(&project).unwrap();
        let entry = project.join("fixture.html");
        fs::write(&entry, b"<p>project</p>").unwrap();
        fs::write(project.join("asset.css"), b"p {color: blue}").unwrap();
        fs::write(temp.path().join("outside.css"), b"outside").unwrap();
        let grant = record(&entry, LocalSource::Workspace);
        let root = PreviewResourceRoot::Project {
            scope: (),
            dir: ScopedRoot::new(&project).unwrap(),
            entry: grant.name.clone(),
        };
        let associated = Arc::new(Associated::default());
        let read = |relative| {
            read_resource(
                &root,
                &grant.name,
                &grant.identity,
                &associated,
                context(),
                relative,
            )
        };
        assert_eq!(read("asset.css").unwrap().bytes, b"p {color: blue}");
        assert!(read("../outside.css").is_err());
        assert_eq!(read(&grant.name).unwrap().bytes, b"<p>project</p>");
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
