//! ZIP extraction stages a bounded, inert directory tree and publishes it
//! atomically without clobbering any existing destination.
use super::contract::{ErrorCode, OrchestrationError};
#[cfg(test)]
use super::local_document::regular_file;
use super::local_document::{denied, file_identity};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 512;

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidArchive")
}
fn failed() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::RuntimeUnavailable,
        false,
        "orch.error.archiveExtractFailed",
    )
}
fn collision() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.archiveDestinationExists",
    )
}

fn entry_path(raw: &str) -> Result<PathBuf, OrchestrationError> {
    // One platform-independent spelling. Avoid Windows drive/device/stream
    // syntax and names normalized differently by common filesystems.
    if raw.is_empty() || raw.len() > 1024 || raw.contains(['\\', ':', '\0']) {
        return Err(denied("orch.error.archiveSlipDenied"));
    }
    let trimmed = raw.strip_suffix('/').unwrap_or(raw);
    let mut out = PathBuf::new();
    for part in trimmed.split('/') {
        let upper = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].iter().any(|prefix| {
                upper
                    .strip_prefix(prefix)
                    .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
            });
        if part.is_empty()
            || matches!(part, "." | "..")
            || part.ends_with(['.', ' '])
            || part.chars().any(char::is_control)
            || part.contains(['<', '>', '"', '|', '?', '*'])
            || reserved
        {
            return Err(denied("orch.error.archiveSlipDenied"));
        }
        out.push(part);
    }
    Ok(out)
}

fn snapshot_file(
    file: File,
) -> Result<(zip::ZipArchive<Cursor<Vec<u8>>>, String), OrchestrationError> {
    let meta = file
        .metadata()
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    let identity = file_identity(&file)?;
    if !meta.is_file() {
        return Err(denied("orch.error.fileIdentityUnverified"));
    }
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(denied("orch.error.outputTooLarge"));
    }
    let mut bytes = Vec::new();
    (&file)
        .take(MAX_ARCHIVE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    let after = file
        .metadata()
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    if bytes.len() as u64 != meta.len()
        || bytes.len() as u64 > MAX_ARCHIVE_BYTES
        || file_identity(&file)? != identity
        || after.len() != meta.len()
        || after.modified().ok() != meta.modified().ok()
    {
        return Err(denied("orch.error.fileIdentityUnverified"));
    }
    let digest = hex::encode(Sha256::digest(&bytes));
    let archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if archive.len() > MAX_ENTRIES {
        return Err(denied("orch.error.outputTooLarge"));
    }
    Ok((archive, digest))
}

fn checked_entry<R: Read>(
    entry: &zip::read::ZipFile<'_, R>,
    seen: &mut HashSet<String>,
) -> Result<(String, PathBuf), OrchestrationError> {
    let raw = entry.name().map_err(|_| invalid())?.into_owned();
    let rel = entry_path(&raw)?;
    if !seen.insert(rel.to_string_lossy().to_lowercase()) || entry.is_symlink() || entry.encrypted()
    {
        return Err(denied("orch.error.archiveSlipDenied"));
    }
    if let Some(mode) = entry.unix_mode() {
        let kind = mode & 0o170000;
        if kind != 0 && kind != if entry.is_dir() { 0o040000 } else { 0o100000 } {
            return Err(denied("orch.error.archiveSlipDenied"));
        }
    }
    Ok((raw, rel))
}

type ArchiveSnapshot = (zip::ZipArchive<Cursor<Vec<u8>>>, String);

fn scoped_relative(root: &Path, path: &Path) -> Result<String, OrchestrationError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| denied("orch.error.pathOutsideWorktree"))?;
    let parts = relative
        .components()
        .map(|part| match part {
            std::path::Component::Normal(name) => name
                .to_str()
                .filter(|v| !v.contains(['\\', ':', '\0']))
                .map(str::to_owned)
                .ok_or_else(|| denied("orch.error.pathOutsideWorktree")),
            _ => Err(denied("orch.error.pathOutsideWorktree")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parts.is_empty() {
        return Err(denied("orch.error.pathOutsideWorktree"));
    }
    Ok(parts.join("/"))
}

fn scoped_snapshot(
    scope: &crate::viewer::ScopedRoot,
    path: &Path,
) -> Result<ArchiveSnapshot, OrchestrationError> {
    let relative = scoped_relative(&scope.path, path)?;
    let file = scope
        .open(&relative)
        .map_err(|_| denied("orch.error.fileIdentityUnverified"))?;
    snapshot_file(file)
}

/// Read with the existing Core Viewer directory handle, not a checked name
/// reopened through an unpinned parent. The input digest covers the snapshot.
pub(super) fn list_scoped(
    root: &Path,
    archive_path: &Path,
    vault_epoch: u64,
) -> Result<Value, OrchestrationError> {
    let scope = crate::viewer::ScopedRoot::new(root)
        .map_err(|_| denied("orch.error.pathOutsideWorktree"))?;
    list_snapshot(scoped_snapshot(&scope, archive_path)?, vault_epoch)
}

#[cfg(test)]
fn list(archive_path: &Path, vault_epoch: u64) -> Result<Value, OrchestrationError> {
    list_snapshot(snapshot_file(regular_file(archive_path)?.0)?, vault_epoch)
}

fn list_snapshot(
    (mut archive, digest): ArchiveSnapshot,
    vault_epoch: u64,
) -> Result<Value, OrchestrationError> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    let mut total = 0_u64;
    let mut filter = super::executor::EphemeralSecretFilter::new(vault_epoch, vec![]);
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|_| invalid())?;
        let (name, _) = checked_entry(&entry, &mut seen)?;
        filter.inspect_chunk(&name)?;
        let bytes = entry.size();
        if bytes > MAX_FILE_BYTES {
            return Err(denied("orch.error.outputTooLarge"));
        }
        total = total
            .checked_add(bytes)
            .filter(|n| *n <= MAX_ARCHIVE_BYTES)
            .ok_or_else(|| denied("orch.error.outputTooLarge"))?;
        entries.push(json!({"path":name,"directory":entry.is_dir(),"bytes":bytes}));
    }
    let result = json!({"archiveSha256":digest,"entries":entries,"totalBytes":total});
    if result.to_string().len() > 256 * 1024 {
        return Err(denied("orch.error.outputTooLarge"));
    }
    Ok(result)
}

/// The stage is outside the mounted worktree. Do not silently fall back to
/// a weaker stage on a host without verified profile-private storage.
#[cfg(unix)]
fn private_stage(profile: &Path, worktree: &Path) -> Result<PathBuf, OrchestrationError> {
    let root = profile
        .canonicalize()
        .map_err(|_| failed())?
        .join("archive-staging");
    if root.starts_with(worktree) || worktree.starts_with(&root) {
        return Err(denied("orch.error.pathOutsideWorktree"));
    }
    super::provider_private::ensure_private_directory(&root)?;
    Ok(root)
}
#[cfg(not(unix))]
fn private_stage(_profile: &Path, _worktree: &Path) -> Result<PathBuf, OrchestrationError> {
    Err(OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.archivePrivateStageUnavailable",
    ))
}

/// Actual production path: capture source and pin destination parents via
/// Core ScopedRoot. A cross-filesystem rename fails without a partial copy.
pub(super) fn extract_scoped(
    root: &Path,
    profile: &Path,
    archive_path: &Path,
    dest: &Path,
    selected: Option<&str>,
    expected: &str,
    vault_epoch: u64,
) -> Result<Value, OrchestrationError> {
    let scope = crate::viewer::ScopedRoot::new(root)
        .map_err(|_| denied("orch.error.pathOutsideWorktree"))?;
    let destination = scoped_relative(&scope.path, dest)?;
    let snapshot = scoped_snapshot(&scope, archive_path)?;
    let directory = private_stage(profile, &scope.path)?;
    extract_snapshot(
        snapshot,
        dest,
        &directory,
        selected,
        Some(expected),
        vault_epoch,
        |payload| {
            let parent = payload.parent().ok_or_else(failed)?;
            let stage = crate::viewer::ScopedRoot::new(parent).map_err(|_| failed())?;
            stage
                .rename_into("payload", &scope, &destination)
                .map_err(|e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        collision()
                    } else {
                        failed()
                    }
                })
        },
    )
}

/// Compatibility for disposable local unit fixtures only. Production domain
/// dispatch always uses extract_scoped with a host-derived private stage.
#[cfg(test)]
pub(super) fn extract(
    archive_path: &Path,
    dest: &Path,
    selected: Option<&str>,
    expected: Option<&str>,
    vault_epoch: u64,
) -> Result<Value, OrchestrationError> {
    let parent = dest
        .parent()
        .ok_or_else(|| denied("orch.error.pathOutsideWorktree"))?;
    let canon = parent.canonicalize().map_err(|_| failed())?;
    if canon != parent || dest.file_name().is_none() {
        return Err(denied("orch.error.pathOutsideWorktree"));
    }
    extract_snapshot(
        snapshot_file(regular_file(archive_path)?.0)?,
        dest,
        &canon,
        selected,
        expected,
        vault_epoch,
        |payload| {
            if parent.canonicalize().ok().as_deref() != Some(canon.as_path()) {
                return Err(denied("orch.error.fileIdentityUnverified"));
            }
            crate::filebrowser::local_ops::rename_no_replace(payload, dest).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists || dest.symlink_metadata().is_ok()
                {
                    collision()
                } else {
                    failed()
                }
            })
        },
    )
}

fn extract_snapshot(
    (mut archive, digest): ArchiveSnapshot,
    dest: &Path,
    stage_dir: &Path,
    selected: Option<&str>,
    expected: Option<&str>,
    vault_epoch: u64,
    publish: impl FnOnce(&Path) -> Result<(), OrchestrationError>,
) -> Result<Value, OrchestrationError> {
    let selected = selected.map(entry_path).transpose()?;
    match dest.symlink_metadata() {
        Ok(_) => return Err(collision()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(failed()),
    }
    if expected.is_some_and(|d| !d.eq_ignore_ascii_case(&digest)) {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.previewStale",
        ));
    }
    let tmp = tempfile::Builder::new()
        .prefix(".taomni-archive-")
        .tempdir_in(stage_dir)
        .map_err(|_| failed())?;
    let stage = tmp.path().join("payload");
    std::fs::create_dir(&stage).map_err(|_| failed())?;
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let mut total = 0u64;
    let mut matched = false;
    let mut filter = super::executor::EphemeralSecretFilter::new(vault_epoch, vec![]);
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|_| invalid())?;
        let (raw, rel) = checked_entry(&entry, &mut seen)?;
        filter.inspect_chunk(&raw)?;
        if selected.as_ref().is_some_and(|s| s != &rel) {
            continue;
        }
        matched = true;
        let target = stage.join(&rel);
        if entry.is_dir() {
            if selected.is_some() {
                return Err(invalid());
            }
            std::fs::create_dir_all(&target).map_err(|_| failed())?;
            continue;
        }
        let size = entry.size();
        if size > MAX_FILE_BYTES
            || total
                .checked_add(size)
                .is_none_or(|n| n > MAX_ARCHIVE_BYTES)
        {
            return Err(denied("orch.error.outputTooLarge"));
        }
        std::fs::create_dir_all(target.parent().ok_or_else(failed)?).map_err(|_| failed())?;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|_| failed())?;
        let copied =
            std::io::copy(&mut (&mut entry).take(size + 1), &mut out).map_err(|_| invalid())?;
        if copied != size {
            return Err(invalid());
        }
        out.sync_all().map_err(|_| failed())?;
        total += copied;
        files.push(raw);
    }
    if selected.is_some() && !matched {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.archiveEntryNotFound",
        ));
    }
    publish(&stage)?;
    Ok(json!({"extractedFiles":files,"totalBytes":total,"destDir":dest.to_string_lossy()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn fixture(path: &Path, names: &[&str]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for name in names {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"payload").unwrap();
        }
        zip.finish().unwrap();
    }
    #[test]
    fn collision_or_late_bad_entry_leaves_no_partial_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let zip = root.join("sample.zip");
        let dest = root.join("out");
        fixture(&zip, &["good.txt", "nested/aa/bad.txt"]);
        // Modify only the equal-length filename in the disposable ZIP's
        // headers so the writer's path-normalization cannot hide the case.
        let mut bytes = std::fs::read(&zip).unwrap();
        let safe = b"nested/aa/bad.txt";
        let bad = b"nested/../bad.txt";
        let mut hits = 0;
        for i in 0..=bytes.len() - safe.len() {
            if &bytes[i..i + safe.len()] == safe {
                bytes[i..i + safe.len()].copy_from_slice(bad);
                hits += 1;
            }
        }
        assert_eq!(hits, 2);
        std::fs::write(&zip, bytes).unwrap();
        assert!(list(&zip, 1).is_err());
        assert!(extract(&zip, &dest, None, None, 1).is_err());
        assert!(!dest.exists());
        fixture(&zip, &["good.txt"]);
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(dest.join("keep"), "untouched").unwrap();
        assert_eq!(
            extract(&zip, &dest, None, None, 1).unwrap_err().code,
            ErrorCode::Conflict
        );
        assert_eq!(
            std::fs::read_to_string(dest.join("keep")).unwrap(),
            "untouched"
        );
        assert!(!dest.join("good.txt").exists());
    }
    #[test]
    fn selected_entry_never_extracts_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let zip = root.join("sample.zip");
        let dest = root.join("out");
        fixture(&zip, &["first.txt", "sub/second.txt"]);
        assert_eq!(
            extract(&zip, &dest, None, Some("stale"), 1)
                .unwrap_err()
                .code,
            ErrorCode::PreviewStale
        );
        assert!(!dest.exists());
        let digest = hex::encode(Sha256::digest(std::fs::read(&zip).unwrap()));
        let receipt = extract(&zip, &dest, Some("sub/second.txt"), Some(&digest), 1).unwrap();
        assert_eq!(receipt["extractedFiles"], json!(["sub/second.txt"]));
        assert!(!dest.join("first.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dest.join("sub/second.txt")).unwrap(),
            "payload"
        );
    }
    #[cfg(unix)]
    #[test]
    fn scoped_archive_stages_privately_and_refuses_aliased_source_or_destination() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("worktree");
        let profile = base.join("profile");
        let outside = base.join("outside");
        for path in [&root, &profile, &outside] {
            std::fs::create_dir(path).unwrap();
        }
        let archive = root.join("input.zip");
        fixture(&archive, &["good.txt"]);
        std::os::unix::fs::symlink(&archive, root.join("link.zip")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link-dir")).unwrap();
        assert!(list_scoped(&root, &root.join("link.zip"), 1).is_err());
        assert!(private_stage(&root, &root).is_err());
        assert!(!root.join("archive-staging").exists());
        let listed = list_scoped(&root, &archive, 1).unwrap();
        let digest = listed["archiveSha256"].as_str().unwrap();
        assert!(
            extract_scoped(
                &root,
                &profile,
                &archive,
                &root.join("link-dir/bad"),
                None,
                digest,
                1
            )
            .is_err()
        );
        assert!(!outside.join("bad").exists());
        let dest = root.join("out");
        assert!(extract_scoped(&root, &profile, &archive, &dest, None, digest, 1).is_ok());
        assert_eq!(std::fs::read(dest.join("good.txt")).unwrap(), b"payload");
        assert_eq!(
            std::fs::read_dir(profile.join("archive-staging"))
                .unwrap()
                .count(),
            0
        );
    }
}
