//! Short-lived proxy route fences for jobs which publish after network I/O.
//!
//! App proxy saves and publication share a lock. An in-flight job may never
//! become current again merely because the user switched A -> B -> A. The
//! generation is process-local: no outstanding HTTP request survives Core
//! restart. The actual config and resolved route are also rechecked, including
//! referenced proxy sessions and credentials. No resolved secret is persisted.

use super::{AppProxyConfig, resolve_strict_with_db};
use crate::vault::Vault;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, Weak};

type Revisions = HashMap<PathBuf, u64>;
static REVISIONS: LazyLock<Mutex<Revisions>> = LazyLock::new(Mutex::default);

pub(super) fn with_config_write<T>(
    path: &Path,
    write: impl FnOnce() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut revisions = REVISIONS
        .lock()
        .map_err(|_| std::io::Error::other("Application proxy revision unavailable"))?;
    let revision = revisions.entry(path.to_path_buf()).or_default();
    // Even a failed write can have partially changed the file. Invalidate
    // outstanding observations before attempting the write.
    *revision = revision
        .checked_add(1)
        .ok_or_else(|| std::io::Error::other("Application proxy revision exhausted"))?;
    write()
}

pub(crate) struct SettingsProxySnapshot {
    path: PathBuf,
    revision: u64,
    config: AppProxyConfig,
    resolved_url: Option<String>,
    db_path: Option<PathBuf>,
    vault: Weak<Vault>,
}

/// Kept alive through the actual publication transaction (not just through
/// the preceding comparison). Never hold it during network I/O.
pub(crate) struct CurrentSettingsProxyRoute {
    _revisions: MutexGuard<'static, Revisions>,
}

fn resolve_url(
    config: &AppProxyConfig,
    db_path: Option<&Path>,
    vault: &Weak<Vault>,
) -> Result<Option<String>, String> {
    let db = if config.enabled && config.mode == "session" {
        Some(
            rusqlite::Connection::open_with_flags(
                db_path.ok_or("Proxy session database unavailable")?,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map_err(|_| "Proxy session database unavailable")?,
        )
    } else {
        None
    };
    let vault = vault.upgrade();
    Ok(resolve_strict_with_db(config, db.as_ref(), vault.as_deref())?.map(|p| p.to_url()))
}

impl SettingsProxySnapshot {
    pub(crate) fn capture(
        path: PathBuf,
        db_path: Option<PathBuf>,
        vault: Weak<Vault>,
    ) -> Result<Self, String> {
        let revisions = REVISIONS
            .lock()
            .map_err(|_| "Application proxy revision unavailable")?;
        let revision = revisions.get(&path).copied().unwrap_or_default();
        let config = AppProxyConfig::load_strict(&path)?;
        let resolved_url = resolve_url(&config, db_path.as_deref(), &vault)?;
        Ok(Self {
            path,
            revision,
            config,
            resolved_url,
            db_path,
            vault,
        })
    }

    pub(crate) fn resolved_url(&self) -> Option<String> {
        self.resolved_url.clone()
    }

    pub(crate) fn lock_current(&self) -> Result<CurrentSettingsProxyRoute, String> {
        let revisions = REVISIONS
            .lock()
            .map_err(|_| "Application proxy revision unavailable")?;
        if revisions.get(&self.path).copied().unwrap_or_default() != self.revision
            || AppProxyConfig::load_strict(&self.path)? != self.config
            || resolve_url(&self.config, self.db_path.as_deref(), &self.vault)? != self.resolved_url
        {
            return Err("Application proxy changed".into());
        }
        Ok(CurrentSettingsProxyRoute {
            _revisions: revisions,
        })
    }
}
