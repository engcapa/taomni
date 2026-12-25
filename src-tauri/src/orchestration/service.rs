//! OrchestrationService, OS-level single-writer lock, and OrchestrationClient (§2.1, §2.2, §3.2).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, HandshakeRequest, HandshakeResponse,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationError, OrchestrationEvent, OrchestrationRequest,
    OrchestrationResponse, PrincipalRole, SubscriptionSnapshot,
};
use super::dispatch_cmd::{dispatch_command, is_read_only_command, req_str};
use super::store::{OrchestrationStore, now_ms};
use serde_json::json;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use uuid::Uuid;

fn try_lock_exclusive(file: &File) -> bool {
    file.try_lock().is_ok()
}

pub struct WriterLease {
    _file: File,
    path: PathBuf,
}

impl WriterLease {
    pub fn try_acquire(data_dir: &Path) -> Result<Self, OrchestrationError> {
        std::fs::create_dir_all(data_dir).map_err(|e| {
            OrchestrationError::new(ErrorCode::RuntimeUnavailable, true, "orch.error.dataDir")
                .with_details(json!({ "reason": e.to_string() }))
        })?;
        let path = data_dir.join("orchestration.writer.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    true,
                    "orch.error.writerLock",
                )
                .with_details(json!({ "reason": e.to_string() }))
            })?;
        if !try_lock_exclusive(&file) {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writerBusy",
            ));
        }
        Ok(Self { _file: file, path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Debug, Clone)]
pub struct SubscriptionHandle {
    pub subscription_id: String,
    pub window_label: String,
    pub generation: String,
}

pub struct OrchestrationService {
    pub(crate) leases: super::ipc::ProxyLeaseRegistry,
    store: Mutex<OrchestrationStore>,
    instance_id: String,
    generation: String,
    data_dir: Option<PathBuf>,
    _writer_lease: Option<WriterLease>,
    read_only: bool,
    vault_epoch: AtomicU64,
    vault_locked: AtomicBool,
    frozen: AtomicBool,
    pub(crate) plugin_registry: Mutex<super::domain_gates::CorePluginCommandRegistry>,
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
            leases: Default::default(),
            store: Mutex::new(store),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: Some(data_dir.to_path_buf()),
            _writer_lease: Some(lease),
            read_only: false,
            vault_epoch: AtomicU64::new(1),
            vault_locked: AtomicBool::new(false),
            frozen: AtomicBool::new(false),
            plugin_registry: Mutex::new(super::plugin_bridge::default_core_plugin_registry()),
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
            leases: Default::default(),
            store: Mutex::new(store),
            instance_id: format!("ro-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: Some(data_dir.to_path_buf()),
            _writer_lease: None,
            read_only: true,
            vault_epoch: AtomicU64::new(1),
            vault_locked: AtomicBool::new(false),
            frozen: AtomicBool::new(false),
            plugin_registry: Mutex::new(super::plugin_bridge::default_core_plugin_registry()),
            events_tx,
            subscriptions: Mutex::new(HashMap::new()),
        })
    }

    pub fn open_in_memory(generation: impl Into<String>) -> Result<Self, String> {
        let generation = generation.into();
        let store = OrchestrationStore::open_in_memory(generation.clone())?;
        let (events_tx, _) = broadcast::channel(512);
        Ok(Self {
            leases: Default::default(),
            store: Mutex::new(store),
            instance_id: format!("inst-{}", Uuid::new_v4().simple()),
            generation,
            data_dir: None,
            _writer_lease: None,
            read_only: false,
            vault_epoch: AtomicU64::new(1),
            vault_locked: AtomicBool::new(false),
            frozen: AtomicBool::new(false),
            plugin_registry: Mutex::new(super::plugin_bridge::default_core_plugin_registry()),
            events_tx,
            subscriptions: Mutex::new(HashMap::new()),
        })
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn vault_epoch(&self) -> u64 {
        self.vault_epoch.load(Ordering::Acquire)
    }

    pub fn is_vault_locked(&self) -> bool {
        self.vault_locked.load(Ordering::Acquire)
    }

    pub fn on_vault_unlocked(&self) {
        self.vault_locked.store(false, Ordering::Release);
    }

    /// Revoke open/unconsumed approvals and bump Vault epoch when Vault locks (§6.3 / TASK-07b / CR-07).
    pub fn on_vault_locked(&self, now: i64) -> Result<usize, OrchestrationError> {
        self.vault_locked.store(true, Ordering::Release);
        let new_epoch = self.vault_epoch.fetch_add(1, Ordering::AcqRel) + 1;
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
            store
                .append_event(
                    None,
                    "vault",
                    new_epoch as i64,
                    "vault.locked",
                    &json!({ "vaultEpoch": new_epoch, "expiredApprovals": count, "revokedLeases": revoked_leases }),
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

    pub fn is_frozen(&self) -> bool {
        self.frozen.load(Ordering::Acquire)
    }

    /// Stop admitting new dispatches and clear subscriptions during graceful shutdown (§2.2).
    pub fn shutdown(&self) {
        self.frozen.store(true, Ordering::Release);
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
        let mut snapshot = store.build_snapshot(sub_id.clone())?;
        snapshot.window_label = label.clone();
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
            let now = now_ms();
            let host_ctx = super::dispatch_cmd::DispatchHostContext {
                vault_locked: self.is_vault_locked(),
                vault_epoch: self.vault_epoch(),
                data_dir: self.data_dir.clone(),
            };
            let res = self.store_guard().and_then(|mut store| {
                super::admission::authorize(&store, principal, &request)?;
                dispatch_command(&mut store, principal, &request, now, None, &host_ctx)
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
        #[cfg(target_os = "linux")]
        if request.command == "local.inspect"
            && principal.role == PrincipalRole::Human
            && principal.channel == "desktop:main"
        {
            return match req_str(&request.params, "runId").and_then(|run| self.inspect(&run)) {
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
            .then(|| self.prepare_inspection(&request.params));
        #[cfg(not(target_os = "linux"))]
        let pin = None;
        let now = now_ms();
        let host_ctx = super::dispatch_cmd::DispatchHostContext {
            vault_locked: self.is_vault_locked(),
            vault_epoch: self.vault_epoch(),
            data_dir: self.data_dir.clone(),
        };
        let result = self.commit(|store| {
            super::admission::authorize(store, principal, &request)?;
            dispatch_command(store, principal, &request, now, pin, &host_ctx)
        });
        match result {
            Ok((seq, result, next)) => {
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

/// Thin client held by `CoreState` and `ApplicationRuntime` — never holds a strong reference back to `AppState` (§2.1).
/// Construction starts NO background threads and publishes NO discovery records; call `start_listener()` and
/// `start_background_loops()` at runtime start.
#[derive(Clone)]
pub struct OrchestrationClient {
    #[cfg(unix)]
    listener: Arc<Mutex<Option<Arc<super::listener::Listener>>>>,
    supervisor_config: Arc<
        Mutex<
            Option<(
                super::supervisor::SupervisorConfig,
                Option<String>,
                Option<String>,
            )>,
        >,
    >,
    supervisor: Arc<Mutex<Option<Arc<super::supervisor_loop::RuntimeSupervisorHandle>>>>,
    automation: Arc<Mutex<Option<Arc<super::automation_loop::AutomationLoopHandle>>>>,
    service: Arc<OrchestrationService>,
}

impl OrchestrationClient {
    pub fn new(service: Arc<OrchestrationService>) -> Self {
        Self {
            service,
            #[cfg(unix)]
            listener: Arc::new(Mutex::new(None)),
            supervisor_config: Arc::new(Mutex::new(None)),
            supervisor: Arc::new(Mutex::new(None)),
            automation: Arc::new(Mutex::new(None)),
        }
    }

    pub fn service(&self) -> &Arc<OrchestrationService> {
        &self.service
    }

    /// Override default provider binaries / worktree directory for the production supervisor
    /// before `ApplicationRuntime::try_start()` starts the loop (CR-02).
    pub fn configure_supervisor(
        &self,
        config: super::supervisor::SupervisorConfig,
        codex_binary: Option<String>,
        acp_binary: Option<String>,
    ) {
        if let Ok(mut guard) = self.supervisor_config.lock() {
            *guard = Some((config, codex_binary, acp_binary));
        }
    }

    /// Start the production supervisor loop, automation loop, and idempotent read-only legacy
    /// chat migration at `ApplicationRuntime::try_start()` (CR-02, CR-09, CR-12).
    pub fn start_background_loops(&self) -> Result<(), String> {
        if self.service.is_frozen() {
            return Err("orchestration service is frozen".into());
        }
        if !self.service.has_writer_lease() || self.service.data_dir().is_none() {
            return Ok(());
        }
        // Idempotent read-only import of legacy `ai_chat_threads` from `taomni.db` (CR-09).
        if let Some(data_dir) = self.service.data_dir() {
            for candidate in [
                data_dir.join("taomni.db"),
                data_dir.join("databases/taomni.db"),
            ] {
                if candidate.is_file() {
                    let _ = self.service.with_store(|s| {
                        s.import_legacy_chat_from_taomni_db(&candidate, now_ms())
                            .map(|_| ())
                    });
                    break;
                }
            }
        }
        {
            let mut sup_guard = self
                .supervisor
                .lock()
                .map_err(|_| "supervisor lock poisoned".to_string())?;
            if sup_guard.is_none() {
                let (cfg, codex_bin, acp_bin) = self
                    .supervisor_config
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .unwrap_or_else(|| {
                        let wt_dir = self
                            .service
                            .data_dir()
                            .map(|d| d.join("worktrees"))
                            .unwrap_or_else(|| std::env::temp_dir().join("taomni-worktrees"));
                        (
                            super::supervisor::SupervisorConfig {
                                claude_binary: std::env::var("TAOMNI_ORCH_CLAUDE_BIN")
                                    .unwrap_or_else(|_| "claude".into()),
                                cli_binary: std::env::var("TAOMNI_QA_CLI").ok().map(PathBuf::from),
                                worktree_base_dir: wt_dir,
                                default_repo_root: None,
                                proxy_url: None,
                            },
                            std::env::var("TAOMNI_ORCH_CODEX_BIN").ok(),
                            std::env::var("TAOMNI_ORCH_ACP_BIN").ok(),
                        )
                    });
                let started = super::supervisor_loop::RuntimeSupervisorHandle::start(
                    self.service.clone(),
                    cfg,
                    codex_bin,
                    acp_bin,
                )?;
                *sup_guard = Some(Arc::new(started));
            }
        }
        {
            let mut auto_guard = self
                .automation
                .lock()
                .map_err(|_| "automation lock poisoned".to_string())?;
            if auto_guard.is_none() {
                let started =
                    super::automation_loop::AutomationLoopHandle::start(self.service.clone())?;
                *auto_guard = Some(Arc::new(started));
            }
        }
        Ok(())
    }

    pub fn is_supervisor_running(&self) -> bool {
        self.supervisor.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn stop_background_loops(&self) {
        if let Some(auto) = self.automation.lock().ok().and_then(|mut g| g.take()) {
            auto.stop();
        }
        if let Some(sup) = self.supervisor.lock().ok().and_then(|mut g| g.take()) {
            sup.stop();
        }
    }

    /// Explicitly bind the local IPC listener and publish discovery at runtime start (§2.2 / TASK-01).
    /// Idempotent when already started; fails cleanly without side effects if frozen or unable to publish.
    pub fn start_listener(&self) -> Result<bool, String> {
        if self.service.is_frozen() {
            return Err("orchestration service is frozen".into());
        }
        if !self.service.has_writer_lease() || self.service.data_dir().is_none() {
            return Ok(false);
        }
        #[cfg(unix)]
        {
            let mut guard = self
                .listener
                .lock()
                .map_err(|_| "orchestration listener lock poisoned".to_string())?;
            if guard.is_some() {
                return Ok(false);
            }
            let started = super::listener::Listener::start(&self.service)?;
            *guard = Some(Arc::new(started));
            Ok(true)
        }
        #[cfg(not(unix))]
        {
            Ok(false)
        }
    }

    pub fn is_listening(&self) -> bool {
        #[cfg(unix)]
        {
            self.listener
                .lock()
                .map(|guard| guard.is_some())
                .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    pub fn listener_endpoint(&self) -> Option<PathBuf> {
        #[cfg(unix)]
        {
            self.listener
                .lock()
                .ok()
                .and_then(|guard| guard.as_ref().map(|l| l.endpoint().to_path_buf()))
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    pub fn stop_listener(&self) {
        #[cfg(unix)]
        {
            let listener = self.listener.lock().ok().and_then(|mut guard| guard.take());
            if let Some(listener) = listener {
                listener.stop();
            }
        }
    }

    pub fn execute(
        &self,
        principal: &AuthenticatedPrincipal,
        request: OrchestrationRequest,
    ) -> OrchestrationResponse {
        self.service.execute(principal, request)
    }

    pub fn subscribe(
        &self,
        window_label: impl Into<String>,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        self.service.subscribe(window_label)
    }

    pub fn unsubscribe(&self, subscription_id: &str) -> bool {
        self.service.unsubscribe(subscription_id)
    }

    pub fn shutdown(&self) {
        self.service.shutdown();
        self.stop_background_loops();
        self.stop_listener();
    }
}
