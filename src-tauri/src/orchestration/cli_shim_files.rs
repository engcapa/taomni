//! No-clobber publication in a profile-private directory. An ownership
//! receipt always describes the exact script, including its installation ID.
use super::*;
use std::io;

const LIMIT: usize = 32 * 1024;

#[cfg(windows)]
use taomni_profile_locks::windows_private_files as private;

pub(super) fn prepare(dir: &Path) -> Result<(), OrchestrationError> {
    #[cfg(windows)]
    {
        if !dir.try_exists().map_err(|_| conflict())? {
            private::create_private_directory(dir).map_err(|_| unavailable())?;
        }
        Ok(())
    }
    #[cfg(unix)]
    crate::orchestration::provider_private::ensure_private_directory(dir)
}

pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>, OrchestrationError> {
    let parent = path.parent().ok_or_else(conflict)?;
    if !parent.try_exists().map_err(|_| conflict())? {
        return Ok(None);
    }
    #[cfg(windows)]
    let data = private::read_private(path, LIMIT);
    #[cfg(unix)]
    let data = {
        use std::io::Read;
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        crate::orchestration::provider_private::private_directory(parent)?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path);
        file.and_then(|file| {
            let meta = file.metadata()?;
            if !meta.is_file()
                || meta.nlink() != 1
                || meta.uid() != unsafe { libc::geteuid() }
                || meta.mode() & 0o077 != 0
                || meta.len() > LIMIT as u64
            {
                return Err(io::Error::other("foreign file"));
            }
            let mut data = Vec::new();
            file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
            Ok(data)
        })
    };
    match data {
        Ok(data) if data.len() <= LIMIT => Ok(Some(data)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Err(conflict()),
    }
}

pub(super) fn publish(
    path: &Path,
    data: &[u8],
    executable: bool,
) -> Result<(), OrchestrationError> {
    if data.len() > LIMIT {
        return Err(conflict());
    }
    #[cfg(windows)]
    {
        let _ = executable;
        private::write_private_atomic(path, data, false).map_err(|_| conflict())?;
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let dir = path.parent().ok_or_else(conflict)?;
        crate::orchestration::provider_private::private_directory(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| unavailable())?;
        let mode = if executable { 0o700 } else { 0o600 };
        file.write_all(data)
            .and_then(|_| {
                file.as_file()
                    .set_permissions(std::fs::Permissions::from_mode(mode))
            })
            .and_then(|_| file.as_file().sync_all())
            .map_err(|_| unavailable())?;
        file.persist_noclobber(path).map_err(|_| conflict())?;
        std::fs::File::open(dir)
            .and_then(|d| d.sync_all())
            .map_err(|_| unavailable())?;
    }
    Ok(())
}

pub(super) fn remove(path: &Path, expected: &[u8]) -> Result<(), OrchestrationError> {
    #[cfg(windows)]
    if !private::remove_private_if(path, LIMIT, |bytes| bytes == expected)
        .map_err(|_| conflict())?
    {
        return Err(conflict());
    }
    #[cfg(unix)]
    {
        let parent = path.parent().ok_or_else(conflict)?;
        if read(path)?.as_deref() != Some(expected) {
            return Err(conflict());
        }
        // Never recursively remove the staging directory. If another file
        // appeared, put it back without replacing anything or preserve it.
        let stage = tempfile::Builder::new()
            .prefix(".cli-review-")
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir_in(parent)
            .map_err(|_| unavailable())?
            .keep();
        let moved = stage.join("review");
        let result = (|| {
            std::fs::rename(path, &moved).map_err(|_| conflict())?;
            if read(&moved).ok().flatten().as_deref() != Some(expected) {
                if std::fs::hard_link(&moved, path).is_ok() {
                    let _ = std::fs::remove_file(&moved);
                }
                return Err(conflict());
            }
            std::fs::remove_file(&moved).map_err(|_| unavailable())
        })();
        let _ = std::fs::remove_dir(&stage);
        result?;
    }
    Ok(())
}
