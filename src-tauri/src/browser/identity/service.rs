//! `BrowserService` integration for identity directory, activation and
//! Core-issued decision resolution.

use super::super::model::{BrowserError, ErrorCode};
use super::super::service::{BrowserService, EmitJob, Inner};
use super::super::session::{LeaseState, new_id as session_id};
use super::access::{already_resolved, resolve_pending};
use super::directory::{apply_action, load_or_create, prepare_and_write};
use super::storage::ensure_identity_partition;
use super::types::*;
use crate::browser::store::now_ms;
use std::sync::Arc;

fn attach_request(error: BrowserError, request_id: &str) -> BrowserError {
    let trimmed = request_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_REQUEST_ID_LEN
        || trimmed.chars().any(char::is_control)
    {
        error
    } else {
        error.request(trimmed)
    }
}

fn policy(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
}

fn stale(detail: &str) -> BrowserError {
    BrowserError::stale_owner(detail)
}

enum ActivationPlan {
    AlreadyActive(BrowserBinding),
    Switch {
        old_lease_id: String,
        old_epoch: u64,
        group_id: String,
        target_id: String,
    },
}

impl BrowserService {
    pub(crate) fn ensure_identity_directory(&self, inner: &mut Inner) -> Result<(), BrowserError> {
        if self.paths.private_browser() {
            return Err(BrowserError::policy_denied("regular-identity-only"));
        }
        {
            let _guard = self
                .directory_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let directory = load_or_create(&self.paths)?;
            inner.identity.directory = Some(directory);
        }
        Ok(())
    }

    pub(crate) fn identity_list(&self) -> Result<IdentityDirectorySnapshot, BrowserError> {
        let mut inner = self.lock();
        if inner.down {
            return Err(BrowserError::unavailable("shutting-down"));
        }
        self.ensure_identity_directory(&mut inner)?;
        Ok(inner
            .identity
            .directory
            .as_ref()
            .map(|directory| directory.snapshot())
            .unwrap_or(IdentityDirectorySnapshot {
                startup: Default::default(),
                cleanup_pending: Vec::new(),
                rules: Vec::new(),
                identities: Vec::new(),
                default_id: String::new(),
                revision: 0,
            }))
    }

    pub(crate) fn identity_apply(
        self: &Arc<Self>,
        app: Option<&tauri::AppHandle>,
        caller: &str,
        request_id: &str,
        expected_revision: u64,
        action: IdentityAction,
    ) -> Result<IdentityApplyResult, BrowserError> {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let request_id =
            validate_request_id(request_id).map_err(|error| attach_request(error, request_id))?;
        let result = {
            let mut inner = self.lock();
            if inner.down {
                return Err(attach_request(
                    BrowserError::unavailable("shutting-down"),
                    &request_id,
                ));
            }
            if inner.exiting {
                return Err(attach_request(
                    BrowserError::unavailable("exiting"),
                    &request_id,
                ));
            }
            let _directory_guard = self
                .directory_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            inner.identity.directory = Some(
                load_or_create(&self.paths).map_err(|error| attach_request(error, &request_id))?,
            );
            if let Some(cached) = inner.identity.cached_apply(caller, &request_id) {
                return Ok(cached);
            }
            let current = inner.identity.directory.as_ref().cloned().ok_or_else(|| {
                attach_request(BrowserError::storage("identity-directory"), &request_id)
            })?;
            if expected_revision != current.revision {
                return Ok(IdentityApplyResult {
                    accepted: false,
                    conflict: true,
                    request_id: request_id.clone(),
                    directory: current.snapshot(),
                });
            }
            let (next, created) = apply_action(&current, &action)
                .map_err(|error| attach_request(error, &request_id))?;
            if let (IdentityAction::CreateFromCurrent { copy, .. }, Some(id)) =
                (&action, created.as_deref())
            {
                super::copy::prepare_copy_and_write(self, id, &next, copy)
            } else {
                prepare_and_write(&self.paths, &next, created.as_deref())
            }
            .map_err(|error| attach_request(error, &request_id))?;
            inner.identity.directory = Some(next.clone());
            let result = IdentityApplyResult {
                accepted: true,
                conflict: false,
                request_id: request_id.clone(),
                directory: next.snapshot(),
            };
            inner
                .identity
                .remember_apply(caller, &request_id, result.clone());
            self.push_identity_change(&mut inner, next.revision);
            result
        };
        self.flush();
        Ok(result)
    }

    fn push_identity_change(&self, inner: &mut Inner, revision: u64) {
        let mut windows: Vec<String> = inner
            .identity
            .bindings
            .iter()
            .filter(|(window, binding)| {
                inner.session.leases.iter().any(|lease| {
                    lease.window_label == **window
                        && lease.lease_id == binding.lease_id
                        && lease.epoch == binding.epoch
                        && lease.epoch == inner.session.epoch
                })
            })
            .map(|(window, _)| window.clone())
            .collect();
        windows.sort();
        windows.dedup();
        for window in windows {
            inner
                .outbox
                .push(EmitJob::IdentityChange { window, revision });
        }
    }

    fn prepare_identity_target(&self, identity_id: &str) -> Result<(), BrowserError> {
        #[cfg(test)]
        let hook = self
            .test
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .identity_prepare
            .clone();
        #[cfg(not(test))]
        let hook: Option<Arc<dyn Fn(&str) -> Result<(), BrowserError> + Send + Sync>> = None;
        let _ = &hook;
        if let Some(hook) = hook {
            hook(identity_id)?;
        }
        ensure_identity_partition(&self.paths, identity_id)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn identity_activate(
        self: &Arc<Self>,
        app: Option<&tauri::AppHandle>,
        caller: &str,
        request_id: &str,
        identity_id: &str,
        mount_id: &str,
    ) -> Result<IdentityActivateResult, BrowserError> {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let request_id =
            validate_request_id(request_id).map_err(|error| attach_request(error, request_id))?;
        let identity_id = identity_id.trim();
        if self.scoped_id().is_some_and(|id| id != identity_id) {
            return Err(attach_request(
                policy("identity-window-switch-required"),
                &request_id,
            ));
        }
        let mount_id = mount_id.trim();
        if mount_id.is_empty() || mount_id.len() > 128 || mount_id.chars().any(char::is_control) {
            return Err(attach_request(policy("mount-id"), &request_id));
        }
        let plan = {
            let mut inner = self.lock();
            if inner.down {
                return Err(attach_request(
                    BrowserError::unavailable("shutting-down"),
                    &request_id,
                ));
            }
            if inner.exiting {
                return Err(attach_request(
                    BrowserError::unavailable("exiting"),
                    &request_id,
                ));
            }
            self.ensure_identity_directory(&mut inner)
                .map_err(|error| attach_request(error, &request_id))?;
            if let Some(cached) = inner.identity.cached_activation(caller, &request_id) {
                return Ok(cached);
            }
            let lease = inner
                .session
                .leases
                .iter()
                .filter(|lease| lease.window_label == caller)
                .max_by_key(|lease| lease.created_seq)
                .cloned()
                .ok_or_else(|| attach_request(stale("lease"), &request_id))?;
            if lease.epoch != inner.session.epoch {
                return Err(attach_request(stale("epoch"), &request_id));
            }
            if lease.mount_id != mount_id {
                return Err(attach_request(stale("mount"), &request_id));
            }
            let binding = inner
                .identity
                .binding_for(caller)
                .cloned()
                .ok_or_else(|| attach_request(stale("binding"), &request_id))?;
            if binding.lease_id != lease.lease_id || binding.window_label != caller {
                return Err(attach_request(stale("binding"), &request_id));
            }
            let target = inner
                .identity
                .directory
                .as_ref()
                .and_then(|directory| {
                    directory
                        .identities
                        .iter()
                        .find(|identity| identity.id == identity_id)
                })
                .cloned()
                .ok_or_else(|| {
                    attach_request(
                        BrowserError::new(ErrorCode::NotFound, false).detail("identity"),
                        &request_id,
                    )
                })?;
            if target.state != IdentityState::Active {
                return Err(attach_request(policy("identity-disabled"), &request_id));
            }
            let already_active = binding.context.kind == BrowserContextKind::Regular
                && binding.context.identity_id.as_deref() == Some(identity_id);
            if already_active {
                ActivationPlan::AlreadyActive(binding)
            } else {
                ActivationPlan::Switch {
                    old_lease_id: lease.lease_id.clone(),
                    old_epoch: lease.epoch,
                    group_id: lease.group_id.clone(),
                    target_id: target.id,
                }
            }
        };

        let binding = match plan {
            ActivationPlan::AlreadyActive(binding) => binding,
            ActivationPlan::Switch {
                old_lease_id,
                old_epoch,
                group_id,
                target_id,
            } => {
                self.prepare_identity_target(&target_id)
                    .map_err(|error| attach_request(error, &request_id))?;
                let mut inner = self.lock();
                if inner.down {
                    return Err(attach_request(
                        BrowserError::unavailable("shutting-down"),
                        &request_id,
                    ));
                }
                if inner.exiting {
                    return Err(attach_request(
                        BrowserError::unavailable("exiting"),
                        &request_id,
                    ));
                }
                let lease_alive = inner.session.leases.iter().any(|lease| {
                    lease.lease_id == old_lease_id
                        && lease.window_label == caller
                        && lease.epoch == old_epoch
                        && lease.epoch == inner.session.epoch
                });
                let binding_alive = inner
                    .identity
                    .binding_for(caller)
                    .is_some_and(|binding| binding.lease_id == old_lease_id);
                if !lease_alive || !binding_alive {
                    return Err(attach_request(stale("lease"), &request_id));
                }
                let target_active = inner
                    .identity
                    .directory
                    .as_ref()
                    .and_then(|directory| {
                        directory
                            .identities
                            .iter()
                            .find(|identity| identity.id == target_id)
                    })
                    .is_some_and(|identity| identity.state == IdentityState::Active);
                if !target_active {
                    return Err(attach_request(policy("identity-disabled"), &request_id));
                }
                inner
                    .session
                    .leases
                    .retain(|lease| lease.window_label != caller);
                let seq = inner.session.next_seq();
                let lease = LeaseState {
                    lease_id: session_id("lease"),
                    epoch: inner.session.epoch,
                    group_id: group_id.clone(),
                    window_label: caller.to_string(),
                    mount_id: mount_id.to_string(),
                    created_seq: seq,
                };
                inner.session.leases.push(lease.clone());
                let generation = inner.generation.clone();
                let binding = BrowserBinding {
                    mount_id: mount_id.to_string(),
                    lease_id: lease.lease_id.clone(),
                    epoch: lease.epoch,
                    window_label: caller.to_string(),
                    group_id,
                    context: BrowserContext::regular(target_id, generation.clone()),
                    generation,
                };
                inner.identity.set_binding(binding.clone());
                inner.session.bump();
                binding
            }
        };
        let snapshot = self
            .build_snapshot(caller)
            .ok_or_else(|| attach_request(stale("group"), &request_id))?;
        let result = IdentityActivateResult {
            request_id: request_id.clone(),
            binding,
            snapshot,
        };
        {
            let mut inner = self.lock();
            inner
                .identity
                .remember_activation(caller, &request_id, result.clone());
        }
        Ok(result)
    }

    pub(crate) fn decision_resolve(
        &self,
        caller: &str,
        request_id: &str,
        choice: DecisionChoice,
        scope: Option<DecisionScope>,
    ) -> Result<DecisionResolveResult, BrowserError> {
        let request_id =
            validate_request_id(request_id).map_err(|error| attach_request(error, request_id))?;
        let mut inner = self.lock();
        if inner.down {
            return Err(attach_request(
                BrowserError::unavailable("shutting-down"),
                &request_id,
            ));
        }
        if inner.exiting {
            return Err(attach_request(
                BrowserError::unavailable("exiting"),
                &request_id,
            ));
        }
        self.ensure_identity_directory(&mut inner)
            .map_err(|error| attach_request(error, &request_id))?;
        if inner.identity.resolved_decision(&request_id).is_some() {
            return Ok(already_resolved(&request_id));
        }
        let issued = inner
            .identity
            .access
            .pending
            .iter()
            .find(|item| item.pending.request_id == request_id)
            .cloned()
            .ok_or_else(|| {
                attach_request(
                    BrowserError::new(ErrorCode::NotFound, false).detail("decision"),
                    &request_id,
                )
            })?;
        let pending = issued.pending;
        if pending.window != caller {
            return Err(attach_request(policy("decision-window"), &request_id));
        }
        let live_window = inner.identity.binding_for(caller).is_some_and(|binding| {
            inner.session.leases.iter().any(|lease| {
                lease.window_label == caller
                    && lease.lease_id == binding.lease_id
                    && lease.epoch == binding.epoch
                    && lease.epoch == inner.session.epoch
            })
        });
        if !live_window {
            let _ = inner.identity.access.take_pending(&request_id);
            return Ok(DecisionResolveResult {
                request_id,
                status: DecisionResolveStatus::Discarded,
                decision: None,
                reason: Some("decision-window-closed".into()),
                retry_entry: Some("reopen-window".into()),
            });
        }
        if issued.binding.as_ref() != inner.identity.binding_for(caller) {
            let _ = inner.identity.access.take_pending(&request_id);
            return Ok(DecisionResolveResult {
                request_id,
                status: DecisionResolveStatus::Discarded,
                decision: None,
                reason: Some("decision-binding-changed".into()),
                retry_entry: Some("new-request".into()),
            });
        }
        let current_identity = inner
            .identity
            .binding_for(caller)
            .and_then(|binding| binding.context.identity_id.clone());
        let active = inner.identity.active_identity_ids();
        let now = now_ms();
        let _ = inner.identity.access.take_pending(&request_id);
        let result = resolve_pending(
            &pending,
            choice,
            scope,
            current_identity.as_deref(),
            &active,
            now,
        );
        if let Some(decision) = result.decision.clone() {
            inner.identity.access.remember_resolved(decision);
        }
        Ok(result)
    }

    #[allow(dead_code)] // Pending decisions are produced by permission flows in P1.
    pub(crate) fn register_pending_decision(&self, decision: PendingDecision) {
        let mut inner = self.lock();
        inner.identity.register_pending_decision(decision);
    }
}
