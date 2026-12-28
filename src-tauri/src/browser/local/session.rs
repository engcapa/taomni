//! Local HTML grant and resource-session service.
//!
//! Every `LocalService` is one browser profile scope. Tabs are keyed by the
//! trusted caller's `tab_id` and owners are window labels; each open, reload
//! or network toggle rotates the resource token and advances the document
//! generation, so stale capability URLs stop working immediately. At most
//! 256 preview tab sessions may be active per profile.
mod projects;
use super::grant::{self, LocalGrant, LocalGrantSummary, LocalSource};
use super::runtime::{LocalOpened, LocalSession, opened_from_session};
use super::transport::Network;
use crate::browser::model::{BrowserError, BrowserLocalGrant, Caps, ErrorCode};
use crate::browser::network::EgressMode;
use crate::proxy::{AppProxyConfig, ResolvedProxy};
use crate::runtime::paths::ProfilePaths;
use crate::viewer::local_html::access::{GrantRequest, new_token};
use crate::viewer::local_html::service::{Profile, Registry, Scope};
use crate::viewer::local_html::sessions::OwnershipError;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

const GRANT_TTL: Duration = Duration::from_millis(grant::GRANT_TTL_MS);
const MAX_ID_LEN: usize = 128;
const PROXY_MODES: [&str; 3] = ["app", "custom", "none"];

type ServiceInner = Profile<LocalSession>;
static REGISTRY: LazyLock<Arc<Registry<LocalSession>>> = LazyLock::new(Default::default);

/// Legacy projection and network policy for a Core-managed profile.
pub struct LocalService {
    scope: Scope<LocalSession>,
    paths: ProfilePaths,
    grant_ttl: Duration,
}

impl LocalService {
    pub fn new(paths: ProfilePaths) -> Self {
        Self::with_grant_ttl(paths, GRANT_TTL)
    }

    fn with_grant_ttl(paths: ProfilePaths, grant_ttl: Duration) -> Self {
        Self {
            scope: REGISTRY.scope(),
            paths,
            grant_ttl,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_grant_ttl(paths: ProfilePaths, ttl: Duration) -> Self {
        Self::with_grant_ttl(paths, ttl)
    }

    #[allow(dead_code)]
    pub fn paths(&self) -> &ProfilePaths {
        &self.paths
    }

    #[cfg(test)]
    pub(crate) fn active_tabs(&self) -> usize {
        self.scope
            .active()
            .map_or(0, |profile| profile.sessions.len())
    }

    /// Issue a one-time short-lived grant for a real regular HTML file.
    pub fn grant(
        &self,
        path: &str,
        source: &str,
        read_only_reason: Option<&str>,
        owner_window: &str,
        profile_generation: &str,
        request_id: Option<&str>,
    ) -> Result<BrowserLocalGrant, BrowserError> {
        self.grant_if(
            path,
            source,
            read_only_reason,
            owner_window,
            profile_generation,
            request_id,
            None,
        )
    }
    pub(crate) fn grant_if(
        &self,
        path: &str,
        source: &str,
        read_only_reason: Option<&str>,
        owner_window: &str,
        profile_generation: &str,
        request_id: Option<&str>,
        expected_file: Option<&str>,
    ) -> Result<BrowserLocalGrant, BrowserError> {
        let summary = self.scope.authorize(
            GrantRequest {
                path,
                source,
                read_only_reason,
                owner_window,
                profile_generation,
                request_id,
                expected_file,
            },
            self.grant_ttl,
        )?;
        Ok(BrowserLocalGrant {
            grant_id: summary.grant_id,
            path: summary.path,
            name: summary.name,
            source: summary.source,
            read_only_reason: summary.read_only_reason,
            expires_at: summary.expires_at,
        })
    }

    /// Inspect a pending grant without consuming it (used by Core to dedupe
    /// against existing local tabs before consuming).
    pub fn peek_grant(
        &self,
        grant_id: &str,
        owner_window: &str,
    ) -> Result<LocalGrantSummary, BrowserError> {
        self.scope
            .peek_grant(grant_id, owner_window)
            .map_err(Into::into)
    }

    /// Move, rather than recreate, the original attachment capability. Preserve
    /// its identity, root, expiry and generation; rotate the token and change
    /// only the owner. The receiving shell still verifies the file on consume.
    pub(crate) fn transfer_attachment_grant(
        &self,
        id: &str,
        caller: &str,
        target: &str,
        request_id: &str,
    ) -> Result<String, BrowserError> {
        grant::validate_owner_window(target)?;
        if !caller.starts_with("plugin-") || !crate::browser::commands::control_shell_label(target)
        {
            return Err(grant::policy("attachment-handoff-only"));
        }
        let mut inner = self.scope.active()?;
        let ServiceInner {
            grants, sessions, ..
        } = &mut *inner;
        grants
            .transfer_attachment(
                id,
                caller,
                target,
                request_id,
                sessions.profile_generation(),
                Instant::now(),
                new_token,
            )
            .map_err(Into::into)
    }

    /// Consume the one-time grant and re-validate the real file identity.
    pub fn consume_grant(
        &self,
        grant_id: &str,
        owner_window: &str,
    ) -> Result<LocalGrant, BrowserError> {
        self.scope
            .consume_grant(grant_id, owner_window)
            .map_err(Into::into)
    }

    /// Consume the grant into a tab resource session (or rebuild an existing
    /// tab's session on restore/reopen with a fresh token and generation).
    pub fn open(
        &self,
        tab_id: &str,
        owner_window: &str,
        grant_value: LocalGrant,
        allow_network: bool,
        allow_scripts: bool,
        proxy_mode: &str,
        proxy: Option<ResolvedProxy>,
    ) -> Result<LocalOpened, BrowserError> {
        validate_tab_id(tab_id)?;
        grant::validate_owner_window(owner_window)?;
        validate_proxy_mode(proxy_mode)?;
        let grant = grant_value.revalidate(owner_window)?;
        let network = network_for(allow_network, proxy.as_ref())?;
        let mut inner = self.scope.active()?;
        let project = match grant.project_entry() {
            Some((path, identity)) => super::project::remembered_for(&self.paths, path, identity)?,
            None => None,
        };
        let document = inner.open_document(tab_id, grant, project, allow_scripts)?;
        let session = Arc::new(LocalSession {
            document,
            allow_network,
            proxy_mode: proxy_mode.to_string(),
            network,
        });
        let old = inner.install(tab_id, session.clone());
        drop(inner);
        if let Some(old) = old {
            old.cancel_network();
        }
        Ok(opened_from_session(&session))
    }

    /// Re-read the saved disk version: rotate token, advance generation, update
    /// the recorded file identity. Missing/symlinked/oversized entries fail.
    pub fn reload(
        &self,
        tab_id: &str,
        owner_window: &str,
        allow_network: bool,
        allow_scripts: bool,
        proxy_mode: &str,
        proxy: Option<ResolvedProxy>,
    ) -> Result<LocalOpened, BrowserError> {
        validate_tab_id(tab_id)?;
        grant::validate_owner_window(owner_window)?;
        validate_proxy_mode(proxy_mode)?;
        let mut inner = self.scope.active()?;
        let existing = current_tab(&inner, tab_id, owner_window)?;
        let document = existing
            .document
            .reload(next_generation(&mut inner), allow_scripts)?;
        let network = network_for(allow_network, proxy.as_ref())?;
        let session = Arc::new(LocalSession {
            document,
            allow_network,
            proxy_mode: proxy_mode.to_string(),
            network,
        });
        let old = inner.install(tab_id, session.clone());
        drop(inner);
        if let Some(old) = old {
            old.cancel_network();
        }
        Ok(opened_from_session(&session))
    }

    /// Enable or revoke network access for one tab: rotate token, cancel the
    /// old transport and refresh while keeping scripts settings and identity.
    pub fn set_network(
        &self,
        tab_id: &str,
        owner_window: &str,
        allow_network: bool,
        proxy_mode: &str,
        proxy: Option<ResolvedProxy>,
    ) -> Result<LocalOpened, BrowserError> {
        validate_tab_id(tab_id)?;
        grant::validate_owner_window(owner_window)?;
        validate_proxy_mode(proxy_mode)?;
        let mut inner = self.scope.active()?;
        let existing = current_tab(&inner, tab_id, owner_window)?;
        let network = network_for(allow_network, proxy.as_ref())?;
        let session = Arc::new(LocalSession {
            document: existing
                .document
                .rotate(next_generation(&mut inner), existing.document.root.clone()),
            allow_network,
            proxy_mode: proxy_mode.to_string(),
            network,
        });
        let old = inner.install(tab_id, session.clone());
        drop(inner);
        if let Some(old) = old {
            old.cancel_network();
        }
        Ok(opened_from_session(&session))
    }

    /// Close one tab session. Missing tabs are already closed; a different
    /// owner window cannot close someone else's session.
    pub fn close_tab(&self, tab_id: &str, owner_window: &str) -> Result<(), BrowserError> {
        validate_tab_id(tab_id)?;
        grant::validate_owner_window(owner_window)?;
        self.scope
            .close_document(tab_id, owner_window)
            .map_err(stale_owner)
    }

    /// Remove every outstanding Mail-owned handoff and live read-only token
    /// in this physical identity. Other modules, identities, and ordinary
    /// local documents are unaffected.
    pub(crate) fn revoke_mail(&self) {
        self.scope.revoke_source(LocalSource::MailAttachment);
    }

    /// Window destroyed: drop every session and pending grant owned by it.
    pub fn close_window(&self, window_label: &str) -> usize {
        self.scope.close_window(window_label)
    }

    #[allow(dead_code)]
    pub fn on_owner_window_closed(&self, window_label: &str) -> usize {
        self.close_window(window_label)
    }

    /// Revoke all sessions, transports and grants for this service (lock,
    /// restore, permission tightening or explicit teardown).
    pub fn invalidate_all(&self) -> usize {
        self.scope.invalidate_all()
    }

    #[allow(dead_code)]
    pub fn clear_all(&self) {
        let _ = self.invalidate_all();
    }

    #[allow(dead_code)]
    pub fn prepare_exit(&self) -> usize {
        self.invalidate_all()
    }

    #[allow(dead_code)]
    pub fn shutdown(&self) {
        let _ = self.invalidate_all();
    }

    /// Vault lock: credential-backed transports must stop; the user retries
    /// after unlock. Invalidate the preview generations so no stale token or
    /// proxy-bearing transport survives.
    #[allow(dead_code)]
    pub fn on_vault_locked(&self) -> usize {
        self.invalidate_all()
    }
}

/// Process-wide teardown invoked before temporary viewer dirs are removed.
pub fn shutdown() {
    REGISTRY.shutdown();
}

pub(crate) fn lookup_token(token: &str) -> Option<Arc<LocalSession>> {
    REGISTRY.lookup(token)
}

/// Convenience wrapper matching Core's preferred phrasing for local HTML
/// egress resolution; delegates to `browser::network::resolve_egress`.
#[allow(dead_code)]
pub fn resolve_local_proxy(
    mode: &str,
    custom: &AppProxyConfig,
    app_proxy_path: &std::path::Path,
    db: Option<&rusqlite::Connection>,
    vault: Option<&crate::vault::Vault>,
) -> Result<crate::browser::network::ResolvedEgress, BrowserError> {
    let mode = EgressMode::parse(mode)?;
    crate::browser::network::resolve_egress(mode, custom, app_proxy_path, db, vault)
}

/// Local preview capabilities for Core snapshots: available without any
/// native web engine because local files render in a sandboxed iframe.
#[allow(dead_code)]
pub fn local_caps() -> Caps {
    Caps {
        isolated: true,
        routes: vec!["app".into(), "custom".into(), "none".into()],
        persistent_sites: false,
        live_move: false,
        find: false,
        download_kinds: Vec::new(),
        engine: "local-preview".into(),
        limitations: Vec::new(),
        capabilities: Vec::new(),
    }
}

fn validate_tab_id(tab_id: &str) -> Result<(), BrowserError> {
    if tab_id.is_empty() || tab_id.len() > MAX_ID_LEN || tab_id.chars().any(char::is_control) {
        return Err(grant::policy("invalid-tab"));
    }
    Ok(())
}

fn validate_proxy_mode(mode: &str) -> Result<(), BrowserError> {
    if PROXY_MODES.contains(&mode) {
        Ok(())
    } else {
        Err(BrowserError::new(ErrorCode::ProxyFailed, false).detail("proxy-mode"))
    }
}

fn network_for(
    allow_network: bool,
    proxy: Option<&ResolvedProxy>,
) -> Result<Option<Network>, BrowserError> {
    if !allow_network {
        return Ok(None);
    }
    Network::new(proxy).map(Some).map_err(|error| {
        let detail = if error.contains("Invalid preview proxy") {
            "proxy-url"
        } else {
            "proxy-client"
        };
        BrowserError::new(ErrorCode::ProxyFailed, true).detail(detail)
    })
}

fn stale_owner(error: OwnershipError) -> BrowserError {
    grant::stale(match error {
        OwnershipError::Unknown => "tab-unknown",
        OwnershipError::Owner => "tab-owner",
        OwnershipError::Generation => "tab-generation",
    })
}

fn current_tab(
    inner: &ServiceInner,
    tab_id: &str,
    owner_window: &str,
) -> Result<Arc<LocalSession>, BrowserError> {
    inner
        .sessions
        .current(tab_id, owner_window)
        .map_err(stale_owner)
}

fn next_generation(inner: &mut ServiceInner) -> u64 {
    inner.sessions.next_generation()
}
