//! Native user-selected recovery files are independent from app backups.
//! The outer password codec is shared. The inner domain is mandatory.
use super::*;
use crate::backup::crypto::{BACKUP_ENC_MAGIC, decrypt_payload, encrypt_payload};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tauri_plugin_dialog::DialogExt;

const DOMAIN: &str = "Taomni shared storage v2\n";
const LIMIT: u64 = 4096;

fn seal(key: &Recovery, passphrase: &str) -> Result<Vec<u8>> {
    if passphrase.trim().chars().count() < 12 {
        return Err("INVALID_INPUT".into());
    }
    let plaintext = Zeroizing::new(format!("{DOMAIN}{}", key.code().as_str()));
    encrypt_payload(plaintext.as_bytes(), passphrase).map_err(|_| "INTEGRITY".into())
}
fn read(path: &Path, passphrase: &str) -> Result<Recovery> {
    let info = path.symlink_metadata().map_err(|_| "LOCAL_IO")?;
    if !info.is_file() || info.len() > LIMIT {
        return Err("INVALID_INPUT".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| "LOCAL_IO")?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "LOCAL_IO")?;
    if bytes.len() as u64 > LIMIT || !bytes.starts_with(BACKUP_ENC_MAGIC) {
        return Err("INVALID_INPUT".into());
    }
    let clear =
        Zeroizing::new(decrypt_payload(&bytes, passphrase).map_err(|_| "WRONG_PASSPHRASE")?);
    let code = std::str::from_utf8(&clear)
        .ok()
        .and_then(|s| s.strip_prefix(DOMAIN))
        .ok_or("INVALID_INPUT")?;
    Recovery::parse(code)
}
fn stage(path: &Path, key: &Recovery, passphrase: &str) -> Result<tempfile::NamedTempFile> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("INVALID_INPUT")?)
        .map_err(|_| "LOCAL_IO")?;
    tmp.write_all(&seal(key, passphrase)?)
        .map_err(|_| "LOCAL_IO")?;
    tmp.as_file().sync_all().map_err(|_| "LOCAL_IO")?;
    if read(tmp.path(), passphrase)?.code() != key.code() {
        return Err("INTEGRITY".into());
    }
    Ok(tmp)
}
impl Access<'_> {
    async fn select_file(&self, save: bool, password: &str) -> Result<(PathBuf, Check)> {
        let before = self.recheck(password).await?;
        let window = self.window.clone();
        self.ctx.report("choosing", 0, None);
        let path = tauri::async_runtime::spawn_blocking(move || {
            let picker = window.dialog().file().set_parent(&window);
            let file = if save {
                picker
                    .set_title("Save as")
                    .set_file_name("Taomni-recovery.taokey")
                    .blocking_save_file()
            } else {
                picker.set_title("Select file to open").blocking_pick_file()
            };
            file.ok_or("CANCELLED")?
                .into_path()
                .map_err(|_| "INVALID_INPUT")
        })
        .await
        .map_err(|_| "LOCAL_IO")??;
        super::super::files::allowed(self.app, &path, save).map_err(|e| e.to_string())?;
        // Native choosers take focus. Invalidate the old proof and verify the
        // original window, session, deadline and password again on return.
        for _ in 0..25 {
            if self.window.is_focused().unwrap_or(false) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let mut after = self.recheck(password).await?;
        if before.session != after.session {
            return Err("AUTH_EXPIRED".into());
        }
        after.deadline = before.deadline;
        self.check(&after)?;
        Ok((path, after))
    }
    pub(super) async fn read_file(
        &self,
        password: &str,
        passphrase: Zeroizing<String>,
    ) -> Result<Recovery> {
        let (path, auth) = self.select_file(false, password).await?;
        let key = tauri::async_runtime::spawn_blocking(move || read(&path, &passphrase))
            .await
            .map_err(|_| "LOCAL_IO")??;
        self.check(&auth)?;
        Ok(key)
    }
    pub(super) async fn export_file(
        &self,
        settings: &Settings,
        id: Uuid,
        password: Zeroizing<String>,
        passphrase: Zeroizing<String>,
    ) -> Result<Value> {
        let local = self.enrolled(settings, id)?;
        if !local.bound() {
            return Err("NOT_FOUND".into());
        }
        if passphrase == password || passphrase.trim().chars().count() < 12 {
            return Err("INVALID_INPUT".into());
        }
        let (path, auth) = self.select_file(true, &password).await?;
        let key = secrets::unlock(self.app, self.profile, &local)
            .await?
            .recovery()?;
        if key.id != id || key.generation != local.generation {
            return Err("KEY_REQUIRED".into());
        }
        let (tmp, path) = tauri::async_runtime::spawn_blocking(move || {
            stage(&path, &key, &passphrase).map(|tmp| (tmp, path))
        })
        .await
        .map_err(|_| "LOCAL_IO")??;
        self.check(&auth)?;
        tmp.persist_noclobber(path).map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                "NAME_CONFLICT"
            } else {
                "LOCAL_IO"
            }
        })?;
        Ok(json!({"verified":true}))
    }
}

#[test]
fn offline_backup_requires_the_right_passphrase_domain_and_intact_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recover.taokey");
    let key = Recovery::generate().unwrap();
    let pass = "separate recovery passphrase";
    assert!(seal(&key, "short").is_err());
    stage(&path, &key, pass)
        .unwrap()
        .persist_noclobber(&path)
        .unwrap();
    assert!(read(&path, pass).unwrap().code() == key.code());
    assert!(read(&path, "unrelated secret").is_err());
    let mut bytes = std::fs::read(&path).unwrap();
    assert!(!bytes.windows(4).any(|w| w == b"TS2-"));
    bytes.pop();
    std::fs::write(&path, &bytes).unwrap();
    assert!(read(&path, pass).is_err());
    std::fs::write(&path, encrypt_payload(key.code().as_bytes(), pass).unwrap()).unwrap();
    assert!(read(&path, pass).is_err());
}
