//! Bounded, low-frequency release diagnostics within the owning profile.
//!
//! Callers must serialize only redacted structured events, never RPC frames,
//! secrets, paths, network targets or user content. Failure is nonfatal.
use serde::Serialize;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

const MAX_LOG_BYTES: u64 = 1024 * 1024;
const MAX_RECORD_BYTES: usize = 8 * 1024;
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Append one JSON record, retaining at most one previous log generation.
/// The path must be constructed by Core beneath the leased profile, not IPC.
pub(crate) fn append_json_line(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() >= MAX_RECORD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "diagnostic record exceeds size limit",
        ));
    }
    bytes.push(b'\n');

    let _guard = WRITE_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "diagnostic path has no parent")
    })?;
    fs::create_dir_all(parent)?;
    // Do not use a replaced directory or log that points at unrelated files.
    if !fs::symlink_metadata(parent)?.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "diagnostic directory is not a regular directory",
        ));
    }

    if let Some(len) = regular_file_len(path)?
        && len.saturating_add(bytes.len() as u64) > MAX_LOG_BYTES
    {
        let archive = path.with_extension("jsonl.1");
        if regular_file_len(&archive)?.is_some() {
            fs::remove_file(&archive)?;
        }
        fs::rename(path, archive)?;
    }
    let mut file = open_log(path)?;
    file.write_all(&bytes)?;
    file.flush()
}

fn regular_file_len(path: &Path) -> io::Result<Option<u64>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => Ok(Some(metadata.len())),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "diagnostic log is not a regular file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn open_log(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: do not follow a substituted symlink.
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "diagnostic log is not a regular file",
        ));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn append_and_rotate_preserve_bounded_json_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache/diagnostics/events.jsonl");
        append_json_line(&path, &json!({"event":"started"})).unwrap();
        append_json_line(&path, &json!({"event":"failed"})).unwrap();
        let contents = fs::read_to_string(&path).unwrap();
        let lines: Vec<serde_json::Value> = contents
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            lines,
            vec![json!({"event":"started"}), json!({"event":"failed"})]
        );
        // A full existing generation must not absorb an additional record.
        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize]).unwrap();
        append_json_line(&path, &json!({"event":"replacement"})).unwrap();
        assert_eq!(
            fs::metadata(path.with_extension("jsonl.1")).unwrap().len(),
            MAX_LOG_BYTES
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"event\":\"replacement\"}\n"
        );
        fs::write(&path, vec![b'y'; MAX_LOG_BYTES as usize]).unwrap();
        append_json_line(&path, &json!({"event":"again"})).unwrap();
        assert_eq!(fs::read(path.with_extension("jsonl.1")).unwrap()[0], b'y');
    }

    #[test]
    fn oversized_event_cannot_create_or_expand_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        assert!(append_json_line(&path, &"x".repeat(MAX_RECORD_BYTES)).is_err());
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_log_and_rotation_target() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let target = dir.path().join("unrelated");
        fs::write(&target, "untouched").unwrap();
        symlink(&target, &path).unwrap();
        assert!(append_json_line(&path, &json!({"event":"failed"})).is_err());
        fs::remove_file(&path).unwrap();
        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize]).unwrap();
        symlink(&target, path.with_extension("jsonl.1")).unwrap();
        assert!(append_json_line(&path, &json!({"event":"failed"})).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "untouched");
        assert_eq!(fs::metadata(&path).unwrap().len(), MAX_LOG_BYTES);
    }
}
