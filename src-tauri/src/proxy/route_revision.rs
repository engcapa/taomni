//! Short-lived proxy route fences for jobs which publish after network I/O.
//!
//! App proxy saves and publication share a lock. An in-flight job may never
//! become current again merely because the user switched A -> B -> A. The
//! generation is process-local: no outstanding HTTP request survives Core
//! restart. The actual config and resolved route are also rechecked, including
//! referenced proxy sessions and credentials. No resolved secret is persisted.

use super::{AppProxyConfig, resolve_strict_with_db, session_proxy_config};
use crate::runtime::sqlite_revision::{SqlitePublication, SqliteRevision};
use crate::vault::{Vault, VaultRoutePublication, VaultRouteRevision};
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
    session_revision: Option<SqliteRevision>,
    credential_revision: Option<VaultRouteRevision>,
}

/// Kept alive through the actual publication transaction (not just through
/// the preceding comparison). Never hold it during network I/O.
pub(crate) struct CurrentSettingsProxyRoute<'a> {
    _revisions: MutexGuard<'static, Revisions>,
    _session: Option<SqlitePublication<'a>>,
    _credential: Option<VaultRoutePublication<'a>>,
}

fn resolve_url(
    config: &AppProxyConfig,
    db_path: Option<&Path>,
    vault: &Weak<Vault>,
) -> Result<Option<String>, String> {
    let db = if config.enabled && config.mode == "session" {
        let db = rusqlite::Connection::open_with_flags(
            db_path.ok_or("Proxy session database unavailable")?,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|_| "Proxy session database unavailable")?;
        db.busy_timeout(std::time::Duration::ZERO)
            .map_err(|_| "Proxy session database unavailable")?;
        Some(db)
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
        let (revision, config) = {
            let revisions = REVISIONS
                .lock()
                .map_err(|_| "Application proxy revision unavailable")?;
            (
                revisions.get(&path).copied().unwrap_or_default(),
                AppProxyConfig::load_strict(&path)?,
            )
        };
        let session_revision = if config.enabled && config.mode == "session" {
            Some(SqliteRevision::observe(
                db_path
                    .as_deref()
                    .ok_or("Proxy session database unavailable")?,
            )?)
        } else {
            None
        };
        let password_ref = if let Some(session) = &session_revision {
            session.read(|conn| {
                session_proxy_config(conn, config.session_id.trim()).map(|c| c.password_ref)
            })?
        } else {
            config.password_ref.clone()
        };
        let credential_revision = if config.enabled && !password_ref.is_empty() {
            let owner = vault
                .upgrade()
                .ok_or("Proxy password vault is unavailable")?;
            Some(owner.observe_route_revision()?)
        } else {
            None
        };
        let resolved_url = resolve_url(&config, db_path.as_deref(), &vault)?;
        if let Some(session) = &session_revision {
            session.check_current()?;
        }
        if let Some(credential) = &credential_revision {
            credential.check_current()?;
        }
        let revisions = REVISIONS
            .lock()
            .map_err(|_| "Application proxy revision unavailable")?;
        if revisions.get(&path).copied().unwrap_or_default() != revision
            || AppProxyConfig::load_strict(&path)? != config
        {
            return Err("Application proxy changed".into());
        }
        Ok(Self {
            path,
            revision,
            config,
            resolved_url,
            db_path,
            vault,
            session_revision,
            credential_revision,
        })
    }

    pub(crate) fn resolved_url(&self) -> Option<String> {
        self.resolved_url.clone()
    }

    pub(crate) fn lock_current(&self) -> Result<CurrentSettingsProxyRoute<'_>, String> {
        self.lock_sources(None)
    }

    /// A consumer already observing the same Core session and Vault DBs
    /// must take just one reservation per DB. Both original observations
    /// must still be current, including changes before proxy resolution.
    pub(crate) fn lock_with_sources<'a>(
        &'a self,
        credential: &'a VaultRouteRevision,
        session: &'a SqliteRevision,
    ) -> Result<CurrentSettingsProxyRoute<'a>, String> {
        self.lock_sources(Some((credential, session)))
    }

    fn lock_sources<'a>(
        &'a self,
        sources: Option<(&'a VaultRouteRevision, &'a SqliteRevision)>,
    ) -> Result<CurrentSettingsProxyRoute<'a>, String> {
        // Resolve before taking any new source reservation or Settings gate.
        // No more Vault/Core DB accesses once the nonblocking reservations
        // are held. A real SQLite write (even an ABA) changes data_version.
        let current_url = resolve_url(&self.config, self.db_path.as_deref(), &self.vault)?;
        let credential = sources
            .map(|(v, _)| v)
            .or(self.credential_revision.as_ref())
            .map(VaultRouteRevision::lock_current)
            .transpose()?;
        let session = sources
            .map(|(_, s)| s)
            .or(self.session_revision.as_ref())
            .map(SqliteRevision::lock_current)
            .transpose()?;
        if sources.is_some() {
            if let Some(v) = &self.credential_revision {
                v.check_current()?;
            }
            if let Some(s) = &self.session_revision {
                s.check_current()?;
            }
        }
        let revisions = REVISIONS
            .lock()
            .map_err(|_| "Application proxy revision unavailable")?;
        if revisions.get(&self.path).copied().unwrap_or_default() != self.revision
            || AppProxyConfig::load_strict(&self.path)? != self.config
            || current_url != self.resolved_url
        {
            return Err("Application proxy changed".into());
        }
        Ok(CurrentSettingsProxyRoute {
            _revisions: revisions,
            _session: session,
            _credential: credential,
        })
    }
}
