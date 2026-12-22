//! Local at-rest encryption for browser-private data (design §8.2).
//!
//! Sensitive browser URLs, titles and session checkpoints are stored encrypted
//! with a per-profile 32-byte key at `<data>/browser/private/key` (0600). The
//! key never leaves the profile, requires no master password and is available
//! before the Vault is unlocked. When the key file is missing, unreadable or
//! has unsafe permissions, saving sensitive fields fails closed with
//! `STORAGE_FAILED` and a reason the UI can show instead of silently writing
//! plaintext.

use super::model::BrowserError;
use super::paths;
use crate::runtime::paths::ProfilePaths;
use crate::vault::crypto::{aead_decrypt_with_context, aead_encrypt_with_context};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::Path;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TEXT_PREFIX: &str = "v1:";
const KEY_FILE_MAX: u64 = 64;

fn key_unavailable() -> BrowserError {
    BrowserError::storage("key-unavailable")
}

fn key_permissions() -> BrowserError {
    BrowserError::storage("key-permissions")
}

fn decrypt_failed() -> BrowserError {
    BrowserError::new(super::model::ErrorCode::StorageFailed, false).detail("decrypt")
}

/// Load the profile's local key, creating it atomically on first use.
pub fn load_or_create_key(paths: &ProfilePaths) -> Result<[u8; KEY_LEN], BrowserError> {
    paths::ensure_private_dir(paths, None)?;
    let path = paths::key_path(paths);
    match read_key(&path)? {
        Some(key) => Ok(key),
        None => create_key(&path),
    }
}

/// Read the existing key without creating one. Missing or invalid keys yield
/// `None`; unsafe permissions are reported so callers can explain the failure.
pub fn read_existing_key(paths: &ProfilePaths) -> Result<Option<[u8; KEY_LEN]>, BrowserError> {
    if !paths::ensure_beneath(&paths.data, &paths::private_dir(paths), false)? {
        return Ok(None);
    }
    read_key(&paths::key_path(paths))
}

fn read_key(path: &Path) -> Result<Option<[u8; KEY_LEN]>, BrowserError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if crate::plugin::data_contract::is_link(&metadata) || !metadata.is_file() {
                return Err(key_unavailable());
            }
            if metadata.len() > KEY_FILE_MAX {
                return Err(key_unavailable());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(key_unavailable()),
    }
    let mut file =
        crate::plugin::data_contract::open_regular(path).map_err(|_| key_unavailable())?;
    let metadata = file.metadata().map_err(|_| key_unavailable())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 {
            return Err(key_permissions());
        }
    }
    #[cfg(not(unix))]
    let _ = &metadata;
    let mut bytes = Vec::new();
    let mut limited = (&mut file).take(KEY_FILE_MAX + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|_| key_unavailable())?;
    if bytes.len() != KEY_LEN {
        return Err(key_unavailable());
    }
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&bytes);
    Ok(Some(key))
}

fn create_key(path: &Path) -> Result<[u8; KEY_LEN], BrowserError> {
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
                .map_err(|_| key_unavailable());
            if written.is_err() {
                let _ = std::fs::remove_file(path);
                return Err(key_unavailable());
            }
            Ok(key)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => match read_key(path)? {
            Some(existing) => Ok(existing),
            None => Err(key_unavailable()),
        },
        Err(_) => Err(key_unavailable()),
    }
}

fn seal_with_key(
    key: &[u8; KEY_LEN],
    context: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, BrowserError> {
    let nonce = crate::vault::crypto::random_nonce();
    let ciphertext = aead_encrypt_with_context(key, &nonce, plaintext, context.as_bytes())
        .map_err(|_| key_unavailable())?;
    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

fn open_with_key(
    key: &[u8; KEY_LEN],
    context: &str,
    sealed: &[u8],
) -> Result<Vec<u8>, BrowserError> {
    if sealed.len() <= NONCE_LEN {
        return Err(decrypt_failed());
    }
    let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
    let mut nonce_array = [0u8; NONCE_LEN];
    nonce_array.copy_from_slice(nonce);
    let plaintext = aead_decrypt_with_context(key, &nonce_array, ciphertext, context.as_bytes())
        .map_err(|_| decrypt_failed())?;
    Ok((*plaintext).clone())
}

fn seal_text_with_key(
    key: &[u8; KEY_LEN],
    context: &str,
    plaintext: &str,
) -> Result<String, BrowserError> {
    let sealed = seal_with_key(key, context, plaintext.as_bytes())?;
    Ok(format!("{TEXT_PREFIX}{}", STANDARD.encode(sealed)))
}

fn open_text_with_key(
    key: &[u8; KEY_LEN],
    context: &str,
    ciphertext: &str,
) -> Result<String, BrowserError> {
    let encoded = ciphertext
        .strip_prefix(TEXT_PREFIX)
        .ok_or_else(decrypt_failed)?;
    let sealed = STANDARD.decode(encoded).map_err(|_| decrypt_failed())?;
    let plaintext = open_with_key(key, context, &sealed)?;
    String::from_utf8(plaintext).map_err(|_| decrypt_failed())
}

pub fn seal_bytes(
    paths: &ProfilePaths,
    context: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, BrowserError> {
    let key = load_or_create_key(paths)?;
    seal_with_key(&key, context, plaintext)
}

pub fn open_bytes(
    paths: &ProfilePaths,
    context: &str,
    sealed: &[u8],
) -> Result<Vec<u8>, BrowserError> {
    let key = read_existing_key(paths)?.ok_or_else(key_unavailable)?;
    open_with_key(&key, context, sealed)
}

/// Seal a UTF-8 string into an ASCII token suitable for SQLite/JSON columns.
pub fn seal_text(
    paths: &ProfilePaths,
    context: &str,
    plaintext: &str,
) -> Result<String, BrowserError> {
    let key = load_or_create_key(paths)?;
    seal_text_with_key(&key, context, plaintext)
}

/// Open a token produced by [`seal_text`]. A missing key, malformed token or
/// tampered ciphertext all fail closed with `STORAGE_FAILED`.
pub fn open_text(
    paths: &ProfilePaths,
    context: &str,
    ciphertext: &str,
) -> Result<String, BrowserError> {
    let key = read_existing_key(paths)?.ok_or_else(key_unavailable)?;
    open_text_with_key(&key, context, ciphertext)
}

/// Cached-key handle for hot paths (history pagination, session checkpoints)
/// that seal/open many small values for one profile. The key is loaded once
/// and remains usable while the file is unchanged for the lifetime of the run.
#[derive(Clone)]
pub struct LocalCipher {
    key: [u8; KEY_LEN],
}

impl LocalCipher {
    /// Observation/restore paths must never create a replacement key.
    pub(crate) fn existing(paths: &ProfilePaths) -> Result<Self, BrowserError> {
        let key =
            read_existing_key(paths)?.ok_or_else(|| BrowserError::storage("key-unavailable"))?;
        Ok(Self { key })
    }

    pub fn open(paths: &ProfilePaths) -> Result<Self, BrowserError> {
        let key = load_or_create_key(paths)?;
        Ok(Self { key })
    }

    pub fn seal_text(&self, context: &str, plaintext: &str) -> Result<String, BrowserError> {
        seal_text_with_key(&self.key, context, plaintext)
    }

    pub fn open_text(&self, context: &str, ciphertext: &str) -> Result<String, BrowserError> {
        open_text_with_key(&self.key, context, ciphertext)
    }

    pub fn seal_bytes(&self, context: &str, plaintext: &[u8]) -> Result<Vec<u8>, BrowserError> {
        seal_with_key(&self.key, context, plaintext)
    }

    pub fn open_bytes(&self, context: &str, sealed: &[u8]) -> Result<Vec<u8>, BrowserError> {
        open_with_key(&self.key, context, sealed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> (tempfile::TempDir, ProfilePaths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = ProfilePaths::isolated(dir.path());
        (dir, paths)
    }

    #[test]
    fn seal_and_open_round_trip_and_bind_context() {
        let (_dir, paths) = profile();
        let sealed = seal_text(&paths, "history.url", "https://example.org/secret?q=1").unwrap();
        assert!(sealed.starts_with("v1:"));
        assert!(!sealed.contains("example.org"));
        assert_eq!(
            open_text(&paths, "history.url", &sealed).unwrap(),
            "https://example.org/secret?q=1"
        );
        // Ciphertext is bound to its context.
        assert!(open_text(&paths, "history.title", &sealed).is_err());
        // Tampering fails closed.
        let mut tampered = sealed.clone();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        assert!(open_text(&paths, "history.url", &tampered).is_err());
    }

    #[test]
    fn key_file_is_owner_only_and_reused() {
        let (_dir, paths) = profile();
        let first = load_or_create_key(&paths).unwrap();
        let second = load_or_create_key(&paths).unwrap();
        assert_eq!(first, second);
        let key_path = paths::key_path(&paths);
        let metadata = std::fs::metadata(&key_path).unwrap();
        assert_eq!(metadata.len(), 32);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        }
        // Opening without a key never creates one.
        let fresh_dir = tempfile::tempdir().unwrap();
        let fresh = ProfilePaths::isolated(fresh_dir.path());
        assert!(open_text(&fresh, "k", "v1:AAAA").is_err());
        assert!(!paths::key_path(&fresh).exists());
    }

    #[test]
    fn unsafe_key_permissions_or_corrupt_key_block_sensitive_saves() {
        let (_dir, paths) = profile();
        load_or_create_key(&paths).unwrap();
        let key_path = paths::key_path(&paths);
        let error = {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o644))
                    .unwrap();
                seal_text(&paths, "k", "secret").unwrap_err()
            }
            #[cfg(not(unix))]
            {
                std::fs::write(&key_path, b"short").unwrap();
                seal_text(&paths, "k", "secret").unwrap_err()
            }
        };
        assert_eq!(error.code, super::super::model::ErrorCode::StorageFailed);
        assert!(error.detail_id.is_some());
        // Corrupt/short key file is never overwritten or replaced.
        let (_dir2, paths2) = profile();
        std::fs::create_dir_all(paths::private_dir(&paths2)).unwrap();
        std::fs::write(paths::key_path(&paths2), b"short").unwrap();
        assert!(seal_text(&paths2, "k", "secret").is_err());
        assert_eq!(std::fs::read(paths::key_path(&paths2)).unwrap(), b"short");
    }

    #[test]
    fn byte_sealing_handles_binary_payloads() {
        let (_dir, paths) = profile();
        let payload = [0u8, 1, 2, 255, 254];
        let sealed = seal_bytes(&paths, "blob", &payload).unwrap();
        assert_eq!(open_bytes(&paths, "blob", &sealed).unwrap(), payload);
    }
}
