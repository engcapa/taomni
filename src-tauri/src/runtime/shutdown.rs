//! Shared graceful preparation and idempotent final teardown.
use super::ApplicationRuntime;
use crate::state::AppState;
use tauri::Manager;

pub(crate) enum ExitAction {
    Quit(Option<String>),
    Restart(Option<String>),
    UpgradeMfa(super::mfa_restart::MfaRestart, Option<String>),
}

pub(crate) async fn request(app: tauri::AppHandle, action: ExitAction) -> Result<(), String> {
    let quiet = std::sync::Mutex::new(None);
    let restarting = !matches!(&action, ExitAction::Quit(_));
    let approval = match &action {
        ExitAction::Quit(id) | ExitAction::Restart(id) | ExitAction::UpgradeMfa(_, id) => {
            id.clone()
        }
    };
    if approval.is_none() {
        app.state::<AppState>()
            .core
            .browser
            .ensure_unguarded_safe()?;
    }
    let (completion, finished) = tokio::sync::oneshot::channel();
    app.state::<crate::app_exit::ExitGate>()
        .run(
            async {
                // Backup needs live stores/services. No permanent stop until all
                // fallible cleanup has succeeded, so a refused exit can be retried.
                crate::backup::scheduler::prepare_exit(&app, restarting).await;
                crate::sockscap::prepare_for_exit(&app, app.state::<AppState>()).await?;
                crate::screenshot::wait_for_recovery_recording().await?;
                // Keep this reversible barrier through commit. Confirmation
                // failures reach the existing exit UI before other owners stop.
                let plugins = app.state::<AppState>().plugins.clone();
                let guard = tauri::async_runtime::spawn_blocking(move || plugins.quiesce())
                    .await.map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())?;
                let state = app.state::<AppState>();
                if let Some(operation) = approval.as_deref() {
                    state.core.browser.recheck_exit(operation).await?;
                }
                state.core.browser.prepare_for_exit(&app, approval.as_deref())?;
                *quiet.lock().expect("exit quiescence poisoned") = Some(guard);
                Ok(())
            },
            || {
                // Commit owns teardown independently of the caller's IPC future.
                // A renderer reload/cancellation cannot reset a partly stopped app.
                let app = app.clone();
                let guard = quiet.lock().expect("exit quiescence poisoned").take();
                tauri::async_runtime::spawn(async move {
                    let _guard = guard;
                    // Bind to the live site engine while the approved original views still exist.
                    // An aborted teardown drops and unregisters these passive observations.
                    let sites = app.state::<AppState>().core.browser.observe_regular_user_exit(&app);
                    if let Err(error) = app.state::<ApplicationRuntime>()
                        .shutdown(&app.state::<AppState>())
                        .await
                    {
                        tracing::warn!(%error, "Application remains open after unconfirmed plugin teardown");
                        app.state::<AppState>().core.browser.resume_after_refused_exit();
                        app.state::<crate::app_exit::ExitGate>().refuse_teardown();
                        let _ = completion.send(Err(error));
                        return;
                    }
                    // Last fallible cleanup succeeded: let every window apply
                    // and acknowledge finalized browser discards before any
                    // window or native view is destroyed.
                    let finalized = app.state::<AppState>().core.browser.finalize_actors();
                    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(2500);
                    while finalized.iter().any(|(s, id)| s.exit_finalize_pending(id)) && tokio::time::Instant::now() < deadline {
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                    for (s, id) in finalized { let pending = s.exit_finalize_pending_windows(&id); if !pending.is_empty() { tracing::warn!(pending_windows = pending.len(), "Browser final receipts timed out after confirmed teardown"); } }
                    app.state::<AppState>().core.browser.shutdown(&app);
                    sites.finish(&app).await;
                    crate::webview_recovery::closing_all(&app);
                    app.state::<crate::app_exit::ExitGate>()
                        .allow_platform_exit();
                    match action {
                        ExitAction::Quit(_) => {
                            let _ = completion.send(Ok(()));
                            app.exit(0);
                        }
                        ExitAction::Restart(_) => {
                            let _ = completion.send(Ok(()));
                            app.restart();
                        }
                        ExitAction::UpgradeMfa(handoff, _) => match handoff.approve() {
                            Ok(approval) => {
                                app.manage(approval);
                                let _ = completion.send(Ok(()));
                                app.exit(0);
                            }
                            Err(error) => {
                                tracing::error!(%error, "MFA handoff failed during restart");
                                let _ = completion.send(Err(error));
                                app.restart();
                            }
                        },
                    }
                });
            },
        )
        .await?;
    finished.await.map_err(|error| error.to_string())??;
    Ok(())
}

pub(crate) fn handle_exit_requested(
    app: &tauri::AppHandle,
    code: Option<i32>,
    api: &tauri::ExitRequestApi,
) {
    let Some(gate) = app.try_state::<crate::app_exit::ExitGate>() else {
        return;
    };
    if gate.platform_exit_allowed() {
        return;
    }
    if gate.is_committed() {
        api.prevent_exit();
        return;
    }
    // Tauri cannot prevent its restart exit code; the backend restart command
    // prepares first. Direct process-plugin restarts still get final fallback.
    if code == Some(tauri::RESTART_EXIT_CODE) {
        return;
    }
    api.prevent_exit();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = request(app, ExitAction::Quit(None)).await {
            tracing::warn!(%error, "Application remains open after refused exit");
        }
    });
}

pub(crate) fn final_exit(app: &tauri::AppHandle) {
    crate::viewer::shutdown();
    crate::screenshot::shutdown();
    if let (Some(runtime), Some(state)) = (
        app.try_state::<ApplicationRuntime>(),
        app.try_state::<AppState>(),
    ) {
        state.core.browser.shutdown(app);
        if let Err(error) = tauri::async_runtime::block_on(runtime.shutdown(&state)) {
            tracing::warn!(%error, "Final plugin termination was not confirmed");
        }
        crate::sockscap::shutdown_on_exit(app, &state);
    }
}

pub(super) async fn stop_business_runtimes(state: &AppState) {
    // Listener shutdown is bounded; all remaining task owners still cancel.
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        state.legacy.mobile.stop(),
    )
    .await;
    let runs = std::mem::take(&mut *state.core.agent.chat_runs.lock().await);
    for (_, run) in runs {
        run.stop().await;
    }
    let cc = std::mem::take(&mut *state.core.agent.cc_processes.lock().await);
    for (_, process) in cc {
        process.stop().await;
    }
    let codex = std::mem::take(&mut *state.core.agent.codex_processes.lock().await);
    for (_, process) in codex {
        process.stop().await;
    }
    let acp = std::mem::take(&mut *state.core.agent.acp_processes.lock().await);
    for (_, process) in acp {
        process.stop().await;
    }
    let media = std::mem::take(&mut *state.core.agent.acp_media_processes.lock().await);
    for (_, process) in media {
        process.stop().await;
    }
    state.core.workspace.dap.shutdown().await;
    state.core.workspace.lsp.shutdown().await;
    let terminals = std::mem::take(&mut *state.core.terminal.terminals.write().await);
    for (_, terminal) in terminals {
        match terminal {
            crate::terminal::ActiveTerminal::Local { child, .. } => {
                if let Ok(mut child) = child.lock() {
                    let _ = child.kill();
                }
            }
            crate::terminal::ActiveTerminal::Ssh {
                forwards, handle, ..
            } => {
                for task in forwards.lock().await.drain(..) {
                    task.abort();
                }
                let _ = handle
                    .disconnect(russh::Disconnect::ByApplication, "Application exiting", "")
                    .await;
            }
        }
    }
    for transfer in state.core.files.transfers.read().await.values() {
        transfer.cancel();
    }
    state
        .core
        .files
        .read_handles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    state
        .core
        .files
        .write_handles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    let servers = std::mem::take(&mut *state.legacy.servers.running.lock().await);
    for (_, server) in servers {
        server.cancel.cancel();
        server.task.abort();
        if let Some(task) = server.auto_stop_task {
            task.abort();
        }
    }
    let tunnels = std::mem::take(&mut *state.core.tunnels.running.lock().await);
    for (_, tunnel) in tunnels {
        tunnel.task.abort();
        for bridge in tunnel.bridges.lock().await.drain(..) {
            bridge.abort();
        }
    }
    state
        .legacy
        .remote_desktop
        .vnc_sessions
        .write()
        .await
        .clear();
    state
        .legacy
        .remote_desktop
        .rdp_sessions
        .write()
        .await
        .clear();
}
