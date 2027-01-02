//! Wire request lifecycle: ingress authority, writer admission and commit publication.
use super::OrchestrationService;
use crate::orchestration as orch;
use orch::command_authority::{
    is_read_only_command, must_preserve_effect_receipt, verify_live_mutation,
};
use orch::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationError,
    OrchestrationRequest, OrchestrationResponse, PrincipalRole,
};
use orch::dispatch_cmd::{dispatch_command, req_str};
use orch::store::{OrchestrationStore, now_ms};
use serde_json::json;

#[path = "event_read.rs"]
mod event_read;
#[path = "task_reference_copy.rs"]
mod task_reference_copy;

impl OrchestrationService {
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
        let epoch = match self.capture_request_epoch(request.authority_key()) {
            Ok(epoch) => epoch,
            Err(error) => return OrchestrationResponse::failure(request.request_id, error, None),
        };
        self.execute_at_epoch(principal, request, resolved_settings_proxy, epoch)
    }

    /// Only trusted transports supply this captured request epoch. Never
    /// deserialize it from wire params or silently substitute a newer epoch.
    pub(crate) fn execute_at_epoch(
        &self,
        principal: &AuthenticatedPrincipal,
        request: OrchestrationRequest,
        resolved_settings_proxy: Result<Option<String>, String>,
        request_epoch: u64,
    ) -> OrchestrationResponse {
        if principal.audience == orch::delegate_authority::AUDIENCE
            && (request.command != "domain.execute"
                || !matches!(
                    request.params["action"].as_str(),
                    Some("delegate.task" | "delegate.status")
                ))
        {
            return OrchestrationResponse::failure(
                request.request_id,
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.delegateTaskRoleDenied",
                ),
                None,
            );
        }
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
        let authority = request.authority_key();
        if self.read_only && !is_read_only_command(authority) {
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
            let mut host_ctx = orch::dispatch_cmd::DispatchHostContext {
                diagnostic_read: None,
                period_approval: None,
                vault_locked: self.is_vault_locked(),
                vault_epoch: self.vault_epoch(),
                instance_id: self.instance_id().to_owned(),
                data_dir: self.data_dir.clone(),
                resolved_settings_proxy: resolved_settings_proxy.clone(),
                desktop_actions: self.desktop_actions.clone(),
                core_plugins: self.plugin_registry.clone(),
                live_plugins: self.live_plugin_registry(),
                #[cfg(target_os = "linux")]
                worktree_inputs: self.worktree_inputs.clone(),
                acp_documents: self.acp_documents.clone(),
                previews: self.previews.clone(),
            };
            let res = self.store_guard().and_then(|mut store| {
                host_ctx.vault_locked = request.command == "events.since" || self.is_vault_locked();
                orch::admission::authorize(&store, principal, &request)?;
                dispatch_command(&mut store, principal, &request, now_ms(), None, &host_ctx)
            });
            return match res {
                Ok((seq, result, next)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, next)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if let Err(error) = verify_live_mutation(self, authority, request_epoch) {
            return OrchestrationResponse::failure(request.request_id, error, None);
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
        if request.requests_cline_probe() {
            return orch::cline_probe::execute(self, principal, request, request_epoch);
        }
        if request.command == "platform.probe"
            && orch::host_probe::eligible(principal)
            && self.is_primary_writer()
            && !self.is_vault_locked()
        {
            return orch::host_probe::execute(self, principal, request, request_epoch);
        }
        if request.command == "usage.scan_cancel" {
            let result = orch::usage_scan_jobs::verify_owner(principal)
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
        // A watch report contains private, revocable metadata. Bypass
        // mutation receipts so replay cannot revive a prior observation.
        if request.command == "pr.watch" && request.params["mode"] == "checks" {
            return match orch::pr_poll::report::execute(self, principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if request.command == "pr.delivery" {
            return match self.delivery(principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if orch::plugin_rates::matches_request(&request) {
            return match orch::plugin_rates::execute(self, principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if orch::worker_sessions::matches_request(&request) {
            return match self.worker_session_read(principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(error) => OrchestrationResponse::failure(request.request_id, error, None),
            };
        }
        if orch::sqlite_object_service::matches_request(principal, &request) {
            return match self.read_sqlite_object(principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if orch::live_reads::matches_request(&request) {
            return match self.read_live_session(principal, &request, request_epoch) {
                Ok((seq, result)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, None)
                }
                Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
            };
        }
        if request.command == "mcp.server_status" {
            let res = self.with_store(|s| {
                orch::admission::authorize(s, principal, &request).map_err(|e| e.message_key)?;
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
            return match orch::p3_dispatch::execute_ssh_verified_service(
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
            return match orch::usage_pricing_cmd::execute_pricing_refresh_service(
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
        if request.command == "usage.scan" {
            return match orch::usage_import::execute(self, principal, &request, request_epoch) {
                Ok((seq, result, next)) => {
                    OrchestrationResponse::success(request.request_id, seq, result, next)
                }
                Err(error) => OrchestrationResponse::failure(request.request_id, error, None),
            };
        }
        let mut host_ctx = orch::dispatch_cmd::DispatchHostContext {
            diagnostic_read: None,
            period_approval: None,
            vault_locked: self.is_vault_locked(),
            vault_epoch: request_epoch,
            instance_id: self.instance_id().to_owned(),
            data_dir: self.data_dir.clone(),
            resolved_settings_proxy,
            desktop_actions: self.desktop_actions.clone(),
            core_plugins: self.plugin_registry.clone(),
            live_plugins: self.live_plugin_registry(),
            #[cfg(target_os = "linux")]
            worktree_inputs: self.worktree_inputs.clone(),
            acp_documents: self.acp_documents.clone(),
            previews: self.previews.clone(),
        };
        let verify_domain_epoch = || {
            if request.command == "domain.execute" {
                verify_live_mutation(self, authority, request_epoch)?;
            }
            Ok(())
        };
        // A large subscription review may require a scoped replay. Do
        // that work outside the write transaction and recheck after admission.
        let period = self
            .period_scans
            .prepare(self, principal, &request, request_epoch);
        let result = self.commit_for_request(authority, request_epoch, |store| {
            // The snapshot above may have been taken before waiting for the
            // writer. Recheck the live epoch under the writer.
            verify_live_mutation(self, authority, request_epoch)?;
            orch::admission::authorize(store, principal, &request)?;
            verify_live_mutation(self, authority, request_epoch)?;
            host_ctx.vault_locked = if request.command == "events.since" {
                !self.can_read_private_events(principal, request_epoch)
            } else {
                self.is_vault_locked()
            };
            host_ctx.diagnostic_read =
                orch::worker_sessions::diagnosis::lookup(self, store, principal, &request);
            host_ctx.period_approval = period
                .and_then(|value| value.admit(self, store))
                .map(Box::new);
            #[cfg(unix)]
            if request.command == "domain.execute"
                && request.params["action"] == orch::file_stat::LIST
            {
                orch::file_stat::limit::guard(
                    self,
                    store,
                    principal,
                    &request.params,
                    request_epoch,
                )?;
            }
            let dispatch = |store: &mut OrchestrationStore| {
                store.live_authorization(|store| {
                    dispatch_command(store, principal, &request, now_ms(), pin, &host_ctx)
                })
            };
            // Diagnostic evidence can require the original subscriber
            // through both preparation and the final mailbox decision.
            if let Some(sub) = host_ctx
                .diagnostic_read
                .as_ref()
                .and_then(|e| e.subscriber.as_deref())
            {
                return self.with_owner_subscription(sub, || {
                    verify_live_mutation(self, authority, request_epoch)?;
                    dispatch(store)
                });
            }
            if request.command == "domain.execute" && request.params.get("taskReference").is_some()
            {
                let deny = || {
                    OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.taskCopyUnavailable",
                    )
                };
                if !self.is_primary_writer()
                    || principal.channel != "desktop:main"
                    || !orch::domain_auth::is_desktop_human(principal)
                {
                    return Err(deny());
                }
                let sub = request.params["taskReference"]["subscriptionId"]
                    .as_str()
                    .ok_or_else(deny)?;
                return self.with_owner_subscription(sub, || {
                    if task_reference_copy::subscription(
                        &store.conn,
                        store.generation(),
                        &request.params,
                        now_ms(),
                    )
                    .as_deref()
                        != Some(sub)
                    {
                        return Err(deny());
                    }
                    verify_live_mutation(self, authority, request_epoch)?;
                    dispatch(store)
                });
            }
            dispatch(store)
        });
        match result {
            Ok((seq, result, next)) => {
                if request.command == "events.since" && !host_ctx.vault_locked {
                    return self.publish_private_events(
                        principal,
                        request_epoch,
                        request.request_id,
                        seq,
                        result,
                    );
                }
                if request.command == "checkpoint.capture" {
                    let finished = orch::checkpoint_publication::finish(
                        self,
                        principal,
                        &request,
                        request_epoch,
                        result,
                        next.is_some(),
                    );
                    return match finished {
                        Ok((seq, value)) => {
                            OrchestrationResponse::success(request.request_id, seq, value, next)
                        }
                        Err(error) => {
                            OrchestrationResponse::failure(request.request_id, error, None)
                        }
                    };
                }
                #[cfg(target_os = "linux")]
                let result = if request.command == "run.retention"
                    && result.get("historyIntent").is_some()
                {
                    let mut receipt = result;
                    if let Err(error) = orch::retention::finish(
                        self,
                        principal,
                        &request,
                        request_epoch,
                        &mut receipt,
                        next.is_some(),
                    ) {
                        return OrchestrationResponse::failure(request.request_id, error, None);
                    }
                    receipt
                } else {
                    result
                };
                // Do not release even a fresh domain result if Vault locks
                // while its operation holds the writer. The commit/fence
                // remains durable; denial does not retry or undo an effect.
                if let Err(err) = verify_domain_epoch() {
                    return OrchestrationResponse::failure(request.request_id, err, None);
                }
                if let Err(err) = orch::domain_replay::verify_live_release(
                    self,
                    principal,
                    &request,
                    &result,
                    host_ctx.vault_epoch,
                    verify_domain_epoch,
                ) {
                    return OrchestrationResponse::failure(request.request_id, err, None);
                }
                let result = if request.command == "domain.execute"
                    && request.params["action"] == orch::wsl_inventory::ACTION
                {
                    match orch::wsl_inventory::finish(
                        self,
                        principal,
                        &request,
                        request_epoch,
                        &result,
                    ) {
                        Ok(view) => view,
                        Err(error) => {
                            return OrchestrationResponse::failure(request.request_id, error, None);
                        }
                    }
                } else if request.command == "domain.execute"
                    && request.params["action"] == orch::serial_inventory::ACTION
                {
                    match orch::serial_inventory::finish(
                        self,
                        principal,
                        &request,
                        request_epoch,
                        &result,
                    ) {
                        Ok(view) => view,
                        Err(error) => {
                            return OrchestrationResponse::failure(request.request_id, error, None);
                        }
                    }
                } else if request.command == "domain.execute"
                    && request.params["action"] == orch::interface_inventory::ACTION
                {
                    match orch::interface_inventory::finish(
                        self,
                        principal,
                        &request,
                        request_epoch,
                        &result,
                    ) {
                        Ok(view) => view,
                        Err(error) => {
                            return OrchestrationResponse::failure(request.request_id, error, None);
                        }
                    }
                } else {
                    result
                };
                OrchestrationResponse::success(request.request_id, seq, result, next)
            }
            Err(err) => OrchestrationResponse::failure(request.request_id, err, None),
        }
    }

    /// Internal state-only transitions hand ownership to a cleanup path at
    /// COMMIT. Never discard that ownership on a subsequent revocation.
    /// Callers must separately authorize every effect and response.
    pub(crate) fn commit_admitted<T>(
        &self,
        command: &str,
        epoch: u64,
        write: impl FnOnce(&mut OrchestrationStore) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        let mut guard = None;
        let result = self.commit(|store| {
            verify_live_mutation(self, command, epoch)?;
            let value = write(store)?;
            guard = Some(self.authority_guard(command, epoch)?);
            Ok(value)
        });
        drop(guard);
        result
    }

    /// Admission under the writer plus an authority guard held *through*
    /// SQLite COMMIT. A revoked state-only mutation rolls back atomically.
    /// Already-submitted non-SQLite effects keep their receipt, but stale
    /// authority never releases their response or permits automatic replay.
    pub(crate) fn commit_for_request<T>(
        &self,
        command: &str,
        request_epoch: u64,
        write: impl FnOnce(&mut OrchestrationStore) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        if !must_preserve_effect_receipt(command) && !is_read_only_command(command) {
            let result = self.commit_admitted(command, request_epoch, write)?;
            verify_live_mutation(self, command, request_epoch)?;
            return Ok(result);
        }
        let mut release_denied = None;
        let result = self.commit(|store| {
            verify_live_mutation(self, command, request_epoch)?;
            let value = write(store)?;
            if must_preserve_effect_receipt(command) {
                release_denied = verify_live_mutation(self, command, request_epoch).err();
            }
            Ok(value)
        })?;

        if let Some(error) = release_denied {
            return Err(error);
        }
        verify_live_mutation(self, command, request_epoch)?;
        Ok(result)
    }
}
