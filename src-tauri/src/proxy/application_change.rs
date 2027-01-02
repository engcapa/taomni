//! Core application-proxy transaction: staged credentials are kept only
//! after the approved configuration write succeeds. Consumers never own the
//! credential materialization or the persistence mechanism.
use super::{
    AppProxyConfig,
    editor::{Planned, writes::Writes},
};
use crate::vault::Vault;
use std::{
    io::{self, Write},
    path::Path,
};

pub(super) fn commit_planned(
    vault: &Vault,
    planned: Planned,
    publish: impl FnOnce(&AppProxyConfig) -> Result<bool, String>,
) -> Result<bool, String> {
    let mut writes = Writes::application(vault, planned.secret)?;
    let changed = publish(&planned.config)?;
    writes.keep();
    Ok(changed)
}

/// Publish a complete same-directory temporary file, never truncate the old
/// proxy document before its replacement is ready. Retry only the existing
/// bounded Windows sharing-violation policy with the same synced temporary.
pub(super) fn save_atomically(path: &Path, config: &AppProxyConfig) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let bytes = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    let mut pending = Some(file);
    crate::atomic_replace::retry(|| {
        match pending.take().expect("pending proxy file").persist(path) {
            Ok(_) => Ok(()),
            Err(error) => {
                pending = Some(error.file);
                Err(error.error)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::editor::Secret;
    use std::sync::{Arc, atomic::Ordering};
    use uuid::Uuid;
    use zeroize::Zeroizing;

    fn candidate() -> (Planned, Secret) {
        let secret = Secret {
            recipient: None,
            kept: Default::default(),
            id: Uuid::new_v4(),
            token: "synthetic-stage".into(),
            value: Arc::new(Zeroizing::new("fixture-only-password".into())),
        };
        let config = AppProxyConfig {
            enabled: true,
            host: "127.0.0.1".into(),
            password_ref: format!("vault:{}", secret.id),
            ..Default::default()
        };
        (
            Planned {
                config,
                secret: Some(secret.clone()),
            },
            secret,
        )
    }

    #[test]
    fn refused_publication_rolls_back_new_secret_and_preserves_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy.json");
        let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
        vault.init("proxy-fixture-master").unwrap();
        let old = AppProxyConfig::default();
        old.save(&path).unwrap();
        let previous = std::fs::read(&path).unwrap();
        let (planned, secret) = candidate();
        let reference = planned.config.password_ref.clone();
        let result = commit_planned(&vault, planned, |config| {
            assert!(vault.resolve(&config.password_ref).unwrap().is_some());
            Err("proxy-editor-stale".into())
        });
        assert_eq!(result.unwrap_err(), "proxy-editor-stale");
        assert_eq!(std::fs::read(&path).unwrap(), previous);
        assert!(!secret.kept.load(Ordering::Acquire));
        assert!(vault.resolve(&reference).is_err());
        assert_eq!(vault.status().unwrap().entry_count, 0);
    }

    #[test]
    fn successful_publication_keeps_only_the_referenced_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy.json");
        let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
        vault.init("proxy-fixture-master").unwrap();
        AppProxyConfig::default().save(&path).unwrap();
        let (planned, secret) = candidate();
        let expected = planned.config.clone();
        assert!(
            commit_planned(&vault, planned, |config| {
                config.save(&path).map_err(|e| e.to_string())?;
                Ok(true)
            })
            .unwrap()
        );
        assert_eq!(AppProxyConfig::load_strict(&path).unwrap(), expected);
        assert!(secret.kept.load(Ordering::Acquire));
        assert_eq!(vault.status().unwrap().entry_count, 1);
        assert_eq!(
            vault
                .resolve(&expected.password_ref)
                .unwrap()
                .unwrap()
                .as_str(),
            "fixture-only-password"
        );
        assert!(
            !std::fs::read_to_string(path)
                .unwrap()
                .contains("fixture-only-password")
        );
    }

    #[test]
    fn failed_reuse_of_a_committed_session_secret_cannot_roll_back_its_first_owner() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
        vault.init("proxy-fixture-master").unwrap();
        let (planned, secret) = candidate();
        let config = planned.config.clone();
        commit_planned(&vault, planned, |_| Ok(true)).unwrap();
        let second = Planned {
            config: config.clone(),
            secret: Some(secret.clone()),
        };
        let error =
            commit_planned(&vault, second, |_| Err("proxy-config-write".into())).unwrap_err();
        assert_eq!(error, "proxy-config-write");
        assert!(secret.kept.load(Ordering::Acquire));
        assert_eq!(vault.status().unwrap().entry_count, 1);
        assert_eq!(
            vault
                .resolve(&config.password_ref)
                .unwrap()
                .unwrap()
                .as_str(),
            "fixture-only-password"
        );
    }

    #[test]
    fn locked_vault_does_not_enter_publication() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
        vault.init("proxy-fixture-master").unwrap();
        vault.lock().unwrap();
        let (planned, secret) = candidate();
        let error = commit_planned(&vault, planned, |_| {
            panic!("locked staged secret cannot reach publication")
        })
        .unwrap_err();
        assert_eq!(error, "proxy-vault-write");
        assert!(!secret.kept.load(Ordering::Acquire));
        assert_eq!(vault.status().unwrap().entry_count, 0);
    }

    #[cfg(windows)]
    #[test]
    fn destination_sharing_denial_preserves_previous_file_and_rolls_back_secret() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy.json");
        let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
        vault.init("proxy-fixture-master").unwrap();
        let old = AppProxyConfig::default();
        old.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // Hold only this test's own file without write or delete sharing.
        let handle = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let (planned, secret) = candidate();
        assert!(
            commit_planned(&vault, planned, |config| {
                config.save(&path).map_err(|e| e.to_string())?;
                Ok(true)
            })
            .is_err()
        );
        drop(handle);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(AppProxyConfig::load_strict(&path).unwrap(), old);
        assert!(!secret.kept.load(Ordering::Acquire));
        assert_eq!(vault.status().unwrap().entry_count, 0);
    }
}
