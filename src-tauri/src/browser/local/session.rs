//! Local HTML grant and resource-session service.
//!
//! Every `LocalService` is one browser profile scope. Tabs are keyed by the
//! trusted caller's `tab_id` and owners are window labels; each open, reload
//! or network toggle rotates the resource token and advances the document
//! generation, so stale capability URLs stop working immediately. At most
//! 256 preview tab sessions may be active per profile.
mod projects;
use super::grant::{
    self, GrantRecord, LocalGrant, LocalGrantSummary, LocalSource, MAX_PENDING_GRANTS,
};
use super::runtime::{LocalOpened, LocalSession, build_root, opened_from_session, verify_entry};
use super::transport::Network;
use crate::browser::model::{BrowserError, BrowserLocalGrant, Caps, ErrorCode, MAX_LOCAL_PREVIEWS};
use crate::browser::network::EgressMode;
use crate::proxy::{AppProxyConfig, ResolvedProxy};
use crate::runtime::paths::ProfilePaths;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const GRANT_TTL: Duration = Duration::from_millis(grant::GRANT_TTL_MS);
const MAX_ID_LEN: usize = 128;
const PROXY_MODES: [&str; 3] = ["app", "custom", "none"];

#[derive(Default)]
struct ServiceInner {
    grants: HashMap<String, GrantRecord>,
    tabs: HashMap<String, Arc<LocalSession>>,
    profile_generation: Option<String>,
    next_document_generation: u64,
}

struct ServiceState {
    scope: u64,
    #[allow(dead_code)] // kept for Core diagnostics/introspection
    paths: ProfilePaths,
    grant_ttl: Duration,
    inner: Mutex<ServiceInner>,
}

#[derive(Default)]
struct Registry {
    next_scope: u64,
    services: HashMap<u64, Weak<ServiceState>>,
    tokens: HashMap<String, Arc<LocalSession>>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(|| Mutex::new(Registry::default()));

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|error| error.into_inner())
}

fn lock_inner(state: &ServiceState) -> MutexGuard<'_, ServiceInner> {
    state
        .inner
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn new_token() -> String {
    Uuid::new_v4().simple().to_string()
}

/// Handle returned from `open`, `reload` and `set_network`. Contains the
/// model `LocalPreview` plus the generation the service assigned.
/// Profile-scoped local HTML service used by Core.
pub struct LocalService {
    state: Arc<ServiceState>,
}

impl LocalService {
    pub fn new(paths: ProfilePaths) -> Self {
        Self::with_grant_ttl(paths, GRANT_TTL)
    }

    fn with_grant_ttl(paths: ProfilePaths, grant_ttl: Duration) -> Self {
        let mut reg = registry();
        reg.next_scope = reg.next_scope.saturating_add(1);
        let scope = reg.next_scope;
        reg.services.retain(|_, weak| weak.strong_count() > 0);
        let state = Arc::new(ServiceState {
            scope,
            paths,
            grant_ttl,
            inner: Mutex::new(ServiceInner::default()),
        });
        reg.services.insert(scope, Arc::downgrade(&state));
        drop(reg);
        Self { state }
    }

    #[cfg(test)]
    pub(crate) fn with_test_grant_ttl(paths: ProfilePaths, ttl: Duration) -> Self {
        Self::with_grant_ttl(paths, ttl)
    }

    #[allow(dead_code)]
    pub fn paths(&self) -> &ProfilePaths {
        &self.state.paths
    }

    #[cfg(test)]
    pub(crate) fn active_tabs(&self) -> usize {
        lock_inner(&self.state).tabs.len()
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
        grant::validate_owner_window(owner_window)?;
        grant::validate_generation(profile_generation)?;
        let source = LocalSource::parse(source)?;
        let mut read_only_reason = grant::validate_read_only_reason(read_only_reason)?;
        let request_id = grant::clean_request_id(request_id);
        // A detached signed plugin may hand off only a registered, read-only
        // HTML mail copy; it never obtains a browser lease or a directory root.
        if owner_window.starts_with("plugin-") {
            if source != LocalSource::MailAttachment || request_id.is_none() {
                return Err(grant::policy("attachment-handoff-only"));
            }
            read_only_reason.get_or_insert_with(|| "mail-attachment".into());
        }
        let entry = grant::validate_entry(path, source)?;
        if expected_file.is_some_and(|expected| entry.module_fingerprint() != expected) {
            return Err(grant::stale("module-file-changed"));
        }
        let grant_id = new_token();
        let ttl = self.state.grant_ttl;
        let expires_at = now_ms().saturating_add(ttl.as_millis() as u64);
        let record = GrantRecord {
            grant_id: grant_id.clone(),
            display_path: entry.display_path.clone(),
            canonical_path: entry.canonical_path,
            name: entry.name.clone(),
            source,
            read_only_reason: read_only_reason.clone(),
            owner_window: owner_window.to_string(),
            request_id,
            profile_generation: profile_generation.to_string(),
            identity: entry.identity,
            root: entry.root,
            expires_at,
            expires_at_instant: Instant::now() + ttl,
        };
        let mut cancelled = Vec::new();
        {
            let mut inner = lock_inner(&self.state);
            if inner.profile_generation.as_deref() != Some(profile_generation) {
                let mut reg = registry();
                cancelled = purge_locked(&mut inner, &mut reg);
                inner.profile_generation = Some(profile_generation.to_string());
            }
            evict_expired_locked(&mut inner);
            if inner.grants.len() >= MAX_PENDING_GRANTS {
                drop(inner);
                for session in &cancelled {
                    session.cancel_network();
                }
                return Err(grant::too_large("too-many-grants"));
            }
            inner.grants.insert(grant_id.clone(), record);
        }
        for session in &cancelled {
            session.cancel_network();
        }
        Ok(BrowserLocalGrant {
            grant_id,
            path: entry.display_path,
            name: entry.name,
            source: source.as_str().into(),
            read_only_reason,
            expires_at,
        })
    }

    /// Inspect a pending grant without consuming it (used by Core to dedupe
    /// against existing local tabs before consuming).
    pub fn peek_grant(
        &self,
        grant_id: &str,
        owner_window: &str,
    ) -> Result<LocalGrantSummary, BrowserError> {
        grant::validate_owner_window(owner_window)?;
        let inner = lock_inner(&self.state);
        let Some(record) = inner.grants.get(grant_id) else {
            return Err(grant::stale("grant-unknown"));
        };
        if record.owner_window != owner_window {
            return Err(grant::stale("grant-owner"));
        }
        if Instant::now() >= record.expires_at_instant {
            return Err(grant::stale("grant-expired"));
        }
        if inner.profile_generation.as_deref() != Some(record.profile_generation.as_str()) {
            return Err(grant::stale("grant-generation"));
        }
        Ok(record.summary())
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
        let mut inner = lock_inner(&self.state);
        let record = inner
            .grants
            .get(id)
            .ok_or_else(|| grant::stale("grant-unknown"))?;
        if record.owner_window != caller
            || record.source != LocalSource::MailAttachment
            || record.request_id.as_deref() != Some(request_id)
            || record.read_only_reason.is_none()
        {
            return Err(grant::policy("attachment-handoff-only"));
        }
        if Instant::now() >= record.expires_at_instant
            || inner.profile_generation.as_deref() != Some(record.profile_generation.as_str())
        {
            return Err(grant::stale("grant-expired"));
        }
        let mut record = inner.grants.remove(id).expect("checked grant exists");
        let token = new_token();
        record.grant_id = token.clone();
        record.owner_window = target.to_string();
        inner.grants.insert(token.clone(), record);
        Ok(token)
    }

    /// Consume the one-time grant and re-validate the real file identity.
    pub fn consume_grant(
        &self,
        grant_id: &str,
        owner_window: &str,
    ) -> Result<LocalGrant, BrowserError> {
        grant::validate_owner_window(owner_window)?;
        let record = {
            let mut inner = lock_inner(&self.state);
            let Some(record) = inner.grants.get(grant_id) else {
                return Err(grant::stale("grant-unknown"));
            };
            // A different owner window cannot burn or consume another window's
            // grant; the rightful caller can still consume it once.
            if record.owner_window != owner_window {
                return Err(grant::stale("grant-owner"));
            }
            if Instant::now() >= record.expires_at_instant {
                inner.grants.remove(grant_id);
                return Err(grant::stale("grant-expired"));
            }
            if inner.profile_generation.as_deref() != Some(record.profile_generation.as_str()) {
                return Err(grant::stale("grant-generation"));
            }
            inner.grants.remove(grant_id).expect("checked grant exists")
        };
        let root = build_root(&record)?;
        verify_entry(&root, &record.name, Some(&record.identity))?;
        Ok(LocalGrant {
            record,
            root: Arc::new(root),
        })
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
        let record = grant_value.record;
        if record.owner_window != owner_window {
            return Err(grant::stale("grant-owner"));
        }
        let entry_identity = verify_entry(&grant_value.root, &record.name, Some(&record.identity))?;
        let network = network_for(allow_network, proxy.as_ref())?;
        let mut inner = lock_inner(&self.state);
        if inner.profile_generation.as_deref() != Some(record.profile_generation.as_str()) {
            return Err(grant::stale("grant-generation"));
        }
        let replacing = inner.tabs.contains_key(tab_id);
        if !replacing && inner.tabs.len() >= MAX_LOCAL_PREVIEWS {
            return Err(BrowserError::new(ErrorCode::TooLarge, true).detail("too-many-previews"));
        }
        let document_generation = next_generation(&mut inner);
        let token = new_token();
        let nonce = new_token();
        let project = if record.source.is_temp() {
            None
        } else {
            super::project::remembered_for(
                &self.state.paths,
                &record.canonical_path,
                &entry_identity,
            )?
        };
        let root = project
            .map(Arc::new)
            .unwrap_or_else(|| grant_value.root.clone());
        let session = Arc::new(LocalSession {
            token: token.clone(),
            tab_id: tab_id.to_string(),
            owner_window: owner_window.to_string(),
            profile_generation: record.profile_generation,
            document_generation,
            entry_path: record.canonical_path,
            associated: Default::default(),
            entry_name: record.name,
            entry_display: record.display_path,
            entry_identity,
            base_root: grant_value.root,
            root,
            source: record.source,
            read_only_reason: record.read_only_reason,
            allow_network,
            allow_scripts,
            proxy_mode: proxy_mode.to_string(),
            nonce,
            network,
        });
        let mut reg = registry();
        let old = inner.tabs.insert(tab_id.to_string(), session.clone());
        if let Some(old) = &old {
            reg.tokens.remove(&old.token);
        }
        reg.tokens.insert(token, session.clone());
        drop(reg);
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
        let mut inner = lock_inner(&self.state);
        let existing = current_tab(&inner, tab_id, owner_window)?;
        let entry_identity = verify_entry(&existing.root, &existing.entry_name, None)?;
        let network = network_for(allow_network, proxy.as_ref())?;
        let document_generation = next_generation(&mut inner);
        let session = Arc::new(LocalSession {
            token: new_token(),
            tab_id: tab_id.to_string(),
            owner_window: owner_window.to_string(),
            profile_generation: existing.profile_generation.clone(),
            document_generation,
            entry_path: existing.entry_path.clone(),
            associated: Default::default(),
            entry_name: existing.entry_name.clone(),
            entry_display: existing.entry_display.clone(),
            entry_identity,
            base_root: existing.base_root.clone(),
            root: existing.root.clone(),
            source: existing.source,
            read_only_reason: existing.read_only_reason.clone(),
            allow_network,
            allow_scripts,
            proxy_mode: proxy_mode.to_string(),
            nonce: new_token(),
            network,
        });
        let old = install_session(&mut inner, tab_id, session.clone());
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
        let mut inner = lock_inner(&self.state);
        let existing = current_tab(&inner, tab_id, owner_window)?;
        let network = network_for(allow_network, proxy.as_ref())?;
        let document_generation = next_generation(&mut inner);
        let session = Arc::new(LocalSession {
            token: new_token(),
            tab_id: tab_id.to_string(),
            owner_window: owner_window.to_string(),
            profile_generation: existing.profile_generation.clone(),
            document_generation,
            entry_path: existing.entry_path.clone(),
            associated: Default::default(),
            entry_name: existing.entry_name.clone(),
            entry_display: existing.entry_display.clone(),
            entry_identity: existing.entry_identity.clone(),
            base_root: existing.base_root.clone(),
            root: existing.root.clone(),
            source: existing.source,
            read_only_reason: existing.read_only_reason.clone(),
            allow_network,
            allow_scripts: existing.allow_scripts,
            proxy_mode: proxy_mode.to_string(),
            nonce: new_token(),
            network,
        });
        let old = install_session(&mut inner, tab_id, session.clone());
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
        let mut inner = lock_inner(&self.state);
        let Some(existing) = inner.tabs.get(tab_id).cloned() else {
            return Ok(());
        };
        if existing.owner_window != owner_window {
            return Err(grant::stale("tab-owner"));
        }
        inner.tabs.remove(tab_id);
        registry().tokens.remove(&existing.token);
        drop(inner);
        existing.cancel_network();
        Ok(())
    }

    /// Remove every outstanding Mail-owned handoff and live read-only token
    /// in this physical identity. Other modules, identities, and ordinary
    /// local documents are unaffected.
    pub(crate) fn revoke_mail(&self) {
        let mut i = lock_inner(&self.state);
        i.grants
            .retain(|_, g| g.source != LocalSource::MailAttachment);
        let removed = i
            .tabs
            .values()
            .filter(|v| v.source == LocalSource::MailAttachment)
            .cloned()
            .collect::<Vec<_>>();
        let mut reg = registry();
        for s in &removed {
            i.tabs.remove(&s.tab_id);
            reg.tokens.remove(&s.token);
        }
        drop(reg);
        drop(i);
        for s in removed {
            s.cancel_network();
        }
    }

    /// Window destroyed: drop every session and pending grant owned by it.
    pub fn close_window(&self, window_label: &str) -> usize {
        let mut inner = lock_inner(&self.state);
        let before = inner.grants.len();
        inner
            .grants
            .retain(|_, record| record.owner_window != window_label);
        let mut removed_grants = before - inner.grants.len();
        let ids: Vec<String> = inner
            .tabs
            .iter()
            .filter(|(_, session)| session.owner_window == window_label)
            .map(|(id, _)| id.clone())
            .collect();
        let mut sessions = Vec::new();
        {
            let mut reg = registry();
            for id in ids {
                if let Some(session) = inner.tabs.remove(&id) {
                    reg.tokens.remove(&session.token);
                    sessions.push(session);
                }
            }
        }
        drop(inner);
        for session in &sessions {
            session.cancel_network();
        }
        removed_grants += sessions.len();
        removed_grants
    }

    #[allow(dead_code)]
    pub fn on_owner_window_closed(&self, window_label: &str) -> usize {
        self.close_window(window_label)
    }

    /// Revoke all sessions, transports and grants for this service (lock,
    /// restore, permission tightening or explicit teardown).
    pub fn invalidate_all(&self) -> usize {
        let mut inner = lock_inner(&self.state);
        let grants = inner.grants.len();
        inner.grants.clear();
        let sessions: Vec<Arc<LocalSession>> = {
            let mut reg = registry();
            inner
                .tabs
                .drain()
                .map(|(_, session)| {
                    reg.tokens.remove(&session.token);
                    session
                })
                .collect()
        };
        drop(inner);
        for session in &sessions {
            session.cancel_network();
        }
        grants + sessions.len()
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

impl Drop for LocalService {
    fn drop(&mut self) {
        let scope = self.state.scope;
        let sessions: Vec<Arc<LocalSession>> = {
            let mut inner = lock_inner(&self.state);
            inner.grants.clear();
            let mut reg = registry();
            reg.services.remove(&scope);
            inner
                .tabs
                .drain()
                .map(|(_, session)| {
                    reg.tokens.remove(&session.token);
                    session
                })
                .collect()
        };
        for session in &sessions {
            session.cancel_network();
        }
    }
}

/// Process-wide teardown invoked before temporary viewer dirs are removed.
pub fn shutdown() {
    let (mut sessions, services): (Vec<Arc<LocalSession>>, Vec<Arc<ServiceState>>) = {
        let mut reg = registry();
        let sessions = reg.tokens.drain().map(|(_, session)| session).collect();
        let services = reg.services.values().filter_map(Weak::upgrade).collect();
        (sessions, services)
    };
    for state in services {
        let mut inner = lock_inner(&state);
        inner.grants.clear();
        for (_, session) in inner.tabs.drain() {
            if !sessions.iter().any(|known| Arc::ptr_eq(known, &session)) {
                sessions.push(session);
            }
        }
    }
    for session in &sessions {
        session.cancel_network();
    }
}

/// Look up the live session for a capability token (used by the protocol).
pub(crate) fn lookup_token(token: &str) -> Option<Arc<LocalSession>> {
    registry().tokens.get(token).cloned()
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

fn current_tab(
    inner: &ServiceInner,
    tab_id: &str,
    owner_window: &str,
) -> Result<Arc<LocalSession>, BrowserError> {
    let existing = inner
        .tabs
        .get(tab_id)
        .cloned()
        .ok_or_else(|| grant::stale("tab-unknown"))?;
    if existing.owner_window != owner_window {
        return Err(grant::stale("tab-owner"));
    }
    if inner.profile_generation.as_deref() != Some(existing.profile_generation.as_str()) {
        return Err(grant::stale("tab-generation"));
    }
    Ok(existing)
}

fn next_generation(inner: &mut ServiceInner) -> u64 {
    inner.next_document_generation = inner.next_document_generation.saturating_add(1);
    inner.next_document_generation
}

/// Insert a new session for a tab and swap the global token index entry.
fn install_session(
    inner: &mut ServiceInner,
    tab_id: &str,
    session: Arc<LocalSession>,
) -> Option<Arc<LocalSession>> {
    let mut reg = registry();
    let old = inner.tabs.insert(tab_id.to_string(), session.clone());
    if let Some(old) = &old {
        reg.tokens.remove(&old.token);
    }
    reg.tokens.insert(session.token.clone(), session);
    old
}

fn evict_expired_locked(inner: &mut ServiceInner) {
    let now = Instant::now();
    inner
        .grants
        .retain(|_, record| now < record.expires_at_instant);
}

fn purge_locked(inner: &mut ServiceInner, reg: &mut Registry) -> Vec<Arc<LocalSession>> {
    inner.grants.clear();
    inner
        .tabs
        .drain()
        .map(|(_, session)| {
            reg.tokens.remove(&session.token);
            session
        })
        .collect()
}
