//! Thin runtime client (`OrchestrationClient`) owning IPC listeners, background supervisor &
//! automation handles without holding a strong reference back to `AppState` (§2.1, §2.2 / CR-02, CR-15).

use super::contract::{
    AuthenticatedPrincipal, OrchestrationError, OrchestrationRequest, OrchestrationResponse,
    SubscriptionSnapshot,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Thin client held by `CoreState` and `ApplicationRuntime` — never holds a strong reference back to `AppState` (§2.1).
/// Construction starts NO background threads and publishes NO discovery records; call `start_listener()` and
/// `start_background_loops()` at runtime start.
#[derive(Clone)]
pub struct OrchestrationClient {
    #[cfg(unix)]
    listener: Arc<Mutex<Option<Arc<super::listener::Listener>>>>,
    #[cfg(windows)]
    listener_win: Arc<Mutex<Option<Arc<super::listener_win::WindowsPipeListener>>>>,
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
    external_mcp: Arc<Mutex<Option<Arc<super::p3_external_mcp_rpc::ExternalMcpRuntimeHandle>>>>,
    service: Arc<OrchestrationService>,
}

impl OrchestrationClient {
    pub fn new(service: Arc<OrchestrationService>) -> Self {
        Self {
            service,
            #[cfg(unix)]
            listener: Arc::new(Mutex::new(None)),
            #[cfg(windows)]
            listener_win: Arc::new(Mutex::new(None)),
            supervisor_config: Arc::new(Mutex::new(None)),
            supervisor: Arc::new(Mutex::new(None)),
            automation: Arc::new(Mutex::new(None)),
            external_mcp: Arc::new(Mutex::new(None)),
        }
    }

    /// R4-11: Reconcile live External MCP loopback server with `external_mcp_enabled` switch.
    pub fn sync_external_mcp_lifecycle(&self) {
        if self.service.is_read_only() || self.service.is_frozen() {
            self.stop_external_mcp();
            return;
        }
        let enabled = self
            .service
            .with_store(|s| Ok(s.load_p3_switches().external_mcp_enabled))
            .unwrap_or(false);
        if enabled {
            if let Ok(mut guard) = self.external_mcp.lock() {
                if guard.is_none() {
                    match super::p3_external_mcp_rpc::ExternalMcpRuntimeHandle::start(
                        self.service.clone(),
                        0,
                    ) {
                        Ok(started) => {
                            let addr = started.addr();
                            self.service.set_external_mcp_address(Some(addr));
                            *guard = Some(Arc::new(started));
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "Failed to start External MCP loopback server");
                            self.service.set_external_mcp_address(None);
                        }
                    }
                }
            }
        } else {
            self.stop_external_mcp();
        }
    }

    fn stop_external_mcp(&self) {
        if let Some(mcp) = self.external_mcp.lock().ok().and_then(|mut g| g.take()) {
            mcp.stop();
        }
        self.service.set_external_mcp_address(None);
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
                                #[cfg(test)]
                                cli_binary: std::env::var_os("TAOMNI_QA_CLI").map(PathBuf::from),
                                #[cfg(not(test))]
                                cli_binary: None,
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
        self.sync_external_mcp_lifecycle();
        Ok(())
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(super) fn active_supervisor(
        &self,
    ) -> Option<Arc<super::supervisor::OrchestrationSupervisor>> {
        self.supervisor.lock().ok()?.as_ref()?.current()
    }

    pub fn is_supervisor_running(&self) -> bool {
        self.supervisor.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn stop_background_loops(&self) {
        self.stop_external_mcp();
        if let Some(auto) = self.automation.lock().ok().and_then(|mut g| g.take()) {
            auto.stop();
        }
        if let Some(sup) = self.supervisor.lock().ok().and_then(|mut g| g.take()) {
            sup.stop();
        }
    }

    /// Explicitly bind the local IPC listener and publish discovery at runtime start (§2.2 / TASK-01, CR-15).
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
        #[cfg(windows)]
        {
            let mut guard = self
                .listener_win
                .lock()
                .map_err(|_| "orchestration winpipe listener lock poisoned".to_string())?;
            if guard.is_some() {
                return Ok(false);
            }
            let started = super::listener_win::WindowsPipeListener::start(&self.service)?;
            *guard = Some(Arc::new(started));
            Ok(true)
        }
        #[cfg(not(any(unix, windows)))]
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
        #[cfg(windows)]
        {
            self.listener_win
                .lock()
                .map(|guard| guard.is_some())
                .unwrap_or(false)
        }
        #[cfg(not(any(unix, windows)))]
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
        #[cfg(windows)]
        {
            self.listener_win
                .lock()
                .ok()
                .and_then(|guard| guard.as_ref().map(|l| l.endpoint().to_path_buf()))
        }
        #[cfg(not(any(unix, windows)))]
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
        #[cfg(windows)]
        {
            let listener = self
                .listener_win
                .lock()
                .ok()
                .and_then(|mut guard| guard.take());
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
        let is_p3_toggle = request.command == "remote.settings_update";
        let resp = self.service.execute(principal, request);
        if is_p3_toggle && resp.ok {
            self.sync_external_mcp_lifecycle();
        }
        resp
    }

    pub fn execute_with_settings_proxy(
        &self,
        principal: &AuthenticatedPrincipal,
        request: OrchestrationRequest,
        resolved_settings_proxy: Result<Option<String>, String>,
    ) -> OrchestrationResponse {
        let is_p3_toggle = request.command == "remote.settings_update";
        let resp =
            self.service
                .execute_with_settings_proxy(principal, request, resolved_settings_proxy);
        if is_p3_toggle && resp.ok {
            self.sync_external_mcp_lifecycle();
        }
        resp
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
