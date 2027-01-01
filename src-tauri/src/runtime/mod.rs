//! Shared application startup, profile ownership and graceful lifecycle.
pub(crate) mod bootstrap;
pub(crate) mod desktop;
pub(crate) mod diagnostic_log;
pub(crate) mod document_lifecycle;
pub(crate) mod generation;
pub(crate) mod local_key;
pub(crate) mod mail_maintenance;
pub(crate) mod mfa_maintenance;
pub(crate) mod mfa_restart;
pub(crate) mod open_files;
pub(crate) mod open_files_ipc;
pub(crate) mod paths;
pub(crate) mod profile;
mod reaper;
pub(crate) mod shutdown;
pub(crate) mod sqlite_revision;
pub(crate) mod tasks;

use crate::{orchestration::OrchestrationClient, plugin::PluginRegistry, state::AppState};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub(crate) struct ApplicationRuntime {
    pub(crate) tasks: tasks::RuntimeTasks,
    plugins: Arc<PluginRegistry>,
    orchestration: OrchestrationClient,
    lifecycle: Mutex<()>,
    started: AtomicBool,
    stopped: AtomicBool,
}
impl ApplicationRuntime {
    pub(crate) fn new(plugins: Arc<PluginRegistry>, orchestration: OrchestrationClient) -> Self {
        Self {
            tasks: Default::default(),
            plugins,
            orchestration,
            lifecycle: Mutex::new(()),
            started: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
        }
    }

    /// Start background supervision and orchestration IPC discovery atomically.
    /// Idempotent when already started; rolls back cleanly on startup error so callers can retry or abort.
    pub(crate) fn try_start(&self) -> Result<(), String> {
        let _guard = self
            .lifecycle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.stopped.load(Ordering::Acquire) {
            return Err("application runtime already stopped".into());
        }
        if self.started.load(Ordering::Acquire) {
            return Ok(());
        }
        if self.orchestration.service().has_writer_lease() {
            self.orchestration.start_listener()?;
            if let Err(err) = self.orchestration.start_background_loops() {
                self.orchestration.stop_listener();
                return Err(err);
            }
        }
        self.started.store(true, Ordering::Release);
        self.plugins.start_supervision();
        self.tasks.spawn_blocking(
            "lsp-cache-prune",
            crate::lsp::LspManager::prune_stale_caches,
        );
        Ok(())
    }

    pub(crate) fn start(&self) {
        if let Err(error) = self.try_start() {
            tracing::error!(%error, "ApplicationRuntime failed to start");
        }
    }

    pub(crate) async fn shutdown(&self, state: &AppState) -> Result<(), String> {
        {
            let _guard = self
                .lifecycle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.stopped.swap(true, Ordering::AcqRel) {
                return Ok(());
            }
        }
        if let Err(error) = self.plugins.shutdown() {
            // No other owner has been torn down yet; keep this cleanup retryable.
            self.stopped.store(false, Ordering::Release);
            return Err(error.to_string());
        }
        crate::viewer::archive::jobs::cancel_all();
        state.rate_updates.shutdown().await;
        state.plugin_downloads.shutdown_and_wait().await;
        self.tasks.shutdown().await;
        shutdown::stop_business_runtimes(state).await;
        Ok(())
    }
}
impl Drop for ApplicationRuntime {
    fn drop(&mut self) {
        self.orchestration.stop_background_loops();
        self.orchestration.stop_listener();
        if self.started.load(Ordering::Acquire) {
            self.orchestration.shutdown();
        }
        // Setup errors and unwinding cannot leave a supervised host running.
        if let Err(error) = self.plugins.shutdown() {
            tracing::warn!(%error, "Plugin termination remained unconfirmed during runtime drop");
        }
    }
}
