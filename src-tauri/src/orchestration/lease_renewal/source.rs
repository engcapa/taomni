//! Bounded private reads shared by lease renewal and the macOS helper
//! binding. No directory descriptor or socket is passed to the guest.
use crate::orchestration::provider_private::{private_directory, private_file};
use std::{
    fs::OpenOptions,
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
pub(in crate::orchestration) fn read_private(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let reject = || io::Error::from(io::ErrorKind::PermissionDenied);
    let folder = path.parent().ok_or_else(reject)?;
    if path.extension().is_some_and(|ext| ext == "lease") {
        private_directory(folder).map_err(|_| reject())?;
        private_directory(folder.parent().ok_or_else(reject)?).map_err(|_| reject())?;
    }
    private_file(path).map_err(|_| reject())?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)?;
    let stamp = |m: &std::fs::Metadata| {
        (
            m.dev(),
            m.ino(),
            m.mode(),
            m.nlink(),
            m.uid(),
            m.len(),
            m.ctime(),
            m.ctime_nsec(),
        )
    };
    let start = file.metadata()?;
    if !start.is_file()
        || start.uid() != unsafe { libc::geteuid() }
        || start.mode() & 0o077 != 0
        || start.nlink() != 1
        || start.len() == 0
        || start.len() > max as u64
    {
        return Err(reject());
    }
    let mut buf = zeroize::Zeroizing::new(Vec::new());
    (&file).take(max as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 != start.len()
        || stamp(&start) != stamp(&file.metadata()?)
        || stamp(&start) != stamp(&path.symlink_metadata()?)
    {
        return Err(reject());
    }
    Ok(std::mem::take(&mut *buf))
}
