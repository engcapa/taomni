//! Core-authoritative grant/worktree resolution, bound approval consumption, and live SQLite
//! identity helpers extracted from `domain_dispatch.rs` (R3-06, R3-09).

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::db_qualification::{DbTargetIdentity, fingerprint_target};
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
        now,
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

/// R5-03: Derive whether this dispatch has any public/external egress from Core grant/effects
/// (NEVER trusting caller self-reported `dispatchHasPublicCodeEgress`).
pub(super) fn dispatch_has_public_code_egress(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    grant: &GrantScope,
) -> Result<bool, OrchestrationError> {
    let grant_has_public_egress = grant.permitted_destinations.iter().any(|d| {
        d.starts_with("public:")
            || d.starts_with("cloud:")
            || d.starts_with("external:")
            || d.starts_with("browser:")
            || d == "github"
            || d == "git:remote"
    });
    if grant_has_public_egress {
        return Ok(true);
    }
    let Some(ref did) = principal.dispatch_id else {
        return Ok(false);
    };
    let prior_public_effect: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM effects
             WHERE dispatch_id = ?1
               AND (kind LIKE 'git.push%' OR kind LIKE 'pr.%' OR kind LIKE 'browser.%' OR kind LIKE 'cloud.%')",
            [did],
            |r| r.get(0),
        )
        .map_err(|e| super::scheduler::store_err("check dispatch public egress", e))?;
    Ok(prior_public_effect > 0)
}

/// R5-03: Derive unknown mail send state strictly from Core `effects` outbox
/// (NEVER trusting caller self-reported `sendStateUnknown`).
pub(super) fn dispatch_has_unknown_mail_send(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
) -> Result<bool, OrchestrationError> {
    let Some(ref did) = principal.dispatch_id else {
        return Ok(false);
    };
    let cnt: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM effects
             WHERE dispatch_id = ?1 AND kind = 'mail.send' AND state IN ('in_flight', 'unknown')",
            [did],
            |r| r.get(0),
        )
        .map_err(|e| super::scheduler::store_err("check unknown mail send", e))?;
    Ok(cnt > 0)
}

pub(super) fn open_sqlite_ro_with_identity(
    db_path: &Path,
) -> Result<(rusqlite::Connection, DbTargetIdentity), OrchestrationError> {
    let canon = std::fs::canonicalize(db_path).map_err(|_| {
        OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.sqliteOpenRoFailed")
    })?;
    let flags =
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = rusqlite::Connection::open_with_flags(&canon, flags).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.sqliteOpenRoFailed",
        )
    })?;
    let _ = conn.execute_batch("PRAGMA query_only = ON;");
    let server_version: String = conn
        .query_row("SELECT sqlite_version()", [], |r| r.get(0))
        .unwrap_or_else(|_| "unknown".into());
    let principal = "ro-handle".to_string();
    let fp = fingerprint_target("sqlite", &canon.to_string_lossy(), &principal);
    Ok((
        conn,
        DbTargetIdentity {
            engine: "sqlite".into(),
            server_version,
            connector: "rusqlite-bundled".into(),
            principal,
            target_fingerprint: fp,
        },
    ))
}

pub(super) fn run_sqlite_ro_stmt(
    conn: &rusqlite::Connection,
    sql: &str,
    param_opt: Option<&str>,
) -> Result<Value, OrchestrationError> {
    let mut stmt = conn.prepare(sql).map_err(|e| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.sqlitePrepare")
            .with_details(json!({ "reason": e.to_string() }))
    })?;
    let col_names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows_out = Vec::new();
    let mut rows = match param_opt {
        Some(p) => stmt.query([p]),
        None => stmt.query([]),
    }
    .map_err(|e| {
        OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.sqliteQueryFailed",
        )
        .with_details(json!({ "reason": e.to_string() }))
    })?;
    while let Some(row) = rows.next().map_err(|_| {
        OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.sqliteRow")
    })? {
        if rows_out.len() >= 200 {
            break;
        }
        let mut obj = serde_json::Map::new();
        for (idx, name) in col_names.iter().enumerate() {
            let val = match row.get_ref(idx) {
                Ok(rusqlite::types::ValueRef::Null) => Value::Null,
                Ok(rusqlite::types::ValueRef::Integer(i)) => json!(i),
                Ok(rusqlite::types::ValueRef::Real(f)) => json!(f),
                Ok(rusqlite::types::ValueRef::Text(b)) => {
                    json!(String::from_utf8_lossy(b).into_owned())
                }
                Ok(rusqlite::types::ValueRef::Blob(b)) => json!(format!("<blob:{}B>", b.len())),
                Err(_) => Value::Null,
            };
            obj.insert(name.clone(), val);
        }
        rows_out.push(Value::Object(obj));
    }
    Ok(json!({ "columns": col_names, "rows": rows_out, "rowCount": rows_out.len() }))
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
