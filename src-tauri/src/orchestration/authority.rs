//! Transactional Run, subtree, and principal binding verification (R4-03, R4-04).
//!
//! All checks run inside the SQLite write transaction against authoritative DB state so
//! Coordinators can never control tasks, dispatches, questions, gates, or mailboxes in
//! another Run or outside their own delegated subtree.

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::{MAX_PARENT_DEPTH, store_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};

#[derive(Debug, Clone)]
pub(crate) struct BoundCaller {
    pub task_id: String,
    pub run_id: String,
    pub dispatch_id: String,
    pub task_role: String,
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied")
}

fn cross_run_denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.crossRunDenied")
}

/// Resolve an active, unfenced Worker/Coordinator caller's authoritative DB identity.
pub(crate) fn resolve_bound_caller(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
) -> Result<BoundCaller, OrchestrationError> {
    if !matches!(
        actor.role,
        PrincipalRole::Worker | PrincipalRole::Coordinator
    ) {
        return Err(denied());
    }
    let dispatch_id = actor.dispatch_id.as_deref().ok_or_else(denied)?;
    let run_id = actor.run_id.as_deref().ok_or_else(denied)?;
    let epoch = i64::try_from(actor.epoch.ok_or_else(denied)?).map_err(|_| denied())?;
    let row: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT t.id, t.role
             FROM dispatches d
             JOIN tasks t ON d.id = t.active_dispatch_id AND d.task_id = t.id
             JOIN runs r ON t.run_id = r.id
             WHERE d.id = ?1 AND t.run_id = ?2 AND d.epoch = ?3
               AND d.state = 'active' AND d.fenced_at IS NULL AND r.state = 'active'",
            params![dispatch_id, run_id, epoch],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("resolve bound caller", e))?;
    let Some((task_id, task_role)) = row else {
        return Err(denied());
    };
    if actor.role == PrincipalRole::Coordinator && task_role != "coordinator" {
        return Err(denied());
    }
    Ok(BoundCaller {
        task_id,
        run_id: run_id.to_string(),
        dispatch_id: dispatch_id.to_string(),
        task_role,
    })
}

/// Return `true` iff `target_task_id` belongs to `run_id` AND equals `ancestor_task_id` or is
/// a descendant of `ancestor_task_id` along `parent_task_id` links.
pub(crate) fn is_task_in_subtree(
    store: &OrchestrationStore,
    run_id: &str,
    ancestor_task_id: &str,
    target_task_id: &str,
) -> Result<bool, OrchestrationError> {
    let mut current = Some(target_task_id.to_string());
    let max_hops = (MAX_PARENT_DEPTH as usize) + 8;
    for _ in 0..max_hops {
        let Some(tid) = current else {
            return Ok(false);
        };
        let row: Option<(String, Option<String>)> = store
            .conn
            .query_row(
                "SELECT run_id, parent_task_id FROM tasks WHERE id = ?1",
                [&tid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("walk task ancestry", e))?;
        let Some((t_run, parent)) = row else {
            return Ok(false);
        };
        if t_run != run_id {
            return Ok(false);
        }
        if tid == ancestor_task_id {
            return Ok(true);
        }
        current = parent;
    }
    Ok(false)
}

/// Verify inside the write transaction that `actor` is authorized to control `target_task_id`.
pub(crate) fn verify_actor_controls_task(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    target_task_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    if !is_task_in_subtree(store, &caller.run_id, &caller.task_id, target_task_id)? {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Verify inside the write transaction that `actor` is authorized to control `target_dispatch_id`.
pub(crate) fn verify_actor_controls_dispatch(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    target_dispatch_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    let target_task: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT t.id, t.run_id FROM dispatches d JOIN tasks t ON t.id = d.task_id WHERE d.id = ?1",
            [target_dispatch_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup dispatch target task", e))?;
    let Some((task_id, run_id)) = target_task else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.dispatchNotFound",
        ));
    };
    if run_id != caller.run_id
        || !is_task_in_subtree(store, &caller.run_id, &caller.task_id, &task_id)?
    {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Verify inside the write transaction that `actor` is authorized to answer `question_id` on `dispatch_id`.
pub(crate) fn verify_actor_controls_question(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    question_id: &str,
    dispatch_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    let row: Option<(String, String, String)> = store
        .conn
        .query_row(
            "SELECT q.dispatch_id, t.id, t.run_id
             FROM questions q
             JOIN dispatches d ON d.id = q.dispatch_id
             JOIN tasks t ON t.id = d.task_id
             WHERE q.id = ?1",
            [question_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup question target", e))?;
    let Some((q_disp, task_id, run_id)) = row else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.questionNotFound",
        ));
    };
    if q_disp != dispatch_id || run_id != caller.run_id {
        return Err(cross_run_denied());
    }
    if task_id == caller.task_id
        || !is_task_in_subtree(store, &caller.run_id, &caller.task_id, &task_id)?
    {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Verify inside the write transaction that `actor` is authorized to resolve `gate_id`.
pub(crate) fn verify_actor_controls_gate(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    gate_id: &str,
) -> Result<(), OrchestrationError> {
    if actor.role == PrincipalRole::Human {
        return Ok(());
    }
    if actor.role != PrincipalRole::Coordinator {
        return Err(denied());
    }
    let caller = resolve_bound_caller(store, actor)?;
    let row: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT run_id, target_id FROM gates WHERE id = ?1",
            [gate_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| store_err("lookup gate target", e))?;
    let Some((run_id, target_id)) = row else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.gateNotFound",
        ));
    };
    if run_id != caller.run_id {
        return Err(cross_run_denied());
    }
    if !is_task_in_subtree(store, &caller.run_id, &caller.task_id, &target_id)? {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// Prevent sending mail into a mailbox owned by a different Run.
pub(crate) fn verify_mail_recipients_in_run(
    store: &OrchestrationStore,
    run_id: &str,
    mailbox_id: &str,
    recipients: &[String],
) -> Result<(), OrchestrationError> {
    let targets: Vec<&str> = if recipients.is_empty() {
        vec![mailbox_id]
    } else {
        recipients.iter().map(String::as_str).collect()
    };
    for mb in targets {
        let existing_run: Option<String> = store
            .conn
            .query_row("SELECT run_id FROM mailboxes WHERE id = ?1", [mb], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| store_err("verify mailbox run", e))?;
        if let Some(owner_run) = existing_run {
            if owner_run != run_id {
                return Err(cross_run_denied());
            }
        }
    }
    Ok(())
}
