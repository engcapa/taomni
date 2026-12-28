//! Bounded approved edits with unique private undo snapshots. No predictable
//! backup name, link following, or overwriting a newly arrived target.
use super::contract::{ErrorCode, OrchestrationError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const MAX_DOCUMENT_BYTES: u64 = 2 * 1024 * 1024;

pub(super) fn denied(key: &str) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, key)
}
fn failed(key: &str) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, key)
}

pub(super) fn regular_file(path: &Path) -> Result<(File, Metadata), OrchestrationError> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x0020_0000);
    }
    let file = opts
        .open(path)
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    let meta = file
        .metadata()
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    if !meta.is_file() || linked(&meta) {
        return Err(denied("orch.error.fileIdentityUnverified"));
    }
    #[cfg(windows)]
    {
        file_identity(&file)?;
    }
    Ok((file, meta))
}

fn linked(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() != 1 {
            return true;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

pub(super) fn file_identity(file: &File) -> Result<String, OrchestrationError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = file
            .metadata()
            .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
        if linked(&m) {
            return Err(denied("orch.error.fileIdentityUnverified"));
        }
        Ok(format!("{}:{}", m.dev(), m.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), info.as_mut_ptr()) }
            == 0
        {
            return Err(denied("orch.error.fileIdentityUnverified"));
        }
        let info = unsafe { info.assume_init() };
        if info.nNumberOfLinks != 1 || info.dwFileAttributes & 0x400 != 0 {
            return Err(denied("orch.error.fileIdentityUnverified"));
        }
        Ok(format!(
            "{}:{}:{}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        ))
    }
    #[cfg(not(any(unix, windows)))]
    Err(denied("orch.error.fileIdentityUnverified"))
}

/// Resolve individual components without accepting a link (even an in-root
/// link). Resolution is read-only; missing intermediate parents require a
/// separate authorized directory workflow.
pub(super) fn edit_path(root: &Path, rel: &Path) -> Result<PathBuf, OrchestrationError> {
    let root = root
        .canonicalize()
        .map_err(|_| denied("orch.error.pathOutsideWorktree"))?;
    if rel.as_os_str().is_empty() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(denied("orch.error.pathOutsideWorktree"));
    }
    let target = super::controlled_exec::resolve_contained_path(&root, rel, false)?;
    let mut cursor = root;
    let mut parts = rel.components().peekable();
    while let Some(part) = parts.next() {
        cursor.push(part.as_os_str());
        match cursor.symlink_metadata() {
            Ok(m) if linked(&m) || (parts.peek().is_some() && !m.is_dir()) => {
                return Err(denied("orch.error.fileIdentityUnverified"));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && parts.peek().is_some() => {
                return Err(denied("orch.error.pathOutsideWorktree"));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(denied("orch.error.fileIdentityUnverified")),
        }
    }
    if target
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .as_deref()
        != target.parent()
    {
        return Err(denied("orch.error.fileIdentityUnverified"));
    }
    Ok(target)
}

pub(super) fn read_bounded(file: &File, meta: &Metadata) -> Result<Vec<u8>, OrchestrationError> {
    if meta.len() > MAX_DOCUMENT_BYTES {
        return Err(denied("orch.error.outputTooLarge"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_DOCUMENT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed("orch.error.undoBackupFailed"))?;
    if bytes.len() as u64 != meta.len() || bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(denied("orch.error.fileIdentityUnverified"));
    }
    Ok(bytes)
}

/// Read actual text through the Core Viewer's scoped root and lossless codec.
/// No personal notes DB, attachment/remote viewer, HTML execution, or binary
/// document parser is entered by this restricted Worker capability.
pub(super) fn viewer_text(
    root: &Path,
    relative: &str,
    max_bytes: u64,
    epoch: u64,
) -> Result<Value, OrchestrationError> {
    const MAX_VIEW_BYTES: u64 = 128 * 1024;
    if max_bytes == 0 || max_bytes > MAX_VIEW_BYTES {
        return Err(denied("orch.error.outputTooLarge"));
    }
    let relative_path = Path::new(relative);
    if relative_path.components().any(|part| match part {
        Component::Normal(name) => name.to_str().is_none_or(|name| name.starts_with('.')),
        _ => true,
    }) || !relative_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "txt" | "md" | "markdown" | "mdown" | "csv" | "tsv"
            )
        })
    {
        return Err(denied("orch.error.viewerTextOnly"));
    }
    let scope = crate::viewer::ScopedRoot::new(root)
        .map_err(|_| denied("orch.error.pathOutsideWorktree"))?;
    let mut file = scope
        .open(relative)
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    let initial = file
        .metadata()
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    let identity = file_identity(&file)?;
    if initial.len() > max_bytes {
        return Err(denied("orch.error.outputTooLarge"));
    }
    let bytes = crate::viewer::bounded_read(&mut file, max_bytes)
        .map_err(|_| failed("orch.error.readFailed"))?;
    let fresh = scope
        .open(relative)
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    let final_meta = fresh
        .metadata()
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    if bytes.len() as u64 != initial.len()
        || bytes.len() as u64 > max_bytes
        || file_identity(&fresh)? != identity
        || final_meta.len() != initial.len()
        || final_meta.modified().ok() != initial.modified().ok()
    {
        return Err(denied("orch.error.fileIdentityUnverified"));
    }
    let (content, encoding, bom) = crate::workspace::viewer_io::decode_text_bytes(&bytes, None)
        .map_err(|_| denied("orch.error.viewerTextOnly"))?;
    let mut filter = super::executor::EphemeralSecretFilter::new(epoch, vec![]);
    filter.inspect_chunk(relative)?;
    filter.inspect_chunk(&content)?;
    let result = json!({"action":"viewer.read", "path":relative, "content":content,
        "sha256":hex::encode(Sha256::digest(&bytes)), "bytes":bytes.len(), "encoding":encoding, "bom":bom});
    if result.to_string().len() > 256 * 1024 {
        return Err(denied("orch.error.outputTooLarge"));
    }
    Ok(result)
}

pub(super) fn edit(
    action: &str,
    root: &Path,
    rel: &Path,
    content: &str,
    expected: Option<&str>,
    profile: Option<&Path>,
) -> Result<Value, OrchestrationError> {
    if content.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(denied("orch.error.outputTooLarge"));
    }
    let target = edit_path(root, rel)?;
    let parent = target
        .parent()
        .ok_or_else(|| denied("orch.error.pathOutsideWorktree"))?;
    let initial = match target.symlink_metadata() {
        Ok(_) => {
            let (file, meta) = regular_file(&target)?;
            let id = file_identity(&file)?;
            let bytes = read_bounded(&file, &meta)?;
            Some((file, meta, id, bytes))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(denied("orch.error.fileIdentityUnverified")),
    };
    if let Some(expected) = expected {
        let actual = initial
            .as_ref()
            .map(|(_, _, _, bytes)| hex::encode(Sha256::digest(bytes)))
            .unwrap_or_else(|| "ABSENT".into());
        if actual != expected {
            return Err(OrchestrationError::new(
                ErrorCode::PreviewStale,
                false,
                "orch.error.previewStale",
            ));
        }
    }
    let mut tmp =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| failed("orch.error.writeFailed"))?;
    tmp.write_all(content.as_bytes())
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| failed("orch.error.writeFailed"))?;
    let undo = if let Some((original, meta, id, old_bytes)) = initial {
        let backup_directory = match profile {
            Some(profile) => private_undo_directory(profile, root)?,
            None => parent.to_path_buf(),
        };
        let mut backup = tempfile::Builder::new()
            .prefix(".taomni-undo-")
            .tempfile_in(backup_directory)
            .map_err(|_| failed("orch.error.undoBackupFailed"))?;
        backup
            .write_all(&old_bytes)
            .and_then(|_| backup.as_file().sync_all())
            .map_err(|_| failed("orch.error.undoBackupFailed"))?;
        // Snapshots are private and created exclusively; a legacy backup or
        // caller-controlled symlink can never be overwritten.
        let (_backup_handle, backup_path) = backup
            .keep()
            .map_err(|_| failed("orch.error.undoBackupFailed"))?;
        let (fresh, fresh_meta) = regular_file(&target)?;
        let latest = read_bounded(&fresh, &fresh_meta)?;
        if file_identity(&fresh)? != id
            || file_identity(&original)? != id
            || latest != old_bytes
            || edit_path(root, rel)? != target
        {
            // Preserve the actual undo contents for recovery even on failure.
            return Err(OrchestrationError::new(
                ErrorCode::PreviewStale,
                false,
                "orch.error.previewStale",
            ));
        }
        tmp.as_file()
            .set_permissions(meta.permissions())
            .map_err(|_| failed("orch.error.writeFailed"))?;
        drop(fresh);
        drop(original);
        tmp.persist(&target)
            .map_err(|_| failed("orch.error.writeFailed"))?;
        Some(backup_path.to_string_lossy().into_owned())
    } else {
        if edit_path(root, rel)? != target {
            return Err(denied("orch.error.fileIdentityUnverified"));
        }
        tmp.persist_noclobber(&target).map_err(|_| {
            OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
        })?;
        None
    };
    Ok(
        json!({"action":action,"path":target.to_string_lossy(),"bytesWritten":content.len(),
        "sha256":hex::encode(Sha256::digest(content.as_bytes())),"undoAvailable":undo.is_some(),"undoBackupPath":undo}),
    )
}

/// Production undo snapshots are not exposed through the worktree. On hosts
/// where a profile-private directory is not proven, existing-file edits
/// cannot claim recoverability and must fail before replacement.
#[cfg(unix)]
fn private_undo_directory(profile: &Path, worktree: &Path) -> Result<PathBuf, OrchestrationError> {
    let root = profile
        .canonicalize()
        .map_err(|_| failed("orch.error.undoBackupFailed"))?
        .join("document-undo");
    let worktree = worktree
        .canonicalize()
        .map_err(|_| denied("orch.error.pathOutsideWorktree"))?;
    if root.starts_with(&worktree) || worktree.starts_with(&root) {
        return Err(denied("orch.error.pathOutsideWorktree"));
    }
    super::provider_private::ensure_private_directory(&root)?;
    Ok(root)
}
#[cfg(not(unix))]
fn private_undo_directory(
    _profile: &Path,
    _worktree: &Path,
) -> Result<PathBuf, OrchestrationError> {
    Err(OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.undoBackupFailed",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_precondition_does_not_touch_existing_content_or_legacy_backup() {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().join("notes.md");
        let legacy = dir.path().join("notes.md.taomni-undo");
        std::fs::write(&doc, "original").unwrap();
        std::fs::write(&legacy, "precious old undo").unwrap();
        assert_eq!(
            edit(
                "document.edit",
                dir.path(),
                Path::new("notes.md"),
                "replacement",
                Some("wrong"),
                None
            )
            .unwrap_err()
            .code,
            ErrorCode::PreviewStale
        );
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), "original");
        let digest = hex::encode(Sha256::digest(b"original"));
        let receipt = edit(
            "document.edit",
            dir.path(),
            Path::new("notes.md"),
            "replacement",
            Some(&digest),
            None,
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), "replacement");
        assert_eq!(
            std::fs::read_to_string(&legacy).unwrap(),
            "precious old undo"
        );
        assert_eq!(
            std::fs::read_to_string(receipt["undoBackupPath"].as_str().unwrap()).unwrap(),
            "original"
        );
        let new = edit(
            "notes.write",
            dir.path(),
            Path::new("new.md"),
            "new",
            Some("ABSENT"),
            None,
        )
        .unwrap();
        assert_eq!(new["undoAvailable"], false);
    }
    #[cfg(unix)]
    #[test]
    fn linked_target_is_never_edited_or_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::write(&real, "keep").unwrap();
        std::os::unix::fs::symlink(&real, dir.path().join("link")).unwrap();
        assert!(
            edit(
                "document.edit",
                dir.path(),
                Path::new("link"),
                "new",
                None,
                None
            )
            .is_err()
        );
        std::fs::hard_link(&real, dir.path().join("hard")).unwrap();
        assert!(
            edit(
                "document.edit",
                dir.path(),
                Path::new("hard"),
                "new",
                None,
                None
            )
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(real).unwrap(), "keep");
    }
    #[cfg(unix)]
    #[test]
    fn production_undo_is_outside_the_worktree_and_missing_parent_is_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("tree");
        let profile = tmp.path().join("profile");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&profile).unwrap();
        std::fs::write(root.join("doc"), "old").unwrap();
        let receipt = edit(
            "document.edit",
            &root,
            Path::new("doc"),
            "new",
            None,
            Some(&profile),
        )
        .unwrap();
        let backup = Path::new(receipt["undoBackupPath"].as_str().unwrap());
        assert!(backup.starts_with(profile.canonicalize().unwrap()));
        assert!(!backup.starts_with(&root));
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "old");
        assert!(
            edit(
                "notes.write",
                &root,
                Path::new("missing/doc"),
                "x",
                Some("ABSENT"),
                Some(&profile)
            )
            .is_err()
        );
        assert!(!root.join("missing").exists());
    }
    #[cfg(unix)]
    #[test]
    fn undo_storage_never_falls_inside_the_authorized_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("notes.md"), "old").unwrap();
        let expected = hex::encode(Sha256::digest(b"old"));
        assert_eq!(
            edit(
                "document.edit",
                root,
                Path::new("notes.md"),
                "new",
                Some(&expected),
                Some(root)
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(
            std::fs::read_to_string(root.join("notes.md")).unwrap(),
            "old"
        );
        assert!(!root.join("document-undo").exists());
    }
}
