//! OrchestrationService, OS-level single-writer lock, and OrchestrationClient (§2.1, §2.2, §3.2).

use super::command_authority::{is_read_only_command, verify_live_mutation, verify_state_commit};
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, HandshakeRequest, HandshakeResponse,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationError, OrchestrationEvent, OrchestrationRequest,
    OrchestrationResponse, PrincipalRole, SubscriptionSnapshot,
};
use super::dispatch_cmd::{dispatch_command, req_str};
use super::store::{OrchestrationStore, now_ms};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use uuid::Uuid;

pub use super::writer_lease::WriterLease;

#[derive(Debug, Clone)]
pub struct SubscriptionHandle {
    pub subscription_id: String,
    pub window_label: String,
    pub generation: String,
}

pub struct OrchestrationService {
    previews: Arc<super::preview_server::Previews>,
    pub(super) session_grants: Mutex<super::session_grants::Grants>,
    pub(super) sqlite_object_read: Mutex<()>,
    pub(crate) live_reads: Option<super::live_reads::LiveReads>,
    pub(crate) leases: super::ipc::ProxyLeaseRegistry,
    store: Mutex<OrchestrationStore>,
    pub(super) scan_jobs: super::usage_scan_jobs::ScanJobs,
    instance_id: String,
    generation: String,
    data_dir: Option<PathBuf>,
    _writer_lease: Option<WriterLease>,
    read_only: bool,
    pub(super) vault_epoch: Arc<AtomicU64>,
    vault_locked: AtomicBool,
    frozen: AtomicBool,
    pub(crate) plugin_registry: Arc<Mutex<super::domain_gates::CorePluginCommandRegistry>>,
    live_plugin_registry: Mutex<Option<Arc<crate::plugin::PluginRegistry>>>,
    ssh_transport: Mutex<Arc<dyn super::p3_ssh_transport::SshRemoteTransport>>,
    external_mcp_addr: Mutex<Option<std::net::SocketAddr>>,
    notification_limiter: Arc<super::domain_exec::NotificationRateLimiter>,
    events_tx: broadcast::Sender<OrchestrationEvent>,
    subscriptions: Mutex<HashMap<String, SubscriptionHandle>>,
}

impl OrchestrationService {
    pub fn open_persistent(data_dir: &Path, generation: impl Into<String>) -> Result<Self, String> {
        let generation = generation.into();
        let lease = WriterLease::try_acquire(data_dir).map_err(|e| e.message_key)?;
        let db_path = data_dir.join("orchestration.db");
        let store = OrchestrationStore::open(&db_path, generation.clone())?;
        let (events_tx, _) = broadcast::channel(512);
        Ok(Self {
            previews: Default::default(),
            live_reads: None,
            session_grants: Mutex::default(),
            sqlite_object_read: Mutex::default(),
            leases: Default::default(),
            store: Mutex::new(store),
            scan_jobs: Default::default(),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: Some(data_dir.to_path_buf()),
            _writer_lease: Some(lease),
            read_only: false,
            vault_epoch: Arc::new(AtomicU64::new(1)),
            vault_locked: AtomicBool::new(false),
            frozen: AtomicBool::new(false),
            plugin_registry: Arc::new(Mutex::new(
                super::plugin_bridge::default_core_plugin_registry(),
            )),
            live_plugin_registry: Mutex::new(None),
            ssh_transport: Mutex::new(Arc::new(
                super::p3_ssh_transport::RusshRemoteTransport::unconfigured(),
            )),
            external_mcp_addr: Mutex::new(None),
            notification_limiter: Arc::new(super::domain_exec::NotificationRateLimiter::default()),
            events_tx,
            subscriptions: Mutex::new(HashMap::new()),
        })
    }

    /// Open a secondary read-only observer without acquiring the single-writer lease (§2.1 / TASK-04).
    /// All mutating commands are rejected with `Unauthorized`; read-only queries and snapshot observation succeed.
    pub fn open_read_only(data_dir: &Path, generation: impl Into<String>) -> Result<Self, String> {
        let generation = generation.into();
        let db_path = data_dir.join("orchestration.db");
        let store = OrchestrationStore::open_read_only(&db_path, generation.clone())?;
        let (events_tx, _) = broadcast::channel(512);
        Ok(Self {
            previews: Default::default(),
            live_reads: None,
            session_grants: Mutex::default(),
            sqlite_object_read: Mutex::default(),
            leases: Default::default(),
            store: Mutex::new(store),
            scan_jobs: Default::default(),
            instance_id: format!("ro-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: Some(data_dir.to_path_buf()),
            _writer_lease: None,
            read_only: true,
            vault_epoch: Arc::new(AtomicU64::new(1)),
            vault_locked: AtomicBool::new(false),
            frozen: AtomicBool::new(false),
            plugin_registry: Arc::new(Mutex::new(
                super::plugin_bridge::default_core_plugin_registry(),
            )),
            live_plugin_registry: Mutex::new(None),
            ssh_transport: Mutex::new(Arc::new(
                super::p3_ssh_transport::RusshRemoteTransport::unconfigured(),
            )),
            external_mcp_addr: Mutex::new(None),
            notification_limiter: Arc::new(super::domain_exec::NotificationRateLimiter::default()),
            events_tx,
            subscriptions: Mutex::new(HashMap::new()),
        })
    }

    pub fn open_in_memory(generation: impl Into<String>) -> Result<Self, String> {
        let generation = generation.into();
        let store = OrchestrationStore::open_in_memory(generation.clone())?;
        let (events_tx, _) = broadcast::channel(512);
        Ok(Self {
            previews: Default::default(),
            live_reads: None,
            session_grants: Mutex::default(),
            sqlite_object_read: Mutex::default(),
            leases: Default::default(),
            store: Mutex::new(store),
            scan_jobs: Default::default(),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: None,
            _writer_lease: None,
            read_only: false,
            vault_epoch: Arc::new(AtomicU64::new(1)),
            vault_locked: AtomicBool::new(false),
            frozen: AtomicBool::new(false),
            plugin_registry: Arc::new(Mutex::new(
                super::plugin_bridge::default_core_plugin_registry(),
            )),
            live_plugin_registry: Mutex::new(None),
            ssh_transport: Mutex::new(Arc::new(
                super::p3_ssh_transport::RusshRemoteTransport::unconfigured(),
            )),
            external_mcp_addr: Mutex::new(None),
            notification_limiter: Arc::new(super::domain_exec::NotificationRateLimiter::default()),
            events_tx,
            subscriptions: Mutex::new(HashMap::new()),
        })
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn external_mcp_address(&self) -> Option<std::net::SocketAddr> {
        self.external_mcp_addr.lock().ok().and_then(|g| *g)
    }

    pub(crate) fn set_external_mcp_address(&self, addr: Option<std::net::SocketAddr>) {
        if let Ok(mut guard) = self.external_mcp_addr.lock() {
            *guard = addr;
        }
    }

    pub fn vault_epoch(&self) -> u64 {
        self.vault_epoch.load(Ordering::Acquire)
    }

    pub fn is_vault_locked(&self) -> bool {
        self.vault_locked.load(Ordering::Acquire)
    }

    pub fn on_vault_unlocked(&self) {
        self.previews.unlock(self.vault_epoch());
        self.vault_locked.store(false, Ordering::Release);
    }

    /// Attach the live `PluginRegistry` during bootstrap so production `domain.execute`
    /// authorizes plugin-backed commands via `authorize_from_live_registry` (R3-06).
    pub fn attach_live_plugin_registry(&self, registry: Arc<crate::plugin::PluginRegistry>) {
        if let Ok(mut guard) = self.live_plugin_registry.lock() {
            *guard = Some(registry);
        }
    }

    pub fn live_plugin_registry(&self) -> Option<Arc<crate::plugin::PluginRegistry>> {
        self.live_plugin_registry
            .lock()
            .ok()
            .and_then(|g| g.clone())
    }

    pub fn attach_ssh_transport(
        &self,
        transport: Arc<dyn super::p3_ssh_transport::SshRemoteTransport>,
    ) {
        if let Ok(mut guard) = self.ssh_transport.lock() {
            *guard = transport;
        }
    }

    pub fn ssh_transport(&self) -> Arc<dyn super::p3_ssh_transport::SshRemoteTransport> {
        self.ssh_transport
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| {
                Arc::new(super::p3_ssh_transport::RusshRemoteTransport::unconfigured())
            })
    }

    /// Revoke open/unconsumed plugin approvals and disable the plugin in Core's allowlist
    /// whenever a module is disabled, upgraded, rolled back, or uninstalled (CR-16 / AC-15).
    pub fn on_plugin_disable_or_upgrade(
        &self,
        plugin_slug: &str,
        now: i64,
    ) -> Result<super::plugin_bridge::PluginLifecycleDrainReport, OrchestrationError> {
        // Never hold the registry lock while acquiring the orchestration
        // writer; dispatch authorization takes these in the opposite order.
        self.plugin_registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_plugin_enabled(plugin_slug, false);
        if self.read_only {
            return Ok(super::plugin_bridge::PluginLifecycleDrainReport {
                plugin_slug: plugin_slug.into(),
                expired_approvals: 0,
                data_preserved: true,
            });
        }
        self.commit(|store| super::plugin_bridge::expire_plugin_approvals(store, plugin_slug, now))
    }

    /// Revoke open/unconsumed approvals and bump Vault epoch when Vault locks (§6.3 / TASK-07b / CR-07).
    pub fn on_vault_locked(&self, now: i64) -> Result<usize, OrchestrationError> {
        self.vault_locked.store(true, Ordering::Release);
        self.scan_jobs.cancel_all();
        let new_epoch = self.vault_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.previews.close();
        if let Ok(mut grants) = self.session_grants.lock() {
            grants.clear();
        }
        let revoked_leases = self.leases.revoke_all();
        if self.read_only {
            return Ok(revoked_leases);
        }
        let expired = self.commit(|store| {
            let count = store
                .conn
                .execute(
                    "UPDATE approvals SET state = 'expired', version = version + 1
                     WHERE state IN ('open', 'allowed') AND consumed_at IS NULL",
                    [],
                )
                .map_err(|e| super::scheduler::store_err("expire approvals on vault lock", e))?;
            let frozen_ssh = store.freeze_running_ssh_executions_on_vault_lock(now);
            store
                .append_event(
                    None,
                    "vault",
                    new_epoch as i64,
                    "vault.locked",
                    &json!({
                        "vaultEpoch": new_epoch,
                        "expiredApprovals": count,
                        "revokedLeases": revoked_leases,
                        "frozenSshExecutions": frozen_ssh
                    }),
                    now,
                )
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            Ok(count)
        })?;
        Ok(expired + revoked_leases)
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    pub fn has_writer_lease(&self) -> bool {
        self._writer_lease.is_some()
    }

    pub fn is_primary_writer(&self) -> bool {
        self._writer_lease.is_some() && !self.is_frozen()
    }

    pub(crate) fn store_guard(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, OrchestrationStore>, OrchestrationError> {
        self.store.lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storePoisoned")
        })
    }

    pub(super) fn try_store_guard(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, OrchestrationStore>, OrchestrationError> {
        self.store.try_lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storeBusy")
        })
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen.load(Ordering::Acquire)
    }

    /// Stop admitting new dispatches and clear subscriptions during graceful shutdown (§2.2).
    pub fn shutdown(&self) {
        self.frozen.store(true, Ordering::Release);
        self.scan_jobs.cancel_all();
        self.previews.close();
        if let Ok(mut grants) = self.session_grants.lock() {
            grants.clear();
        }
        if let Ok(mut subs) = self.subscriptions.lock() {
            subs.clear();
        }
    }

    pub fn handshake(
        &self,
        req: &HandshakeRequest,
    ) -> Result<HandshakeResponse, OrchestrationError> {
        if req.protocol != ORCHESTRATION_PROTOCOL_V1 {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.protocolMismatch",
            )
            .with_details(json!({ "supported": ORCHESTRATION_PROTOCOL_V1 })));
        }
        if req.generation != self.generation || req.instance_id != self.instance_id {
            return Err(OrchestrationError::new(
                ErrorCode::ProfileChanged,
                false,
                "orch.error.profileChanged",
            ));
        }
        Ok(HandshakeResponse {
            ok: true,
            protocol: ORCHESTRATION_PROTOCOL_V1.to_string(),
            generation: self.generation.clone(),
            instance_id: self.instance_id.clone(),
            capabilities: vec![
                "runs".into(),
                "tasks".into(),
                "questions".into(),
                "mailbox".into(),
                "approvals".into(),
                "plan-review".into(),
            ],
            writer_role: if self._writer_lease.is_some() {
                "primary".to_string()
            } else {
                "in_memory".to_string()
            },
        })
    }

    pub fn subscribe(
        &self,
        window_label: impl Into<String>,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        if self.is_frozen() {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.runtimeUnavailable",
            ));
        }
        let sub_id = format!("sub-{}", Uuid::new_v4().simple());
        let label = window_label.into();
        let store = self.store.lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storePoisoned")
        })?;
        let snapshot = store.build_snapshot_for_window(
            sub_id.clone(),
            &label,
            !self.read_only && !self.is_vault_locked(),
        )?;
        if let Ok(mut subs) = self.subscriptions.lock() {
            subs.insert(
                sub_id.clone(),
                SubscriptionHandle {
                    subscription_id: sub_id,
                    window_label: label,
                    generation: self.generation.clone(),
                },
            );
        }
        Ok(snapshot)
    }

    pub fn unsubscribe_window(&self, id: &str, window: &str) -> bool {
        let Ok(mut subs) = self.subscriptions.lock() else {
            return false;
        };
        if subs.get(id).is_some_and(|s| s.window_label == window) {
            subs.remove(id);
            true
        } else {
            false
        }
    }

    pub fn unsubscribe(&self, subscription_id: &str) -> bool {
        self.subscriptions
            .lock()
            .map(|mut subs| subs.remove(subscription_id).is_some())
            .unwrap_or(false)
    }

    pub fn has_subscription(&self, subscription_id: &str) -> bool {
        self.subscriptions
            .lock()
            .map(|subs| subs.contains_key(subscription_id))
            .unwrap_or(false)
    }

    pub fn event_receiver(&self) -> broadcast::Receiver<OrchestrationEvent> {
        self.events_tx.subscribe()
    }

    pub fn execute(
        &self,
        principal: &AuthenticatedPrincipal,
        request: OrchestrationRequest,
    ) -> OrchestrationResponse {
        self.execute_with_settings_proxy(principal, request, Ok(None))
    }

    pub fn execute_with_settings_proxy(
        &self,
        principal: &AuthenticatedPrincipal,
        request: OrchestrationRequest,
        resolved_settings_proxy: Result<Option<String>, String>,
    ) -> OrchestrationResponse {
        if !request.params.is_object()
            || request.request_id.trim().is_empty()
            || request.request_id.chars().count() > 256
        {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidRequest",
                ),
                None,
            );
        }
        if request.protocol != ORCHESTRATION_PROTOCOL_V1 {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.protocolMismatch",
                ),
                None,
            );
        }
        if self.read_only && !is_read_only_command(&request.command) {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::Unauthorized,
                    false,
                    "orch.error.readOnlyClient",
                ),
                None,
            );
        }
        if self.read_only {
            let mut host_ctx = super::dispatch_cmd::DispatchHostContext {
                vault_locked: self.is_vault_locked(),
                vault_epoch: self.vault_epoch(),
                data_dir: self.data_dir.clone(),
                resolved_settings_proxy: resolved_settings_proxy.clone(),
                notification_limiter: self.notification_limiter.clone(),
                core_plugins: self.plugin_registry.clone(),
                live_plugins: self.live_plugin_registry(),
                previews: self.previews.clone(),
                usage_scan_cancel: None,
            };
            let res = self.store_guard().and_then(|mut store| {
                host_ctx.vault_locked = self.is_vault_locked();
                super::admission::authorize(&store, principal, &request)?;
                dispatch_command(&mut store, principal, &request, now_ms(), None, &host_ctx)
            });
            return match res {
                Ok((seq, result, next)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, next)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if self.is_frozen() && !is_read_only_command(&request.command) {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.runtimeShuttingDown",
                ),
                None,
            );
        }
        let request_epoch = self.vault_epoch();
        // Reject self-asserted authority fields in params (§3.2).
        if let Some(obj) = request.params.as_object() {
            for forbidden in ["from", "role", "personOnly", "answerer"] {
                if obj.contains_key(forbidden) {
                    return OrchestrationResponse::failure(
                        request.request_id,
                        OrchestrationError::new(
                            ErrorCode::Unauthorized,
                            false,
                            "orch.error.selfAssertedAuthority",
                        ),
                        None,
                    );
                }
            }
        }
        if request.command == "usage.scan_cancel" {
            let result = super::usage_scan_jobs::verify_owner(principal)
                .and_then(|_| req_str(&request.params, "scanRequestId"))
                .and_then(|id| self.scan_jobs.cancel(principal, &id));
            return match result {
                Ok(requested) => OrchestrationResponse {
                    ok: true,
                    request_id: request.request_id,
                    // This is an in-memory signal, NOT a committed scan result.
                    seq: None,
                    result: Some(json!({"cancelRequested": requested})),
                    error: None,
                    next: None,
                },
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        #[cfg(target_os = "linux")]
        if request.command == "local.inspect"
            && principal.role == PrincipalRole::Human
            && principal.channel == "desktop:main"
        {
            return match req_str(&request.params, "runId")
                .and_then(|run| self.inspect_at_epoch(&run, request_epoch))
            {
                Ok(seq) => OrchestrationResponse::success(
                    request.request_id,
                    seq,
                    json!({"inspected":true}),
                    None,
                ),
                Err(error) => OrchestrationResponse::failure(request.request_id, error, None),
            };
        }
        // Resolve Git outside the SQLite writer. Only a main-window user may
        // request local reads. A cached run remains replayable if the repo moved.
        #[cfg(target_os = "linux")]
        let pin = (request.command == "run.plan"
            && request.params["leadAgent"] == "Taomni Built-in"
            && principal.role == PrincipalRole::Human
            && principal.channel == "desktop:main")
            .then(|| self.prepare_inspection(&request.params, request_epoch));
        #[cfg(not(target_os = "linux"))]
        let pin = None;
        let now = now_ms();
        if request.command == "pr.delivery" {
            return match self.delivery(principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if super::sqlite_object_service::matches_request(principal, &request) {
            return match self.read_sqlite_object(principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if super::live_reads::matches_request(&request) {
            return match self.read_live_session(principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if request.command == "mcp.server_status" {
            let res = self.with_store(|s| {
                super::admission::authorize(s, principal, &request).map_err(|e| e.message_key)?;
                let enabled = s.load_p3_switches().external_mcp_enabled;
                let seq = s.watermark_seq().unwrap_or(0);
                let addr = self.external_mcp_address();
                Ok((
                    seq,
                    json!({
                        "enabled": enabled,
                        "running": addr.is_some(),
                        "address": addr.map(|a| a.to_string())
                    }),
                ))
            });
            return match res {
                Ok((seq, val)) => {
                    OrchestrationResponse::success(request.request_id, seq, val, None)
                }
                Err(msg) => OrchestrationResponse::failure(
                    request.request_id,
                    OrchestrationError::new(ErrorCode::Unauthorized, false, msg),
                    None,
                ),
            };
        }
        if matches!(
            request.command.as_str(),
            "ssh.exec_start" | "ssh.exec_renew" | "ssh.exec_reconcile"
        ) {
            return match super::p3_dispatch::execute_ssh_verified_service(
                self,
                principal,
                &request,
                now,
                request_epoch,
            ) {
                Ok((seq, result, next)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, next)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        // R3-15: Persist validated pricing route before remote fetch & keep network I/O outside SQLite lock!
        if request.command == "usage.pricing_refresh" {
            if self.is_vault_locked() {
                return OrchestrationResponse::failure(
                    request.request_id,
                    OrchestrationError::new(ErrorCode::VaultLocked, true, "orch.error.vaultLocked"),
                    None,
                );
            }
            return match super::usage_pricing_cmd::execute_pricing_refresh_service(
                self,
                principal,
                &request,
                &resolved_settings_proxy,
                now,
                request_epoch,
            ) {
                Ok((seq, result, next)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, next)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        let scan_job = if request.command == "usage.scan" {
            match self.scan_jobs.begin(principal, &request.request_id) {
                Ok(job) => {
                    // Close the gap between the earlier admission checks and registration.
                    if self.is_frozen() || self.is_vault_locked() {
                        self.scan_jobs.cancel_all();
                        let error = if self.is_vault_locked() {
                            OrchestrationError::new(
                                ErrorCode::VaultLocked,
                                true,
                                "orch.error.vaultLocked",
                            )
                        } else {
                            OrchestrationError::new(
                                ErrorCode::RuntimeUnavailable,
                                false,
                                "orch.error.runtimeShuttingDown",
                            )
                        };
                        return OrchestrationResponse::failure(request.request_id, error, None);
                    }
                    Some(job)
                }
                Err(err) => return OrchestrationResponse::failure(request.request_id, err, None),
            }
        } else {
            None
        };
        let mut host_ctx = super::dispatch_cmd::DispatchHostContext {
            vault_locked: self.is_vault_locked(),
            vault_epoch: request_epoch,
            data_dir: self.data_dir.clone(),
            resolved_settings_proxy,
            notification_limiter: self.notification_limiter.clone(),
            core_plugins: self.plugin_registry.clone(),
            live_plugins: self.live_plugin_registry(),
            previews: self.previews.clone(),
            usage_scan_cancel: scan_job.as_ref().map(|job| job.token()),
        };
        let verify_domain_epoch = || {
            if request.command == "domain.execute" {
                verify_live_mutation(self, &request.command, request_epoch)?;
            }
            Ok(())
        };
        let result = self.commit(|store| {
            // The snapshot above may have been taken before waiting for the
            // writer. Recheck the live epoch while holding the authority lock.
            verify_live_mutation(self, &request.command, request_epoch)?;
            super::admission::authorize(store, principal, &request)?;
            verify_live_mutation(self, &request.command, request_epoch)?;
            host_ctx.vault_locked = self.is_vault_locked();
            let outcome = store.live_authorization(|store| {
                dispatch_command(store, principal, &request, now_ms(), pin, &host_ctx)
            })?;
            verify_state_commit(self, &request.command, request_epoch)?;
            Ok(outcome)
        });
        drop(scan_job);
        match result {
            Ok((seq, result, next)) => {
                // Do not release even a fresh domain result if Vault locks
                // while its operation holds the writer. The commit/fence
                // remains durable; denial does not retry or undo an effect.
                if let Err(err) = verify_domain_epoch() {
                    return OrchestrationResponse::failure(request.request_id, err, None);
                }
                if let Err(err) = super::domain_replay::verify_live_release(
                    self,
                    principal,
                    &request,
                    &result,
                    host_ctx.vault_epoch,
                    verify_domain_epoch,
                ) {
                    return OrchestrationResponse::failure(request.request_id, err, None);
                }
                OrchestrationResponse::success(request.request_id, seq, result, next)
            }
            Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
        }
    }

    /// Publish the stored projections, in commit order, while still holding the writer.
    pub(crate) fn commit<T>(
        &self,
        write: impl FnOnce(&mut OrchestrationStore) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        let mut store = self.store_guard()?;
        let (value, events) = store.atomic(|store| {
            let before = store
                .watermark_seq()
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            let value = write(store)?;
            let events = store.events_since(store.generation(), before, 500)?;
            Ok((value, events))
        })?;
        for event in events {
            let _ = self.events_tx.send(event);
        }
        Ok(value)
    }

    pub fn with_store<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut OrchestrationStore) -> Result<R, String>,
    {
        let mut guard = self
            .store
            .lock()
            .map_err(|_| "orchestration store poisoned".to_string())?;
        f(&mut guard)
    }
}

pub use super::service_client::OrchestrationClient;
