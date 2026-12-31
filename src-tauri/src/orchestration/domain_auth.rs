//! Core-authoritative grant/worktree resolution, bound approval consumption, and live SQLite
//! identity helpers extracted from `domain_dispatch.rs` (R3-06, R3-09).

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::policy::{GrantScope, SensitivityLabel};
use super::store::OrchestrationStore;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub(super) fn is_desktop_human(principal: &AuthenticatedPrincipal) -> bool {
    principal.role == PrincipalRole::Human
        && principal.channel.starts_with("desktop:")
        && principal.dispatch_id.is_none()
}

pub(super) fn resolve_caller_grant_and_root(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    action: &str,
    requested_root: Option<&str>,
    vault_epoch: u64,
    vault_locked: bool,
    now: i64,
) -> Result<(GrantScope, Option<String>), OrchestrationError> {
    let now = store.authorization_now(now);
    if is_desktop_human(principal) {
        let actions: BTreeSet<String> = [
            action.to_string(),
            "worktree:read".into(),
            "worktree:write".into(),
            "worktree:exec".into(),
        ]
        .into_iter()
        .collect();
        let root = requested_root.map(ToOwned::to_owned);
        return Ok((
            GrantScope {
                actions,
                permitted_labels: [SensitivityLabel::Public, SensitivityLabel::Internal]
                    .into_iter()
                    .collect(),
                permitted_destinations: [
                    "local".into(),
                    "local:workspace".into(),
                    "local:desktop".into(),
                    "ssh:fixed-session".into(),
                ]
                .into_iter()
                .collect(),
                worktree_root: root.clone(),
                expires_at_ms: now + 60_000,
                vault_epoch: if vault_locked {
                    vault_epoch.saturating_sub(1)
                } else {
                    vault_epoch
                },
            },
            root,
        ));
    }

    let Some(ref did) = principal.dispatch_id else {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.dispatchBindingRequired",
        ));
    };
    let row: Option<(String, String, i64, String, Option<String>)> = store
        .conn
        .query_row(
            "SELECT t.run_id, d.state, d.epoch, t.requested_scope_json,
                    (SELECT w.worktree_path FROM worktrees w WHERE w.owner_dispatch_id = d.id AND w.task_id=t.id AND w.run_id=t.run_id AND w.quarantined=0 LIMIT 1)
             FROM dispatches d JOIN tasks t ON t.id = d.task_id
             WHERE d.id = ?1 AND d.fenced_at IS NULL",
            [did],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| super::scheduler::store_err("resolve dispatch grant", e))?;
    let Some((run_id, d_state, d_epoch, scope_raw, bound_wt)) = row else {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.staleDispatch",
        ));
    };
    if d_state != "active" || principal.epoch.is_some_and(|e| e as i64 != d_epoch) {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.staleDispatch",
        ));
    }
    if principal.run_id.as_deref().is_some_and(|r| r != run_id) {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.crossRunDenied",
        ));
    }
    let requested_actions: BTreeSet<String> = serde_json::from_str::<Vec<String>>(&scope_raw)
        .unwrap_or_default()
        .into_iter()
        .collect();
    // R4-13 & R5-03: Strictly FAIL-CLOSED and read actions, labels, destinations, expiry, revocation from DB!
    let grant_row: Option<(String, String, String, i64, Option<i64>)> = store
        .conn
        .query_row(
            "SELECT actions_json, labels_json, destinations_json, expires_at, revoked_at FROM grants
             WHERE dispatch_id = ?1 AND run_id = ?2 AND id=(SELECT grant_set_id FROM dispatches WHERE id=?1)
               AND (parent_grant_id IS NULL OR EXISTS (
                   SELECT 1 FROM delegation_ceiling c JOIN grants p ON p.id=c.grant_id
                   WHERE c.task_id=(SELECT task_id FROM dispatches WHERE id=?1)
                     AND c.grant_id=grants.parent_grant_id AND c.expires_at>?3
                     AND NOT EXISTS (SELECT value FROM json_each(grants.labels_json)
                                     EXCEPT SELECT value FROM json_each(p.labels_json))
                     AND NOT EXISTS (SELECT value FROM json_each(grants.destinations_json)
                                     EXCEPT SELECT value FROM json_each(p.destinations_json))))",
            rusqlite::params![did, run_id,now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| super::scheduler::store_err("query dispatch grant", e))?;
    let Some((g_actions_raw, g_labels_raw, g_dests_raw, g_exp, g_rev)) = grant_row else {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.grantRequired",
        ));
    };
    if g_rev.is_some() || g_exp <= now {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.grantRevokedOrExpired",
        ));
    }
    // A leaf grant cannot outlive, expand, or detach from any of its
    // ancestors. The immediate SQL ceiling alone is not a recursive proof.
    super::grant_lineage::dispatch_binding(store, &run_id, did, now)?;
    let g_actions: BTreeSet<String> = serde_json::from_str::<Vec<String>>(&g_actions_raw)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let actions: BTreeSet<String> = requested_actions
        .intersection(&g_actions)
        .cloned()
        .collect();
    let permitted_labels: BTreeSet<SensitivityLabel> =
        serde_json::from_str::<Vec<SensitivityLabel>>(&g_labels_raw)
            .unwrap_or_default()
            .into_iter()
            .collect();
    let mut permitted_destinations: BTreeSet<String> =
        serde_json::from_str::<Vec<String>>(&g_dests_raw)
            .unwrap_or_default()
            .into_iter()
            .collect();
    // Local workspace permission implies ControlledFileExecutor's local destination (never external/personal/cloud).
    if permitted_destinations.contains("local:workspace") {
        permitted_destinations.insert("local".into());
    }
    let expires_at = g_exp;

    if let (Some(bound), Some(req)) = (bound_wt.as_deref(), requested_root) {
        let cb = std::fs::canonicalize(bound).unwrap_or_else(|_| PathBuf::from(bound));
        let cr = std::fs::canonicalize(req).unwrap_or_else(|_| PathBuf::from(req));
        if cb != cr {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.worktreeRootMismatch",
            ));
        }
    }
    // R4-13: NEVER fall back to caller-supplied `requested_root` when no worktree is bound!
    let effective_root = bound_wt;
    Ok((
        GrantScope {
            actions,
            permitted_labels,
            permitted_destinations,
            worktree_root: effective_root.clone(),
            expires_at_ms: expires_at,
            vault_epoch: if vault_locked {
                vault_epoch.saturating_sub(1)
            } else {
                vault_epoch
            },
        },
        effective_root,
    ))
}

/// R5-03: Unified Core authorization check for every `domain.execute` entry point.
pub(super) fn authorize_domain_action(
    store: &OrchestrationStore,
    grant: &GrantScope,
    action: &str,
    required_labels: &[SensitivityLabel],
    required_destination: &str,
    target_path: Option<&Path>,
    current_vault_epoch: u64,
    now: i64,
) -> Result<(), OrchestrationError> {
    grant.authorize(
        action,
        required_labels,
        required_destination,
        current_vault_epoch,
        store.authorization_now(now),
        target_path,
    )
}

/// R5-03: Require a candidate filesystem path to resolve strictly inside the bound worktree
/// for non-desktop-human callers (prevents escaping worktree via `dbPath`/`archivePath`/`destDir`).
pub(super) fn require_contained_in_worktree(
    principal: &AuthenticatedPrincipal,
    effective_root: Option<&str>,
    candidate: &Path,
    must_exist: bool,
) -> Result<PathBuf, OrchestrationError> {
    if is_desktop_human(principal) {
        return Ok(candidate.to_path_buf());
    }
    let root_str = effective_root.ok_or_else(|| {
        OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.worktreeNotBound")
    })?;
    let canon_root = std::fs::canonicalize(root_str).map_err(|_| {
        OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.worktreeNotBound")
    })?;
    if must_exist {
        let canon_cand = std::fs::canonicalize(candidate).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.pathOutsideWorktree",
            )
        })?;
        if !canon_cand.starts_with(&canon_root) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.pathOutsideWorktree",
            ));
        }
        return Ok(canon_cand);
    }
    // Path may not exist yet (e.g. archive extract destination or isolated browser profile subdir).
    let rel = if candidate.is_absolute() {
        let mut probe = candidate.to_path_buf();
        let mut suffix_parts = Vec::new();
        while !probe.exists() {
            let Some(name) = probe.file_name() else {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.pathOutsideWorktree",
                ));
            };
            suffix_parts.push(name.to_os_string());
            if !probe.pop() {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.pathOutsideWorktree",
                ));
            }
        }
        let mut resolved = std::fs::canonicalize(&probe).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.pathOutsideWorktree",
            )
        })?;
        for part in suffix_parts.into_iter().rev() {
            resolved.push(part);
        }
        if !resolved.starts_with(&canon_root) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.pathOutsideWorktree",
            ));
        }
        resolved
    } else {
        super::controlled_exec::resolve_contained_path(&canon_root, candidate, false)?
    };
    if !rel.starts_with(&canon_root) {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.pathOutsideWorktree",
        ));
    }
    Ok(rel)
}

/// A personal-data context is not a code dispatch with one additional label.
/// Any unclassified destination, bound code worktree or non-personal action
/// is incompatible until an independent scoped session/egress broker exists.
pub(super) fn dispatch_has_public_code_egress(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    grant: &GrantScope,
) -> Result<bool, OrchestrationError> {
    if grant.worktree_root.is_some()
        || grant.permitted_destinations.iter().any(|destination| {
            !matches!(
                destination.as_str(),
                "local:personal" | "local:desktop" | "local"
            )
        })
        || grant.actions.iter().any(|action| {
            // An exact owner review has no dispatch, worktree,
            // other action, secondary label or shared destination.
            if matches!(
                action.as_str(),
                "ocr.recognize"
                    | "capture.screenshot"
                    | "voice.transcribe"
                    | "viewer.read_xlsx"
                    | "viewer.read_docx_table"
                    | "viewer.read_csv_range"
                    | "fs.compare_file_metadata"
            ) {
                let owner =
                    AuthenticatedPrincipal::desktop_human("main", principal.authenticated_at_ms);
                return principal != &owner
                    || grant.actions.len() != 1
                    || grant.permitted_destinations.len() != 1
                    || !grant.permitted_destinations.contains("local:desktop")
                    || grant.permitted_labels.len() != 1
                    || !grant
                        .permitted_labels
                        .contains(&SensitivityLabel::Confidential);
            }
            // A fixed task status may only target this owner's desktop.
            // This action is not available through domain.execute or a lease.
            if action == super::local_notice::ACTION {
                let owner =
                    AuthenticatedPrincipal::desktop_human("main", principal.authenticated_at_ms);
                return !cfg!(target_os = "linux")
                    || principal != &owner
                    || grant.actions.len() != 1
                    || grant.permitted_destinations.len() != 1
                    || !grant.permitted_destinations.contains("local:desktop")
                    || grant.permitted_labels.len() != 1
                    || !grant.permitted_labels.contains(&SensitivityLabel::Internal);
            }
            // Device-only removal is never an ordinary dispatch grant.
            if action == "calendar.local.remove" {
                return !is_desktop_human(principal)
                    || principal.channel != "desktop:main"
                    || principal.run_id.is_some()
                    || grant.actions.len() != 1;
            }
            !matches!(
                action.as_str(),
                "mail.search"
                    | "mail.read"
                    | "mail.draft"
                    | "mail.send"
                    | "calendar.list"
                    | "calendar.create"
                    | "contacts.search"
            )
        })
    {
        return Ok(true);
    }
    let Some(ref did) = principal.dispatch_id else {
        return Ok(false);
    };
    let prior_incompatible_effect: bool = store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM effects WHERE dispatch_id=?1 AND kind NOT IN
         ('mail.search','mail.read','mail.draft','mail.send','calendar.list','calendar.create','contacts.search'))",
        [did], |row| row.get(0),
    ).map_err(|e| super::scheduler::store_err("check isolated personal context",e))?;
    Ok(prior_incompatible_effect)
}

/// Validate the live grant and consumed approval again after preparing a
/// sensitive operation, immediately before invoking its controlled executor.
pub(super) fn recheck_before_effect(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    grant: &GrantScope,
    approval_id: Option<&str>,
    now: i64,
) -> Result<i64, OrchestrationError> {
    let now = store.authorization_now(now);
    if grant.expires_at_ms <= now {
        return Err(OrchestrationError::new(
            ErrorCode::Expired,
            false,
            "orch.error.grantRevokedOrExpired",
        ));
    }
    if !is_desktop_human(principal) {
        let run_id = principal.run_id.as_deref().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.dispatchBindingRequired",
            )
        })?;
        let dispatch = principal.dispatch_id.as_deref().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.dispatchBindingRequired",
            )
        })?;
        super::grant_lineage::dispatch_binding(store, run_id, dispatch, now)?;
    }
    if let Some(id) = approval_id {
        store.verify_consumed_approval_live(id, now)?;
    }
    Ok(now)
}

/// A fresh dispatch or actor cannot erase an unresolved send. Until the
/// future mail broker can prove an independent account/draft identity,
/// conservatively fence sends across this profile's durable effect ledger.
pub(super) fn dispatch_has_unknown_mail_send(
    store: &OrchestrationStore,
    _principal: &AuthenticatedPrincipal,
) -> Result<bool, OrchestrationError> {
    store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM effects WHERE kind='mail.send'
           AND state IN ('prepared','dispatched','in_flight','unknown'))",
            [],
            |row| row.get(0),
        )
        .map_err(|e| super::scheduler::store_err("check unknown mail send", e))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn require_approval_for_action(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    action: &str,
    target: &str,
    canonical_args: &Value,
    require_person_only: bool,
    now: i64,
    approval_id: Option<&str>,
) -> Result<bool, OrchestrationError> {
    let now = store.authorization_now(now);
    if let Some(aid) = approval_id {
        store.consume_approval_bound(
            aid,
            action,
            target,
            canonical_args,
            principal.dispatch_id.as_deref(),
            require_person_only,
            now,
        )?;
        return Ok(true);
    }
    if principal.role == PrincipalRole::Human
        && principal.channel.starts_with("desktop:")
        && principal.dispatch_id.is_none()
        && canonical_args
            .get("humanConfirmed")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return Ok(true);
    }
    Err(OrchestrationError::new(
        ErrorCode::HumanRequired,
        false,
        "orch.error.approvalRequired",
    ))
}

#[cfg(test)]
mod personal_context_tests {
    use super::*;
    #[test]
    fn personal_context_rejects_code_worktrees_and_unclassified_destinations() {
        let store = OrchestrationStore::open_in_memory("profile").unwrap();
        let principal = AuthenticatedPrincipal::desktop_human("main", 1);
        let isolated = GrantScope {
            actions: ["mail.search".to_owned()].into_iter().collect(),
            permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
            permitted_destinations: ["local:personal".into()].into_iter().collect(),
            worktree_root: None,
            expires_at_ms: 100,
            vault_epoch: 1,
        };
        assert!(!dispatch_has_public_code_egress(&store, &principal, &isolated).unwrap());
        for destination in [
            "ssh:fixed-session",
            "storage:object",
            "local:workspace",
            "browser:sandbox",
            "plugin:slug:mail",
            "unknown-dest",
        ] {
            let mut mixed = isolated.clone();
            mixed.permitted_destinations.insert(destination.into());
            assert!(dispatch_has_public_code_egress(&store, &principal, &mixed).unwrap());
        }
        let mut mixed = isolated.clone();
        mixed.actions.insert("worktree:write".into());
        assert!(dispatch_has_public_code_egress(&store, &principal, &mixed).unwrap());
        let mut mixed = isolated;
        mixed.worktree_root = Some("project".into());
        assert!(dispatch_has_public_code_egress(&store, &principal, &mixed).unwrap());
    }

    #[test]
    fn unresolved_mail_effect_is_not_cleared_by_new_actor_or_dispatch() {
        let store = OrchestrationStore::open_in_memory("profile").unwrap();
        let principal = AuthenticatedPrincipal::desktop_human("another-window", 1);
        assert!(!dispatch_has_unknown_mail_send(&store, &principal).unwrap());
        store.conn.execute("INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at) VALUES('old','run','task','old-dispatch','req','mail.send','draft','prepared',1,1)",[]).unwrap();
        for state in ["prepared", "dispatched", "unknown"] {
            store
                .conn
                .execute(
                    "UPDATE effects SET state=?1 WHERE operation_id='old'",
                    [state],
                )
                .unwrap();
            assert!(dispatch_has_unknown_mail_send(&store, &principal).unwrap());
        }
        store
            .conn
            .execute(
                "UPDATE effects SET state='confirmed' WHERE operation_id='old'",
                [],
            )
            .unwrap();
        assert!(!dispatch_has_unknown_mail_send(&store, &principal).unwrap());
    }
}
