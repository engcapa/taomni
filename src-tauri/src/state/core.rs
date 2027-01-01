//! Shared core owners. Optional feature implementation state belongs in hosts.
use super::domains::*;
use crate::runtime::paths::ProfilePaths;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;

pub struct CoreState {
    pub paths: ProfilePaths,
    pub tunnels: Arc<crate::tunnel::TunnelRegistry>,
    pub clipboard: Arc<Mutex<Option<arboard::Clipboard>>>,
    pub db: Mutex<rusqlite::Connection>,
    pub notes_db: Mutex<rusqlite::Connection>,
    pub vault: Arc<crate::vault::Vault>,
    /// Serialize shell revocation and resume with their Vault transitions.
    pub(crate) vault_transition: tokio::sync::Mutex<()>,
    pub opencode_go_catalog: Arc<crate::llm::opencode_go::catalog::CatalogService>,
    pub workspace: WorkspaceRuntime,
    pub terminal: TerminalRuntime,
    pub files: FileRuntime,
    pub(crate) local_html: Arc<crate::viewer::local_html::owner::Owner>,
    pub(crate) document_edits: crate::viewer::document_commit::DocumentEdits,
    pub(crate) proxy_editor: crate::proxy::editor::BookOwner,
    pub database: DatabaseRuntime,
    pub agent: AgentRuntime,
    /// Single-writer orchestration client (no strong reference back to AppState).
    pub orchestration: crate::orchestration::OrchestrationClient,
    // Declared last: all stores and runtime owners close before profile locks release.
    pub(crate) _profile: Arc<crate::runtime::profile::ProfileRuntimeLeases>,
}

impl CoreState {
    // Neither desktop nor headless Core creates a legacy writer. Keep the
    // first-migration decision compiled into this composition, outside IPC.
    pub(crate) const LEGACY_DOCUMENT_WRITERS_ACTIVE: bool = false;

    pub(crate) fn new(
        paths: ProfilePaths,
        db: rusqlite::Connection,
        notes_db: rusqlite::Connection,
        vault: Arc<crate::vault::Vault>,
        profile: Arc<crate::runtime::profile::ProfileRuntimeLeases>,
    ) -> Self {
        let sdk = Arc::new(crate::sdk::SdkManager::load(
            paths.config.join("taomni/sdk.json"),
        ));
        let lsp = Arc::new(crate::lsp::LspManager::with_sdk(sdk.clone()));
        let dap = Arc::new(crate::dap::DapManager::with_lsp(lsp.clone()));
        let proxy_editor = crate::proxy::editor::BookOwner::default();
        let local_html = Arc::new(crate::viewer::local_html_policy::offline_owner(
            profile.generation.as_str(),
            &db,
        ));
        // The first explicit lock event can arrive long after a locked startup.
        if !vault
            .status()
            .is_ok_and(|status| status.state != crate::vault::VaultStateKind::Locked)
        {
            local_html.set_locked(true);
        }
        let mut orch_service = crate::orchestration::OrchestrationService::open_persistent(
            &paths.data,
            profile.generation.as_str(),
        )
        .unwrap_or_else(|error| {
            tracing::error!(%error, "Persistent orchestration unavailable, disabling Fleet");
            let mut disabled = crate::orchestration::OrchestrationService::open_in_memory(
                profile.generation.as_str(),
            )
            .expect("disabled orchestration service");
            disabled.disable_after_open_failure(&error);
            disabled
        });
        // A persisted Vault starts locked after Core restart. Do not admit
        // orchestration writes while actual Vault authority is unavailable.
        if !orch_service.is_frozen() {
            if let Err(error) = orch_service.initialize_vault_authority(&vault) {
                tracing::error!(
                    ?error,
                    "Could not initialize orchestration Vault authority; disabling Fleet"
                );
                orch_service.shutdown();
            }
        }
        // R5-08: Wire production Vault-backed `RusshRemoteTransport` on CoreState startup!
        orch_service.attach_ssh_transport(Arc::new(
            crate::orchestration::p3_ssh_transport::RusshRemoteTransport::with_vault(vault.clone()),
        ));
        let db_connections = Arc::new(RwLock::new(HashMap::new()));
        let sftp_sessions = Arc::new(RwLock::new(HashMap::new()));
        let oss_sessions = Arc::new(RwLock::new(HashMap::new()));
        orch_service.live_reads = Some(crate::orchestration::live_reads::LiveReads {
            db: Arc::downgrade(&db_connections),
            sftp: Arc::downgrade(&sftp_sessions),
            storage: Arc::downgrade(&oss_sessions),
            lsp: Arc::downgrade(&lsp),
            dap: Arc::downgrade(&dap),
            vault: Arc::downgrade(&vault),
            proxy_db: db.path().map(std::path::PathBuf::from),
            settings_proxy_path: crate::proxy::default_app_proxy_path(),
        });
        let orchestration = crate::orchestration::OrchestrationClient::new(Arc::new(orch_service));
        Self {
            paths,
            local_html,
            document_edits: Default::default(),
            proxy_editor,
            _profile: profile,
            tunnels: Arc::new(crate::tunnel::TunnelRegistry::new()),
            clipboard: Arc::new(Mutex::new(None)),
            db: Mutex::new(db),
            notes_db: Mutex::new(notes_db),
            vault,
            vault_transition: Default::default(),
            opencode_go_catalog: crate::llm::opencode_go::catalog::shared_catalog(),
            workspace: WorkspaceRuntime { lsp, dap, sdk },
            terminal: TerminalRuntime {
                terminals: Arc::new(RwLock::new(HashMap::new())),
                terminal_outputs: Arc::new(crate::terminal::TerminalOutputHub::new()),
                ssh_auth_responders: Arc::new(Mutex::new(HashMap::new())),
                local_directory_runtime: Arc::new(Mutex::new(HashMap::new())),
            },
            files: FileRuntime {
                sftp_sessions,
                transfers: Arc::new(RwLock::new(HashMap::new())),
                oss_sessions,
                read_handles: Arc::new(Mutex::new(HashMap::new())),
                write_handles: Arc::new(Mutex::new(HashMap::new())),
            },
            database: DatabaseRuntime {
                db_connections,
                hbase_sessions: Arc::new(RwLock::new(HashMap::new())),
            },
            agent: AgentRuntime {
                cc_processes: tokio::sync::Mutex::new(HashMap::new()),
                codex_processes: tokio::sync::Mutex::new(HashMap::new()),
                acp_processes: tokio::sync::Mutex::new(HashMap::new()),
                acp_media_processes: tokio::sync::Mutex::new(HashMap::new()),
                chat_runs: Arc::new(crate::chat::run::ChatRunRegistry::new(HashMap::new())),
                cc_pending_tool_calls: Arc::new(Mutex::new(HashMap::new())),
                cc_pending_permissions: Arc::new(Mutex::new(HashMap::new())),
                pending_approvals: Default::default(),
                thread_windows: Arc::new(crate::windowing::thread_delivery::ThreadWindows::new()),
                captures: Arc::new(crate::agent::capture::CaptureRegistry::new(
                    std::env::temp_dir().join("taomni-cc-captures"),
                )),
                cc_capture_cancels: Arc::new(Mutex::new(HashMap::new())),
                agent_thread_cwd: Arc::new(Mutex::new(HashMap::new())),
                cc_tab_sessions: Arc::new(Mutex::new(HashMap::new())),
                cc_tab_windows: Arc::new(Mutex::new(HashMap::new())),
                agent_db_bindings: Arc::new(RwLock::new(HashMap::new())),
                agent_db_selected_objects: Arc::new(RwLock::new(HashMap::new())),
                agent_code_workspaces: Arc::new(RwLock::new(HashMap::new())),
            },
            orchestration,
        }
    }
}
