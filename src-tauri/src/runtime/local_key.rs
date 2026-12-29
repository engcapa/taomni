//! Local at-rest keys owned by Core. Callers select a fixed path in their
//! own profile namespace. A read never repairs or replaces an existing key.
use crate::vault::crypto::KEY_LEN;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::Path;

const KEY_FILE_MAX: u64 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyError {
    Unavailable,
    #[cfg(unix)]
    Permissions,
}

pub(crate) fn load_or_create(path: &Path) -> Result<[u8; KEY_LEN], KeyError> {
    match read(path)? {
        Some(key) => Ok(key),
        None => create(path),
    }
}

pub(crate) fn read(path: &Path) -> Result<Option<[u8; KEY_LEN]>, KeyError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if crate::plugin::data_contract::is_link(&metadata) || !metadata.is_file() {
                return Err(KeyError::Unavailable);
            }
            if metadata.len() > KEY_FILE_MAX {
                return Err(KeyError::Unavailable);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(KeyError::Unavailable),
    }
    let mut file =
        crate::plugin::data_contract::open_regular(path).map_err(|_| KeyError::Unavailable)?;
    let metadata = file.metadata().map_err(|_| KeyError::Unavailable)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 {
            return Err(KeyError::Permissions);
        }
    }
    #[cfg(not(unix))]
    let _ = &metadata;
    let mut bytes = Vec::new();
    let mut limited = (&mut file).take(KEY_FILE_MAX + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|_| KeyError::Unavailable)?;
    if bytes.len() != KEY_LEN {
        return Err(KeyError::Unavailable);
    }
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&bytes);
    Ok(Some(key))
}

fn create(path: &Path) -> Result<[u8; KEY_LEN], KeyError> {
    let mut key = [0u8; KEY_LEN];
    rand::fill(&mut key);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    match options.open(path) {
        Ok(mut file) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
            }
            let written = file
                .write_all(&key)
                .and_then(|()| file.sync_all())
                .map_err(|_| KeyError::Unavailable);
            if written.is_err() {
                let _ = std::fs::remove_file(path);
                return Err(KeyError::Unavailable);
            }
            Ok(key)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => match read(path)? {
            Some(existing) => Ok(existing),
            None => Err(KeyError::Unavailable),
        },
        Err(_) => Err(KeyError::Unavailable),
    }
}
