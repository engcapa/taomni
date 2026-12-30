//! Stage model bytes separately from installed revisions. Never inherit
//! group write access from the desktop launcher for a new download.
//! A prior partial may be resumed, but an externally writable legacy
//! weight must be copied and reverified before private publication.
use crate::asr::catalog;
use std::{
    fs::{self, Metadata},
    io::ErrorKind,
    path::Path,
};
use tokio::fs::{File, OpenOptions};
use tokio_util::sync::CancellationToken;

fn changed() -> String {
    "The model staging file changed. Check the download directory and retry.".to_owned()
}

#[derive(PartialEq, Eq)]
pub(super) struct Snapshot {
    bytes: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
    #[cfg(unix)]
    mode: u32,
    #[cfg(windows)]
    windows: (u32, u32, u32),
}

impl Snapshot {
    #[cfg(windows)]
    fn windows_identity(
        file: &impl std::os::windows::io::AsRawHandle,
    ) -> Result<(u32, u32, u32), String> {
        use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        let mut data = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // SAFETY: this call borrows the live handle. The output buffer
        // is read only on success, while the same handle is retained.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), data.as_mut_ptr()) }
            == 0
        {
            return Err(changed());
        }
        let value = unsafe { data.assume_init() };
        if value.nNumberOfLinks != 1
            || value.dwFileAttributes & 0x410 != 0
            || (value.nFileIndexHigh, value.nFileIndexLow) == (0, 0)
        {
            return Err(changed());
        }
        Ok((
            value.dwVolumeSerialNumber,
            value.nFileIndexHigh,
            value.nFileIndexLow,
        ))
    }

    fn from(metadata: Metadata, #[cfg(windows)] windows: (u32, u32, u32)) -> Result<Self, String> {
        if !metadata.is_file() {
            return Err(changed());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(changed());
            }
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(unix)]
        // SAFETY: geteuid has no arguments and returns the calling account.
        if metadata.nlink() != 1 || metadata.uid() != unsafe { libc::geteuid() } {
            return Err(changed());
        }
        Ok(Self {
            bytes: metadata.len(),
            modified: metadata.modified().map_err(|_| changed())?,
            #[cfg(unix)]
            unix: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
            #[cfg(unix)]
            mode: metadata.mode(),
            #[cfg(windows)]
            windows,
        })
    }

    pub(super) async fn read(path: &Path) -> Result<Option<Self>, String> {
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || Self::named(&path))
            .await
            .map_err(|_| changed())?
    }

    fn named(path: &Path) -> Result<Option<Self>, String> {
        let metadata = match fs::symlink_metadata(path) {
            Ok(m) if m.is_file() => m,
            Ok(_) => return Err(changed()),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(changed());
            }
            let file = fs::OpenOptions::new()
                .access_mode(0x80) // FILE_READ_ATTRIBUTES
                .share_mode(7)
                .custom_flags(0x0020_0000) // FILE_FLAG_OPEN_REPARSE_POINT
                .open(path)
                .map_err(|_| changed())?;
            Self::from(
                file.metadata().map_err(|_| changed())?,
                Self::windows_identity(&file)?,
            )
            .map(Some)
        }
        #[cfg(not(windows))]
        Self::from(metadata).map(Some)
    }

    async fn opened(file: &File) -> Result<Self, String> {
        let metadata = file.metadata().await.map_err(|_| changed())?;
        #[cfg(windows)]
        return Self::from(metadata, Self::windows_identity(file)?);
        #[cfg(not(windows))]
        Self::from(metadata)
    }

    // An import may itself refer to the paused transfer. Never remove a
    // selected input or an unknown replacement when retiring the cache.
    pub(super) async fn distinct_partial(path: &Path, source: &File) -> Option<Self> {
        let input = Self::opened(source).await.ok()?;
        Self::read(path).await.ok()?.filter(|part| part != &input)
    }

    pub(super) async fn retire_partial(self, path: &Path) {
        if Self::read(path)
            .await
            .is_ok_and(|present| present.as_ref() == Some(&self))
        {
            let _ = tokio::fs::remove_file(path).await;
        }
    }

    pub(super) fn len(&self) -> u64 {
        self.bytes
    }

    // A restart never truncates a directory entry before validating
    // the opened file against the original request.
    pub(super) async fn writer(
        path: &Path,
        prior: Option<Self>,
        offset: u64,
        cancel: &CancellationToken,
    ) -> Result<File, String> {
        check(cancel)?;
        if offset > 0 && prior.as_ref().is_none_or(|item| item.bytes != offset) {
            return Err(changed());
        }
        let mut options = OpenOptions::new();
        options
            .write(true)
            .append(offset > 0)
            .create_new(prior.is_none());
        #[cfg(unix)]
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        options.share_mode(1).custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        let file = options.open(path).await.map_err(|e| e.to_string())?;
        let opened = Self::opened(&file).await?;
        if prior.as_ref().is_some_and(|original| original != &opened)
            || Self::read(path).await?.as_ref() != Some(&opened)
        {
            return Err(changed());
        }
        check(cancel)?;
        if offset == 0 && opened.bytes > 0 {
            file.set_len(0).await.map_err(|e| e.to_string())?;
        }
        Ok(file)
    }
}

pub(super) fn import(dir: &Path) -> Result<(File, tempfile::TempPath), String> {
    let item = tempfile::Builder::new()
        .prefix(".voice-import-")
        .suffix(".part")
        .tempfile_in(dir)
        .map_err(|e| e.to_string())?;
    let (file, path) = item.into_parts();
    Ok((File::from_std(file), path))
}

fn check(cancel: &CancellationToken) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Err("CANCELLED".into());
    }
    Ok(())
}

pub(super) fn verify(
    m: &catalog::Model,
    part: &Path,
    cancel: Option<&CancellationToken>,
) -> Result<(), String> {
    let cancellation = CancellationToken::new();
    let token = cancel.unwrap_or(&cancellation);
    check(token)?;
    let snapshot = || Snapshot::named(part)?.ok_or_else(changed);
    let original = snapshot()?;
    catalog::verify(m, part)?;
    check(token)?;
    if snapshot()? != original {
        return Err(changed());
    }
    #[cfg(unix)]
    if matches!(m.id, "whisper-base" | "whisper-base-q8") && original.mode & 0o022 != 0 {
        replace_shared_partial(m, part, &original, token)?;
    }
    check(token)
}

#[cfg(unix)]
fn replace_shared_partial(
    m: &catalog::Model,
    path: &Path,
    original: &Snapshot,
    cancel: &CancellationToken,
) -> Result<(), String> {
    use std::{
        io::{Read, Write},
        os::unix::fs::OpenOptionsExt,
    };
    let input = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| changed())?;
    let same = || -> Result<(), String> {
        if &Snapshot::from(input.metadata().map_err(|_| changed())?)? != original
            || &Snapshot::from(fs::symlink_metadata(path).map_err(|_| changed())?)? != original
        {
            return Err(changed());
        }
        Ok(())
    };
    same()?;
    let mut stage = tempfile::Builder::new()
        .prefix(".voice-weight-")
        .tempfile_in(path.parent().ok_or_else(changed)?)
        .map_err(|e| e.to_string())?;
    let mut remaining = m.bytes;
    let mut block = zeroize::Zeroizing::new(vec![0u8; 64 * 1024]);
    let mut reader = &input;
    while remaining != 0 {
        check(cancel)?;
        let count = reader.read(&mut block).map_err(|_| changed())?;
        if count == 0 {
            return Err(changed());
        }
        remaining = remaining.checked_sub(count as u64).ok_or_else(changed)?;
        stage
            .write_all(&block[..count])
            .map_err(|e| e.to_string())?;
    }
    stage.as_file().sync_all().map_err(|e| e.to_string())?;
    check(cancel)?;
    catalog::verify(m, stage.path())?;
    same()?;
    let next = Snapshot::from(stage.as_file().metadata().map_err(|_| changed())?)?;
    if next.mode & 0o077 != 0
        || Snapshot::from(fs::symlink_metadata(stage.path()).map_err(|_| changed())?)? != next
    {
        return Err(changed());
    }
    check(cancel)?;
    // Replace only the original disposable partial. The verified
    // installed model is still handled by the existing publication code.
    stage.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

#[cfg(test)]
#[path = "staging_tests.rs"]
mod tests;
