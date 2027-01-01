//! Own only the new network container derived from our random installation.
//! Never adopt an existing profile. Windows handles creation and removal.
use super::{failed, sid_text};
use crate::store::{redirected, unique};
use std::{
    ffi::OsString,
    fs::{self, File},
    io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Security::{
        FreeSid,
        Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile},
    },
    UI::Shell::{CSIDL_LOCAL_APPDATA, SHGetFolderPathW},
};

pub(super) struct Profile {
    name: Vec<u16>,
    folder: PathBuf,
    owned: bool,
}

fn local() -> io::Result<PathBuf> {
    let mut path = [0; 260];
    // SAFETY: the shell writes at most MAX_PATH characters for the current user.
    if unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_LOCAL_APPDATA as i32,
            null_mut(),
            0,
            path.as_mut_ptr(),
        )
    } != 0
    {
        return Err(failed());
    }
    let n = path.iter().position(|&c| c == 0).ok_or_else(failed)?;
    let root = PathBuf::from(OsString::from_wide(&path[..n])).join("Packages");
    if !root.is_absolute() || redirected(&fs::symlink_metadata(&root)?) {
        return Err(failed());
    }
    root.canonicalize()
}

fn inspect(folder: &Path) -> io::Result<()> {
    let mut pending = vec![folder.to_path_buf()];
    let mut count = 0;
    while let Some(path) = pending.pop() {
        let m = fs::symlink_metadata(&path)?;
        if redirected(&m) || path.canonicalize()?.as_os_str() != path.as_os_str() {
            return Err(failed());
        }
        if m.is_dir() {
            for e in fs::read_dir(path)? {
                count += 1;
                if count >= 4096 {
                    return Err(failed());
                }
                pending.push(e?.path());
            }
        } else if !m.is_file() || !unique(&File::open(path)?) {
            return Err(failed());
        }
    }
    Ok(())
}

impl Profile {
    pub(super) fn new(id: &str, expected: &str) -> io::Result<Self> {
        let suffix = id.strip_prefix("cr.sb.net").ok_or_else(failed)?;
        if suffix.len() != 40 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(failed());
        }
        // Windows materializes the profile using its lowercase package name.
        let folder = local()?.join(id.to_ascii_lowercase());
        if folder.try_exists()? {
            return Err(failed());
        }
        let name: Vec<_> = id.encode_utf16().chain([0]).collect();
        let label = if cfg!(feature = "windows-cef-release") {
            "Tao Browser network service"
        } else {
            "Taomni isolated QA"
        };
        let label: Vec<_> = label.encode_utf16().chain([0]).collect();
        let mut sid = null_mut();
        // SAFETY: terminated names, zero capabilities, one owned SID on success.
        let result = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                label.as_ptr(),
                label.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        let profile = Self {
            name,
            folder,
            owned: true,
        };
        let actual = sid_text(sid);
        // SAFETY: the SID belongs to this successful creation.
        unsafe {
            FreeSid(sid);
        }
        if actual? != expected {
            return Err(failed());
        }
        inspect(&profile.folder)?;
        Ok(profile)
    }
    fn remove(&mut self) -> io::Result<()> {
        if self.owned {
            if self.folder.try_exists()? {
                inspect(&self.folder)?;
            }
            // SAFETY: this exact, terminated name was successfully created by us.
            let result = unsafe { DeleteAppContainerProfile(self.name.as_ptr()) };
            if result != 0 {
                return Err(io::Error::from_raw_os_error(result));
            }
            self.owned = false;
            if self.folder.try_exists()? {
                return Err(failed());
            }
        }
        Ok(())
    }
    pub(super) fn retire(mut self) -> io::Result<()> {
        self.remove()
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = self.remove();
    }
}
