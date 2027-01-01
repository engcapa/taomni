//! Explicit dispatch holds for the desktop owner. These never authorize an
//! operation, release an ordinary gate, interrupt a worker or start a retry.
use super::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
    OrchestrationStore, Value, json, req_str,
};
use crate::orchestration::{authority, scheduler::store_err};
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;
use uuid::Uuid;

type Result<T> = std::result::Result<T, OrchestrationError>;
type Reply = (u64, Value, Option<&'static str>, String);

// The namespace is assigned by the writer, never selected by a caller.
// Older coordinator-resolvable gates keep their existing IDs and contract.
pub(in crate::orchestration) const PREFIX: &str = "gate-main-";

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

pub(super) fn authorize(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    writer: &str,
    epoch: u64,
) -> Result<()> {
    let owner = req.command == "gate.create"
        || (req.command == "gate.resolve"
            && (req.params["gateId"]
                .as_str()
                .is_some_and(|id| id.starts_with(PREFIX))
                || req.params.get("expected").is_some()));
    if !owner {
        return Ok(());
    }
    if actor != &AuthenticatedPrincipal::desktop_human("main", actor.authenticated_at_ms) {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.roleDenied",
        ));
    }
    let expected = &req.params["expected"];
    if expected["generation"] != store.generation()
        || expected["writer"] != writer
        || expected["vaultEpoch"] != epoch.to_string()
    {
        return Err(stale());
    }
    Ok(())
}

// Only unclaimed tasks in active runs. An existing owner hold remains
// releasable after an upstream failure. Never hide a foreign/ambiguous gate
// behind a seemingly fresh offer.
const REVIEW: &str = "SELECT t.run_id,t.id,t.revision,g.id,g.version
   FROM tasks t JOIN runs r ON r.id=t.run_id
   LEFT JOIN gates g ON g.target_id=t.id AND g.state!='approved'
   WHERE (?1 IS NULL OR t.id=?1) AND r.state='active'
     AND typeof(t.revision)='integer' AND t.revision BETWEEN 1 AND 9223372036854775806
     AND t.attempt_count=0 AND t.active_dispatch_id IS NULL
     AND json_valid(t.spec_json) AND json_type(t.spec_json)='object' AND COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=0
     AND json_type(t.spec_json,'$.cancelledBy') IS NULL
     AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.task_id=t.id)
     AND ((g.target_id IS NULL AND t.revision<9223372036854775806 AND t.state IN ('ready','pending'))
       OR (t.state IN ('ready','pending','blocked_dependency') AND g.run_id=t.run_id
         AND g.state='open' AND g.version=1 AND g.expires_at IS NULL
         AND g.resolved_at IS NULL AND g.decision IS NULL AND g.principal_ref IS NULL
         AND length(g.id)=42 AND g.id GLOB 'gate-main-*' AND substr(g.id,11) NOT GLOB '*[^0-9a-f]*'
         AND NOT EXISTS(SELECT 1 FROM gates x WHERE x.target_id=t.id AND x.state!='approved' AND x.id IS NOT g.id)))";

fn review(
    row: &rusqlite::Row<'_>,
    writer: &str,
    generation: &str,
    epoch: u64,
) -> rusqlite::Result<(String, Value)> {
    let task: String = row.get(1)?;
    let expected = json!({
        "runId":row.get::<_,String>(0)?, "taskId":task, "writer":writer,
        "generation":generation, "vaultEpoch":epoch.to_string(),
        "taskRevision":row.get::<_,i64>(2)?.to_string(),
        "gateId":row.get::<_,Option<String>>(3)?,
        "revision":row.get::<_,Option<i64>>(4)?.map(|v|v.to_string()),
    });
    Ok((task, expected))
}

pub(in crate::orchestration) fn project(
    store: &OrchestrationStore,
    tasks: &mut Value,
    writer: &str,
    epoch: u64,
) -> rusqlite::Result<()> {
    let Some(tasks) = tasks.as_array_mut() else {
        return Ok(());
    };
    for row in tasks.iter_mut().filter_map(Value::as_object_mut) {
        row.remove("dispatchGate");
    }
    let mut stmt = store.conn.prepare(REVIEW)?;
    let mut offers = stmt
        .query_map([None::<String>], |r| {
            review(r, writer, store.generation(), epoch)
        })?
        .collect::<rusqlite::Result<HashMap<String, Value>>>()?;
    for task in tasks {
        if let Some(id) = task["id"].as_str()
            && let Some(expected) = offers.remove(id)
            && task["runId"] == expected["runId"]
            && task["revision"] == expected["taskRevision"]
        {
            task["dispatchGate"] = expected;
        }
    }
    Ok(())
}

fn current(
    store: &OrchestrationStore,
    task: &str,
    expected: &Value,
    writer: &str,
    epoch: u64,
) -> Result<i64> {
    let (_, actual) = store
        .conn
        .query_row(REVIEW, [task], |r| {
            review(r, writer, store.generation(), epoch)
        })
        .optional()
        .map_err(|e| store_err("review owner gate", e))?
        .ok_or_else(stale)?;
    if actual != *expected {
        return Err(stale());
    }
    actual["taskRevision"]
        .as_str()
        .and_then(|revision| revision.parse::<i64>().ok())
        .ok_or_else(stale)
}

pub(super) fn execute(
    store: &mut OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    writer: &str,
    epoch: u64,
    now: i64,
) -> Result<Reply> {
    if store.conn.is_autocommit() {
        return store.atomic(|store| execute(store, actor, req, writer, epoch, now));
    }
    authorize(store, actor, req, writer, epoch)?;
    let input = &req.params;
    let expected = &input["expected"];
    let task = req_str(expected, "taskId")?;
    let run = req_str(expected, "runId")?;
    let revision = current(store, &task, expected, writer, epoch)?;
    let creating = req.command == "gate.create";
    let shape = if creating {
        if !expected["gateId"].is_null() {
            return Err(stale());
        }
        json!({"expected":expected})
    } else {
        if req.command != "gate.resolve" || !expected["gateId"].is_string() {
            return Err(stale());
        }
        json!({"gateId":expected["gateId"],"revision":expected["revision"],"decision":"allow","expected":expected})
    };
    if input != &shape {
        return Err(stale());
    }
    // Advance the review even after an open/close cycle leaves no blocker.
    let changed = store
        .conn
        .execute(
            "UPDATE tasks SET revision=revision+1,updated_at=?4
             WHERE id=?1 AND run_id=?2 AND revision=?3
               AND active_dispatch_id IS NULL AND attempt_count=0",
            params![task, run, revision, now],
        )
        .map_err(|e| store_err("advance dispatch hold review", e))?;
    if changed != 1 {
        return Err(stale());
    }
    let (gate, seq, state, version) = if creating {
        let id = format!("{PREFIX}{}", Uuid::new_v4().simple());
        let seq = store.insert_gate(&id, &run, &task, None, now)?;
        (id, seq, "open", "1")
    } else {
        let id = req_str(expected, "gateId")?;
        let seq = store.resolve_gate(&id, 1, "allow", &actor.subject, None, now)?;
        (id, seq, "approved", "2")
    };
    Ok((
        seq,
        json!({"runId":run,"taskId":task,"gateId":gate,"state":state,"revision":version}),
        None,
        gate,
    ))
}

pub(super) fn resolve(
    store: &mut OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    writer: &str,
    epoch: u64,
    now: i64,
) -> Result<Reply> {
    let gate = req_str(&req.params, "gateId")?;
    if gate.starts_with(PREFIX) || req.params.get("expected").is_some() {
        return execute(store, actor, req, writer, epoch, now);
    }
    authority::verify_actor_controls_gate(store, actor, &gate)?;
    let version = req.params["revision"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok())
        .ok_or_else(|| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRevision")
        })?;
    let decision = req_str(&req.params, "decision")?;
    let reason = req.params["reason"].as_str();
    let seq = store.resolve_gate(&gate, version, &decision, &actor.subject, reason, now)?;
    Ok((seq, json!({"gateId":gate,"decision":decision}), None, gate))
}

#[cfg(test)]
#[path = "task_gate_tests.rs"]
mod tests;
