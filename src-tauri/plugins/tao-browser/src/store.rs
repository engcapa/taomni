//! The SDK holds the profile and writer leases. Only the portable settings
//! file is eligible for a file snapshot. Engine storage is excluded.
use crate::profile::Settings;
use std::{
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use taomni_plugin_api::{ErrorCode, RpcError};
use tempfile::NamedTempFile;

const LIMIT: u64 = 512 * 1024;
const NAME: &str = "preferences.json";

#[cfg(windows)]
pub(crate) fn redirected(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(unix)]
pub(crate) fn redirected(meta: &Metadata) -> bool {
    meta.is_symlink()
}

#[cfg(windows)]
pub(crate) fn unique(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file remains open for the call and info is writable.
    unsafe {
        GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0 && info.nNumberOfLinks == 1
    }
}
#[cfg(unix)]
pub(crate) fn unique(file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    file.metadata().is_ok_and(|m| m.nlink() == 1)
}

fn invalid() -> io::Error {
    io::Error::other("browser-data-invalid")
}

#[derive(Clone)]
pub(crate) struct Store(PathBuf);

impl Store {
    pub(crate) fn data_path(&self) -> &Path {
        &self.0
    }

    pub fn open(root: &Path) -> io::Result<(Self, Settings)> {
        let mut path = root.to_owned();
        for part in ["plugins", "tao-browser", "data"] {
            path.push(part);
            if let Err(e) = fs::create_dir(&path)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e);
            }
            let meta = fs::symlink_metadata(&path)?;
            if !meta.is_dir() || redirected(&meta) || fs::canonicalize(&path)? != path {
                return Err(invalid());
            }
        }
        let store = Self(path);
        let settings = match store.read(NAME)? {
            None => Settings::default(),
            Some(bytes) => {
                let settings: Settings = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
                settings.validate().map_err(|_| invalid())?;
                settings
            }
        };
        Ok((store, settings))
    }

    pub(super) fn read(&self, name: &'static str) -> io::Result<Option<Vec<u8>>> {
        if fs::canonicalize(&self.0)? != self.0 || redirected(&fs::symlink_metadata(&self.0)?) {
            return Err(invalid());
        }
        let path = self.0.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(e) => return Err(e),
            Ok(meta) if !meta.is_file() || redirected(&meta) || meta.len() > LIMIT => {
                return Err(invalid());
            }
            _ => {}
        }
        let file = File::open(&path)?;
        if !unique(&file) || fs::canonicalize(&path)? != path {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid());
        }
        Ok(Some(bytes))
    }

    pub fn save(
        &self,
        next: &Settings,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        self.write(NAME, next, check)
    }

    pub(super) fn write(
        &self,
        name: &'static str,
        next: &impl serde::Serialize,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        let failure = |_| RpcError::new(ErrorCode::InvalidState, "browser-write-failed");
        let bytes =
            serde_json::to_vec(next).map_err(|_| RpcError::from_code(ErrorCode::InvalidState))?;
        if bytes.len() as u64 > LIMIT {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                "browser-data-limit",
            ));
        }
        if fs::canonicalize(&self.0).map_err(failure)? != self.0 {
            return Err(failure(invalid()));
        }
        let mut file = NamedTempFile::new_in(&self.0).map_err(failure)?;
        file.write_all(&bytes).map_err(failure)?;
        file.as_file().sync_all().map_err(failure)?;
        check()?;
        let meta = fs::symlink_metadata(&self.0).map_err(failure)?;
        if redirected(&meta)
            || !meta.is_dir()
            || fs::canonicalize(&self.0).map_err(failure)? != self.0
            || !unique(file.as_file())
        {
            return Err(failure(invalid()));
        }
        let path = self.0.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Ok(meta)
                if meta.is_file()
                    && !redirected(&meta)
                    && fs::canonicalize(&path).map_err(failure)? == path
                    && unique(&File::open(&path).map_err(failure)?) => {}
            _ => return Err(failure(invalid())),
        }
        file.persist(path).map_err(|e| failure(e.error))?;
        Ok(())
    }
}
