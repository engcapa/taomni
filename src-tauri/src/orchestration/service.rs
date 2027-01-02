//! OrchestrationService, OS-level single-writer lock, and OrchestrationClient (§2.1, §2.2, §3.2).

use super::command_authority::{requires_unlocked_vault, verify_live_mutation};
use super::contract::{
    ErrorCode, HandshakeRequest, HandshakeResponse, ORCHESTRATION_PROTOCOL_V1, OrchestrationError,
    OrchestrationEvent, SubscriptionSnapshot,
};
use super::store::{OrchestrationStore, now_ms};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use uuid::Uuid;

#[path = "service_execute.rs"]
mod execute;
#[path = "service_startup.rs"]
mod startup;
#[path = "service_subscription.rs"]
mod subscription;

pub use super::writer_lease::WriterLease;

const VAULT_LOCKED_BIT: u64 = 1 << 63;

#[derive(Debug, Clone)]
pub struct SubscriptionHandle {
    pub subscription_id: String,
    pub window_label: String,
    pub generation: String,
}

pub struct OrchestrationService {
    previews: Arc<super::preview_server::Previews>,
    #[cfg(target_os = "linux")]
    pub(super) model_reviews: super::model_gateway::Reviews,
    #[cfg(target_os = "linux")]
    pub(super) pty_sessions: super::managed_pty::Sessions,
    pub(super) worker_sessions: super::worker_sessions::Manager,
    pub(super) session_grants: Mutex<super::session_grants::Grants>,
    pub(super) sqlite_object_read: Mutex<()>,
    #[cfg(target_os = "linux")]
    pub(super) worktree_inputs: Arc<super::worktree_mgr::inputs::Reviews>,
    pub(super) acp_documents: Arc<super::acp_document::Reviews>,
    pub(super) pr_reports: super::pr_poll::report::Reports,
    pub(super) cost_reports: super::cost_report::Reports,
    pub(super) personal_mail: super::personal_mail::Manager,
    pub(super) plugin_rates: super::plugin_rates::Manager,
    pub(super) model_artifacts: super::model_artifacts::Manager,
    pub(super) local_ocr: super::local_ocr::Manager,
    pub(super) local_voice: super::local_voice::Manager,
    pub(super) local_workbook: super::local_workbook::Manager,
    pub(super) history_groups: super::history_index::Groups,
    pub(super) cline_probe: super::cline_probe::Manager,
    pub(super) wsl_inventory: super::wsl_inventory::Manager,
    pub(super) subscription_review: Mutex<Option<super::billing_receipts::entitlement::Ticket>>,
    pub(super) period_scans: super::billing_receipts::entitlement::boundary::period_scan::Manager,
    pub(super) billing_receiver: super::billing_receipts::batch::inbox::receive::Receiver,
    pub(super) billing_review: Mutex<Option<super::billing_receipts::batch::Review>>,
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
    // Lock bit and epoch are one atomic admission observation.
    request_authority: AtomicU64,
    frozen: AtomicBool,
    startup_error: Option<startup::Issue>,
    // Short admission/publication gate. Never hold while waiting for the
    // SQLite writer or executing external work.
    authority_gate: Mutex<()>,
    // Unlock cannot clear the admission veto before lock cleanup commits.
    vault_transition: Mutex<()>,
    // Serialize physical desktop transitions with the logical admission veto.
    pub(crate) vault_command_transition: tokio::sync::Mutex<()>,
    pub(crate) plugin_registry: Arc<Mutex<super::domain_gates::CorePluginCommandRegistry>>,
    live_plugin_registry: Mutex<Option<Arc<crate::plugin::PluginRegistry>>>,
    ssh_transport: Mutex<Arc<dyn super::p3_ssh_transport::SshRemoteTransport>>,
    external_mcp_addr: Mutex<Option<std::net::SocketAddr>>,
    pub(super) desktop_actions: Arc<super::domain_exec::DesktopActions>,
    events_tx: broadcast::Sender<OrchestrationEvent>,
    subscriptions: Mutex<HashMap<String, subscription::Active>>,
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
            #[cfg(target_os = "linux")]
            model_reviews: Default::default(),
            #[cfg(target_os = "linux")]
            pty_sessions: Default::default(),
            worker_sessions: Default::default(),
            session_grants: Mutex::default(),
            sqlite_object_read: Mutex::default(),
            subscription_review: Default::default(),
            period_scans: Default::default(),
            billing_receiver: Default::default(),
            billing_review: Mutex::default(),
            #[cfg(target_os = "linux")]
            worktree_inputs: Default::default(),
            acp_documents: Default::default(),
            pr_reports: Default::default(),
            cost_reports: Default::default(),
            personal_mail: Default::default(),
            plugin_rates: Default::default(),
            model_artifacts: Default::default(),
            local_ocr: Default::default(),
            local_voice: Default::default(),
            local_workbook: Default::default(),
            history_groups: Default::default(),
            cline_probe: Default::default(),
            wsl_inventory: Default::default(),
            leases: Default::default(),
            store: Mutex::new(store),
            scan_jobs: Default::default(),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: Some(data_dir.to_path_buf()),
            _writer_lease: Some(lease),
            read_only: false,
            vault_epoch: Arc::new(AtomicU64::new(1)),
            request_authority: AtomicU64::new(1),
            frozen: AtomicBool::new(false),
            startup_error: None,
            authority_gate: Mutex::default(),
            vault_transition: Mutex::default(),
            vault_command_transition: tokio::sync::Mutex::new(()),
            plugin_registry: Arc::new(Mutex::new(
                super::plugin_bridge::default_core_plugin_registry(),
            )),
            live_plugin_registry: Mutex::new(None),
            ssh_transport: Mutex::new(Arc::new(
                super::p3_ssh_transport::RusshRemoteTransport::unconfigured(),
            )),
            external_mcp_addr: Mutex::new(None),
            desktop_actions: Arc::new(super::domain_exec::DesktopActions::default()),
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
            #[cfg(target_os = "linux")]
            model_reviews: Default::default(),
            #[cfg(target_os = "linux")]
            pty_sessions: Default::default(),
            worker_sessions: Default::default(),
            session_grants: Mutex::default(),
            sqlite_object_read: Mutex::default(),
            subscription_review: Default::default(),
            period_scans: Default::default(),
            billing_receiver: Default::default(),
            billing_review: Mutex::default(),
            #[cfg(target_os = "linux")]
            worktree_inputs: Default::default(),
            acp_documents: Default::default(),
            pr_reports: Default::default(),
            cost_reports: Default::default(),
            personal_mail: Default::default(),
            plugin_rates: Default::default(),
            model_artifacts: Default::default(),
            local_ocr: Default::default(),
            local_voice: Default::default(),
            local_workbook: Default::default(),
            history_groups: Default::default(),
            cline_probe: Default::default(),
            wsl_inventory: Default::default(),
            leases: Default::default(),
            store: Mutex::new(store),
            scan_jobs: Default::default(),
            instance_id: format!("ro-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: Some(data_dir.to_path_buf()),
            _writer_lease: None,
            read_only: true,
            vault_epoch: Arc::new(AtomicU64::new(1)),
            request_authority: AtomicU64::new(1),
            frozen: AtomicBool::new(false),
            startup_error: None,
            authority_gate: Mutex::default(),
            vault_transition: Mutex::default(),
            vault_command_transition: tokio::sync::Mutex::new(()),
            plugin_registry: Arc::new(Mutex::new(
                super::plugin_bridge::default_core_plugin_registry(),
            )),
            live_plugin_registry: Mutex::new(None),
            ssh_transport: Mutex::new(Arc::new(
                super::p3_ssh_transport::RusshRemoteTransport::unconfigured(),
            )),
            external_mcp_addr: Mutex::new(None),
            desktop_actions: Arc::new(super::domain_exec::DesktopActions::default()),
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
            #[cfg(target_os = "linux")]
            model_reviews: Default::default(),
            #[cfg(target_os = "linux")]
            pty_sessions: Default::default(),
            worker_sessions: Default::default(),
            session_grants: Mutex::default(),
            sqlite_object_read: Mutex::default(),
            subscription_review: Default::default(),
            period_scans: Default::default(),
            billing_receiver: Default::default(),
            billing_review: Mutex::default(),
            #[cfg(target_os = "linux")]
            worktree_inputs: Default::default(),
            acp_documents: Default::default(),
            pr_reports: Default::default(),
            cost_reports: Default::default(),
            personal_mail: Default::default(),
            plugin_rates: Default::default(),
            model_artifacts: Default::default(),
            local_ocr: Default::default(),
            local_voice: Default::default(),
            local_workbook: Default::default(),
            history_groups: Default::default(),
            cline_probe: Default::default(),
            wsl_inventory: Default::default(),
            leases: Default::default(),
            store: Mutex::new(store),
            scan_jobs: Default::default(),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: None,
            _writer_lease: None,
            read_only: false,
            vault_epoch: Arc::new(AtomicU64::new(1)),
            request_authority: AtomicU64::new(1),
            frozen: AtomicBool::new(false),
            startup_error: None,
            authority_gate: Mutex::default(),
            vault_transition: Mutex::default(),
            vault_command_transition: tokio::sync::Mutex::new(()),
            plugin_registry: Arc::new(Mutex::new(
                super::plugin_bridge::default_core_plugin_registry(),
            )),
            live_plugin_registry: Mutex::new(None),
            ssh_transport: Mutex::new(Arc::new(
                super::p3_ssh_transport::RusshRemoteTransport::unconfigured(),
            )),
            external_mcp_addr: Mutex::new(None),
            desktop_actions: Arc::new(super::domain_exec::DesktopActions::default()),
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
        self.request_authority.load(Ordering::Acquire) & !VAULT_LOCKED_BIT
    }

    pub fn is_vault_locked(&self) -> bool {
        self.request_authority.load(Ordering::Acquire) & VAULT_LOCKED_BIT != 0
    }

    pub fn on_vault_unlocked(&self) {
        let _transition = self
            .vault_transition
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _gate = self
            .authority_gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let epoch = self.vault_epoch();
        self.previews.unlock(epoch);
        self.request_authority.store(epoch, Ordering::Release);
    }

    /// Bootstrap an already initialized but locked Vault conservatively. An
    /// empty profile remains usable for the supported non-secret local paths.
    pub(crate) fn initialize_vault_authority(
        &self,
        vault: &crate::vault::Vault,
    ) -> Result<(), OrchestrationError> {
        if !vault.status().is_ok_and(|status| {
            matches!(
                status.state,
                crate::vault::VaultStateKind::Empty | crate::vault::VaultStateKind::Unlocked
            )
        }) {
            self.on_vault_locked(now_ms())?;
        }
        Ok(())
    }

    /// Capture before a transport schedules blocking work or waits for a
    /// writer. A locked request cannot inherit a later unlocked epoch.
    pub(crate) fn capture_request_epoch(&self, command: &str) -> Result<u64, OrchestrationError> {
        let observed = self.request_authority.load(Ordering::Acquire);
        // Public deltas remain available. Preserve the lock bit through queuing.
        if command == "events.since" {
            return Ok(observed);
        }
        let epoch = observed & !VAULT_LOCKED_BIT;
        if requires_unlocked_vault(command) && observed & VAULT_LOCKED_BIT != 0 {
            return Err(OrchestrationError::new(
                ErrorCode::VaultLocked,
                true,
                "orch.error.vaultLocked",
            ));
        }
        verify_live_mutation(self, command, epoch)?;
        if requires_unlocked_vault(command) {
            let _gate = self.authority_guard(command, epoch)?;
        }
        Ok(epoch)
    }

    /// Keep the captured Vault epoch valid only while publishing the two
    /// prepared Agent restore names. Never hold this gate through extraction.
    pub(crate) fn agent_restore_guard(
        &self,
        epoch: u64,
    ) -> Result<std::sync::MutexGuard<'_, ()>, OrchestrationError> {
        let gate = self.authority_guard("backup.agent_restore", epoch)?;
        if !self.is_primary_writer() || self.is_read_only() {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.restoreWriterRequired",
            ));
        }
        Ok(gate)
    }

    pub(super) fn authority_guard(
        &self,
        command: &str,
        epoch: u64,
    ) -> Result<std::sync::MutexGuard<'_, ()>, OrchestrationError> {
        let gate = self.authority_gate.lock().map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.runtimeShuttingDown",
            )
        })?;
        verify_live_mutation(self, command, epoch)?;
        Ok(gate)
    }

    /// Attach the live `PluginRegistry` during bootstrap so production `domain.execute`
    /// authorizes plugin-backed commands via `authorize_from_live_registry` (R3-06).
    pub fn attach_live_plugin_registry(&self, registry: Arc<crate::plugin::PluginRegistry>) {
        if let Ok(mut guard) = self.live_plugin_registry.lock() {
            *guard = Some(registry);
            drop(guard);
            self.plugin_rates.revoke();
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
        if plugin_slug == crate::plugin::agent_rates::SLUG {
            self.plugin_rates.revoke();
        }
        if plugin_slug == taomni_local_voice_api::SLUG {
            self.local_voice.revoke();
        }
        if plugin_slug == taomni_screenshot_api::SLUG {
            self.local_ocr.revoke();
        }
        if plugin_slug == taomni_mail_api::SLUG {
            self.personal_mail.revoke();
        }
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
        let _transition = self
            .vault_transition
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let new_epoch = {
            let _gate = self
                .authority_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            self.previews.retire(false); // Fence writes now, join outside this gate.
            self.request_authority
                .fetch_or(VAULT_LOCKED_BIT, Ordering::AcqRel);
            let epoch = self
                .vault_epoch()
                .checked_add(1)
                .filter(|epoch| *epoch < VAULT_LOCKED_BIT)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.runtimeShuttingDown",
                    )
                })?;
            self.vault_epoch.store(epoch, Ordering::Release);
            self.request_authority
                .store(epoch | VAULT_LOCKED_BIT, Ordering::Release);
            epoch
        };
        // The new epoch is visible before waiting for the writer or revoking leases.
        #[cfg(target_os = "linux")]
        self.model_reviews.revoke();
        #[cfg(target_os = "linux")]
        self.pty_sessions.revoke();
        self.worker_sessions.revoke();
        #[cfg(target_os = "linux")]
        self.worktree_inputs.revoke();
        self.acp_documents.revoke();
        self.pr_reports.revoke();
        self.cost_reports.revoke();
        self.period_scans.revoke();
        self.billing_receiver.revoke();
        self.personal_mail.revoke();
        self.model_artifacts.revoke();
        self.plugin_rates.revoke();
        self.wsl_inventory.revoke();
        self.local_ocr.revoke();
        self.local_voice.revoke();
        self.desktop_actions.notifications.revoke();
        self.local_workbook.revoke();
        self.history_groups.revoke();
        self.cline_probe.revoke();
        if let Ok(mut review) = self.subscription_review.lock() {
            *review = None;
        }
        if let Ok(mut review) = self.billing_review.lock() {
            *review = None;
        }
        self.scan_jobs.cancel_all();
        self.previews.close();
        if let Ok(mut grants) = self.session_grants.lock() {
            grants.clear();
        }
        let revoked_leases = self.leases.revoke_all();
        if self.read_only {
            return Ok(revoked_leases);
        }
        let expired = self.commit(|store| {
            store
                .conn
                .execute(
                    "DELETE FROM settings WHERE key GLOB 'provider.recheck.v1.*'",
                    [],
                )
                .map_err(|e| {
                    super::scheduler::store_err("invalidate account check on vault lock", e)
                })?;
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
        });
        let expired = match expired {
            Ok(value) => value,
            Err(error) => {
                self.shutdown();
                return Err(error);
            }
        };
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
        let store = self.store.lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storePoisoned")
        })?;
        #[cfg(windows)]
        self.verify_profile(&store)?;
        Ok(store)
    }

    pub(super) fn try_store_guard(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, OrchestrationStore>, OrchestrationError> {
        let store = self.store.try_lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storeBusy")
        })?;
        #[cfg(windows)]
        self.verify_profile(&store)?;
        Ok(store)
    }

    #[cfg(windows)]
    fn verify_profile(&self, store: &OrchestrationStore) -> Result<(), OrchestrationError> {
        if let Some(lease) = &self._writer_lease {
            lease.verify()?;
        }
        store.verify_database()
    }

    /// Keep the fallback service inert. Only the main window may receive
    /// actionable startup guidance. Never forward SQLite errors or paths.
    pub(crate) fn disable_after_open_failure(&mut self, message: &str) {
        self.startup_error = startup::classify(message, cfg!(windows));
        self.shutdown();
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen.load(Ordering::Acquire)
    }
    /// Stop admitting new dispatches and clear subscriptions during graceful shutdown (§2.2).
    pub fn shutdown(&self) {
        {
            let _gate = self
                .authority_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            self.previews.retire(true);
            self.frozen.store(true, Ordering::Release);
        }
        #[cfg(target_os = "linux")]
        self.model_reviews.revoke();
        #[cfg(target_os = "linux")]
        self.pty_sessions.revoke();
        self.worker_sessions.revoke();
        #[cfg(target_os = "linux")]
        self.worktree_inputs.revoke();
        self.acp_documents.revoke();
        self.pr_reports.revoke();
        self.cost_reports.revoke();
        self.period_scans.revoke();
        self.billing_receiver.revoke();
        self.personal_mail.revoke();
        self.model_artifacts.revoke();
        self.plugin_rates.revoke();
        self.wsl_inventory.revoke();
        self.local_ocr.revoke();
        self.local_voice.revoke();
        self.desktop_actions.shutdown();
        self.local_workbook.revoke();
        self.history_groups.revoke();
        self.cline_probe.revoke();
        if let Ok(mut review) = self.subscription_review.lock() {
            *review = None;
        }
        if let Ok(mut review) = self.billing_review.lock() {
            *review = None;
        }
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

    /// Publish the stored projections, in commit order, while still holding the writer.
    pub(crate) fn commit<T>(
        &self,
        write: impl FnOnce(&mut OrchestrationStore) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.commit_then(write, Ok)
    }

    /// Publish a staged in-memory change only after the durable transaction,
    /// before a competing writer can change the authority it depended on.
    /// Errors from publish cannot roll back SQL. It must not reenter the store.
    pub(super) fn commit_then<T, U>(
        &self,
        write: impl FnOnce(&mut OrchestrationStore) -> Result<T, OrchestrationError>,
        publish: impl FnOnce(T) -> Result<U, OrchestrationError>,
    ) -> Result<U, OrchestrationError> {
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
        publish(value)
    }

    pub fn with_store<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut OrchestrationStore) -> Result<R, String>,
    {
        let mut guard = self
            .store
            .lock()
            .map_err(|_| "orchestration store poisoned".to_string())?;
        #[cfg(windows)]
        self.verify_profile(&guard).map_err(|e| e.message_key)?;
        f(&mut guard)
    }
}

pub use super::service_client::OrchestrationClient;

#[test]
fn r95_disabled_service_exposes_only_allowlisted_startup_guidance_to_main() {
    let startup_guidance = |key: &str, windows| {
        startup::classify(key, windows)
            .map(|issue| startup::unavailable("main", Some(issue)).message_key)
    };
    assert_eq!(
        startup_guidance("orch.error.writerLock", true),
        Some("orch.error.windowsProfileReview".to_owned())
    );
    assert_eq!(
        startup_guidance("orch.error.unsafeDatabaseProfile", true),
        Some("orch.error.windowsProfileReview".to_owned())
    );
    assert_eq!(startup_guidance("orch.error.writerLock", false), None);
    assert_eq!(
        startup_guidance("sqlite error at /private/profile", true),
        None
    );
    let mut service = OrchestrationService::open_in_memory("disabled").unwrap();
    service.disable_after_open_failure("orch.error.writerBusy");
    assert!(service.is_frozen());
    assert_eq!(
        service.subscribe("main").err().unwrap().message_key,
        "orch.error.writerBusy"
    );
    assert_eq!(
        service.subscribe("detached").err().unwrap().message_key,
        "orch.error.runtimeUnavailable"
    );
    assert!(service.subscriptions.lock().unwrap().is_empty());
}
