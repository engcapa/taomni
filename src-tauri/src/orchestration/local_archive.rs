//! ZIP extraction stages a bounded, inert directory tree and publishes it
//! atomically without clobbering any existing destination.
use super::contract::{ErrorCode, OrchestrationError};
use super::local_document::{denied, regular_file};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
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

fn snapshot(
    archive_path: &Path,
) -> Result<(zip::ZipArchive<Cursor<Vec<u8>>>, String), OrchestrationError> {
    let (file, meta) = regular_file(archive_path)?;
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(denied("orch.error.outputTooLarge"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_ARCHIVE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.len() as u64 != meta.len() || bytes.len() as u64 > MAX_ARCHIVE_BYTES {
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

/// Actual bounded archive preview. Return the immutable input digest so an
/// exact extraction approval can bind to what the caller inspected.
pub(super) fn list(archive_path: &Path, vault_epoch: u64) -> Result<Value, OrchestrationError> {
    let (mut archive, digest) = snapshot(archive_path)?;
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

pub(super) fn extract(
    archive_path: &Path,
    dest: &Path,
    selected: Option<&str>,
    expected: Option<&str>,
    vault_epoch: u64,
) -> Result<Value, OrchestrationError> {
    let selected = selected.map(entry_path).transpose()?;
    let parent = dest
        .parent()
        .ok_or_else(|| denied("orch.error.pathOutsideWorktree"))?;
    let canon = parent.canonicalize().map_err(|_| failed())?;
    if canon != parent || dest.file_name().is_none() {
        return Err(denied("orch.error.pathOutsideWorktree"));
    }
    match dest.symlink_metadata() {
        Ok(_) => return Err(collision()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(failed()),
    }
    // The same immutable snapshot and path checks back preview and execution.
    let (mut archive, digest) = snapshot(archive_path)?;
    if expected.is_some_and(|d| !d.eq_ignore_ascii_case(&digest)) {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.previewStale",
        ));
    }
    let tmp = tempfile::Builder::new()
        .prefix(".taomni-archive-")
        .tempdir_in(&canon)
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
    if parent.canonicalize().ok().as_deref() != Some(canon.as_path()) {
        return Err(denied("orch.error.fileIdentityUnverified"));
    }
    crate::filebrowser::local_ops::rename_no_replace(&stage, dest).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists || dest.symlink_metadata().is_ok() {
            collision()
        } else {
            failed()
        }
    })?;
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
}
